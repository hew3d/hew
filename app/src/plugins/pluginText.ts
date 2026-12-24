/**
 * Plugin-written text, made safe to show. A manifest string can hide
 * characters or pass for Hew's own words, so anything the app shows that a
 * plugin wrote goes through `cleanText` first, the same rules the Rust side
 * applies before it builds a consent payload.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import type { PluginLang } from './contributionView'
import type { BlockReason } from './hostCore'
import type { LocalizableString, PluginManifest } from './types'

/** What Rust's `char::is_whitespace` accepts (Unicode White_Space). Each
 *  becomes one space; JavaScript's `\s` differs (it takes U+FEFF and not
 *  U+0085), so the set is spelled out. */
const WHITESPACE = /[\u0009-\u000D\u0020\u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]/
/** Other control characters (C0, DEL, C1). Removed. */
const CONTROL = /[\u0000-\u001F\u007F-\u009F]/
/** Characters that hide or reorder text, or draw as blank: the bidirectional
 *  controls, zero-width characters, soft hyphen, variation selectors, tag
 *  characters, the blank Hangul and braille fillers, and the Arabic and
 *  Syriac format marks. Kept in step with `is_invisible` and `clean_text` in
 *  `crates/plugin-host`. */
const INVISIBLE =
  /[\u00AD\u034F\u0600-\u0605\u061C\u06DD\u070F\u08E2\u115F\u1160\u17B4\u17B5\u180B-\u180F\u200B-\u200F\u202A-\u202E\u2060-\u206F\u2800\u3164\uFE00-\uFE0F\uFEFF\uFFA0\uFFF0-\uFFFB\u{1D173}-\u{1D17A}\u{E0000}-\u{E0FFF}]/u
/** A surrogate that is not half of a pair. */
const LONE_SURROGATE = /\p{Surrogate}/u
/** Combining marks; a run of more than two is cut to two. */
const COMBINING = /[\u0300-\u036F\u1AB0-\u1AFF\u1DC0-\u1DFF\u20D0-\u20FF\uFE20-\uFE2F]/
const MAX_COMBINING_RUN = 2

export const MAX_NAME_CHARS = 64

/** The same rules as `clean_text` in `crates/plugin-host`: whitespace runs
 *  become one space and the ends are trimmed; other control and invisible
 *  characters are removed; at most two combining marks in a row stay; text
 *  over `max` characters is cut to fit with a trailing ellipsis. */
export function cleanText(text: string, max: number): string {
  const out: string[] = []
  let space = false
  let marks = 0
  for (const c of text) {
    if (WHITESPACE.test(c)) {
      space = true
      marks = 0
      continue
    }
    // Half of a surrogate pair is not text: the PDF writer refuses it.
    if (CONTROL.test(c) || INVISIBLE.test(c) || LONE_SURROGATE.test(c)) continue
    if (COMBINING.test(c)) {
      if (marks >= MAX_COMBINING_RUN) continue
      marks++
    } else {
      marks = 0
    }
    if (space && out.length > 0) out.push(' ')
    space = false
    out.push(c)
  }
  if (max === 0) return ''
  if (out.length <= max) return out.join('')
  return out.slice(0, max - 1).join('').trimEnd() + '\u2026'
}

/** The English form of a manifest string, or null for a catalog key. */
function english(text: LocalizableString | null | undefined): string | null {
  if (typeof text === 'string') return text
  if (text === null || text === undefined || typeof text !== 'object') return null
  if ('$t' in text) return null
  const map = text as Record<string, string>
  const pick = map.en ?? Object.values(map)[0]
  return typeof pick === 'string' ? pick : null
}

/** The name a row shows: the manifest's English name, cleaned; the id when
 *  there is none. A `{ $t }` name is the plugin's own catalog message in
 *  `lang` (D35); the id when no catalog in it has the key. */
