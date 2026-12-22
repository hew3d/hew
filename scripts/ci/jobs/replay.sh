#!/usr/bin/env bash
# Replay every committed recording into a fresh kernel, then hold each
# module to the native determinism table, in both flavors. Reads the Node
# packages in target/wasm-flavors. Needs no JS install.
set -euo pipefail
cd "$(dirname "$0")/../../.."

for flavor in production preview; do
  scripts/wasm-flavors.sh use-node "$flavor"
  node tools/replay-runner/run.mjs
  node tools/replay-runner/determinism.mjs --strict
done
