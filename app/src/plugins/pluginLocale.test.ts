/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * What a plugin's catalogs are and which of them speak (M5 D31 to D33), as
 * pure functions in `pluginLocale.ts`:
 *
 *   MAX_CATALOG_BYTES, MAX_CATALOG_MESSAGES, MAX_CATALOG_MESSAGE_CHARS,
 *   MAX_CATALOG_KEY_CHARS
 *   parseCatalog(text: string): Record<string, string> | null
 *     the catalog's messages in a map with no prototype, or null when the
 *     whole file is to be ignored (not a flat object of strings, or over a
 *     limit)
 *   isLocaleTag(tag: unknown): boolean
 *     a well-formed language tag of at most 35 characters
 *   chainCandidates({ override, hew, locales }): string[]
 *     the tags to try, in order and without repeats: the override, Hew's
 *     language by exact tag, by primary subtag, the manifest's default
 *   languageChain({ override, hew, locales, usable }): string[]
 *     the candidates for which `usable(tag)` holds; `[]` with no `locales`
 *   mergeCatalogs(chain, catalogs): Record<string, string>
 *     the catalogs merged, the first in the chain winning, no prototype
 *
 * How the host reads the files and tells the plugin is in
 * `hostCore.test.ts` ("the plugin host, languages").
 */

import { describe, expect, it } from 'vitest'
import {
  chainCandidates,
  isLocaleTag,
  languageChain,
  MAX_CATALOG_BYTES,
  MAX_CATALOG_KEY_CHARS,
  MAX_CATALOG_MESSAGE_CHARS,
  MAX_CATALOG_MESSAGES,
  mergeCatalogs,
  parseCatalog,
} from './pluginLocale'

describe('the catalog limits (D31)', () => {
  it('are 2 MiB, 5000 messages, 4000 characters a message and keys of 1 to 128 characters', () => {
    expect(MAX_CATALOG_BYTES).toBe(2 * 1024 * 1024)
    expect(MAX_CATALOG_MESSAGES).toBe(5000)
    expect(MAX_CATALOG_MESSAGE_CHARS).toBe(4000)
    expect(MAX_CATALOG_KEY_CHARS).toBe(128)
  })
})

