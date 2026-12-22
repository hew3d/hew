#!/usr/bin/env bash
# Advisories, licenses, bans and sources for one cargo tree.
# Usage: cargo-deny.sh <workspace|tauri-shell>
# Needs cargo-deny at the version in scripts/ci/pins.env.
set -euo pipefail
cd "$(dirname "$0")/../../.."

case "${1:-}" in
  workspace) manifest=./Cargo.toml ;;
  # The Tauri host crate is deliberately not a workspace member, so a run
  # over the root would never see its dependencies.
  tauri-shell) manifest=./shells/tauri/src-tauri/Cargo.toml ;;
  *) echo "usage: cargo-deny.sh <workspace|tauri-shell>" >&2; exit 2 ;;
esac

# cargo-deny reads yank status from cargo's sparse-index cache and never
# refreshes it, so a yanked crate could pass on a stale one.
rm -rf "${CARGO_HOME:-$HOME/.cargo}"/registry/index/*/.cache

# One deny.toml at the repository root governs both trees; naming it keeps a
# stray deny.toml in an intermediate directory from taking over.
cargo deny --manifest-path "$manifest" --all-features --config deny.toml check