export function displayName(manifest: Pick<PluginManifest, 'id' | 'name'>, lang?: PluginLang): string {
  const name = manifest.name
  const key = typeof name === 'object' && name !== null && '$t' in name ? (name as { $t: unknown }).$t : undefined
  let text: string | null
  if (key === undefined) text = english(name)
  else {
    try {
      text = typeof key === 'string' && key !== '' ? (lang?.lookup(key) ?? null) : null
    } catch {
      text = null
    }
  }
  const clean = cleanText(text ?? '', MAX_NAME_CHARS)
  return clean === '' ? manifest.id : clean
}

/** The manifest's description, picked and cleaned as `displayName` picks the
 *  name; empty when there is none. */
export function displayDescription(manifest: Pick<PluginManifest, 'description'>, lang?: PluginLang): string {
  const described = manifest.description
  if (described === undefined || described === null) return ''
  const key = typeof described === 'object' && '$t' in described ? (described as { $t: unknown }).$t : undefined
  let text: string | null
  if (key === undefined) text = english(described)
  else {
    try {
      text = typeof key === 'string' && key !== '' ? (lang?.lookup(key) ?? null) : null
    } catch {
      text = null
    }
  }
  return cleanText(text ?? '', MAX_DESCRIPTION_SHOWN)
}

/** The longest description shown. */
export const MAX_DESCRIPTION_SHOWN = 500

/** Orders by code point, as the desktop store's sorted map orders its keys
 *  (UTF-8 byte order); `<` on strings compares UTF-16 code units, which puts
 *  a character outside the Basic Multilingual Plane before U+E000..U+FFFF. */
export function compareCodePoints(a: string, b: string): number {
  let i = 0
  let j = 0
  while (i < a.length && j < b.length) {
    const x = a.codePointAt(i) as number
    const y = b.codePointAt(j) as number
    if (x !== y) return x < y ? -1 : 1
    i += x > 0xffff ? 2 : 1
    j += y > 0xffff ? 2 : 1
  }
  return Number(i < a.length) - Number(j < b.length)
}

/** What a surface of a plugin the plugin list blocked says (INDEX-PLAN I46),
 *  with the list's own reason; a damaged block has none. */
export function blockedLine(reason: string): string {
  const why = cleanText(reason, MAX_BLOCK_REASON_CHARS)
  return why === '' ? i18n._(msg`The Hew plugin list blocked this plugin.`) : i18n._(msg`The Hew plugin list blocked this plugin: ${why}`)
}

/** What a plugin that may not run now says of why, by the block's reason:
 *  a stopped window's notice, and the toast of a click that could not run. */
export const BLOCKED_LINES: Record<BlockReason, MessageDescriptor> = {
  blocked: msg`The Hew plugin list blocked this plugin.`,
  needs_developer_mode: msg`This plugin runs from a folder. To run it, turn on developer mode in Settings > Plugins.`,
  needs_review: msg`This plugin's folder changed. Review the change in Library > Plugins.`,
  folder_missing: msg`Hew can't find this plugin's folder.`,
  main_missing: msg`Hew can't find this plugin's main file.`,
}

/** Why the host stopped a plugin that kept taking the keyboard: what its log
 *  and the host's row say, in English. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- English for the log and the host's row; a window words it by STOPPED_NOTICE_LINES
export const FOCUS_THEFT_REASON = 'took the keyboard while you were typing'

/** The whole line a stopped window shows, by the reason its host gave. */
export const STOPPED_NOTICE_LINES: Readonly<Record<string, MessageDescriptor>> = {
  [FOCUS_THEFT_REASON]: msg`It took the keyboard while you were typing.`,
}

/** Where a plugin from the plugin list is published (INDEX-PLAN I52). */
export function listedLine(reference: string): string {
  const address = cleanText(reference, 256)
  return i18n._(msg`From the Hew plugin list. Published at ${address}.`)
}

/** The longest block reason shown (`MAX_BLOCK_REASON_CHARS` in
 *  `plugin-host`). */
export const MAX_BLOCK_REASON_CHARS = 500
