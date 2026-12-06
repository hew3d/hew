#!/usr/bin/env bash
# The single-edge table, a companion to the curves scoreboard
# (scripts/scoreboard.sh): what Fillet and Chamfer do on one edge at a time.
#
# Rebuilds every model under corpus/curves/ through the Hew API, rounds and
# chamfers every sharp edge on its own (and, on the boxes and bosses, every
# pair of edges that meet, one after the other), rewrites
# corpus/curves/SINGLE_EDGE.tsv, and prints what changed since the last run,
# rows that no longer build first. It reads corpus/curves/SCOREBOARD.tsv, so
# run scripts/scoreboard.sh first when that table is stale.
#
#   scripts/single-edge-table.sh           run, rewrite the table, print the comparison
#   scripts/single-edge-table.sh --check   run and fail if the table would change
#
# SINGLE_EDGE_DETAIL=<absolute path> also writes every row with the refusal's
# detail and its time.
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
  *) echo "usage: scripts/single-edge-table.sh [--check]" >&2; exit 2 ;;
esac

HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" UPDATE_SINGLE_EDGE="$update" \
  cargo test -p api --test single_edge_table -- --nocapture the_single_edge_table_matches_the_checked_in_table
