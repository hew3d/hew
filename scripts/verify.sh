#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

# Change to repo root
cd "$(dirname "$0")/.."

# ---------------------------------------------------------------------------
# The Preview wall (docs/dev/DEVELOPMENT.md "Preview features"): every lane
# that depends on the build flag runs in BOTH configurations. A production
# build is the one that protects regular users, so a production step is
# never inferred from the caller's shell: HEW_PREVIEW is removed from the
# environment here, and only the preview steps set it, explicitly, as
# `HEW_PREVIEW=1 <command>`. Nothing below skips the production half.
# ---------------------------------------------------------------------------
unset HEW_PREVIEW
# No gate build may hold the plugin realm probe.
unset HEW_PROBE
# The scoreboard test rewrites its table when this is set
# (scripts/scoreboard.sh sets it). The gate only ever checks the table.
unset UPDATE_SCOREBOARD
unset UPDATE_PUSHPULL PUSHPULL_ONLY
# The flag is a cfg, so in one target directory each build overwrites the
# other's artifacts for those crates, and every gate run would recompile
# them twice (and the next run twice again). The preview steps build into
# their own directory instead, so both stay cached side by side.
case "${CARGO_TARGET_DIR:-}" in
  "") PREVIEW_TARGET="$PWD/target/preview" ;;
  /*) PREVIEW_TARGET="$CARGO_TARGET_DIR/preview" ;;
  *) PREVIEW_TARGET="$PWD/$CARGO_TARGET_DIR/preview" ;;
esac
TAURI_PREVIEW_TARGET="$PWD/shells/tauri/src-tauri/target/preview"
# The crates whose code the flag changes: crates/api (where cfg(hew_preview)
# is set) and everything that links it. Every other crate builds the same
# either way, so its tests run once.
preview_crates() {
  cargo tree -i api --workspace -e normal,build,dev --prefix none \
    | sed -E 's/ v[0-9].*//' | sort -u | sed 's/^/-p /' | tr '\n' ' '
}

# Lanes. The pipeline runs these checks as parallel jobs (.github/workflows/
# ci.yml), and this script runs them locally. With no argument it runs every
# lane in order; each lane here is the single source of truth for what that
# job checks:
#
#   rust    packaging tests, cargo fmt, clippy, cargo test, in five parts
#           that the pipeline runs as separate jobs. `rust <part>` runs one;
#           `rust` alone runs all five in this order:
#             workspace    packaging tests, fmt, clippy, and the production
#                          tests of every crate but kernel and skp-export
#             skp          skp-export's tests, and wasm-viewer with its `skp`
#                          feature (clippy, then tests)
#             kernel       kernel's tests
#             preview      clippy and tests, preview build, for the crates
#                          the flag changes
#             plugin-host  plugin-host with all features, in both builds
#   wasm    build the kernel's two WASM flavors and the model viewer's two
#           (scripts/wasm-flavors.sh), all without wasm-opt: nothing this
#           gate tests needs the size-optimized module, and wasm-opt is most
#           of a wasm-pack build's time. The module that ships is built by
#           the release workflow and by CI's `wasm-release` job, which holds
#           it to its size ceiling
#   web     typecheck, lint, i18n, vitest in both builds (each held to
#           app/scripts/check-unit-skips.mjs), then the production app build,
#           the model viewer's bundle (its shape, not its size budgets),
#           the check of what they must not contain
#           (scripts/check-production-artifacts.mjs), and the site (needs both flavors
#           and the viewer in target/wasm-flavors; leaves app/src/wasm/pkg
#           as the preview module, the dev default, and
#           app/src/wasm/pkg-viewer and pkg-viewer-skp beside it)
#   tauri   Tauri host crate fmt, then clippy and tests in both builds
#           (needs app/dist from the web lane)
#   gate    the previous-release gate (D30): this tree's kernel against the
#           previous release's, extracted from its tag
#           (scripts/release-gate.sh). Needs the tag in the local clone;
#           CI fetches tags for it
#   wall    the production build's wall tests alone (Rust and Tauri): the
#           cheap part of the production half, for a caller that skips the
#           rest (scripts/verify-full.sh SKIP_VERIFY=1)
#
# `--changed [base]` is not a lane: it hands over to scripts/verify-changed.sh,
# the quick check that runs only what the current change can reach.
if [ "${1:-}" = "--changed" ]; then
  shift
  exec scripts/verify-changed.sh "$@"
