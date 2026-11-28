/**
 * What sits between the items of a list shown to a person: a comma and a
 * space in English, the Arabic comma in Arabic. One message, so every list
 * (the Mend summaries, object names, purge previews) shares one catalog
 * entry. Read it at use time, not at module load, so a language switch is
 * honoured.
 */

import { t } from '@lingui/core/macro'

export function listSeparator(): string {
  return t({ comment: 'Separator between items in a spoken-style list such as "a, b and c". Keep any trailing space.', message: ', ' })
}

/** `items` joined with the active locale's list separator. */
export function joinList(items: readonly string[]): string {
  return items.join(listSeparator())
}
