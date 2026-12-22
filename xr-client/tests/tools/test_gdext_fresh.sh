#!/usr/bin/env bash
# Tests for tools/gdext-fresh.sh: the launch guard that builds the GDExtension
# library the Godot editor binary loads (the .gdextension linux.debug entry)
# and refuses to launch on a library older than the Rust source.
#
# Each case builds a throwaway project with a fake cargo, so no Rust toolchain
# or Godot is needed.  Usage (from xr-client/):  bash tests/tools/test_gdext_fresh.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/../.." && pwd)"
guard="$here/tools/gdext-fresh.sh"
pass=0
fail=0

work="$(mktemp -d "${TMPDIR:-/tmp}/gdext-fresh-test.XXXXXX")"
trap 'rm -r "$work"' EXIT
# shellcheck source=../../../scripts/tests/lib/stand-ins.sh
. "$here/../scripts/tests/lib/stand-ins.sh"
stand_ins_can_run "$work"

# A project laid out like xr-client: .gdextension with debug and release
# entries, rust/src, and a fake cargo that "builds" by touching the library in
# $CARGO_TARGET_DIR/<profile>/ (as real cargo honours CARGO_TARGET_DIR).
make_project() {
  local p="$work/$1"
  mkdir -p "$p/rust/src" "$p/rust/target/debug" "$p/rust/target/release" "$p/bin"
  cat > "$p/demo.gdextension" <<'EOF'
[configuration]
entry_symbol = "gdext_rust_init"

[libraries]
linux.debug.x86_64 = "res://rust/target/debug/libdemo.so"
linux.release.x86_64 = "res://rust/target/release/libdemo.so"
EOF
  echo 'pub fn f() {}' > "$p/rust/src/lib.rs"
  echo '[package]' > "$p/rust/Cargo.toml"
  plant_stand_in "$p/bin" cargo <<'EOF'
#!/usr/bin/env bash
echo "$PWD|$*|${CARGO_TARGET_DIR:-}" >> "$FAKE_CARGO_LOG"
[ "${FAKE_CARGO_FAIL:-0}" = 1 ] && { echo "error: could not compile" >&2; exit 101; }
[ "${FAKE_CARGO_NOOP:-0}" = 1 ] && exit 0
profile=debug
for a in "$@"; do [ "$a" = --release ] && profile=release; done
mkdir -p "${CARGO_TARGET_DIR:-target}/$profile"
touch "${CARGO_TARGET_DIR:-target}/$profile/libdemo.so"
EOF
  echo "$p"
}

# age a file: touch -d is GNU; fall back to a fixed epoch stamp
age() { touch -d "$2" "$1" 2>/dev/null || touch -t 200001010000 "$1"; }

run() { # run <project> [env...] -> sets out, rc
  local p="$1"; shift
  arm_stand_ins "$p/bin" cargo
  out="$(cd "$p" && env PATH="$STAND_IN_PATH" FAKE_CARGO_LOG="$p/cargo.log" "$@" bash "$guard" "$p" 2>&1)"
  rc=$?
}

check() { # check <name> <condition-result>
  if [ "$2" = 0 ]; then pass=$((pass + 1)); echo "ok   - $1"; else fail=$((fail + 1)); echo "FAIL - $1"; echo "$out" | sed 's/^/       /'; fi
}

# 1. a stale library is rebuilt: the guard builds the debug profile in rust/
p="$(make_project rebuild)"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
run "$p"
check "stale debug library is rebuilt and the guard passes" "$(if [ $rc = 0 ] && ! [ "$p/rust/src/lib.rs" -nt "$p/rust/target/debug/libdemo.so" ]; then echo 0; else echo 1; fi)"
check "the build is a plain (debug) cargo build in rust/" "$(if grep -q "^$p/rust|build|" "$p/cargo.log" && ! grep -q -- --release "$p/cargo.log"; then echo 0; else echo 1; fi)"

# 2. a library still older than the source after the build is refused (exit 3)
p="$(make_project refuse)"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
run "$p" FAKE_CARGO_NOOP=1
check "a library older than rust/src is refused" "$(if [ $rc = 3 ] && echo "$out" | grep -q "older than"; then echo 0; else echo 1; fi)"
check "the refusal names the newest source file" "$(if echo "$out" | grep -q "rust/src/lib.rs"; then echo 0; else echo 1; fi)"

# 3. a fresh release library does not satisfy the guard: Godot's editor binary loads debug
p="$(make_project decoy)"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
touch "$p/rust/target/release/libdemo.so"
run "$p" FAKE_CARGO_NOOP=1
check "a fresh release .so does not hide a stale debug .so" "$(if [ $rc = 3 ]; then echo 0; else echo 1; fi)"

# 4. a missing library is refused
p="$(make_project missing)"
run "$p" FAKE_CARGO_NOOP=1
check "a missing debug library is refused" "$(if [ $rc = 3 ] && echo "$out" | grep -q "missing"; then echo 0; else echo 1; fi)"

