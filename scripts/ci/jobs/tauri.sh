#!/usr/bin/env bash
# Tauri host crate fmt and clippy. tauri's generate_context! reads app/dist at
# compile time, so this builds the production app first, from the kernel
# flavors in target/wasm-flavors: the same sequence windows-nightly.yml runs.
set -euo pipefail
cd "$(dirname "$0")/../../.."

pnpm install --frozen-lockfile
scripts/wasm-flavors.sh use production
HEW_UNOPTIMIZED_WASM=1 pnpm --dir app build
scripts/verify.sh tauri
