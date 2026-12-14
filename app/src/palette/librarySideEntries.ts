/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy; English only until the feature graduates. */
import type { PaletteEntry } from './registry'

/** The command that opens the Library on its Plugins side. A module of its
 *  own because `registry.ts` holds no plugin words; the Preview wall drops
 *  the entry while the feature is off. */
export function librarySideEntries(): PaletteEntry[] {
  return [{ id: 'open-plugins', label: 'Plugins', description: 'Manage installed plugins and get new ones', group: 'Actions' }]
}
