#!/usr/bin/env bash
# Web app: typecheck, lint, i18n, Vitest, app and site builds. Reads the
# kernel flavors in target/wasm-flavors.
set -euo pipefail
cd "$(dirname "$0")/../../.."

pnpm install --frozen-lockfile

# This lane builds against the unoptimized test kernel; see the precache
# ceiling in app/vite.config.ts.
HEW_UNOPTIMIZED_WASM=1 scripts/verify.sh web
