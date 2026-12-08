// @vitest-environment jsdom
/**
 * Oracle for work package F4, decision 26 of docs/design/pdf-fonts.md: the
 * date on the page follows Hew's language, without changing the format for a
 * British or Austrian user.
 *
 * Contract: new module `app/src/print/todayText.ts` exporting
 *
 *   todayLocale(uiLocale: string, languages: readonly string[]): string
 *     `uiLocale` is what `intlLocale()` returns (for Arabic that is
 *     'ar-u-nu-latn'). Result: the first entry of `languages` whose language
 *     subtag (text before the first '-' or '_', compared case-insensitively)
 *     equals the language subtag of `uiLocale`, returned as written in
 *     `languages`; else `uiLocale` itself.
 *   todayText(now: Date, uiLocale: string, languages: readonly string[]): string
 *     `new Intl.DateTimeFormat(todayLocale(...), { year: 'numeric',
 *     month: 'short', day: 'numeric' }).format(now)`; if that throws, the
 *     ISO date `YYYY-MM-DD` of `now`.
 */
import { describe, expect, it } from 'vitest'
import { todayLocale, todayText } from './todayText'

const NOW = new Date(2026, 11, 7, 12, 0, 0)

describe('todayLocale (decision 26)', () => {
  it('keeps a British user on en-GB when the UI is English', () => {
    expect(todayLocale('en', ['en-GB', 'en'])).toBe('en-GB')
  })
  it('skips languages with a different subtag, taking the first that matches', () => {
    expect(todayLocale('en', ['ja-JP', 'en-US'])).toBe('en-US')
  })
  it('falls back to the UI locale when nothing in the list matches', () => {
    expect(todayLocale('en', ['ja-JP', 'fr-FR'])).toBe('en')
    expect(todayLocale('de', ['en-US'])).toBe('de')
  })
  it('keeps an Austrian user on de-AT', () => {
    expect(todayLocale('de', ['de-AT'])).toBe('de-AT')
    expect(todayLocale('de', ['en-US', 'de-AT', 'de-DE'])).toBe('de-AT')
  })
  it('uses the Arabic UI locale, with Western digits, when the browser prefers English', () => {
    expect(todayLocale('ar-u-nu-latn', ['en-US'])).toBe('ar-u-nu-latn')
  })
  it('matches an Arabic user list by language subtag', () => {
    expect(todayLocale('ar-u-nu-latn', ['en-US', 'ar-EG'])).toBe('ar-EG')
  })
  it('falls back to the UI locale for an empty list', () => {
    expect(todayLocale('en', [])).toBe('en')
    expect(todayLocale('de', [])).toBe('de')
  })
  it('compares subtags case-insensitively and accepts underscores', () => {
    expect(todayLocale('EN', ['en-gb'])).toBe('en-gb')
    expect(todayLocale('en', ['en_GB'])).toBe('en_GB')
  })
  it('does not treat a longer language code as a prefix match', () => {
    expect(todayLocale('en', ['enm-GB'])).toBe('en')
  })
})

describe('todayText', () => {
  it('formats for the chosen locale', () => {
    expect(todayText(NOW, 'en', ['en-GB', 'en'])).toBe('7 Dec 2026')
    expect(todayText(NOW, 'en', ['en-US'])).toBe('Dec 7, 2026')
    expect(todayText(NOW, 'en', ['ja-JP', 'en-US'])).toBe('Dec 7, 2026')
  })
  it('follows the UI language even when the browser prefers another', () => {
    expect(todayText(NOW, 'ar-u-nu-latn', ['en-US'])).toBe('7 ديسمبر 2026')
    expect(todayText(NOW, 'de', ['en-US'])).toBe('7. Dez. 2026')
  })
  it('falls back to the ISO date when the locale tag is unusable', () => {
    expect(todayText(NOW, 'not a locale!!', [])).toBe('2026-12-07')
  })
})
