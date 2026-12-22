#!/usr/bin/env bash
# One shard of the chromium E2E suite against one build.
# Usage: e2e-chromium.sh <preview|production> <shard 1-4>
# Reads the kernel flavors in target/wasm-flavors. Needs Playwright's
# Chromium and pdftoppm.
set -euo pipefail
cd "$(dirname "$0")/../../.."

build="${1:?usage: e2e-chromium.sh <preview|production> <shard>}"
shard="${2:?usage: e2e-chromium.sh <preview|production> <shard>}"
HEW_CI_OUT="${HEW_CI_OUT:-$PWD/ci-out}"
mkdir -p "$HEW_CI_OUT"

pnpm install --frozen-lockfile
scripts/wasm-flavors.sh use "$build"

# The embed specs serve this bundle. Vite is run directly, as in verify.sh:
# the modules are unoptimized, so sizes are not judged here.
pnpm --dir app exec vite build -c vite.viewer.config.ts
pnpm --dir app exec vite build -c vite.viewer-skp.config.ts
node app/scripts/check-viewer-bundle.mjs --no-budgets

export CI=1
# The PDF render check is required here, not skipped without poppler.
export HEW_REQUIRE_PDF_ORACLE=1
if [ "$build" = preview ]; then export HEW_PREVIEW=1; else export HEW_PREVIEW=0; fi
export PLAYWRIGHT_JSON_OUTPUT_FILE="$HEW_CI_OUT/e2e-report.json"

pnpm --dir app exec playwright test --project=chromium --shard="$shard/4" --reporter=list,html,json
node scripts/check-e2e-skips.mjs "$PLAYWRIGHT_JSON_OUTPUT_FILE" "$build"
