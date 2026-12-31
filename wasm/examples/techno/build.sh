#!/usr/bin/env bash
# Builds the page into dist/: the engine as wasm, its glue inside engine.js,
# and the rigs as rigs.js. Needs the wasm32-unknown-unknown target, node, and
# the wasm-bindgen CLI at the version Cargo.lock has.
set -euo pipefail
cd "$(dirname "$0")"
root=../../..
target=${CARGO_TARGET_DIR:-$root/target}

# opt-level 3 over the profile's "s": half a megabyte more to download, and
# 17% less processor on a phone.
CARGO_PROFILE_WASM_OPT_LEVEL=3 cargo build --manifest-path $root/Cargo.toml -p tatum-wasm \
  --target wasm32-unknown-unknown --profile wasm --locked --target-dir "$target"

rm -rf dist && mkdir dist
wasm-bindgen --target no-modules --out-dir dist/glue "$target/wasm32-unknown-unknown/wasm/tatum_wasm.wasm"
mv dist/glue/tatum_wasm_bg.wasm dist/tatum.wasm
# The glue in a function: each call is a new instance of the engine.
{ cat page/engine.head.js; echo "const glue = () => {"; cat dist/glue/tatum_wasm.js; echo "return wasm_bindgen; };"; cat page/engine.tail.js; } > dist/engine.js
rm -r dist/glue
cp page/index.html page/mini.html page/lines.js page/songs.js page/moves.js page/compose.js page/themes.js page/code.js dist/
node rigs.mjs
