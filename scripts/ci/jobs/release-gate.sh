#!/usr/bin/env bash
# The previous-release gate. The checkout must hold the previous release's
# tag.
set -euo pipefail
cd "$(dirname "$0")/../../.."

scripts/verify.sh gate
