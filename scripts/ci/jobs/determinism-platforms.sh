#!/usr/bin/env bash
# The determinism golden and the curves scoreboard on macOS and Windows.
# Kept to bash 3.2: it runs under macOS's /bin/bash and under Git Bash.
set -euo pipefail
cd "$(dirname "$0")/../../.."

scripts/determinism.sh --check
scripts/scoreboard.sh --check
