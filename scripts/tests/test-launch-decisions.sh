#!/usr/bin/env bash
# Render both routes without a daemon, production env files or provider credentials.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$root"
mkdir -p "$tmp/stratum/providers/system-one"
cp docker-compose.unified.yml "$tmp/"
cp stratum/providers/system-one/consumers.yaml "$tmp/stratum/providers/system-one/"
cat >"$tmp/.env" <<'ENV'
VISIONCLAW_AGENT_KEY=fixture
SOLID_PROXY_SECRET_KEY=fixture
CLOUDFLARE_TUNNEL_TOKEN=fixture
VISIONCLAW_JEV_ENDPOINT=https://example.invalid
VISIONCLAW_JEV_ALLOW_CLOUD=1
LOOM_JEV_ALLOW_CLOUD=1
CODESCAPE_JEV_ALLOW_CLOUD=1
VISIONCLAW_JEV_KEY_ENV=TYPESAFE_API_KEY
TYPESAFE_API_KEY=test-only
ENV
for route in external local; do
    env -i PATH="$PATH" HOME="$HOME" LAUNCH_SH_NO_MAIN=1 STRATUM_DECISIONS="$route" \
        bash -c 'source "$1/scripts/launch.sh"; PROJECT_ROOT=$2; COMPOSE_FILE="$2/docker-compose.unified.yml"
          COMPOSE_PROFILES=dev,prod,loom,codescape,tunnel
          docker_compose config --format json' _ "$root" "$tmp" >"$tmp/$route.json"
done
DECISION_WEIGHTS=/fixture docker compose --env-file /dev/null \
    -f stratum/providers/system-one/compose.yaml config --format json >"$tmp/provider.json"
python3 - "$tmp" "${JEV_DEPLOYMENT_TEST:-}" <<'PY'
import json, pathlib, subprocess, sys
def config(name):
    return json.loads((pathlib.Path(sys.argv[1]) / (name + ".json")).read_text())
provider = config("provider")
network = provider["networks"]["decisions"]
assert network["internal"]
engine = provider["services"]["engine"]
assert "stratum-decision-facade" in engine["networks"]["decisions"]["aliases"]
assert all(p["host_ip"] == "127.0.0.1" and p["target"] == 8097 for p in engine["ports"])
assert provider["services"]["facade"]["network_mode"] == "service:engine"
local, external = config("local"), config("external")
route = local["networks"]["stratum_decisions"]
assert route["external"] and route["name"] == network["name"]
assert "stratum_decisions" not in external["networks"]
assert "stratum_decisions" not in local["services"]["cloudflared"]["networks"]
for name, prefix in [("visionclaw","VISIONCLAW"), ("visionclaw-production","VISIONCLAW"),
                     ("loom","LOOM"), ("codescape","CODESCAPE")]:
    service = local["services"][name]
    assert set(service["networks"]) == {"stratum_decisions", "visionclaw_network"}
    env = service["environment"]
    assert env[prefix + "_JEV_ENDPOINT"] == "http://stratum-decision-facade:8097/v1/systemone"
    assert env[prefix + "_JEV_MODEL"] == "laya-typed-decisions"
    assert env[prefix + "_JEV_LOCAL"] == "1"
    assert env[prefix + "_JEV_ALLOW_CLOUD"] == env["AGENTBOX_SYSTEM_ONE_PROXY"] == "0"
    assert env[prefix + "_JEV_KEY_ENV"] == env["TYPESAFE_API_KEY"] == env["AGENTBOX_SYSTEM_ONE_ENDPOINT"] == ""
    assert all("stratum-decision-facade" in env[k].split(",") for k in ["NO_PROXY", "no_proxy"])
    old = external["services"][name]["environment"]
    assert old[prefix + "_JEV_ALLOW_CLOUD"] == "1"
    if prefix == "VISIONCLAW" and sys.argv[2]:
        subprocess.run([sys.argv[2], "--ignored", "--exact", "resolved_local_route_covers_all_items"],
                       env=env, check=True)
PY
export LAUNCH_SH_NO_MAIN=1
source "$root/scripts/launch.sh"
engine_id=$(printf 'a%.0s' {1..64})
facade_id=$(printf 'b%.0s' {1..64})
docker() {
    case "$1" in
        network) printf '[{"Internal":%s,"Labels":{"com.docker.compose.project":"stratum-decisions","com.docker.compose.network":"decisions"}}]' "$internal" ;;
        ps) if [[ "$*" == *service=engine* ]]; then echo "$engine_id"; else echo "$facade_id"; fi ;;
        inspect) printf '[{"Id":"%s","NetworkSettings":{"Networks":{"stratum-decisions_decisions":{"Aliases":["stratum-decision-facade"]}}}},{"HostConfig":{"NetworkMode":"container:%s"}}]' "$engine_id" "$owner" ;;
        *) return 1 ;;
    esac
}
internal=true owner=$engine_id STRATUM_DECISIONS=local
check_decision_route
if internal=false check_decision_route 2>/dev/null; then exit 1; fi
if owner=$facade_id check_decision_route 2>/dev/null; then exit 1; fi
if facade_id="" check_decision_route 2>/dev/null; then exit 1; fi
if STRATUM_DECISIONS=typo check_decision_route 2>/dev/null; then exit 1; fi
echo "Decision routes, service settings, network isolation and failure handling passed."
