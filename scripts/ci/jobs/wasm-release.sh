#!/usr/bin/env bash
# The size-optimized kernel that ships (wasm-opt on), its precache ceiling,
# and the model viewer's size budgets. Leaves the modules in app/src/wasm.
# Needs wasm-pack on PATH.
set -euo pipefail
cd "$(dirname "$0")/../../.."

# The production flavor, always: this is the module beta.hew3d.com ships.
scripts/wasm-flavors.sh build production web
scripts/wasm-flavors.sh build-viewer
scripts/wasm-flavors.sh build-viewer-skp
scripts/wasm-flavors.sh use production

# The shipped module must fit the service worker's precache ceiling
# (maximumFileSizeToCacheInBytes in app/vite.config.ts). The gate's own app
# build uses the unoptimized module and a raised ceiling, so this is where
# kernel growth past the limit turns a PR red.
size="$(stat -c %s app/src/wasm/pkg/wasm_api_bg.wasm)"
echo "wasm_api_bg.wasm: $size bytes"
[ "$size" -le $((18 * 1024 * 1024)) ]

# The model viewer's size budgets, judged on the optimized module, the one a
# release zips: the gate's own bundle build uses the unoptimized kernel,
# whose size means nothing. `build:viewer` ends in
# app/scripts/check-viewer-bundle.mjs, which holds the file list and the
# budgets; a budget is raised only by the maintainer. It uses the viewer
# kernels `use production` just put in place, whose mtimes are fresh, so
# nothing is compiled again here.
pnpm install --frozen-lockfile
pnpm --dir app build:viewer
