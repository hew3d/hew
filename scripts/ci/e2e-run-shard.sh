#!/usr/bin/env bash
# One shard of the chromium E2E suite against one build.
# Usage: e2e-run-shard.sh <preview|production> <shard>
# The shard count is the row's in scripts/ci/jobs.tsv, and the files are split
# by recorded duration (scripts/ci/e2e-shard.mjs). Reads the kernel flavors in
# target/wasm-flavors. Needs Playwright's Chromium and pdftoppm.
set -euo pipefail
cd "$(dirname "$0")/../.."

usage="usage: e2e-run-shard.sh <preview|production> <shard>"
build="${1:?$usage}"
shard="${2:?$usage}"
count="$(awk -F'\t' -v id="e2e-chromium-$build" '$1 == id {
  n = split($7, keys, ";")
  for (i = 1; i <= n; i++) if (sub(/^shard=/, "", keys[i])) print split(keys[i], values, ",")
}' scripts/ci/jobs.tsv)"
[ -n "$count" ] || { echo "e2e-run-shard: no shards for build $build in scripts/ci/jobs.tsv" >&2; exit 2; }
# The future-proof fixtures are written once by the future-fixtures job (D81)
# and read here; a shard never compiles them. The helper runs with
# HEW_FUTURE_FIXTURES=prebuilt, so a missing file fails the shard before
# Playwright starts, naming it.
export HEW_FUTURE_FIXTURES=prebuilt
fixtures=app/e2e/.generated/future-fixtures
missing=()
for name in keep tied readonly readonly-def approx others unclaimed \
    container-35 geometry-13 leftover; do
  [ -f "$fixtures/$name.hew" ] || missing+=("$fixtures/$name.hew")
done
if [ ${#missing[@]} -gt 0 ]; then
  echo "e2e-run-shard: the future-fixtures job's output is incomplete; missing: ${missing[*]}" >&2
  exit 1
fi
HEW_CI_OUT="${HEW_CI_OUT:-$PWD/ci-out}"
mkdir -p "$HEW_CI_OUT"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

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

# The file universe is Playwright's own, so there is no second glob to drift
# from playwright.config.ts. The wall spec runs in e2e-wall.
# Its stdout repeats every test, so it is shown only when the listing fails.
PLAYWRIGHT_JSON_OUTPUT_FILE="$tmp/list.json" \
  pnpm --dir app exec playwright test --project=chromium --list --reporter=json >"$tmp/list.log" ||
  { cat "$tmp/list.log"; exit 1; }
node scripts/ci/e2e-shard.mjs --files "$tmp/list.json" >"$tmp/listed"
mapfile -t listed < <(grep -vx 'preview-wall\.spec\.ts' "$tmp/listed")
node scripts/ci/e2e-shard.mjs --build "$build" --count "$count" --shard "$shard" \
  -- "${listed[@]}" >"$tmp/assigned"
mapfile -t assigned <"$tmp/assigned"
echo "e2e-run-shard: $build shard $shard/$count: ${#assigned[@]} of ${#listed[@]} spec files"
printf '  %s\n' "${assigned[@]}"
# With no pattern Playwright would run everything.
[ ${#assigned[@]} -gt 0 ] || { echo "e2e-run-shard: no spec for this shard" >&2; exit 1; }

# A positional argument is an unanchored regular expression on the absolute
# path, so each file is named with its directory and an end anchor.
patterns=()
for spec in "${assigned[@]}"; do
  patterns+=("e2e/$(sed 's/[][\.*^$+?(){}|]/\\&/g' <<<"$spec")\$")
done

export PLAYWRIGHT_JSON_OUTPUT_FILE="$HEW_CI_OUT/e2e-report.json"
pnpm --dir app exec playwright test --project=chromium --reporter=list,html,json "${patterns[@]}"

# The proof that the shard ran its files, no more and no fewer.
node scripts/ci/e2e-shard.mjs --files "$PLAYWRIGHT_JSON_OUTPUT_FILE" | LC_ALL=C sort >"$tmp/ran"
differ="$(LC_ALL=C sort "$tmp/assigned" | LC_ALL=C comm -3 - "$tmp/ran")"
if [ -n "$differ" ]; then
  echo "e2e-run-shard: the report does not match the assignment (indented: ran, not assigned):" >&2
  echo "$differ" >&2
  exit 1
fi
echo "e2e-run-shard: the report names the ${#assigned[@]} assigned spec files"
node scripts/check-e2e-skips.mjs "$PLAYWRIGHT_JSON_OUTPUT_FILE" "$build"
