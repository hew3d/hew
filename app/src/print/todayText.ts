/**
 * The date printed on the page (docs/design/pdf-fonts.md decision 26): it
 * follows Hew's language, without changing the format for a user whose
 * browser prefers a regional variant of that language (en-GB, de-AT).
 */
const subtag = (tag: string): string => (tag.split(/[-_]/)[0] ?? '').toLowerCase()

/**
 * The first of `languages` whose language subtag equals `uiLocale`'s, as
 * written there; else `uiLocale` itself.
 */
export function todayLocale(uiLocale: string, languages: readonly string[]): string {
  const want = subtag(uiLocale)
  return languages.find((l) => subtag(l) === want) ?? uiLocale
}

function isoDate(now: Date): string {
  const p = (n: number, w: number): string => String(n).padStart(w, '0')
  return `${p(now.getFullYear(), 4)}-${p(now.getMonth() + 1, 2)}-${p(now.getDate(), 2)}`
}

/**
 * `now` as "Dec 7, 2026" in the locale of `todayLocale`; the ISO date when
 * the tag is unusable. A numbering system or calendar the UI locale names
 * (`intlLocale()` gives Arabic as `ar-u-nu-latn`) wins over the browser
 * entry's, so the date's digits match the rest of the app.
 */
export function todayText(now: Date, uiLocale: string, languages: readonly string[]): string {
  try {
    const ui = new Intl.Locale(uiLocale)
    // BCP 47 tags use hyphens; an underscore tag ('en_US') makes Intl throw.
    const tag = todayLocale(uiLocale, languages).replace(/_/g, '-')
    return new Intl.DateTimeFormat(tag, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
      ...(ui.numberingSystem !== undefined ? { numberingSystem: ui.numberingSystem } : {}),
      ...(ui.calendar !== undefined ? { calendar: ui.calendar } : {}),
    }).format(now)
  } catch {
    return isoDate(now)
  }
}
