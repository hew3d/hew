#!/usr/bin/env bash
#
# The kernel's two WASM flavors (docs/dev/DEVELOPMENT.md "Preview features").
#
# The module embeds crates/api's live API, whose Preview wall is fixed at
# compile time (HEW_PREVIEW=1 -> cfg(hew_preview)), so a production module and
# a preview module are different builds. Each is built ONCE per gate run into
# its own directory, then copied into the slot a consumer reads:
#
#   build <production|preview> <web|nodejs> [--no-opt]
#       wasm-pack into target/wasm-flavors/<flavor>/<target>/, with HEW_PREVIEW
#       set for preview and REMOVED from the environment for production, and
#       a `preview-build` stamp ("1" or "0") beside the package. A --no-opt
#       build also leaves a `no-opt` stamp.
#   build-viewer [--no-opt]
#       the model viewer's kernel (crates/wasm-viewer, web target) into
#       target/wasm-flavors/viewer/web/. It has no flavors: one build, with
#       HEW_PREVIEW removed from the environment, that both flavors use.
#   build-viewer-skp [--no-opt]
#       the same crate with its `skp` feature (the SketchUp importer) into
#       target/wasm-flavors/viewer-skp/web/: the module of hew-viewer-skp.wasm.
#       It has its own cargo target directory, so the two viewer builds do
#       not overwrite each other's artifacts.
#   use <production|preview>
#       copy the web package into app/src/wasm/pkg, and the viewer's into
#       app/src/wasm/pkg-viewer and app/src/wasm/pkg-viewer-skp (what Vite, Vitest and Playwright load), and
#       freshen their mtimes so app/scripts/build-wasm.mjs does not rebuild
#       over them. A --no-opt package gets that script's `dev-build` mark, so
#       a later plain `pnpm --dir app build` rebuilds rather than bundle an
#       unoptimized kernel (the gate's own app build opts in with
#       HEW_UNOPTIMIZED_WASM=1).
#   use-node <production|preview>
#       copy the Node package into tools/replay-runner/pkg-node.
#
# The playtest's kernel (docs/design/future-proof-files.md D28) is a third
# axis: `production-probe` and `preview-probe` are the same flavors built with
# the kernel's `format-probe` cargo feature, into their own directories and
# their own cargo target directory, with a `format-probe-build` stamp ("1")
# beside the package. `build`, `use` and `use-node` take them like any other
# flavor. They are for the acceptance playtest only: the gate never builds
# one, and scripts/check-format-probe.mjs fails a release module that holds
# a probe.
#
# A missing flavor is an error, never a fallback to whatever is in the slot.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."

STASH="target/wasm-flavors"

