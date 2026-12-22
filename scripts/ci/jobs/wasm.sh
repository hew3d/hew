#!/usr/bin/env bash
# The kernel, built once per flavor for the test lanes, and the model
# viewer's kernels, all without wasm-opt. Needs wasm-pack on PATH.
set -euo pipefail
cd "$(dirname "$0")/../../.."

# Production flavor (web + Node).
scripts/wasm-flavors.sh build production web --no-opt
scripts/wasm-flavors.sh build production nodejs --no-opt

# Preview flavor (web + Node).
scripts/wasm-flavors.sh build preview web --no-opt
scripts/wasm-flavors.sh build preview nodejs --no-opt

# Model viewer kernels (web): plain, and with SketchUp import.
scripts/wasm-flavors.sh build-viewer --no-opt
scripts/wasm-flavors.sh build-viewer-skp --no-opt
