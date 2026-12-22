#!/usr/bin/env bash
# The future-proof-files fixtures (design D81): the kernel test that writes
# them, once, into app/e2e/.generated/future-fixtures. The chromium shards read
# that directory as an artifact and do not compile anything. The ten names are
# the helper's FUTURE_FIXTURES (app/e2e/helpers/futureFixtures.ts); a test in
# scripts/ci/tests checks that this job and the helper agree.
set -euo pipefail
cd "$(dirname "$0")/../../.."

out="app/e2e/.generated/future-fixtures"
HEW_FIXTURE_OUT="$PWD/$out" \
  cargo test -p kernel --test all -- --ignored write_fixtures

missing=0
for name in keep tied readonly readonly-def approx others unclaimed \
    container-35 geometry-13 leftover; do
  if [ ! -f "$out/$name.hew" ]; then
    echo "future-fixtures: missing $out/$name.hew" >&2
    missing=1
  fi
done
[ "$missing" = 0 ]
