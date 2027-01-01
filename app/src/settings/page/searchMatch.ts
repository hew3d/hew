/**
 * What the Settings search finds (D25): for a setting, its label, description,
 * page name, section name and the option labels offered right now; for a block,
 * the same plus its named parts; for a shortcut command, what `matchCommands`
 * finds. Matching ignores case and uses the current language.
 */

import type { PaletteEntry } from '../../palette/registry'
import { PAGES, SECTIONS, isSettingEntry, resolveText, type BlockPart, type SettingsItem } from '../settingsList'
import { matchCommands } from './commandMatch'

// oxlint-disable-next-line lingui/no-unlocalized-strings -- Unicode normalization form name
const fold = (s: string): string => s.normalize('NFKC').toLowerCase()

/** The words of an item a query can match, in the current language. */
function wordsOf(item: SettingsItem): string[] {
  const page = PAGES.find((p) => p.id === item.page)
  const section = SECTIONS.find((s) => s.id === item.section)
  const words = [resolveText(item.label)]
  if (item.description !== undefined) words.push(resolveText(item.description))
  if (page !== undefined) words.push(resolveText(page.label))
  if (section !== undefined) words.push(resolveText(section.label))
  if (isSettingEntry(item)) words.push(...item.options().map((o) => o.label))
  else words.push(...item.parts().map((p) => resolveText(p.label)))
  return words
}

/** The items (settings and blocks) that `query` finds, in list order. */
export function searchItems(query: string, items: readonly SettingsItem[]): SettingsItem[] {
  const q = fold(query.trim())
  if (q === '') return []
  return items.filter((item) => wordsOf(item).some((w) => fold(w).includes(q)))
}

/** The parts of a block that `query` names, for a result to name and land on.
 *  None where the block's own name matches: that result is the block. */
export function matchedParts(query: string, item: SettingsItem): BlockPart[] {
  const q = fold(query.trim())
  const has = (text: BlockPart['label']): boolean => fold(resolveText(text)).includes(q)
  if (isSettingEntry(item) || has(item.label)) return []
  return item.parts().filter((p) => has(p.label))
}

/** The shortcut commands `query` finds, best first (see `matchCommands`). */
export function searchCommands(query: string, commands: readonly PaletteEntry[]): PaletteEntry[] {
  return matchCommands(query.trim(), commands)
}
