#!/usr/bin/env bash
# npm audit of one worker.
# Usage: worker-audit.sh <worker>
set -euo pipefail
cd "$(dirname "$0")/../../.."

worker="${1:?usage: worker-audit.sh <worker>}"
# Workers have independent npm lockfiles outside the pnpm workspace. Their
# development tooling is included: it handles deployment credentials.
cd "workers/$worker"
npm audit --audit-level high
