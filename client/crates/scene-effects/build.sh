#!/bin/sh
# Rebuilds client/src/wasm/scene-effects from this crate. Run from anywhere; commit the result.
#
# The committed module was built with
#   rustc 1.99.1 (target wasm32-unknown-unknown)
#   wasm-pack 0.15.0
#   wasm-bindgen 0.2.131 (fixed by Cargo.lock; wasm-pack installs the matching CLI)
#   wasm-opt from binaryen 117 (npm binaryen@117.0.0; wasm-pack's own download is not used)
#
# It keeps the look that has shipped. After a change, compare positions, opacity, sizes and the
# fog against the previous module before committing.
set -eu
crate=$(cd "$(dirname "$0")" && pwd)
dest="$crate/../../src/wasm/scene-effects"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

wasm-pack build "$crate" --target web --release --no-opt --out-dir "$work/pkg" -- --locked
npm install --prefix "$work/binaryen" --no-save binaryen@117.0.0
"$work/binaryen/node_modules/.bin/wasm-opt" -O \
  --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
  --enable-mutable-globals --enable-multivalue --enable-reference-types \
  "$work/pkg/scene_effects_bg.wasm" -o "$work/scene_effects_bg.wasm"

cp "$work/pkg/scene_effects.js" "$work/pkg/scene_effects.d.ts" "$work/pkg/scene_effects_bg.wasm.d.ts" \
  "$work/scene_effects_bg.wasm" "$dest/"
