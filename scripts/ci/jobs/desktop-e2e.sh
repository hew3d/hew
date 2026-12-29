#!/usr/bin/env bash
# Desktop E2E: the real Tauri binary through WebdriverIO and tauri-driver,
# then the plugin realm probe, then the plugin smoke set on the production
# build. Needs the Tauri libraries, Xvfb, WebKitWebDriver, tauri-driver and
# wasm-pack.
set -euo pipefail
cd "$(dirname "$0")/../../.."

pnpm install --frozen-lockfile

# wasm-pack build first: e2e:build's `tauri build` runs the app's vite build,
# which imports the WASM pkg.
#
# A preview build (HEW_PREVIEW=1), kernel and shell alike, so the specs run
# with what is still in Preview. The e2e:build scripts set it for the shell
# themselves.
HEW_PREVIEW=1 wasm-pack build crates/wasm-api --target web --no-opt --out-dir ../../app/src/wasm/pkg
HEW_PREVIEW=1 wasm-pack build crates/wasm-viewer --target web --no-opt --out-dir ../../app/src/wasm/pkg-viewer
HEW_PREVIEW=1 wasm-pack build crates/wasm-viewer --target web --no-opt --out-dir ../../app/src/wasm/pkg-viewer-skp -- --features skp

# Harness-enabled debug binary (VITE_HEW_TEST=1 -> window.__hew_test installs).
pnpm --dir shells/tauri e2e:build

# tauri-driver needs a display even headless.
xvfb-run -a pnpm --dir shells/tauri e2e

# Plugin realm probe: rebuilds the debug binary as a production build that
# holds the probe (HEW_PROBE=1) under the probe's parent CSP (`desktop.probe`
# in shells/csp/policies.json), then records how the webview treats the
# sandboxed realm. The JSON is the input to docs/agents/PLUGINS.md. The
# kernel goes back to the production flavor first: the app refuses the other.
env -u HEW_PREVIEW wasm-pack build crates/wasm-api --target web --no-opt --out-dir ../../app/src/wasm/pkg
pnpm --dir shells/tauri e2e:build:probe
xvfb-run -a pnpm --dir shells/tauri e2e:probe

# The production build, as a release is made but with the test harness, and the
# plugin smoke set on it. The kernel is already the production one.
pnpm --dir shells/tauri e2e:build:production
xvfb-run -a pnpm --dir shells/tauri e2e:production
