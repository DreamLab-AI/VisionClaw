#!/usr/bin/env bash
# Run without an operator key, gate, daemon or application checkout.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp"; rm -rf -- "$tmp"' EXIT
# shellcheck source=lib/stand-ins.sh
. "$root/scripts/tests/lib/stand-ins.sh"
stand_ins_can_run "$tmp"
mkdir -p "$tmp/bin" "$tmp/project/scripts"
cp "$root/scripts/launch.sh" "$tmp/project/scripts/"
launch="$tmp/project/scripts/launch.sh"
echo 'echo loaded >> "$EVENTS"; export DEPLOY_ONLY=bad STRATUM_ORIGIN=https://wrong.invalid' > "$tmp/project/.env.dev"
plant_stand_in "$tmp/bin" stratum <<'SH'
#!/bin/bash
set -eu
[[ -z ${DEPLOY_ONLY:-} && $STRATUM_ORIGIN == https://member.invalid ]] || exit 99
printf 'client %s\n' "$*" >> "$EVENTS"
exit "${CLIENT_RESULT:-0}"
SH
plant_stand_in "$tmp/bin" docker <<'SH'
#!/bin/bash
echo docker >> "$EVENTS"
exit 70
SH
arm_stand_ins "$tmp/bin" stratum docker
export EVENTS="$tmp/events" PATH="$STAND_IN_PATH" STRATUM_ORIGIN=https://member.invalid
export STRATUM_KEY_FILE="$tmp/member.nsec" STRATUM_WORKSPACE_SESSION=alpha
: > "$STRATUM_KEY_FILE"
chmod 600 "$STRATUM_KEY_FILE"
"$launch" workspace project --cols 98
"$launch" workspace-status --json
rc=0
CLIENT_RESULT=39 "$launch" workspace || rc=$?
[[ $rc == 39 ]]
[[ $(cat "$EVENTS") == $'client attach project --cols 98\nclient app capabilities --json\nclient attach' ]]
: > "$EVENTS"
for command in restart-agent rebuild-agent 'up dev --with-agent' 'down --with-workspace'; do
    read -ra args <<<"$command"
    rc=0
    "$launch" "${args[@]}" 2>/dev/null || rc=$?
    [[ $rc == 64 ]]
done
[[ ! -s $EVENTS ]]

# Run the real dispatcher with the deployment boundary instrumented.
cat >"$tmp/stack" <<'SH'
export LAUNCH_SH_NO_MAIN=1
source "$LAUNCH" up dev --with-workspace
launch_stack() {
    [[ -z ${STRATUM_KEY_FILE:-} && -z ${STRATUM_ORIGIN:-} ]] || exit 98
    load_env_config
    return "$STACK_RESULT"
}
main up dev --with-workspace
SH
export LAUNCH="$launch"
rc=0
STRATUM_KEY_FILE="$tmp/missing" STACK_RESULT=0 bash "$tmp/stack" 2>/dev/null || rc=$?
[[ $rc == 64 && ! -s $EVENTS ]]
rc=0
STRATUM_WORKSPACE_SESSION=-bad STACK_RESULT=0 bash "$tmp/stack" 2>/dev/null || rc=$?
[[ $rc == 64 && ! -s $EVENTS ]]
rc=0
STACK_RESULT=7 bash "$tmp/stack" || rc=$?
[[ $rc == 7 && $(cat "$EVENTS") == loaded ]]
: > "$EVENTS"
STACK_RESULT=0 bash "$tmp/stack"
[[ $(cat "$EVENTS") == $'loaded\nclient attach -- alpha' ]]
echo "Member command, deployment isolation, exit and retirement checks passed."
