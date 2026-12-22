#!/usr/bin/env bash
# The relay contract on both implementations. relay-contract.sh runs its own
# `npm ci` when it needs one.
set -euo pipefail
cd "$(dirname "$0")/../../.."

CI=1 scripts/relay-contract.sh