fi
usage() {
  echo "usage: scripts/verify.sh [rust [workspace|kernel|preview|plugin-host|skp]|gate|wasm|web|tauri|wall] | --changed [base]" >&2
  exit 2
}
LANE="${1:-all}"
case "$LANE" in
  all|rust|gate|wasm|web|tauri|wall) ;;
  *) usage ;;
esac
# Only the rust lane takes a second argument: the part to run.
PART=""
if [ $# -gt 1 ]; then
  if [ "$LANE" != "rust" ] || [ $# -gt 2 ]; then usage; fi
  PART="$2"
  case "$PART" in
    workspace|kernel|preview|plugin-host|skp) ;;
    *) usage ;;
  esac
fi
lane() { [ "$LANE" = "all" ] || [ "$LANE" = "$1" ]; }
part() { [ -z "$PART" ] || [ "$PART" = "$1" ]; }

# ---------------------------------------------------------------------------
# Toolchain drift guard.
#
# rustup enforces rust-toolchain.toml by itself, and pnpm enforces the
# `packageManager` field by itself, but nothing enforces wasm-pack — and it
# builds the kernel this gate then tests. A local wasm-pack that differs from
# the pinned one means this gate is not testing what CI will. Offline: a
# version string comparison, no network.
# ---------------------------------------------------------------------------
if lane wasm; then
  echo "=== wasm-pack version (pinned) ==="
  WANT_WASM_PACK="$(sed -n 's/^WASM_PACK_VERSION="\(.*\)"$/\1/p' scripts/install-wasm-pack.sh)"
  HAVE_WASM_PACK="$(wasm-pack --version 2>/dev/null | awk '{print $2}' || true)"
  if [ "$HAVE_WASM_PACK" != "$WANT_WASM_PACK" ]; then
    echo "verify: FAILED — wasm-pack is '${HAVE_WASM_PACK:-not installed}', pinned is '$WANT_WASM_PACK'."
    echo "A different wasm-pack builds a different kernel than CI will. Fix with:"
    echo "  scripts/install-wasm-pack.sh"
    exit 1
  fi
  echo "wasm-pack $HAVE_WASM_PACK"
fi

if lane rust && part workspace; then
  echo "=== Flatpak packaging command tests ==="
  python3 -B -m unittest discover -s packaging/tests -v

  echo "=== cargo fmt --check ==="
  cargo fmt --check

  echo "=== cargo clippy --workspace --all-targets -- -D warnings (production) ==="
  cargo clippy --workspace --all-targets -- -D warnings

  # kernel's tests are the `kernel` part: they are most of the test time.
  # skp-export and the SketchUp-feature viewer are the `skp` part.
  echo "=== cargo test --workspace --exclude kernel --exclude skp-export (production) ==="
  cargo test --workspace --exclude kernel --exclude skp-export

  # The kernel's format probes (D28 of the future-proof-files design) are on
  # in every workspace test run; a plain `-p` build must not have them. This
  # scan is here, not in the wall lane, so the rust lane (which CI and the
  # full run both reach) checks the CLI a person would install.
  echo "=== production: no format probe in hew-cli ==="
  cargo build -p hew-cli
  node scripts/check-format-probe.mjs --cli "${CARGO_TARGET_DIR:-target}/debug/hew-cli"
fi

