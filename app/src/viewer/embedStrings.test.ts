/**
 * The embed's string table (docs/design/model-viewer.md D29): every shipped
 * locale carries every key, and the language rule picks among them.
 */
import { describe, expect, it } from 'vitest'
import { SHIPPED_LOCALES } from '../i18n/locales'
import { EMBED_STRINGS, missingStrings, resolveEmbedLanguage, viewerStringsFrom, type EmbedStrings } from './embedStrings'

describe('embed strings', () => {
  it('SPEC(D29): every shipped locale has every key', () => {
    expect(missingStrings(EMBED_STRINGS)).toEqual([])
    // An empty English entry would make the check above vacuous.
    expect(Object.keys(EMBED_STRINGS.en)).toContain('view3d')
  })

  it('SPEC(D29): the check reports a shipped locale that lacks a key, has a blank one, or is absent', () => {
    expect(SHIPPED_LOCALES).toContain('de')
    const lacking: Partial<EmbedStrings> = { ...EMBED_STRINGS.de, back: '  ', numberedGroup: 'Gruppe' }
    delete lacking.fit
    const found = missingStrings({ ...EMBED_STRINGS, de: lacking })
    expect(found).toHaveLength(3)
    expect(found).toEqual(expect.arrayContaining(['de.fit', 'de.back', 'de.numberedGroup']))
    expect(missingStrings({ en: EMBED_STRINGS.en })).toContain('de')
  })

  it('numbers unnamed parts from 1, and leaves an unplaced one unnumbered', () => {
    const { unnamed } = viewerStringsFrom(EMBED_STRINGS.en)
    expect(unnamed('object', 2)).toBe('Object 3')
    expect(unnamed('instance', 0)).toBe('Component 1')
    expect(unnamed('object', null)).toBe('Object')
  })
})

describe('embed language', () => {
  it("takes the element's lang, then the page's, by primary subtag, then English", () => {
    expect(resolveEmbedLanguage('de', 'en')).toEqual({ locale: 'de', tag: 'de' })
    expect(resolveEmbedLanguage('de-AT', null)).toEqual({ locale: 'de', tag: 'de-AT' })
    expect(resolveEmbedLanguage(null, 'de-CH')).toEqual({ locale: 'de', tag: 'de-CH' })
    // An element language that is not shipped falls through to the page's.
    expect(resolveEmbedLanguage('fr', 'de')).toEqual({ locale: 'de', tag: 'de' })
    expect(resolveEmbedLanguage('en-GB', 'de')).toEqual({ locale: 'en', tag: 'en-GB' })
    expect(resolveEmbedLanguage('fr', 'it')).toEqual({ locale: 'en', tag: 'en' })
    expect(resolveEmbedLanguage(null, '')).toEqual({ locale: 'en', tag: 'en' })
  })

  it('skips a tag that is not one, so numbers never format with it', () => {
    expect(resolveEmbedLanguage('de_AT', 'de')).toEqual({ locale: 'de', tag: 'de' })
    expect(resolveEmbedLanguage('!!', null)).toEqual({ locale: 'en', tag: 'en' })
  })
})
