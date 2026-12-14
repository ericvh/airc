#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --locked --release -p airc-browser --target wasm32-unknown-unknown
target=$(cargo metadata --format-version 1 --no-deps --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
wasm-bindgen --target web --no-typescript --out-dir web/pkg "$target/wasm32-unknown-unknown/release/airc_browser.wasm"