# 5. a failed build is refused, even with a fresh-looking library on disk
p="$(make_project buildfail)"
touch "$p/rust/target/debug/libdemo.so"
run "$p" FAKE_CARGO_FAIL=1
check "a failed cargo build is refused" "$(if [ $rc = 2 ] && echo "$out" | grep -q "cargo build failed"; then echo 0; else echo 1; fi)"

# 6. CARGO_TARGET_DIR in the caller's environment cannot redirect the build away
#    from the path Godot loads
p="$(make_project targetdir)"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
run "$p" CARGO_TARGET_DIR="$work/elsewhere"
check "CARGO_TARGET_DIR is pinned to the path the .gdextension names" "$(if [ $rc = 0 ] && grep -q "|$p/rust/target$" "$p/cargo.log" && [ ! -e "$work/elsewhere" ]; then echo 0; else echo 1; fi)"

# 7. GDEXT_SKIP_BUILD=1 checks without building, and still refuses a stale library
p="$(make_project skip)"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
run "$p" GDEXT_SKIP_BUILD=1
check "GDEXT_SKIP_BUILD=1 does not run cargo but still refuses" "$(if [ $rc = 3 ] && [ ! -e "$p/cargo.log" ]; then echo 0; else echo 1; fi)"

# 8. a fresh library with the build skipped passes
p="$(make_project fresh)"
age "$p/rust/src/lib.rs" "2 hours ago"; age "$p/rust/Cargo.toml" "2 hours ago"
touch "$p/rust/target/debug/libdemo.so"
run "$p" GDEXT_SKIP_BUILD=1
check "a library newer than every source passes" "$(if [ $rc = 0 ]; then echo 0; else echo 1; fi)"

# 9. Cargo.toml counts as source (a dependency bump changes the library)
p="$(make_project manifest)"
age "$p/rust/src/lib.rs" "2 hours ago"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "1 hour ago"
touch "$p/rust/Cargo.toml"
run "$p" GDEXT_SKIP_BUILD=1
check "a Cargo.toml newer than the library is refused" "$(if [ $rc = 3 ]; then echo 0; else echo 1; fi)"

# 10. a path dependency's source counts (crates/visionclaw-tri-layout and friends)
p="$(make_project pathdep)"
mkdir -p "$p/crates/dep/src"
printf '[package]\n[dependencies]\ndep = { path = "../crates/dep" }\n' > "$p/rust/Cargo.toml"
echo '[package]' > "$p/crates/dep/Cargo.toml"
age "$p/rust/src/lib.rs" "3 hours ago"; age "$p/rust/Cargo.toml" "3 hours ago"; age "$p/crates/dep/Cargo.toml" "3 hours ago"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
echo 'pub fn g() {}' > "$p/crates/dep/src/lib.rs"
run "$p" GDEXT_SKIP_BUILD=1
check "a path dependency's source newer than the library is refused" "$(if [ $rc = 3 ] && echo "$out" | grep -q "crates/dep/src/lib.rs"; then echo 0; else echo 1; fi)"

# ── launchers: tools/live.sh and tools/capture.sh run the guard before Godot ──
fake_godot() { # a Godot stand-in that records its arguments
  plant_stand_in "$1/bin" godot <<'EOF2'
#!/usr/bin/env bash
echo "$PWD|$*" >> "$FAKE_GODOT_LOG"
EOF2
}
launch() { # launch <project> <tool> [env...]  (capture.sh gets a script argument)
  local p="$1" tool="$2"; shift 2
  arm_stand_ins "$p/bin" cargo godot
  local targs=(); [ "$tool" = capture.sh ] && targs=(tests/visual/x.gd)
  out="$(env PATH="$STAND_IN_PATH" FAKE_CARGO_LOG="$p/cargo.log" FAKE_GODOT_LOG="$p/godot.log" \
    GODOT="$p/bin/godot" XR_BACKEND_WS=ws://backend.test:4000 LIVE_DIR="$p/live" LIVE_PROJECT="$p" "$@" \
    bash "$here/tools/$tool" "${targs[@]}" 2>&1)"
  rc=$?
  sleep 0.3 # live.sh starts Godot detached
}

# 11. live.sh refuses to start Godot on a stale library
p="$(make_project live-stale)"; fake_godot "$p"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
launch "$p" live.sh FAKE_CARGO_NOOP=1
check "live.sh does not start Godot on a stale library" "$(if [ $rc = 3 ] && [ ! -e "$p/godot.log" ] && [ ! -e "$p/live/RUNNING" ]; then echo 0; else echo 1; fi)"

# 12. live.sh builds, then starts Godot in XR mode against the backend and writes RUNNING
p="$(make_project live-ok)"; fake_godot "$p"
touch "$p/rust/target/debug/libdemo.so"; age "$p/rust/target/debug/libdemo.so" "2 hours ago"
launch "$p" live.sh
check "live.sh builds and then starts Godot with --xr-mode on" "$(if [ $rc = 0 ] && grep -q "^$p|.*--path \. .*--xr-mode on" "$p/godot.log" && grep -q "|build|" "$p/cargo.log"; then echo 0; else echo 1; fi)"
check "live.sh records pid, log and backend in RUNNING" "$(if grep -q '^pid=[0-9]' "$p/live/RUNNING" && grep -q '^backend=ws://backend.test:4000$' "$p/live/RUNNING"; then echo 0; else echo 1; fi)"