describe('reading a catalog (D31, D32)', () => {
  it('takes a flat object of strings, in a map with no prototype', () => {
    const messages = parseCatalog('{"a": "A", "b.c": "B {n, plural, one {#} other {##}}"}')
    expect(messages).toEqual({ a: 'A', 'b.c': 'B {n, plural, one {#} other {##}}' })
    expect(Object.getPrototypeOf(messages)).toBeNull()
  })

  it('takes an empty object, empty messages and any text as a message without checking it as MessageFormat', () => {
    expect(parseCatalog('{}')).toEqual({})
    expect(parseCatalog('{"a": ""}')).toEqual({ a: '' })
    // Invalid MessageFormat is found when the plugin calls `t` (D32).
    expect(parseCatalog('{"a": "{count, plural, one {#"}')).toEqual({ a: '{count, plural, one {#' })
  })

  it('keeps keys named like object members as own keys', () => {
    const messages = parseCatalog('{"__proto__": "p", "constructor": "c", "toString": "t"}')
    expect(messages).not.toBeNull()
    expect(Object.keys(messages ?? {}).sort()).toEqual(['__proto__', 'constructor', 'toString'])
    expect((messages as Record<string, string>)['__proto__']).toBe('p')
    expect(Object.getPrototypeOf(messages)).toBeNull()
  })

  it('ignores the whole file when it is not a flat object of strings', () => {
    for (const text of [
      '',
      'not json',
      '[]',
      '["a"]',
      'null',
      '"a"',
      '5',
      '{"a": 1}',
      '{"a": null}',
      '{"a": true}',
      '{"a": ["x"]}',
      '{"a": {"b": "c"}}',
      '{"a": "fine", "b": {"nested": "no"}}',
    ]) {
      expect(parseCatalog(text), text).toBeNull()
    }
  })

  it('ignores the whole file for one over-long message, but takes one at the limit', () => {
    expect(parseCatalog(JSON.stringify({ ok: 'a'.repeat(MAX_CATALOG_MESSAGE_CHARS) }))).toEqual({ ok: 'a'.repeat(MAX_CATALOG_MESSAGE_CHARS) })
    expect(parseCatalog(JSON.stringify({ ok: 'fine', bad: 'a'.repeat(MAX_CATALOG_MESSAGE_CHARS + 1) }))).toBeNull()
  })

  it('counts a message in characters, not UTF-16 units', () => {
    const emoji = '\u{1F4D0}'.repeat(MAX_CATALOG_MESSAGE_CHARS)
    expect(parseCatalog(JSON.stringify({ a: emoji }))).toEqual({ a: emoji })
    expect(parseCatalog(JSON.stringify({ a: emoji + 'x' }))).toBeNull()
  })

  it('ignores the whole file for a key of 0 or more than 128 characters, but takes 1 and 128', () => {
    expect(parseCatalog(JSON.stringify({ [`k`]: 'x', ['k'.repeat(MAX_CATALOG_KEY_CHARS)]: 'y' }))).toEqual({ k: 'x', ['k'.repeat(MAX_CATALOG_KEY_CHARS)]: 'y' })
    expect(parseCatalog(JSON.stringify({ ok: 'x', ['k'.repeat(MAX_CATALOG_KEY_CHARS + 1)]: 'y' }))).toBeNull()
    expect(parseCatalog('{"ok": "x", "": "y"}')).toBeNull()
  })

  it('ignores the whole file over 5000 messages, but takes 5000', () => {
    const many = (n: number): string => JSON.stringify(Object.fromEntries(Array.from({ length: n }, (_, i) => [`k${i}`, 'v'])))
    expect(Object.keys(parseCatalog(many(MAX_CATALOG_MESSAGES)) ?? {})).toHaveLength(MAX_CATALOG_MESSAGES)
    expect(parseCatalog(many(MAX_CATALOG_MESSAGES + 1))).toBeNull()
  })

  it('never throws', () => {
    for (const text of ['{', '{"a":', '\u0000', '{"a": "\\ud800"}', 'x'.repeat(10_000)]) {
      expect(() => parseCatalog(text), text).not.toThrow()
    }
  })
})

describe('a language tag the override may hold (D37)', () => {
  it('is a well-formed tag of at most 35 characters', () => {
    for (const tag of ['de', 'en', 'de-AT', 'pt-BR', 'zh-Hant-TW', 'sr-Latn-RS', 'es-419', 'de-DE-u-co-phonebk']) {
      expect(isLocaleTag(tag), tag).toBe(true)
    }
    // 35 characters: three variant subtags after the language and a region.
    const longest = 'de-aaaaaaaa-bbbbbbbb-cccccccc-ddddd'
    expect(longest).toHaveLength(35)
    expect(isLocaleTag(longest)).toBe(true)
    expect(isLocaleTag(longest + 'e')).toBe(false)
  })

  it('is not an empty string, a path, markup or anything that is not a string', () => {
    for (const tag of ['', ' ', 'd', 'de_DE', 'de AT', '../en', 'de/..', 'de\u0000', '<b>', 'de-', '-de', '1234', 'de--AT', 'x'.repeat(36), 5, null, undefined, {}, ['de']]) {
      expect(isLocaleTag(tag), String(tag)).toBe(false)
    }
  })
})

