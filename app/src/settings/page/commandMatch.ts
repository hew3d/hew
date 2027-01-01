/**
 * Which shortcut commands a query finds (D25): by name, by the palette's
 * synonyms, or by the text of a current shortcut. The description is not
 * searched. The Keyboard shortcuts filter and the page's search share this.
 */

import type { PaletteEntry } from '../../palette/registry'
import { rankEntries } from '../../palette/search'
import { isMac } from '../../platform'
import { formatChordString } from '../../keymap/chord'
import { chordsFor } from '../../keymap/keymap'

// oxlint-disable-next-line lingui/no-unlocalized-strings -- Unicode normalization form name
const fold = (s: string): string => s.normalize('NFKC').trim().toLowerCase()

/**
 * The entries `query` matches, best first: an exact shortcut, then names and
 * synonyms as the palette ranks them, then shortcuts containing the query.
 * A single character matches a shortcut only when it is the whole of it, or
 * "s" would find every Shift shortcut. A blank query matches nothing.
 */
export function matchCommands(query: string, entries: readonly PaletteEntry[]): PaletteEntry[] {
  const q = fold(query)
  if (q === '') return []
  const byId = new Map(entries.map((e) => [e.id, e]))
  const shortcuts = (e: PaletteEntry): string[] => chordsFor(e.id).map((c) => fold(formatChordString(c, isMac)))
  const exact = entries.filter((e) => shortcuts(e).includes(q))
  const named = rankEntries(
    query,
    entries.map((e) => ({ ...e, description: '' })),
    [],
  ).map((e) => byId.get(e.id) ?? e)
  const partial = q.length > 1 ? entries.filter((e) => shortcuts(e).some((s) => s.includes(q))) : []
  return [...new Set([...exact, ...named, ...partial])]
}
