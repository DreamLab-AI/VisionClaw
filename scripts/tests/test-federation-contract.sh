#!/usr/bin/env bash
# No daemon or running services required. Optional first argument is a bridge checkout.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd -P)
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
render() {
    env -i PATH="$PATH" HOME="$HOME" VISIONCLAW_AGENT_KEY=fixture SOLID_PROXY_SECRET_KEY=fixture CLOUDFLARE_TUNNEL_TOKEN=fixture "$@" \
        docker compose --env-file /dev/null "${files[@]}" --profile '*' config --no-env-resolution --format json
}

# Plain VisionClaw: no separate checkout is mounted or named.
files=(-f docker-compose.unified.yml)
render | jq -e --arg root "$root" '
      .services as $services |
      ($services.codescape.environment) as $env |
      ($services.visionclaw.volumes | any(.source == $root + "/src" and .target == "/app/src" and .read_only)) and
      ([$services[].volumes[]? | select(.type == "bind") | .source] | all(test("/(agentbox|stratum)(/|$)") | not)) and
      ([$env.CODESCAPE_PATH_MAP, $env.CODESCAPE_REPO] | all((contains("/repos/estate/agentbox") or contains("stratum-extensions")) | not))
    ' >/dev/null

# The optional overlay mounts only source directories of the operator's checkout.
ext=/fixture/extensions
files=(-f docker-compose.unified.yml -f docker-compose.stratum-extensions.yml)
render STRATUM_EXTENSIONS_DIR="$ext" | jq -e --arg ext "$ext" '
      .services.codescape as $codescape |
      ($codescape.environment) as $env |
      "/repos/estate/stratum-extensions" as $scene |
      ($env.CODESCAPE_REPO | split(",") | index("stratum-extensions=" + $scene) != null) and
      ($env.CODESCAPE_PATH_MAP | split(":") | index("/home/devuser/workspace/project/stratum=" + $scene) != null) and
      ([$env.CODESCAPE_PATH_MAP, $env.CODESCAPE_REPO] | all(contains("/repos/estate/agentbox") | not)) and
      ([$codescape.volumes[] | select(.type == "bind" and (.source | startswith($ext + "/")))] as $mounts |
        ($mounts | all(.read_only and (.target == $scene + (.source | ltrimstr($ext))))) and
        ([$mounts[].target | ltrimstr($scene + "/")] | sort) == [".gitignore","clients","jobs","providers","scripts","sidecars","skills"])
    ' >/dev/null
if render 2>/dev/null >/dev/null; then
    echo 'The extensions overlay must refuse to render without STRATUM_EXTENSIONS_DIR' >&2
    exit 1
fi
echo "Federation contract and source mounts verified"
