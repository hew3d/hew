#!/usr/bin/env bash
# Coverage-guided fuzzing of the plugin package reader
# (crates/plugin-host/fuzz). Builds libFuzzer with coverage instrumentation
# on the pinned toolchain (no nightly and no cargo-fuzz needed), writes the
# seed packages and fuzzes for a fixed time.
#
#   scripts/fuzz-plugin-package.sh [seconds] [more libFuzzer flags]
#
# The default is 600 seconds. A failing input is written under
# crates/plugin-host/fuzz/artifacts/; replay it with
#   crates/plugin-host/fuzz/target/<host>/release/package_zip <file>
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

seconds="${1:-600}"
[ "$#" -gt 0 ] && shift

fuzz=crates/plugin-host/fuzz
host="$(rustc -vV | sed -n 's/^host: //p')"
target="$PWD/$fuzz/target"

export HEW_PREVIEW=1
# The seed writer is built plain, the fuzz target instrumented.
CARGO_TARGET_DIR="$target/seeds" cargo build --manifest-path "$fuzz/Cargo.toml" --release --bin seeds
# --target keeps the instrumentation off build scripts and proc macros.
RUSTFLAGS="--cfg fuzzing -Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table -Cllvm-args=-sanitizer-coverage-trace-compares -Cdebug-assertions -Coverflow-checks" \
  CARGO_TARGET_DIR="$target" \
  cargo build --manifest-path "$fuzz/Cargo.toml" --release --target "$host" --bin package_zip

mkdir -p "$fuzz/corpus/package_zip" "$fuzz/artifacts/package_zip"
"$target/seeds/release/seeds" "$fuzz/corpus/package_zip"

"$target/$host/release/package_zip" \
  -max_total_time="$seconds" -max_len=65536 -timeout=25 -rss_limit_mb=2048 \
  -print_final_stats=1 -artifact_prefix="$fuzz/artifacts/package_zip/" \
  "$@" "$fuzz/corpus/package_zip"
