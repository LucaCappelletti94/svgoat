#!/usr/bin/env bash
# Requires rustup and wasm-bindgen-cli 0.2.129, installed below when missing.
set -euo pipefail
if [[ $# != 1 ]]; then
  echo 'Usage: bash player/build.sh OUT_DIR' >&2
  exit 2
fi
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$1"
output="$(cd "$1" && pwd)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v wasm-bindgen >/dev/null || [[ "$(wasm-bindgen --version)" != 'wasm-bindgen 0.2.129' ]]; then
  cargo install wasm-bindgen-cli --version 0.2.129 --locked --force
fi
rustup target add wasm32-unknown-unknown
cd "$root"
RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER= cargo build --release -p svgoat-player --target wasm32-unknown-unknown --target-dir "$root/target"
wasm-bindgen --target web --out-dir "$output" --out-name svgoat_player "$root/target/wasm32-unknown-unknown/release/svgoat_player.wasm"
cp "$root/player/index.html" "$output/index.html"
