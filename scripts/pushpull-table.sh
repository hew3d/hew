#!/usr/bin/env bash
# The Push/Pull outcome table (docs/dev/DEVELOPMENT.md, "The curves
# scoreboard", beside it).
#
# Rebuilds every model under corpus/curves/ through the Hew API, rounds and
# chamfers its case edges at 1 mm and 5 mm, pushes a deterministic sample of
# blend facets and faces beside blends at several multiples of the blend's
# size, rewrites corpus/curves/PUSHPULL.tsv, and prints what changed since
# the last run, rows that got worse first.
#
#   scripts/pushpull-table.sh           run, rewrite the table, print the comparison
#   scripts/pushpull-table.sh --check   run and fail if the table would change
#
# The blend commands are Preview features, so this is a preview build. It
# uses the gate's preview target directory, so it shares a cache with
# scripts/scoreboard.sh.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."

case "${CARGO_TARGET_DIR:-}" in
  "") PREVIEW_TARGET="$PWD/target/preview" ;;
  /*) PREVIEW_TARGET="$CARGO_TARGET_DIR/preview" ;;
  *) PREVIEW_TARGET="$PWD/$CARGO_TARGET_DIR/preview" ;;
esac

update=1
case "${1:-}" in
  "") ;;
  --check) update=0 ;;
  *) echo "usage: scripts/pushpull-table.sh [--check]" >&2; exit 2 ;;
esac

HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" UPDATE_PUSHPULL="$update" \
  cargo test -p api --test pushpull_table -- --nocapture the_pushpull_table_matches_the_checked_in_table
