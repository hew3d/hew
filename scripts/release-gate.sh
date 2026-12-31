#!/usr/bin/env bash
# The previous-release gate (future-proof-files D30). Proves that this tree
# still writes files the previous release can read, or that it stops it
# from reading them on purpose, with the container number on the break list.
#
#   scripts/release-gate.sh            extract the tagged kernel, run the gate
#   scripts/release-gate.sh --extract  extract only
#
# Needs the release tag named in crates/release-gate/previous-release.txt
# in the local clone (CI: fetch tags). No network beyond what cargo needs to
# fetch registry crates, which the previous kernel shares with this tree.
# It also runs the kernel's carry_gate_stream test (HEW_CARRY_GATE_CASES sets
# its case count, default 24) and gates the files that test writes.
#
# HEW_CARRY_GATE_PACKAGES, when set, is the package selection for that test
# (cargo's `-p` flags, `-p kernel` among them). Cargo builds the kernel's
# dependencies differently for different selections, so a caller that has just
# tested a set of crates (scripts/verify-changed.sh) names the same set here
# and the test binary it already built is reused.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."

GATE=crates/release-gate
SCRATCH=target/release-gate/prev   # gitignored (/target/); the gate's Cargo.toml names it
read -r TAG _ < "$GATE/previous-release.txt"

if ! git rev-parse --verify --quiet "refs/tags/$TAG^{commit}" >/dev/null; then
  echo "release-gate: tag $TAG is not in this clone." >&2
  echo "  Fetch it (git fetch --tags) or, in CI, check out with fetch-tags." >&2
  exit 1
fi

# Extract exactly what the previous kernel needs: its crate, the workspace
# manifest its `.workspace = true` keys inherit from, and its toolchain pin.
rm -rf "$SCRATCH"
mkdir -p "$SCRATCH"
git archive "$TAG" crates/kernel Cargo.toml rust-toolchain.toml | tar -x -C "$SCRATCH"
# The extracted workspace root lists crates that were not extracted; the
# kernel is the only member it needs.
python3 - "$SCRATCH/Cargo.toml" <<'PY'
import re, sys
p = sys.argv[1]
t = open(p).read()
t, n = re.subn(r'(?ms)^members\s*=\s*\[.*?\]', 'members = ["crates/kernel"]', t, count=1)
assert n == 1, "no workspace members list to cut down"
t = re.sub(r'(?ms)^exclude\s*=\s*\[.*?\]\n', '', t)
open(p, 'w').write(t)
PY
# Rename the package so both kernels can sit in one dependency graph; the
# version stays the release's own.
python3 - "$SCRATCH/crates/kernel/Cargo.toml" <<'PY'
import sys
p = sys.argv[1]
t = open(p).read()
assert t.count('name = "kernel"\n') == 1
t = t.replace('name = "kernel"\n', 'name = "kernel-prev"\n', 1)
# A later release's test-only self dependency would name the old package.
t = "".join(l for l in t.splitlines(True) if not l.startswith('kernel = { path = "."'))
open(p, 'w').write(t)
PY
echo "release-gate: previous kernel is $TAG, extracted to $SCRATCH"

[ "${1:-}" = "--extract" ] && exit 0

# D30's reduced document_fuzz stream with probe ops: the kernel's carry
# oracle writes every file it saves into this directory, and the gate holds
# each of them to the same rules as its fixed list.
STREAM="$PWD/target/release-gate/stream"
rm -rf "$STREAM"
mkdir -p "$STREAM"
echo "release-gate: running the carry stream (cargo test -p kernel carry_gate_stream)"
read -r -a CARRY_PACKAGES <<<"${HEW_CARRY_GATE_PACKAGES:--p kernel}"
HEW_CARRY_GATE_OUT="$STREAM" cargo test "${CARRY_PACKAGES[@]}" --test all carry_gate_stream
export HEW_CARRY_GATE_OUT="$STREAM"

cd "$GATE"
# The gate has its own lockfile, outside the workspace's. Build only what
# it pins: a lockfile that no longer matches its manifests (a dependency
# added to the kernel, a new previous release) fails here, by name, rather
# than resolving fresh versions in CI.
if ! cargo metadata --locked --format-version 1 >/dev/null; then
  echo "release-gate: $GATE/Cargo.lock is out of date with its manifests." >&2
  echo "  Run 'cargo update --workspace' in $GATE (after scripts/release-gate.sh --extract)" >&2
  echo "  and commit the updated Cargo.lock." >&2
  exit 1
fi
cargo test --locked --test gate -- --nocapture
