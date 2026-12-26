#!/usr/bin/env bash
# A stop of the production container reaches the server, which saves before it ends (ADR-2252).
# Runs scripts/production-startup.sh with stand-ins for the server, nginx and nc. Needs no Docker.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/app" "$T/bin"
fails=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; fails=$((fails + 1)); }

sed -e "s#/app/#$T/app/#g" -e "s#/var/#$T/var/#g" "$ROOT/scripts/production-startup.sh" > "$T/start.sh"
cat > "$T/app/visionclaw-server" <<S
#!/usr/bin/env bash
trap 'sleep 0.5; echo saved > "$T/saved"; exit 0' TERM
[ -e "$T/crash" ] && exit 3
echo up > "$T/server-up"
while :; do sleep 0.1; done
S
cat > "$T/bin/nginx" <<S
#!/usr/bin/env bash
trap 'echo stopped > "$T/nginx-stopped"; exit 0' TERM QUIT
echo up > "$T/nginx-up"
while [ ! -e "$T/nginx-dies" ]; do sleep 0.1; done
exit 4
S
printf '#!/usr/bin/env bash\n[ -e "%s/bound" ]\n' "$T" > "$T/bin/nc"
printf '#!/usr/bin/env bash\nexit 1\n' > "$T/bin/nvidia-smi"
chmod +x "$T/app/visionclaw-server" "$T"/bin/*

# start <file to wait for>: runs the script and waits until the file is there.
start() {
  rm -f "$T"/{saved,server-up,nginx-up,nginx-stopped,nginx-dies}
  PATH="$T/bin:$PATH" bash "$T/start.sh" > "$T/log" 2>&1 &
  PID=$!
  for _ in {1..100}; do [ -e "$T/$1" ] && return; sleep 0.1; done
  bad "it did not start: $(cat "$T/log")"
}
# ended: waits up to 8 s, less than Docker's grace period, and sets CODE.
ended() {
  for _ in {1..80}; do kill -0 "$PID" 2>/dev/null || { wait "$PID"; CODE=$?; return 0; }; sleep 0.1; done
  kill -9 "$PID"; pkill -9 -f "$T/" ; CODE=none; return 1
}

touch "$T/bound"
start nginx-up; kill -TERM $PID
ended && ok "a stop ends the script in time" || bad "the script ran on after a stop"
[ -e "$T/saved" ] && ok "the server ended by itself and saved" || bad "the server did not save"
[ -e "$T/nginx-stopped" ] && ok "nginx was stopped" || bad "nginx was not stopped"
[ "$CODE" = 143 ] && ok "the exit code says that it was stopped" || bad "exit code $CODE"

start nginx-up; touch "$T/nginx-dies"
ended; [ "$CODE" = 4 ] && ok "nginx ending ends the container with its code" || bad "exit code $CODE"
[ -e "$T/saved" ] && ok "and the server saves then too" || bad "the server did not save"

rm "$T/bound"; start server-up; kill -TERM $PID
ended; [ "$CODE" = 143 ] && [ -e "$T/saved" ] && ok "a stop during the start works" || bad "a stop during the start: $CODE"

touch "$T/crash"; rm -f "$T/saved"
PATH="$T/bin:$PATH" bash "$T/start.sh" > "$T/log" 2>&1 & PID=$!
ended; [ "$CODE" = 3 ] || [ "$CODE" = 1 ] && ok "a server that crashes at the start ends the script" || bad "exit code $CODE"

[ $fails = 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
