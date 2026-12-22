#!/usr/bin/env bash
# Exercise the SDK and catalogue with a fake Docker client and no live bindings.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
launch=$root/scripts/launch.sh
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp"; rm -rf -- "$tmp"' EXIT
# shellcheck source=lib/stand-ins.sh
. "$root/scripts/tests/lib/stand-ins.sh"
export RELEASE="$tmp/output"
export STRATUM_TOOLCHAIN_IMAGE="registry.example/workhorse@sha256:$(printf '%064d' 42)"
plant_stand_in "$tmp/bin" docker <<'DOCKER'
#!/usr/bin/env bash
set -eu
[[ $# == 6 && $1 == buildx && $2 == build && $3 == --load && $4 == --iidfile ]]
[[ $5 == "$RELEASE/image.id" && $6 == "$RELEASE/context" ]]
printf 'sha256:%064d\n' 1 > "$5"
DOCKER
arm_stand_ins "$tmp/bin" docker
export PATH="$STAND_IN_PATH"
reject() {
    if "$launch" "$@" >/dev/null 2>&1; then
        echo "Unexpected success: $*" >&2
        exit 1
    fi
}
reject workspace-stage "$tmp/duplicate" --binary "$STRATUM_WORKER_BIN/stratum-skills"
cp "$tmp/bin/docker" "$tmp/stratum-workspace-attach"
reject workspace-stage "$tmp/reserved" --binary "$tmp/stratum-workspace-attach"
cp "$tmp/bin/docker" "$tmp/stratum-notebook"
reject workspace-stage "$tmp/both" --notebooks --binary "$tmp/stratum-notebook"
reject workspace-stage "$tmp/conflict" --local-tools
STRATUM_TOOLCHAIN_IMAGE=registry.example/workhorse:latest reject workspace-stage "$tmp/unpinned"
"$launch" workspace-build "$RELEASE"
reject workspace-stage "$RELEASE"
STRATUM_SDK=$(realpath "$STRATUM_SDK")
STRATUM_WORKER_BIN=$(realpath "$STRATUM_WORKER_BIN")
cd "$RELEASE"
same_file() {
    local left right
    left=$(sha256sum "$1")
    right=$(sha256sum "$2")
    [[ ${left%% *} == "${right%% *}" ]]
}
[[ -s image.id && $(stat -c %a .) == 700 && $(stat -c %a context/etc/stratum) == 755 ]]

same_file context/etc/stratum/profile.toml "$STRATUM_SDK/deploy/workhorse/profile.toml"

same_file context/etc/stratum/sessions.toml "$STRATUM_SDK/deploy/workspace/sessions.toml"
[[ ! -e store/profile.toml && ! -e context/store && ! -e context/notebooks ]]
jq -e '.skills | length == 108' store/index.json >/dev/null
for sample in hermes-scheduler/examples/jobs.json codex-companion/examples/{review.json,slots.rs} stream-chain/examples/{analysis.json,refactor.json,test.json,optimise.json,availability.json,availability.sh} skill-tuning/examples/{spec.json,edits.json,search-target.sh} cuda/example/kernel.cu pytorch-ml/example/train.py unsloth/example/train.py unsloth/example/job.json token-audit/examples/{claude,codex}.jsonl tree-search-coder/examples/{local,model}.json sparc-methodology/{references/roles.md,examples/slots.rs} voyager-skill-library/examples/{slots,metadata}.json expel-lesson-extractor/examples/{task,model}.json; do
    same_file "$root/stratum/skills/$sample" "store/$sample"
done
find context store -type l -printf '%p -> %l\n' | LC_ALL=C sort | same_file - SYMLINKS
sha256sum --check --quiet SHA256SUMS

# Bind one real package to a synthetic installation and compare both profiles.
socket=pod-00000000000000000000000000000001
mkdir -p "$tmp/bind/skills/docs-review"
cp "$root/stratum/sidecars/docs-review/SKILL.md" "$tmp/bind/skills/docs-review/"
cat > "$tmp/bind/catalogue.toml" <<EOF
[[skill]]
name = "docs-review"
class = "sidecar"
action = "keep"
tier0 = true
mcp = ["$socket"]
EOF
cat > "$tmp/bind/profile.toml" <<EOF
schema = "stratum-profile/1"
[[feature]]
name = "docs-review"
[feature.mcp.$socket]
command = "/usr/local/bin/stratum-ws-bridge"
args = ["stdio", "--socket", "/run/member-apps/$socket.sock"]
EOF
"$launch" workspace-stage "$tmp/member" --notebooks --bindings "$tmp/bind"
same_file context/etc/stratum/profile.toml "$tmp/member/context/etc/stratum/profile.toml"
grep -Fq "stratum-notebook session start buildcheck" "$tmp/member/context/Dockerfile"
[[ -x $tmp/member/context/notebooks/stratum-notebook ]]
same_file "$root/stratum/clients/notebooks/stratum_kernel.py" "$tmp/member/context/notebooks/stratum_kernel.py"
grep -Fq "$socket" "$tmp/member/store/profile.toml"
jq -e '.skills | length == 109' "$tmp/member/store/index.json" >/dev/null
echo "Standalone and member stores, release isolation and build arguments passed."
