/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The chain-and-catalog loader the host and Settings > Plugins share (M5 Q2,
 * D31 to D35), `pluginLangLoad.ts`. The pure rules stay in `pluginLocale.ts`;
 * this is the one place that reads catalog files and makes a `PluginLang`:
 *
 *   loadPluginLang({ locales, override, hew, readFile, cache?, note?, hewLocale? })
 *     Promise<{ chain: string[]; messages: Messages; lang: PluginLang }>
 *     - `readFile(path)` reads one package file (rejects when it cannot);
 *       the loader reads `<locales.catalogs>/<tag>.json` for each of
 *       `chainCandidates`, and only for those. A trailing `/` on the folder
 *       is ignored.
 *     - a catalog that cannot be read, is over 2 MiB or fails `readCatalog`
 *       is left out and `note` gets one line,
 *       `Catalog <tag>.json ignored: <why>.`; a catalog that is simply
 *       absent is left out with no line.
 *     - `cache` (tag -> messages, or null for none) is read and filled: a
 *       tag already in it is not read again.
 *     - `chain` is the candidates that have a catalog, `messages` their
 *       merge (first wins), `lang.lookup` reads `messages`, and `lang.hew`
 *       is read when asked, from `hewLocale()` (default: the `hew` given).
 *     - without `locales`: chain `[]`, nothing read, `lang.lookup` always null.
 */

import { describe, expect, it, vi } from 'vitest'
import { MAX_CATALOG_BYTES } from './pluginLocale'
import { loadPluginLang } from './pluginLangLoad'

const bytes = (text: string): ArrayBuffer => new TextEncoder().encode(text).buffer as ArrayBuffer

/** A package's files; any other path rejects, as an unreadable file does. */
function files(map: Record<string, string>) {
  return vi.fn(async (path: string): Promise<ArrayBuffer> => {
    if (!(path in map)) throw new Error(`no ${path}`)
    return bytes(map[path])
  })
}

const locales = { default: 'en', catalogs: 'locales' }
const base = { locales, override: null, hew: 'en' }

