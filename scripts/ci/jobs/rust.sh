#!/usr/bin/env bash
# One part of the Rust gate (the parts are defined in scripts/verify.sh).
# The plugin-host part, which has the most room, also runs the
# workflow/manifest check, so a job added to the YAML alone cannot silently
# never run locally, and the pipeline scripts' own unit tests. Those tests
# run last, so their failure does not hide the part's cargo results.
set -euo pipefail
part="${1:?usage: rust.sh <part>}"
cd "$(dirname "$0")/../../.."

if [ "$part" = plugin-host ]; then
  python3 scripts/ci/check-workflows.py
fi
scripts/verify.sh rust "$part"
if [ "$part" = plugin-host ]; then
  echo "=== pipeline script tests ==="
  python3 -B -m unittest discover -s scripts/ci/tests
fi