# A relative CARGO_TARGET_DIR would resolve against wasm-pack's crate
# directory, not this one; make the preview directory absolute from here, as
# scripts/verify.sh does for its cargo steps.
case "${CARGO_TARGET_DIR:-}" in
  "") PREVIEW_TARGET="$PWD/target/preview" ;;
  /*) PREVIEW_TARGET="$CARGO_TARGET_DIR/preview" ;;
  *) PREVIEW_TARGET="$PWD/$CARGO_TARGET_DIR/preview" ;;
esac
PROBE_TARGET="$(dirname "$PREVIEW_TARGET")/probe"
VIEWER_SKP_TARGET="$(dirname "$PREVIEW_TARGET")/viewer-skp"

die() { echo "wasm-flavors: $*" >&2; exit 1; }

flavor_ok() {
  case "$1" in production|preview|production-probe|preview-probe) ;; *) die "flavor must be production, preview, production-probe or preview-probe, not '$1'" ;; esac
}

copy_into() { # <from> <to> <a file only a finished build leaves in <from>>
  [ -f "$1/$3" ] || die "$1 is not built; run: scripts/wasm-flavors.sh build ..."
  rm -rf "$2"
  mkdir -p "$(dirname "$2")"
  cp -R "$1" "$2"
  find "$2" -type f -exec touch {} +
}

# The mark names the module by its mtime, as app/scripts/build-wasm.mjs reads
# it, so it is written after copy_into has freshened the files.
mark_unoptimized() { # <package dir> <wasm file name>
  [ -f "$1/no-opt" ] || return 0
  node -e 'const fs = require("fs"); fs.writeFileSync(process.argv[2], String(fs.statSync(process.argv[1]).mtimeMs))' \
    "$1/$2" "$1/dev-build"
}

cmd="${1:-}"
case "$cmd" in
  build)
    flavor="${2:-}"; target="${3:-}"; shift 3 || die "usage: build <flavor> <web|nodejs> [--no-opt]"
    flavor_ok "$flavor"
    case "$target" in web|nodejs) ;; *) die "target must be web or nodejs, not '$target'" ;; esac
    out="$STASH/$flavor/$target"
    rm -rf "$out"
    # NB: wasm-pack's --out-dir is relative to the crate dir.
    case "$flavor" in
      preview)
        # Its own cargo target directory, so the two flavors do not overwrite
        # each other's artifacts and an unchanged kernel is not recompiled.
        HEW_PREVIEW=1 CARGO_TARGET_DIR="$PREVIEW_TARGET" wasm-pack build crates/wasm-api --target "$target" "$@" --out-dir "../../$out"
        echo 1 > "$out/preview-build"
        ;;
      production)
        env -u HEW_PREVIEW wasm-pack build crates/wasm-api --target "$target" "$@" --out-dir "../../$out"
        echo 0 > "$out/preview-build"
        ;;
      preview-probe)
        # wasm-pack passes what follows `--` to cargo.
        HEW_PREVIEW=1 CARGO_TARGET_DIR="$PROBE_TARGET/preview" wasm-pack build crates/wasm-api --target "$target" "$@" --out-dir "../../$out" -- --features format-probe
        echo 1 > "$out/preview-build"
        echo 1 > "$out/format-probe-build"
        ;;
      production-probe)
        env -u HEW_PREVIEW CARGO_TARGET_DIR="$PROBE_TARGET/production" wasm-pack build crates/wasm-api --target "$target" "$@" --out-dir "../../$out" -- --features format-probe
        echo 0 > "$out/preview-build"
        echo 1 > "$out/format-probe-build"
        ;;
    esac
    case " $* " in *" --no-opt "*) : > "$out/no-opt" ;; esac
    echo "wasm-flavors: built $flavor/$target"
    ;;
  build-viewer)
    shift
    out="$STASH/viewer/web"
    rm -rf "$out"
    env -u HEW_PREVIEW wasm-pack build crates/wasm-viewer --target web "$@" --out-dir "../../$out"
    case " $* " in *" --no-opt "*) : > "$out/no-opt" ;; esac
    echo "wasm-flavors: built viewer/web"
    ;;
  build-viewer-skp)
    shift
    out="$STASH/viewer-skp/web"
    rm -rf "$out"
    # wasm-pack passes what follows `--` to cargo.
    env -u HEW_PREVIEW CARGO_TARGET_DIR="$VIEWER_SKP_TARGET" wasm-pack build crates/wasm-viewer --target web "$@" --out-dir "../../$out" -- --features skp
    case " $* " in *" --no-opt "*) : > "$out/no-opt" ;; esac
    echo "wasm-flavors: built viewer-skp/web"
    ;;
  use)
    flavor="${2:-}"; flavor_ok "$flavor"
    # All checked before any slot is touched.
    [ -f "$STASH/viewer/web/wasm_viewer_bg.wasm" ] || die "$STASH/viewer/web is not built; run: scripts/wasm-flavors.sh build-viewer"
    [ -f "$STASH/viewer-skp/web/wasm_viewer_bg.wasm" ] || die "$STASH/viewer-skp/web is not built; run: scripts/wasm-flavors.sh build-viewer-skp"
    copy_into "$STASH/$flavor/web" app/src/wasm/pkg preview-build
    mark_unoptimized app/src/wasm/pkg wasm_api_bg.wasm
    copy_into "$STASH/viewer/web" app/src/wasm/pkg-viewer wasm_viewer_bg.wasm
    mark_unoptimized app/src/wasm/pkg-viewer wasm_viewer_bg.wasm
    copy_into "$STASH/viewer-skp/web" app/src/wasm/pkg-viewer-skp wasm_viewer_bg.wasm
    mark_unoptimized app/src/wasm/pkg-viewer-skp wasm_viewer_bg.wasm
    echo "wasm-flavors: app/src/wasm/pkg is the $flavor module"
    ;;
  use-node)
    flavor="${2:-}"; flavor_ok "$flavor"
    copy_into "$STASH/$flavor/nodejs" tools/replay-runner/pkg-node preview-build
    echo "wasm-flavors: tools/replay-runner/pkg-node is the $flavor module"
    ;;
  *)
    die "usage: scripts/wasm-flavors.sh build <production|preview|production-probe|preview-probe> <web|nodejs> [--no-opt] | build-viewer [--no-opt] | build-viewer-skp [--no-opt] | use <flavor> | use-node <flavor>"
    ;;
esac
