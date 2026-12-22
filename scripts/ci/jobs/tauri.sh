#!/usr/bin/env bash
# Tauri host crate fmt and clippy. Reads the built web app in app/dist.
set -euo pipefail
cd "$(dirname "$0")/../../.."

pnpm install --frozen-lockfile
scripts/verify.sh tauri
