#!/usr/bin/env bash
# Render all routes without a daemon, production env files or provider credentials.
# The provider manifests live in the operator's Stratum extensions checkout: set
# STRATUM_EXTENSIONS_DIR to render them. Without it the render is skipped and the
# route checks run against fixtures.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$root"
if [[ -n ${STRATUM_EXTENSIONS_DIR:-} ]]; then
ext=$(cd "$STRATUM_EXTENSIONS_DIR" && pwd)
mkdir -p "$tmp/ext/providers/system-one"
cp docker-compose.unified.yml docker-compose.stratum-extensions.yml "$tmp/"
cp "$ext/providers/system-one/consumers.yaml" "$tmp/ext/providers/system-one/"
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
STRATUM_ROUTE_MODEL=poison
STRATUM_ROUTE_NETWORK=poison
ENV
for route in external local openjev; do
    env -i PATH="$PATH" HOME="$HOME" LAUNCH_SH_NO_MAIN=1 STRATUM_DECISIONS="$route" STRATUM_EXTENSIONS_DIR="$tmp/ext" \
        bash -c 'source "$1/scripts/launch.sh"; PROJECT_ROOT=$2; COMPOSE_FILE="$2/docker-compose.unified.yml"
          COMPOSE_PROFILES=dev,prod,loom,codescape,tunnel
          docker_compose config --format json' _ "$root" "$tmp" >"$tmp/$route.json"
done
DECISION_WEIGHTS=/fixture docker compose --env-file /dev/null \
    -f "$ext/providers/system-one/compose.yaml" config --format json >"$tmp/provider.json"
OPENJEV_MODEL_DIR=/fixture OPENJEV_WEIGHTS_SHA256=fixture docker compose --env-file /dev/null \
    -f "$ext/providers/system-one/openjev.yaml" config --format json >"$tmp/openjev-provider.json"
python3 - "$tmp" "${JEV_DEPLOYMENT_TEST:-}" "$ext" <<'PY'
import json, os, pathlib, subprocess, sys

def check_gpu(base, overlay, selector, backend):
    cmd = ["docker", "compose", "--env-file", "/dev/null", "-f", base,
           "-f", overlay, "-f", "embeddings.yaml", "-f", "broker.yaml", "config", "--format", "json"]
    env = dict(PATH=os.environ["PATH"], HOME=os.environ["HOME"], DECISION_WEIGHTS="/fixture",
               OPENJEV_MODEL_DIR="/fixture", OPENJEV_WEIGHTS_SHA256="fixture", DECISION_EMBED_GID="123", DECISION_SOCKET_DIR="/fixture/broker")
    for device in [None, "", "2", "GPU-12345678-1234-1234-1234-123456789abc"]:
        result = subprocess.run(cmd, cwd=sys.argv[3] + "/providers/system-one", capture_output=True,
                                env=env if device is None else {**env, selector: device})
        if not device:
            assert result.returncode and selector.encode() in result.stderr
            continue
        result.check_returncode()
        services = json.loads(result.stdout)["services"]
        assert services["engine"]["environment"][backend] == "cuda"
        for name, service in services.items():
            assert "ports" not in service
            mounts = [v for v in service["volumes"] if v["target"] == "/run/decision-broker"]
            if name == "facade":
                assert service["environment"]["SSO_BROKER_SOCKET"] == "/run/decision-broker/decision.sock"
                assert len(mounts) == 1 and mounts[0]["source"] == "/fixture/broker"
            else:
                assert not mounts
            assert "gpus" not in service
            devices = service.get("deploy", {}).get("resources", {}).get("reservations", {}).get("devices", [])
            assert devices == ([dict(driver="nvidia", capabilities=["gpu"], device_ids=[device])]
                               if name == "engine" else [])

check_gpu("compose.yaml", "gpu.yaml", "DECISION_GPU", "LAYA_DEVICE")
check_gpu("openjev.yaml", "openjev-gpu.yaml", "OPENJEV_GPU", "OPENJEV_DEVICE")

