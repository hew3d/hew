#!/usr/bin/env bash
#
# Compile, without running, what a kernel change makes the pre-merge check
# compile (scripts/verify-changed.sh), so that new worktrees can clone the
# result with scripts/clone-builds.py instead of building from scratch.
#
#   scripts/warm-builds.sh
#
# Run it in the checkout worktrees are cloned from, after it moves to a new
# commit; scripts/setup-warm-builds.sh makes that a nightly job. The package selection is the check's own: cargo reuses a crate only
# when it was built with the same features, and those follow the selection.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."
unset HEW_PREVIEW

# A full disk hurts more than a cold build. A first run takes up to 170 GB, a
# later one replaces what is there.
if [ -d target/debug ] && [ -d target/preview/debug ]; then NEED_GB=50; else NEED_GB=170; fi
NEED_GB="${HEW_WARM_MIN_FREE_GB:-$NEED_GB}"
FREE_GB=$(( $(df -Pk . | awk 'NR == 2 { print $4 }') / 1048576 ))
if [ "$FREE_GB" -lt "$NEED_GB" ]; then
  echo "warm-builds: $FREE_GB GB free here, $NEED_GB needed; not building" >&2
  exit 1
fi

packages() { sed 's/^/-p\n/'; }

mapfile_compat() { # <array name>: reads stdin (macOS ships bash 3.2)
  local line
  eval "$1=()"
  while IFS= read -r line; do eval "$1+=(\"\$line\")"; done
}

mapfile_compat PKGS < <(echo crates/kernel/src/lib.rs | node scripts/affected-crates.mjs | packages)
mapfile_compat FLAGGED < <(cargo tree -i api --workspace -e normal,build,dev --prefix none |
  sed -E 's/ v[0-9].*//' | LC_ALL=C sort -u | packages)

echo "== the production build"
cargo clippy "${PKGS[@]}" --all-targets -- -D warnings
cargo clippy "${PKGS[@]}" --features wasm-viewer/skp --all-targets -- -D warnings
cargo test --no-run "${PKGS[@]}"
cargo test --no-run "${PKGS[@]}" --features wasm-viewer/skp

echo "== the preview build"
export HEW_PREVIEW=1 CARGO_TARGET_DIR="$PWD/target/preview"
cargo clippy "${FLAGGED[@]}" --all-targets -- -D warnings
cargo test --no-run "${FLAGGED[@]}"
