#!/usr/bin/env bash
# Baut die Verschlüsselung für die Webseite neu: src/gate/keys.js und keys_bg.wasm.gz.
# Braucht das Rust-Ziel wasm32-unknown-unknown und wasm-bindgen-cli 0.2.131.
set -euo pipefail
cd "$(dirname "$0")/../.."
bindgen=${WASM_BINDGEN:-wasm-bindgen}
"$bindgen" --version | grep -qx 'wasm-bindgen 0.2.131'
# Pfade dieses Rechners gehören nicht in die Datei.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home"$'\x1f'"--remap-path-prefix=$PWD=/wyrmchime"
cargo build --locked -p wyrmchime-e2e-web --profile web --target wasm32-unknown-unknown
target=$(cargo metadata --format-version 1 --no-deps --locked | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
out=$(mktemp -d)
trap 'rm -r "$out"' EXIT
"$bindgen" --target web --no-typescript --remove-name-section --remove-producers-section --out-name keys --out-dir "$out" \
    "$target/wasm32-unknown-unknown/web/wyrmchime_e2e_web.wasm"
mv "$out/keys.js" src/gate/keys.js
gzip -9nc "$out/keys_bg.wasm" > src/gate/keys_bg.wasm.gz
