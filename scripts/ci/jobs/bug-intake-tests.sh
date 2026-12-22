#!/usr/bin/env bash
# The bug-intake unit suite. It has no install step: no dependencies at test
# time.
set -euo pipefail
cd "$(dirname "$0")/../../.."

cd workers/bug-intake
npm test