# The SketchUp half: skp-export, and wasm-viewer with its `skp` feature, which
# no other run enables (the second viewer module, hew-viewer-skp.wasm, is
# built with it).
if lane rust && part skp; then
  # A workspace run turns on the kernel's format probes (D28) for every crate;
  # alone, skp-export has to ask for them.
  echo "=== cargo test -p skp-export --features kernel/format-probe (production) ==="
  cargo test -p skp-export --features kernel/format-probe

  echo "=== cargo clippy -p wasm-viewer --features skp --all-targets -- -D warnings (production) ==="
  cargo clippy -p wasm-viewer --features skp --all-targets -- -D warnings

  echo "=== cargo test -p wasm-viewer --features skp (production) ==="
  cargo test -p wasm-viewer --features skp
fi

if lane rust && part kernel; then
  echo "=== cargo test -p kernel (production) ==="
  cargo test -p kernel
fi

if lane rust && part preview; then
  PREVIEW_CRATES="$(preview_crates)"
  echo "=== HEW_PREVIEW=1 cargo clippy $PREVIEW_CRATES--all-targets -- -D warnings (preview) ==="
  # shellcheck disable=SC2086 # one -p per crate
  HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" cargo clippy $PREVIEW_CRATES --all-targets -- -D warnings

  echo "=== HEW_PREVIEW=1 cargo test $PREVIEW_CRATES(preview) ==="
  # shellcheck disable=SC2086
  HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" cargo test $PREVIEW_CRATES
fi

if lane rust && part plugin-host; then
  # The plugin store's filesystem half sits behind plugin-host's `fs`
  # feature, which no workspace crate enables, so the other parts never
  # build it. In a production build the crate is empty; this proves it.
  echo "=== cargo clippy -p plugin-host --all-features --all-targets -- -D warnings (production) ==="
  cargo clippy -p plugin-host --all-features --all-targets -- -D warnings

  echo "=== cargo test -p plugin-host --all-features (production) ==="
  cargo test -p plugin-host --all-features

  echo "=== HEW_PREVIEW=1 cargo clippy -p plugin-host --all-features --all-targets -- -D warnings (preview) ==="
  HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" cargo clippy -p plugin-host --all-features --all-targets -- -D warnings

  echo "=== HEW_PREVIEW=1 cargo test -p plugin-host --all-features (preview) ==="
  HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" cargo test -p plugin-host --all-features
fi

if lane gate; then
  echo "=== previous-release gate (kernel vs the previous release's kernel) ==="
  scripts/release-gate.sh
fi

# Only when asked for by name: the rust and tauri lanes already run these.
if [ "$LANE" = "wall" ]; then
  echo "=== production wall tests (Rust) ==="
  cargo test -p api --test preview_wall
  cargo test -p hew-cli --test preview_wall
  cargo test -p wasm-api --lib preview_wall
  echo "=== production wall tests (Tauri native menu) ==="
  node shells/tauri/scripts/stage-cli-sidecar.mjs
  cargo test --manifest-path shells/tauri/src-tauri/Cargo.toml preview_menu
fi

if lane wasm; then
  # Each flavor is built once and copied into place by the lanes that use
  # it. Both skip wasm-opt (most of a wasm-pack build's time): the gate's
  # app build is a check, not the artifact that ships.
  echo "=== WASM, production flavor (no wasm-opt) ==="
  scripts/wasm-flavors.sh build production web --no-opt
  echo "=== WASM, preview flavor (HEW_PREVIEW=1, no wasm-opt) ==="
  scripts/wasm-flavors.sh build preview web --no-opt
  echo "=== WASM, model viewer (one build, no wasm-opt) ==="
  scripts/wasm-flavors.sh build-viewer --no-opt
  echo "=== WASM, model viewer with SketchUp import (one build, no wasm-opt) ==="
  scripts/wasm-flavors.sh build-viewer-skp --no-opt
  # The dev server's default is the preview build.
  scripts/wasm-flavors.sh use preview
fi

