#!/usr/bin/env bash
# test-stand-ins.sh — a stand-in that cannot run ends the test; the script under
# test never starts and no real program is called. Recording programs named docker
# and ssh take the place of the real ones, further along PATH.
#   bash scripts/tests/test-stand-ins.sh
# With TMPDIR on a noexec mount, set RECORDERS to a directory that allows programs.
# shellcheck disable=SC2016,SC2034 # the checks are expressions run by eval
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
rec="$(mktemp -d "${RECORDERS:-$tmp}/recorders.XXXXXX")"; trap 'rm -rf "$tmp" "$rec"' EXIT
fail=0
check() { if eval "$2"; then echo "  ok   $1"; else echo "  FAIL $1"; fail=1; fi; }
for name in docker ssh; do
    printf '#!/bin/sh\necho "%s $*" >> "%s/calls"\nexit 98\n' "$name" "$rec" >"$rec/$name"
    chmod 755 "$rec/$name"
done
export PATH="$rec:$PATH"
docker recorder works
check "the recorders record" '[[ "$(cat "$rec/calls")" == "docker recorder works" ]]'
: >"$rec/calls"

under_test='source "$1/scripts/tests/lib/stand-ins.sh"
printf "#!/bin/sh\nexit 0\n" | plant_stand_in "$2/bin" docker
[ "$3" = broken ] && chmod 644 "$2/bin/docker"
arm_stand_ins "$2/bin" docker
[ "$3" = breaks-later ] && chmod 644 "$2/bin/docker"
touch "$2/started"
PATH="$STAND_IN_PATH" bash -c "docker compose down; ssh host true"'
run() { rm -rf "$tmp/case"; mkdir "$tmp/case"; out="$(bash -c "$under_test" _ "$root" "$tmp/case" "$1" 2>&1)"; rc=$?; }

run broken
check "a stand-in that cannot run ends the test (rc=$rc)" '[[ $rc == 97 && "$out" == *"does not run"*"Nothing was started."* ]]'
check "the script under test did not start" '[[ ! -e "$tmp/case/started" ]]'
if [[ -z "${RECORDERS:-}" ]]; then
    run sound
    check "a sound stand-in runs, and ssh is not found (rc=$rc)" '[[ $rc == 127 && -e "$tmp/case/started" && "$out" == *ssh*"not found"* ]]'
    run breaks-later
    check "a stand-in that breaks after the check reaches nothing (rc=$rc)" '[[ $rc == 127 && -e "$tmp/case/started" ]]'
fi

# Each test that plants a stand-in or calls the real docker, with no program allowed
# to run from its temporary directory / without the switch.
unset VISIONCLAW_TESTS_MAY_USE_REAL_DOCKER
if [[ -n "${RECORDERS:-}" ]]; then
    for t in test-dev-inputs test-launch-workspace test-workspace-release; do
        out="$(bash "$root/scripts/tests/$t.sh" 2>&1)"; rc=$?
        check "$t refuses here (rc=$rc)" '[[ $rc == 97 && "$out" == *"does not run"* ]]'
    done
fi
for t in scripts/tests/test-launch-speech scripts/tests/test-launch-decisions scripts/tests/test-federation-contract \
    tests/endpoint-analysis/{crash-timing-analysis,database-specific-tests,load-testing,run-comprehensive-tests}; do
    out="$(bash "$root/$t.sh" 2>&1)"; rc=$?
    check "$t refuses without the switch (rc=$rc)" '[[ $rc == 97 && "$out" == *VISIONCLAW_TESTS_MAY_USE_REAL_DOCKER=1* ]]'
done
check "no real program was called" '[[ ! -s "$rec/calls" ]]'
exit $fail
