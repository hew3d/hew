#!/usr/bin/env bash
# Regenerate the visual goldens, then prove the suite passes against them.
# The kernel is built and selected as for e2e-visual.sh (preview flavor,
# no wasm-opt). Needs wasm-pack and Playwright's Chromium.
set -euo pipefail
cd "$(dirname "$0")/../../.."

pnpm install --frozen-lockfile

# The app dev server imports the wasm bindings from app/src/wasm/pkg, so the
# build must exist before Playwright boots vite.
scripts/wasm-flavors.sh build preview web --no-opt
scripts/wasm-flavors.sh build-viewer --no-opt
scripts/wasm-flavors.sh build-viewer-skp --no-opt
scripts/wasm-flavors.sh use preview

CI=1 HEW_PREVIEW=1 pnpm --dir app run e2e:visual:update

# Self-consistency: the suite must pass against the PNGs it just wrote, or
# the regeneration is unstable and must not be committed.
CI=1 HEW_PREVIEW=1 pnpm --dir app run e2e:visual

# Which goldens changed.
git -C . status --short app/e2e/visual || true