if lane web; then
  # One command per line, no && lists: a && list's failure was observed once
  # being carried past under set -e (typecheck errors logged, gate still
  # printed "all green" — cause not reproduced). Separate simple commands
  # leave errexit nothing to misjudge, and each step gets its own header.
  # Typecheck and lint read the kernel's generated types from
  # app/src/wasm/pkg and pkg-viewer, which are untracked: a clean checkout
  # (CI's web job) has nothing there until a flavor is copied in, which
  # brings the viewer's package with it. The flavors' types
  # differ (a preview kernel has gated `Scene` methods and exports a
  # production one lacks), so the app is type-checked against both: code
  # that names a gated member without a shim fails the production pass.
  # The plugin boot script embeds the generated API, so a change there shifts
  # its hash. This fails at once, naming the command that rewrites it, instead
  # of surfacing later as a failing unit test.
  echo "=== pnpm --dir sdk/plugin check (boot script current; fix: pnpm --dir sdk/plugin build) ==="
  pnpm --dir sdk/plugin check

  echo "=== kernel types (production flavor into app/src/wasm/pkg) ==="
  scripts/wasm-flavors.sh use production

  echo "=== pnpm --dir app typecheck (production kernel types) ==="
  pnpm --dir app typecheck

  echo "=== pnpm --dir app typecheck:test (production kernel types) ==="
  pnpm --dir app typecheck:test

  echo "=== kernel types (preview flavor into app/src/wasm/pkg) ==="
  scripts/wasm-flavors.sh use preview

  echo "=== pnpm --dir app typecheck ==="
  pnpm --dir app typecheck

  echo "=== pnpm --dir app typecheck:test ==="
  pnpm --dir app typecheck:test

  echo "=== pnpm --dir app lint ==="
  pnpm --dir app lint

  # Localization (docs/LOCALIZATION.md): the catalogs must match the source,
  # checked by scripts/check-catalogs.sh. A SHIPPED locale may lag behind
  # the source (untranslated entries show in English), so its coverage is
  # reported, not enforced.
  echo "=== pnpm --dir app i18n:extract (catalogs in sync) ==="
  scripts/check-catalogs.sh

  echo "=== pnpm --dir app i18n:check (shipped catalog coverage) ==="
  pnpm --dir app i18n:check

  echo "=== pnpm --dir app i18n:menus --check (native menu labels current) ==="
  pnpm --dir app i18n:menus --check

  # The unit suites in both builds, each against its own WASM flavor (the
  # app's kernel loader refuses a module of the other flavor). Each run is
  # held to the skip rule by app/scripts/check-unit-skips.mjs: the preview
  # run skips nothing, the production run skips only what the Preview wall
  # marks ("preview-wall:"), and neither may fail. The production run goes
  # last so the app build below, a production build on the production
  # module, starts from it.
  UNIT_REPORT="$(mktemp -t hew-unit-XXXXXX)"
  for build in preview production; do
    if [ "$build" = preview ]; then flag=1; else flag=0; fi
    echo "=== HEW_PREVIEW=$flag vitest run ($build) ==="
    scripts/wasm-flavors.sh use "$build"
    HEW_PREVIEW="$flag" pnpm --dir app exec vitest run --reporter=default --reporter=json --outputFile="$UNIT_REPORT"
    node app/scripts/check-unit-skips.mjs "$UNIT_REPORT" "$build"
  done
  rm -f "$UNIT_REPORT"

  # The kernel here is the unoptimized test module, which is larger than
  # the shipped one: HEW_UNOPTIMIZED_WASM=1 tells app/scripts/build-wasm.mjs
  # to build on it as it is, for this build only.
  echo "=== pnpm --dir app build (production) ==="
  HEW_UNOPTIMIZED_WASM=1 pnpm --dir app build

  # The model viewer's bundle, built on the same unoptimized test module. Its
  # shape is judged here (the file list, one module, no wasm inside the
  # script); its size budgets mean something only on the optimized module,
  # so `pnpm --dir app build:viewer` judges them in CI's `wasm-release` job
  # and in the release. Vite is run directly: build:viewer would rebuild the
  # kernel with wasm-opt.
  echo "=== model viewer bundle (sizes not judged: unoptimized kernel) ==="
  pnpm --dir app exec vite build -c vite.viewer.config.ts
  pnpm --dir app exec vite build -c vite.viewer-skp.config.ts
  node app/scripts/check-viewer-bundle.mjs --no-budgets

  # What that build, the production kernel and both shells' policies must
  # not contain: anything of a Preview feature that loads code.
  echo "=== production artifacts (policy, capabilities, bundle, kernel exports) ==="
  # A plain preview build is checked too: it must not hold the plugin realm
  # probe either. It goes to a scratch directory, leaving app/dist as the
  # production build the tauri lane compiles in.
  scripts/wasm-flavors.sh use preview
  PREVIEW_DIST="$(mktemp -d -t hew-preview-dist-XXXXXX)"
  HEW_PREVIEW=1 HEW_UNOPTIMIZED_WASM=1 pnpm --dir app exec vite build --outDir "$PREVIEW_DIST" --emptyOutDir
  node scripts/check-production-artifacts.mjs --viewer-dist app/dist-viewer --preview-dist "$PREVIEW_DIST"
  rm -rf "$PREVIEW_DIST"

  echo "=== pnpm --dir site check ==="
  pnpm --dir site check

  echo "=== pnpm --dir site build ==="
  pnpm --dir site build
