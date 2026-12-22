#!/usr/bin/env bash
# No daemon or running services required. Optional first argument is a bridge checkout.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd -P)
# shellcheck source=lib/stand-ins.sh
. "$root/scripts/tests/lib/stand-ins.sh"
needs_real_docker "it renders the compose file with \`docker compose config\`."
reference=${1:-}
if [[ -n $reference ]]; then
    reference=$(realpath -e "$reference/schema/federation-kinds.json")
fi
cd "$root"
contract=src/uri/federation-kinds.json
# Exported from 2496889c00ec939f8c70f82e509304b38972f638 (ADR-2061).
echo "beb954700b8d3e9b8e67275a883c74f8d7ccff01219c937f89c1ec4b5425886c  $contract" | sha256sum -c -
if [[ -n $reference ]]; then
    [[ $(sha256sum < "$reference") == "$(sha256sum < "$contract")" ]] ||
        { echo "Bridge contract drift in $reference" >&2; exit 1; }
fi
grep -Fxq "agentbox/" .dockerignore
grep -Fq 'include_str!("federation-kinds.json")' src/uri/mod.rs
if grep -nE 'agentbox/schema|COPY .*agentbox/' Dockerfile.unified scripts/gpu-physics-gate.sh src/uri/mod.rs; then
    echo 'Build depends on a separate checkout' >&2
    exit 1
fi

# Inspect defaults without reading deployment secrets or inheriting site overrides.
env -i PATH="$PATH" HOME="$HOME" VISIONCLAW_AGENT_KEY=fixture SOLID_PROXY_SECRET_KEY=fixture CLOUDFLARE_TUNNEL_TOKEN=fixture \
    docker compose --env-file /dev/null -f docker-compose.unified.yml --profile '*' \
    config --no-env-resolution --format json |
    jq -e --arg root "$root" '
      .services as $services |
      ($services.codescape.environment) as $env |
      "/repos/estate/stratum-extensions" as $scene |
      ($services.visionclaw.volumes | any(.source == $root + "/src" and .target == "/app/src" and .read_only)) and
      ([$services[].volumes[]? | select(.type == "bind") | .source] | all(test("/agentbox(/|$)") | not)) and
      ($env.CODESCAPE_REPO | split(",") | index("stratum-extensions=" + $scene) != null) and
      ($env.CODESCAPE_PATH_MAP | split(":") | index("/home/devuser/workspace/project/stratum=" + $scene) != null) and
      ([$env.CODESCAPE_PATH_MAP, $env.CODESCAPE_REPO] | all(contains("/repos/estate/agentbox") | not)) and
      ([$services.codescape.volumes[] | select(.type == "bind" and (.source == $root + "/stratum" or (.source | startswith($root + "/stratum/"))))] as $mounts |
        ($mounts | all(.read_only and (.target == $scene + (.source | ltrimstr($root + "/stratum"))))) and
        ([$mounts[].target | ltrimstr($scene + "/")] | sort) == [".gitignore","clients","jobs","providers","scripts","sidecars","skills"])
    ' >/dev/null
echo "Federation contract and source mounts verified"
