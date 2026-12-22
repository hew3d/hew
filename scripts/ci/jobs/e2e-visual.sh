#!/usr/bin/env bash
# The visual goldens. They run the preview build (the Vite dev server, flag
# on), so they take the preview kernel. Reads the kernel flavors in
# target/wasm-flavors. Needs Playwright's Chromium.
set -euo pipefail
cd "$(dirname "$0")/../../.."

# Fonts are an input to the goldens; list them so two hosts can be compared.
if command -v fc-list >/dev/null 2>&1; then
  fc-list : family file | sort || true
fi

pnpm install --frozen-lockfile
scripts/wasm-flavors.sh use preview

CI=1 HEW_PREVIEW=1 pnpm --dir app exec playwright test --project=visual
