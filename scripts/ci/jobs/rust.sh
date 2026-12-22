#!/usr/bin/env bash
# The Rust gate. The workflow/manifest check runs first, so a job added to
# the YAML alone cannot silently never run locally.
set -euo pipefail
cd "$(dirname "$0")/../../.."

python3 scripts/ci/check-workflows.py
scripts/verify.sh rust
