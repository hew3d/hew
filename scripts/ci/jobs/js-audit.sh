#!/usr/bin/env bash
# pnpm audit: the shipped dependencies block, everything else only reports.
set -euo pipefail
cd "$(dirname "$0")/../../.."

HEW_CI_OUT="${HEW_CI_OUT:-$PWD/ci-out}"

# BLOCKING: the dependencies that are actually shipped to a user, the app's
# runtime tree. This is clean today and must stay clean.
pnpm audit --prod --audit-level moderate

# REPORTING ONLY. What this still reports is development tooling that cannot
# be patched from here without overriding a parent's own version range. In
# the desktop E2E harness (`shells/tauri`): `serialize-javascript` 6.x, which
# Mocha 10 pins through `@wdio/mocha-framework`; `basic-ftp` 5.x, which
# `get-uri` 6 pins under `@puppeteer/browsers`; and `extract-zip`, which has
# no patched release. `glob` and `minimatch` majors chosen by their parents
# are also reported, from that harness and from the app's build and lint
# tooling.
#
# Making this half blocking therefore means either ignoring those advisories
# in the pnpm audit configuration or overriding the parents' dependencies.
# Neither is needed to protect what ships, which `--prod` above already gates.
if ! pnpm audit --audit-level high; then
  note="pnpm audit --audit-level high reported findings (non-blocking)"
  mkdir -p "$HEW_CI_OUT"
  echo "$note" >>"$HEW_CI_OUT/notes.txt"
  echo "note: $note"
fi
