#!/usr/bin/env bash
# The whole Preview wall spec against one build.
# Usage: e2e-wall.sh <preview|production>
# Reads the kernel flavors in target/wasm-flavors. Needs Playwright's
# Chromium.
set -euo pipefail
cd "$(dirname "$0")/../../.."

build="${1:?usage: e2e-wall.sh <preview|production>}"
HEW_CI_OUT="${HEW_CI_OUT:-$PWD/ci-out}"
mkdir -p "$HEW_CI_OUT"

pnpm install --frozen-lockfile
scripts/wasm-flavors.sh use "$build"

export CI=1
if [ "$build" = preview ]; then export HEW_PREVIEW=1; else export HEW_PREVIEW=0; fi
export PLAYWRIGHT_JSON_OUTPUT_FILE="$HEW_CI_OUT/e2e-report.json"

pnpm --dir app exec playwright test --project=chromium preview-wall.spec.ts --reporter=list,html,json
node scripts/check-e2e-skips.mjs "$PLAYWRIGHT_JSON_OUTPUT_FILE" "$build" --wall
