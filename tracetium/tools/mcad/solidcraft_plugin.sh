#!/usr/bin/env bash
# Builds the SolidCraft plugin that comes with Tracetium: tools/mcad/solidcraft_plugin.sh <out.zip>
# The program embeds it when it is built with TRACETIUM_SOLIDCRAFT_PLUGIN=<out.zip> (an absolute path).
# Needs: rustup target add wasm32-unknown-unknown
set -euo pipefail
out=${1:?usage: solidcraft_plugin.sh <out.zip>}
case $out in /*) ;; *) out=$PWD/$out ;; esac
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target}
cargo build --locked -p tr-solidcraft-plugin --lib --release --target wasm32-unknown-unknown
cargo run --locked -q -p tr-solidcraft-plugin --bin solidcraft-pack -- \
  "$target/wasm32-unknown-unknown/release/tr_solidcraft_plugin.wasm" "$out"
echo "$out $(cat "$out.version")"
