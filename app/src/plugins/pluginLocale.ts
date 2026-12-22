/* oxlint-disable lingui/no-unlocalized-strings -- catalog problems are author-facing: they reach the plugin author through the "Catalog ... ignored" log line, never the page. */
/**
 * What a plugin's catalogs are and which of them speak (M5 D31 to D33): pure
 * functions with no host and no DOM. How the host reads the files and tells
 * the plugin is in `hostCore.ts`.
 */

/** A catalog file is read up to this many bytes. */
export const MAX_CATALOG_BYTES = 2 * 1024 * 1024
export const MAX_CATALOG_MESSAGES = 5000
export const MAX_CATALOG_MESSAGE_CHARS = 4000
export const MAX_CATALOG_KEY_CHARS = 128

/** The longest language tag the host reads, asks for or stores. */
const MAX_TAG_CHARS = 35

/** A plugin's catalog, with no prototype: a key named `constructor` or
 *  `__proto__` is just a key. */
export type Messages = Record<string, string>

/** The manifest's `locales`, as far as the chain needs it. */
export interface LocalesDecl {
  default: string
  catalogs: string
}

const TAG = /^[A-Za-z]{2,8}(?:-[A-Za-z0-9]{1,8})*$/

/** A well-formed language tag of at most 35 characters. Nothing else is
 *  ever made into a file name. */
export function isLocaleTag(tag: unknown): tag is string {
  return typeof tag === 'string' && tag.length <= MAX_TAG_CHARS && TAG.test(tag)
}

const empty = (): Messages => Object.create(null) as Messages

/** Characters in `text`, counting a pair of UTF-16 units as one. */
function charCount(text: string, max: number): number {
  if (text.length <= max) return text.length
  if (text.length > max * 2) return max + 1
  let n = 0
  for (const _ of text) n++
  return n
}

/** What is wrong with a catalog's text, or its messages when nothing is. The
 *  reason is a clause that fits after "ignored:". */
export function readCatalog(text: string): { messages: Messages } | { problem: string } {
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch {
    return { problem: 'it is not valid JSON' }
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return { problem: 'it is not one JSON object of messages' }
  const keys = Object.keys(parsed)
  if (keys.length > MAX_CATALOG_MESSAGES) return { problem: `it has more than ${MAX_CATALOG_MESSAGES} messages` }
  const out = empty()
  for (const key of keys) {
    const value = (parsed as Record<string, unknown>)[key]
    if (typeof value !== 'string') return { problem: 'a message is not text' }
    const keyChars = charCount(key, MAX_CATALOG_KEY_CHARS)
    if (keyChars === 0 || keyChars > MAX_CATALOG_KEY_CHARS) return { problem: `a key is empty or longer than ${MAX_CATALOG_KEY_CHARS} characters` }
    if (charCount(value, MAX_CATALOG_MESSAGE_CHARS) > MAX_CATALOG_MESSAGE_CHARS) return { problem: `a message is longer than ${MAX_CATALOG_MESSAGE_CHARS} characters` }
    out[key] = value
  }
  return { messages: out }
}

/** The messages of a catalog's text, or null when the whole file is to be
 *  ignored: it is not a flat object of strings, or breaks a limit (D31).
 *  Whether a message is valid MessageFormat is not looked at (D32). */
export function parseCatalog(text: string): Messages | null {
  const read = readCatalog(text)
  return 'messages' in read ? read.messages : null
}

/** The primary subtag of a tag: the part before the first `-`. */
const primaryOf = (tag: string): string => tag.split('-', 1)[0]

/** The tags to try, in order and without repeats: the override, Hew's
 *  language by exact tag, by primary subtag, the manifest's default. None
 *  for a plugin with no `locales`; a tag that is not well formed is never
 *  one (it would name a file). */
export function chainCandidates({ override, hew, locales }: { override: string | null; hew: string; locales: LocalesDecl | undefined }): string[] {
  if (locales === undefined) return []
  const out: string[] = []
  const add = (tag: unknown): void => {
    if (isLocaleTag(tag) && !out.includes(tag)) out.push(tag)
  }
  add(override)
  add(hew)
  if (isLocaleTag(hew)) add(primaryOf(hew))
  add(locales.default)
  return out
}

/** The candidates that have a usable catalog. */
export function languageChain(input: { override: string | null; hew: string; locales: LocalesDecl | undefined; usable(tag: string): boolean }): string[] {
  return chainCandidates(input).filter((tag) => input.usable(tag))
}

/** The catalogs of `chain` merged, the first in the chain winning. */
export function mergeCatalogs(chain: readonly string[], catalogs: Readonly<Record<string, Messages | undefined>>): Messages {
  const out = empty()
  for (let i = chain.length - 1; i >= 0; i--) {
    const catalog = Object.prototype.hasOwnProperty.call(catalogs, chain[i]) ? catalogs[chain[i]] : undefined
    if (catalog === undefined) continue
    for (const key of Object.keys(catalog)) out[key] = catalog[key]
  }
  return out
}
