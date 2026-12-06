#!/usr/bin/env bash
#
# Fails when the message catalogs are not what `pnpm --dir app i18n:extract`
# produces from the source. The check checksums every file under
# app/src/locales (file list included), runs the extract, and fails only if
# the checksum moved. Catalogs that were regenerated but not yet staged pass,
# because the extract changes nothing further; a string added to the source
# with no extract, or a new locale directory the extract creates, fails.
#
# Runnable from any directory; it works from the repository root.

set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

# git hash-object rather than shasum, which not every Linux has.
locales_sum() {
  find app/src/locales -type f | LC_ALL=C sort | {
    files="$(cat)"
    printf '%s\n' "$files" | git hash-object --stdin-paths
    printf '%s\n' "$files"
  } | git hash-object --stdin
}

before="$(locales_sum)"
pnpm --dir app i18n:extract
if [ "$(locales_sum)" != "$before" ]; then
  echo "message catalogs are out of date: \`pnpm --dir app i18n:extract\` just changed them. Review and commit the result."
  git --no-pager diff --stat -- app/src/locales
  exit 1
fi
