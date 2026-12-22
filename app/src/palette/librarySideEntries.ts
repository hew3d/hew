import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { PaletteEntry } from './registry'

/** The command that opens the Library on its Plugins side. A module of its
 *  own because `registry.ts` holds no plugin words; the Preview wall drops
 *  the entry while the feature is off. */
export function librarySideEntries(): PaletteEntry[] {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- group id, not text
  return [{ id: 'open-plugins', label: i18n._(msg`Plugins`), description: i18n._(msg`Manage installed plugins and get new ones`), group: 'Actions' }]
}