describe('loadPluginLang', () => {
  it('makes the chain Hew language by exact tag, by primary subtag, then the default', async () => {
    const readFile = files({ 'locales/de-AT.json': '{"a":"AT"}', 'locales/de.json': '{"a":"DE","b":"B"}', 'locales/en.json': '{"a":"EN","b":"EB","c":"C"}' })
    const out = await loadPluginLang({ ...base, hew: 'de-AT', readFile })
    expect(out.chain).toEqual(['de-AT', 'de', 'en'])
    expect(out.lang.chain).toEqual(['de-AT', 'de', 'en'])
    expect(out.lang.lookup('a')).toBe('AT')
    expect(out.lang.lookup('b')).toBe('B')
    expect(out.lang.lookup('c')).toBe('C')
    expect(out.lang.lookup('nope')).toBeNull()
    expect(out.messages).toEqual({ a: 'AT', b: 'B', c: 'C' })
  })

  it('puts the override first', async () => {
    const readFile = files({ 'locales/fr.json': '{"a":"FR"}', 'locales/de.json': '{"a":"DE"}', 'locales/en.json': '{"a":"EN"}' })
    const out = await loadPluginLang({ ...base, hew: 'de', override: 'fr', readFile })
    expect(out.chain).toEqual(['fr', 'de', 'en'])
    expect(out.lang.lookup('a')).toBe('FR')
  })

  it('leaves out a tag that has no catalog, without a line', async () => {
    const note = vi.fn()
    const out = await loadPluginLang({ ...base, hew: 'ja', readFile: files({ 'locales/en.json': '{"a":"EN"}' }), note })
    expect(out.chain).toEqual(['en'])
    expect(note).not.toHaveBeenCalled()
  })

  it('leaves out a malformed or over-limit catalog with one line each, and the rest still speak', async () => {
    const note = vi.fn()
    const readFile = files({
      'locales/de.json': '{"a": 5}',
      'locales/fr.json': 'not json',
      'locales/en.json': '{"a":"EN"}',
    })
    const out = await loadPluginLang({ ...base, hew: 'de', override: 'fr', readFile, note })
    expect(out.chain).toEqual(['en'])
    expect(note).toHaveBeenCalledWith('Catalog de.json ignored: a message is not text.')
    expect(note).toHaveBeenCalledWith('Catalog fr.json ignored: it is not valid JSON.')

    const big = vi.fn(async (path: string) => (path === 'locales/de.json' ? new ArrayBuffer(MAX_CATALOG_BYTES + 1) : bytes('{"a":"EN"}')))
    const note2 = vi.fn()
    const out2 = await loadPluginLang({ ...base, hew: 'de', readFile: big, note: note2 })
    expect(out2.chain).toEqual(['en'])
    expect(note2).toHaveBeenCalledWith('Catalog de.json ignored: it is larger than 2 MiB.')
  })

  it('reads a catalog folder named with a trailing slash', async () => {
    const readFile = files({ 'loc/en.json': '{"a":"EN"}' })
    const out = await loadPluginLang({ ...base, locales: { default: 'en', catalogs: 'loc/' }, readFile })
    expect(out.lang.lookup('a')).toBe('EN')
    expect(readFile).toHaveBeenCalledWith('loc/en.json')
  })

  it('never makes a malformed tag into a file name', async () => {
    const readFile = files({ 'locales/en.json': '{"a":"EN"}' })
    await loadPluginLang({ ...base, hew: '../../x', override: 'a/b', readFile })
    expect(readFile.mock.calls.map((c) => c[0])).toEqual(['locales/en.json'])
  })

  it('reads nothing and speaks nothing for a plugin with no locales', async () => {
    const readFile = files({ 'locales/en.json': '{"a":"EN"}' })
    const out = await loadPluginLang({ locales: undefined, override: 'de', hew: 'de', readFile })
    expect(readFile).not.toHaveBeenCalled()
    expect(out.chain).toEqual([])
    expect(out.lang.lookup('a')).toBeNull()
  })

  it('does not read a tag again once it is in the cache, and fills the cache', async () => {
    const readFile = files({ 'locales/de.json': '{"a":"DE"}', 'locales/en.json': '{"a":"EN"}' })
    const cache = new Map()
    await loadPluginLang({ ...base, hew: 'de', readFile, cache })
    expect(readFile).toHaveBeenCalledTimes(2)
    expect([...cache.keys()].sort()).toEqual(['de', 'en'])
    const again = await loadPluginLang({ ...base, hew: 'de', readFile, cache })
    expect(readFile).toHaveBeenCalledTimes(2)
    expect(again.lang.lookup('a')).toBe('DE')
    // A tag with no catalog is remembered as none, not read again.
    await loadPluginLang({ ...base, hew: 'ja', readFile, cache })
    await loadPluginLang({ ...base, hew: 'ja', readFile, cache })
    expect(readFile).toHaveBeenCalledTimes(3)
    expect(cache.get('ja')).toBeNull()
  })

  it('shares one read of a tag between overlapping loads on the same cache', async () => {
    let release!: () => void
    const gate = new Promise<void>((r) => (release = r))
    const map: Record<string, string> = { 'locales/de.json': '{"a":"DE"}', 'locales/en.json': '{"a":"EN"}' }
    const readFile = vi.fn(async (path: string): Promise<ArrayBuffer> => {
      await gate
      if (!(path in map)) throw new Error(`no ${path}`)
      return bytes(map[path])
    })
    const cache = new Map()
    const first = loadPluginLang({ ...base, hew: 'de', readFile, cache })
    const second = loadPluginLang({ ...base, hew: 'de', readFile, cache })
    release()
    const [a, b] = await Promise.all([first, second])
    expect(a.chain).toEqual(['de', 'en'])
    expect(b.chain).toEqual(['de', 'en'])
    expect(b.lang.lookup('a')).toBe('DE')
    expect(readFile).toHaveBeenCalledTimes(2)
  })

  it('says a catalog the store refuses as too large was ignored', async () => {
    const { PluginError } = await import('./pluginError')
    const note = vi.fn()
    const readFile = vi.fn(async (path: string): Promise<ArrayBuffer> => {
      if (path === 'locales/de.json') throw new PluginError('package_too_large', '"locales/de.json" is larger than 2097152 bytes.')
      if (path === 'locales/fr.json') throw 'package_too_large: "locales/fr.json" is too large.'
      if (path === 'locales/en.json') return bytes('{"a":"EN"}')
      throw new Error(`no ${path}`)
    })
    const out = await loadPluginLang({ ...base, hew: 'de', override: 'fr', readFile, note })
    expect(out.chain).toEqual(['en'])
    expect(note).toHaveBeenCalledWith('Catalog de.json ignored: it is larger than 2 MiB.')
    expect(note).toHaveBeenCalledWith('Catalog fr.json ignored: it is larger than 2 MiB.')
    expect(note).toHaveBeenCalledTimes(2)
  })

  it('follows Hew language when asked, not when made', async () => {
    let hew = 'de'
    const out = await loadPluginLang({ ...base, hew, readFile: files({ 'locales/en.json': '{}' }), hewLocale: () => hew })
    expect(out.lang.hew).toBe('de')
    hew = 'ja'
    expect(out.lang.hew).toBe('ja')
    const plain = await loadPluginLang({ ...base, hew: 'fr', readFile: files({}) })
    expect(plain.lang.hew).toBe('fr')
  })

  it('looks up a key named constructor or __proto__ as a key, not through the prototype', async () => {
    const out = await loadPluginLang({ ...base, readFile: files({ 'locales/en.json': '{"constructor":"C"}' }) })
    expect(out.lang.lookup('constructor')).toBe('C')
    expect(out.lang.lookup('__proto__')).toBeNull()
    expect(out.lang.lookup('toString')).toBeNull()
  })
})
