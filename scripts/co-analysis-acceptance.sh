#!/usr/bin/env bash
# End-to-end acceptance check of co-analysis (slice S11 of crates/coanalysis/WIRING-PLAN.md): a real
# server on loopback without a GPU, a synthetic vault and bundle, signed requests, the desktop client's
# own code and, where there is one, a headless Chromium. What it checks: co-analysis-acceptance.mjs.
#
#   scripts/co-analysis-acceptance.sh
#
# It builds what is not given, uses ports it finds free, writes under a new directory and stops all it
# started. It needs client/node_modules, sqlite3 and node, and must not run as root.
#
#   SERVER_BIN=…            visionclaw-server, a development build (default: cargo build)
#   COANALYSIS_BIN=…        the offline command (default: cargo build --release in crates/coanalysis)
#   CLIENT_DIST=…           the built client (default: vite build)
#   CHROMIUM=…              headless Chromium; without it that part is skipped, and the run fails
#   CHROMIUM_LIBRARIES=…    its libraries, if they are not where the system looks
#   SERVER_LIBRARIES=…      the server's, such as the CUDA runtime (default: LD_LIBRARY_PATH)
#   EVIDENCE=…              where the pictures go (default: the run's directory)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
root=$PWD

[[ $EUID -ne 0 ]] || { echo "not as root: a folder that cannot be read is part of the check" >&2; exit 2; }
for tool in node sqlite3; do
  command -v "$tool" >/dev/null || { echo "$tool is missing" >&2; exit 2; }
done
[[ -d client/node_modules ]] || { echo "client/node_modules is missing (npm ci in client)" >&2; exit 2; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/co-analysis.XXXXXX")
export WORK CLIENT_DEPS="$root/client/node_modules" EVIDENCE="${EVIDENCE:-$WORK}"
export SERVER_LIBRARIES="${SERVER_LIBRARIES-${LD_LIBRARY_PATH:-}}"
mkdir -p "$EVIDENCE"
echo "everything of this run is in $WORK"

if [[ -z "${SERVER_BIN:-}" ]]; then
  cargo build --locked --bin visionclaw-server
  SERVER_BIN="${CARGO_TARGET_DIR:-$root/target}/debug/visionclaw-server"
fi
if [[ -z "${COANALYSIS_BIN:-}" ]]; then
  (cd crates/coanalysis && cargo build --release --locked --bin coanalysis)
  COANALYSIS_BIN="${CARGO_TARGET_DIR:-$root/crates/coanalysis/target}/release/coanalysis"
fi
if [[ -z "${CLIENT_DIST:-}" && -n "${CHROMIUM:-}" ]]; then
  CLIENT_DIST="$WORK/dist"
  (cd client && NODE_ENV=production node_modules/.bin/vite build --outDir "$CLIENT_DIST" --emptyOutDir) >"$WORK/vite.log" 2>&1 \
    || { tail -20 "$WORK/vite.log" >&2; exit 2; }
fi
export SERVER_BIN COANALYSIS_BIN CLIENT_DIST="${CLIENT_DIST:-}"
exec node scripts/co-analysis-acceptance.mjs