describe('the language chain (D33)', () => {
  const all = (): boolean => true
  const only =
    (...tags: string[]) =>
    (tag: string): boolean =>
      tags.includes(tag)
  const locales = { default: 'en', catalogs: 'locales' }

  it('is the override, Hew by exact tag, Hew by primary subtag, then the default, in that order', () => {
    expect(chainCandidates({ override: 'fr', hew: 'de-AT', locales })).toEqual(['fr', 'de-AT', 'de', 'en'])
    expect(languageChain({ override: 'fr', hew: 'de-AT', locales, usable: all })).toEqual(['fr', 'de-AT', 'de', 'en'])
  })

  it('has no repeats', () => {
    expect(languageChain({ override: 'de', hew: 'de', locales: { default: 'de', catalogs: 'l' }, usable: all })).toEqual(['de'])
    expect(languageChain({ override: null, hew: 'en', locales, usable: all })).toEqual(['en'])
    expect(languageChain({ override: 'en', hew: 'de-AT', locales, usable: all })).toEqual(['en', 'de-AT', 'de'])
    expect(chainCandidates({ override: 'de', hew: 'de-AT', locales: { default: 'de', catalogs: 'l' } })).toEqual(['de', 'de-AT'])
  })

  it('holds only tags that have a usable catalog', () => {
    expect(languageChain({ override: 'fr', hew: 'de-AT', locales, usable: only('de', 'en') })).toEqual(['de', 'en'])
    expect(languageChain({ override: null, hew: 'ja', locales, usable: only('en') })).toEqual(['en'])
    expect(languageChain({ override: 'fr', hew: 'ja', locales, usable: only() })).toEqual([])
  })

  it('leaves out an override that has no catalog: the next tag leads', () => {
    expect(languageChain({ override: 'xx', hew: 'de', locales, usable: only('de', 'en') })[0]).toBe('de')
  })

  it('is empty for a plugin with no locales', () => {
    expect(languageChain({ override: 'de', hew: 'de', locales: undefined, usable: all })).toEqual([])
    expect(chainCandidates({ override: 'de', hew: 'de', locales: undefined })).toEqual([])
  })

  it('ignores an override that is not a well-formed tag, and so does not ask for its file', () => {
    for (const bad of ['../../etc/passwd', 'de/..', '', 'x'.repeat(36), 'de AT', null]) {
      const candidates = chainCandidates({ override: bad, hew: 'de', locales })
      expect(candidates, String(bad)).toEqual(['de', 'en'])
    }
  })

  it('does not ask for a file of a malformed Hew language', () => {
    expect(chainCandidates({ override: null, hew: '', locales })).toEqual(['en'])
    expect(chainCandidates({ override: null, hew: '../x', locales })).toEqual(['en'])
  })

  it('falls back to the default when Hew speaks a language the plugin has no catalog for (Arabic)', () => {
    expect(languageChain({ override: null, hew: 'ar', locales, usable: only('en', 'de') })).toEqual(['en'])
  })
})

describe('the catalogs merged (D39)', () => {
  const map = (o: Record<string, string>): Record<string, string> => Object.assign(Object.create(null) as Record<string, string>, o)

  it('is every message of every catalog, the first in the chain winning', () => {
    const merged = mergeCatalogs(['de', 'en'], { de: map({ a: 'A-de', c: 'C-de' }), en: map({ a: 'A-en', b: 'B-en' }) })
    expect(merged).toEqual({ a: 'A-de', b: 'B-en', c: 'C-de' })
    expect(Object.getPrototypeOf(merged)).toBeNull()
  })

  it('takes a catalog the chain names and skips one it does not', () => {
    expect(mergeCatalogs(['en'], { de: map({ a: 'x' }), en: map({ b: 'y' }) })).toEqual({ b: 'y' })
    expect(mergeCatalogs([], { en: map({ b: 'y' }) })).toEqual({})
  })

  it('keeps an empty message over a later one, and survives keys named like object members', () => {
    const merged = mergeCatalogs(['de', 'en'], { de: map({ a: '', ['__proto__']: 'p' }), en: map({ a: 'A', constructor: 'c' }) })
    expect(merged.a).toBe('')
    expect(Object.keys(merged).sort()).toEqual(['__proto__', 'a', 'constructor'])
  })
})
