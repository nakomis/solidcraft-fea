#!/bin/bash
# Builds the Hotspot plugin component into plugin/hotspot/hotspot.wasm and checks the package.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CLI="${SOLIDCRAFT_CLI:-/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli}"
cd "$ROOT"
cargo build --release --target wasm32-unknown-unknown -p hotspot-src
wasm-tools component new target/wasm32-unknown-unknown/release/hotspot_src.wasm -o plugin/hotspot/hotspot.wasm
ls -l plugin/hotspot/hotspot.wasm
"$CLI" plugin check plugin/hotspot