def config(name):
    return json.loads((pathlib.Path(sys.argv[1]) / (name + ".json")).read_text())
for route_name, provider_name, expected_model in [
        ("local","provider","laya-typed-decisions"), ("openjev","openjev-provider","openjev")]:
    provider = config(provider_name)
    for service in provider["services"].values():
        assert "gpus" not in service and "devices" not in service.get("deploy", {}).get("resources", {}).get("reservations", {})
    network = provider["networks"]["decisions"]
    assert network["internal"]
    if route_name == "openjev":
        assert provider["services"]["facade"]["environment"]["SSO_MODEL"] == expected_model
        assert provider["services"]["engine"]["volumes"][0]["read_only"]
    engine = provider["services"]["engine"]
    assert "stratum-decision-facade" in engine["networks"]["decisions"]["aliases"]
    assert all("ports" not in service for service in provider["services"].values())
    assert provider["services"]["facade"]["network_mode"] == "service:engine"
    local, external = config(route_name), config("external")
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
        assert env[prefix + "_JEV_MODEL"] == expected_model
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
else
    echo 'STRATUM_EXTENSIONS_DIR unset: provider manifest render skipped'
fi
export LAUNCH_SH_NO_MAIN=1
source "$root/scripts/launch.sh"
# Local routes need the extensions checkout and fail before any Docker call.
docker() { echo "unexpected docker $*" >&2; return 99; }
for route in local openjev; do
    if (unset STRATUM_EXTENSIONS_DIR; STRATUM_DECISIONS=$route check_decision_route) 2>"$tmp/err"; then exit 1; fi
    grep -q STRATUM_EXTENSIONS_DIR "$tmp/err"
    if (unset STRATUM_EXTENSIONS_DIR; COMPOSE_PROFILES=dev STRATUM_DECISIONS=$route docker_compose config) 2>"$tmp/err"; then exit 1; fi
    grep -q STRATUM_EXTENSIONS_DIR "$tmp/err"
done
(unset STRATUM_EXTENSIONS_DIR; STRATUM_DECISIONS=external check_decision_route)
mkdir -p "$tmp/fixture-ext"
export STRATUM_EXTENSIONS_DIR="$tmp/fixture-ext"
engine_id=$(printf 'a%.0s' {1..64})
facade_id=$(printf 'b%.0s' {1..64})
docker() {
    case "$1" in
        network) printf '[{"Internal":%s,"Labels":{"com.docker.compose.project":"%s","com.docker.compose.network":"decisions"}}]' "$internal" "$fixture_project" ;;
        ps) [[ "$*" == *"project=$fixture_project"* ]] || return 1; if [[ "$*" == *service=engine* ]]; then echo "$engine_id"; else echo "$facade_id"; fi ;;
        inspect) printf '[{"Id":"%s","NetworkSettings":{"Networks":{"%s_decisions":{"Aliases":["stratum-decision-facade"]}}}},{"HostConfig":{"NetworkMode":"container:%s"}}]' "$engine_id" "$fixture_project" "$owner" ;;
        *) return 1 ;;
    esac
}
fixture_project=stratum-decisions internal=true owner=$engine_id STRATUM_DECISIONS=local
check_decision_route
if STRATUM_DECISIONS=openjev check_decision_route 2>/dev/null; then exit 1; fi
fixture_project=stratum-openjev STRATUM_DECISIONS=openjev check_decision_route
if internal=false check_decision_route 2>/dev/null; then exit 1; fi
if owner=$facade_id check_decision_route 2>/dev/null; then exit 1; fi
if facade_id="" check_decision_route 2>/dev/null; then exit 1; fi
if STRATUM_DECISIONS=typo check_decision_route 2>/dev/null; then exit 1; fi
echo "Decision routes, service settings, network isolation and failure handling passed."