fi

# ---------------------------------------------------------------------------
# Desktop shell (Tauri host crate).
#
# The Tauri host is deliberately NOT a cargo workspace member (it drags
# desktop-only deps into the kernel test loop), so the checks above skip it
# entirely. The desktop app is our PRIMARY testing target, yet a bug in the
# host crate — a broken menu wiring, a bad command signature, an invalid
# tauri.conf.json or capability file — only surfaces at `tauri dev`/`build`
# time unless we check it here. So hold it to the same fmt + clippy bar as the
# workspace.
#
# These run AFTER the app build so that `app/dist` exists: tauri's
# generate_context! macro reads frontendDist at compile time, and tauri-build's
# build script validates tauri.conf.json + capabilities/*.json on the way
# through. A clean clippy here therefore also means the config is well-formed.
# ---------------------------------------------------------------------------
if lane tauri; then
  TAURI_MANIFEST="shells/tauri/src-tauri/Cargo.toml"

  # tauri.conf.json declares bundle.externalBin (the hew-cli sidecar), which
  # makes tauri-build's build script hard-fail the moment this crate is
  # compiled — not just bundled — if the matching binaries/hew-cli-<host
  # triple> file isn't already on disk. Stage it before the fmt/clippy below.
  echo "=== Stage hew-cli sidecar ==="
  node shells/tauri/scripts/stage-cli-sidecar.mjs

  echo "=== cargo fmt --check (tauri shell) ==="
  cargo fmt --check --manifest-path "$TAURI_MANIFEST"

  echo "=== cargo clippy --all-targets -- -D warnings (tauri shell, production) ==="
  cargo clippy --manifest-path "$TAURI_MANIFEST" --all-targets -- -D warnings

  echo "=== cargo test (tauri shell, production) ==="
  cargo test --manifest-path "$TAURI_MANIFEST"

  echo "=== HEW_PREVIEW=1 cargo clippy --all-targets -- -D warnings (tauri shell, preview) ==="
  HEW_PREVIEW=1 CARGO_TARGET_DIR="$TAURI_PREVIEW_TARGET" cargo clippy --manifest-path "$TAURI_MANIFEST" --all-targets -- -D warnings

  echo "=== HEW_PREVIEW=1 cargo test (tauri shell, preview) ==="
  HEW_PREVIEW=1 CARGO_TARGET_DIR="$TAURI_PREVIEW_TARGET" cargo test --manifest-path "$TAURI_MANIFEST"
fi

echo "verify: all green ($LANE)"