# 13. live.sh needs the backend named; it never guesses an address
p="$(make_project live-nobackend)"; fake_godot "$p"
arm_stand_ins "$p/bin" cargo godot
out="$(env PATH="$STAND_IN_PATH" FAKE_CARGO_LOG="$p/cargo.log" FAKE_GODOT_LOG="$p/godot.log" GODOT="$p/bin/godot" \
  LIVE_DIR="$p/live" LIVE_PROJECT="$p" XR_BACKEND_WS= bash "$here/tools/live.sh" 2>&1)"; rc=$?
check "live.sh without XR_BACKEND_WS refuses" "$(if [ $rc = 2 ] && [ ! -e "$p/godot.log" ]; then echo 0; else echo 1; fi)"

# 14. capture.sh runs a script windowed with XR off, passing its arguments through
p="$(make_project capture)"; fake_godot "$p"
launch "$p" capture.sh FAKE_CARGO_NOOP=1 GDEXT_SKIP_BUILD=0
check "capture.sh refuses a stale library too" "$(if [ $rc = 3 ] && [ ! -e "$p/godot.log" ]; then echo 0; else echo 1; fi)"
touch "$p/rust/target/debug/libdemo.so"
arm_stand_ins "$p/bin" cargo godot
out="$(env PATH="$STAND_IN_PATH" FAKE_CARGO_LOG="$p/cargo.log" FAKE_GODOT_LOG="$p/godot.log" GODOT="$p/bin/godot" \
  XR_BACKEND_WS=ws://backend.test:4000 LIVE_PROJECT="$p" bash "$here/tools/capture.sh" tests/visual/x.gd -- typed="a b" 2>&1)"; rc=$?
check "capture.sh runs the script with --xr-mode off and the arguments" "$(if [ $rc = 0 ] && grep -q -- "--xr-mode off .*--script tests/visual/x.gd -- typed=a b" "$p/godot.log"; then echo 0; else echo 1; fi)"

# 15. live.sh reads the backend from live.env in LIVE_DIR (the pinned deployment
#     configuration), and the caller's environment still wins over the file
p="$(make_project live-envfile)"; fake_godot "$p"
touch "$p/rust/target/debug/libdemo.so"
mkdir -p "$p/live"
printf '# pinned backend\nXR_BACKEND_WS=ws://from-file.test:4000\n' > "$p/live/live.env"
launch "$p" live.sh GDEXT_SKIP_BUILD=1 XR_BACKEND_WS=
check "live.sh takes XR_BACKEND_WS from live.env" "$(if [ $rc = 0 ] && grep -q '^backend=ws://from-file.test:4000$' "$p/live/RUNNING"; then echo 0; else echo 1; fi)"
check "RUNNING says unstamped for a tree that was not exported" "$(if grep -q '^build=unstamped$' "$p/live/RUNNING"; then echo 0; else echo 1; fi)"
rm -f "$p/live/RUNNING" "$p/godot.log"
printf '{\n  "sha": "0123456789abcdef0123456789abcdef01234567",\n  "ref": "t",\n  "exported_at": "2026-11-10T00:00:00Z"\n}\n' > "$p/build_stamp.json"
launch "$p" live.sh GDEXT_SKIP_BUILD=1
check "the caller's XR_BACKEND_WS wins over live.env" "$(if [ $rc = 0 ] && grep -q '^backend=ws://backend.test:4000$' "$p/live/RUNNING"; then echo 0; else echo 1; fi)"
check "RUNNING records the exported commit" "$(if grep -q '^build=0123456789abcdef0123456789abcdef01234567$' "$p/live/RUNNING"; then echo 0; else echo 1; fi)"

# 16. with LIVE_DIR unset (the documented launch), live.env in the export root, one
#     level above the export, is found; a quoted value loses its quotes
root="$work/export-root"; mkdir -p "$root"
p="$(make_project vc-0123456789)"; fake_godot "$p"
touch "$p/rust/target/debug/libdemo.so"
mkdir -p "$root/vc-0123456789"; mv "$p" "$root/vc-0123456789/xr-client"; p="$root/vc-0123456789/xr-client"
printf 'XR_BACKEND_WS="ws://export-root.test:4000"\n' > "$root/live.env"
arm_stand_ins "$p/bin" cargo godot
out="$(env PATH="$STAND_IN_PATH" FAKE_CARGO_LOG="$p/cargo.log" FAKE_GODOT_LOG="$p/godot.log" GODOT="$p/bin/godot" \
  GDEXT_SKIP_BUILD=1 XR_BACKEND_WS= LIVE_DIR= LIVE_PROJECT="$p" bash "$here/tools/live.sh" 2>&1)"; rc=$?
sleep 0.3
check "live.sh finds live.env in the export root without LIVE_DIR" "$(if [ $rc = 0 ] && grep -q '^backend=ws://export-root.test:4000$' "$root/vc-0123456789/RUNNING"; then echo 0; else echo 1; fi)"

echo "gdext-fresh: $pass passed, $fail failed"
[ "$fail" = 0 ]
