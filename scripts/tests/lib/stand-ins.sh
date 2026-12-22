# shellcheck shell=bash
# stand-ins.sh — programs a test plants in place of real ones (docker, cargo …).
#
# A stand-in that is only put first on PATH is not enough. Where the temporary
# directory is mounted noexec it cannot run, the shell goes on along PATH, and
# the script under test calls the real docker. So a test
#
#   1. plants each stand-in with `plant_stand_in DIR NAME < script`,
#   2. calls `arm_stand_ins DIR NAME...`, which runs every one by its absolute
#      path, checks that each name resolves to it, and ends the test if not,
#   3. starts the script under test with PATH="$STAND_IN_PATH", which holds the
#      stand-ins and the named system tools below, and nothing else.
#
# A test that calls the real docker on purpose starts with `needs_real_docker`.

# What the scripts under test may use from the system. Never add a program that
# reaches a daemon, another machine or another user: no docker, ssh, sudo,
# systemctl, curl.
STAND_IN_TOOLS=(awk basename bash cat chmod cmp comm cp cut date diff dirname env expr find flock
    git grep head hostname id install jq ln ls mkdir mktemp mv nohup nproc od paste printf python3 readlink
    realpath rm rmdir sed seq setsid sh sha256sum sleep sort stat tac tail tar tee test timeout touch tput tr
    true uname uniq wc xargs yq)
# These must be stand-ins or absent.
STAND_IN_GUARDED=(docker docker-compose podman ssh scp sudo systemctl supervisorctl cloudflared)

stand_ins_refuse() {
    echo "stand-ins: $* Nothing was started." >&2
    exit 97
}

# plant_stand_in DIR NAME < script : the script must begin with a `#!` line.
plant_stand_in() {
    local file="$1/$2" first
    IFS= read -r first
    [[ "$first" == '#!'* ]] || stand_ins_refuse "the stand-in for $2 has no #! line."
    mkdir -p "$1"
    {
        printf '%s\n' "$first"
        # shellcheck disable=SC2016 # expanded by the stand-in
        printf '[ "${1-}" = --stand-in ] && { echo "stand-in %s"; exit 0; }\n' "$2"
        cat
    } >"$file"
    chmod 755 "$file"
}

# arm_stand_ins DIR NAME... : sets STAND_IN_PATH, or ends the test with status 97.
arm_stand_ins() {
    local dir="$1" name found said tools
    shift
    for name in "$@"; do
        said="$("$dir/$name" --stand-in 2>&1)" || true
        [[ "$said" == "stand-in $name" ]] || stand_ins_refuse \
            "the stand-in for $name does not run ($said). If $dir is on a noexec mount, set TMPDIR to a directory that allows programs."
    done
    tools="$dir/.tools"
    mkdir -p "$tools"
    for name in "${STAND_IN_TOOLS[@]}"; do
        found="$(type -P "$name")" && ln -sf "$found" "$tools/$name"
    done
    for name in "$@"; do
        found="$(PATH="$dir:$tools" type -P "$name")" || true
        [[ "$found" == "$dir/$name" ]] || stand_ins_refuse "$name resolves to '$found', not to its stand-in."
    done
    for name in "${STAND_IN_GUARDED[@]}"; do
        found="$(PATH="$dir:$tools" type -P "$name")" || true
        [[ -z "$found" || "$found" == "$dir/$name" ]] || stand_ins_refuse "the real $name ($found) is within reach."
    done
    # shellcheck disable=SC2034 # read by the sourcing test
    STAND_IN_PATH="$dir:$tools"
}

# stand_ins_can_run DIR : for the top of a test that plants its stand-ins later.
stand_ins_can_run() {
    printf '#!/bin/sh\n' | plant_stand_in "$1/.probe" docker
    arm_stand_ins "$1/.probe" docker
}

# needs_real_docker WHAT : refuses unless the caller has said yes to WHAT.
needs_real_docker() {
    [[ "${VISIONCLAW_TESTS_MAY_USE_REAL_DOCKER:-}" == 1 ]] && return 0
    echo "This test calls the real docker: $1" >&2
    echo "Set VISIONCLAW_TESTS_MAY_USE_REAL_DOCKER=1 to run it. Nothing was started." >&2
    exit 97
}
