/**
 * Number formatting for an explicit locale: the mechanics behind
 * `i18n/format.ts`'s `formatNumber`, with no dependency on the app's i18n
 * state, so the embeddable viewer can format numbers too.
 *
 * Formatters are cached per (locale, options) — `Intl.NumberFormat`
 * construction is the expensive part, and the Measurements box formats on
 * every pointer move.
 */

const cache = new Map<string, Intl.NumberFormat>()

export interface FormatNumberOptions {
  /** Exact number of fraction digits (both min and max). */
  fractionDigits?: number
  /** Maximum fraction digits; trailing zeros are dropped. Ignored when
   * `fractionDigits` is set. */
  maxFractionDigits?: number
  /** Digit grouping (thousands separators). Default on. */
  grouping?: boolean
}

/** Format `value` for the BCP 47 tag `locale`. */
export function formatNumberIn(locale: string, value: number, opts: FormatNumberOptions = {}): string {
  const key = `${locale}|${opts.fractionDigits ?? ''}|${opts.maxFractionDigits ?? ''}|${opts.grouping ?? true}`
  let nf = cache.get(key)
  if (nf === undefined) {
    const init: Intl.NumberFormatOptions = { useGrouping: opts.grouping ?? true }
    if (opts.fractionDigits !== undefined) {
      init.minimumFractionDigits = opts.fractionDigits
      init.maximumFractionDigits = opts.fractionDigits
    } else if (opts.maxFractionDigits !== undefined) {
      init.maximumFractionDigits = opts.maxFractionDigits
    }
    nf = new Intl.NumberFormat(locale, init)
    cache.set(key, nf)
  }
  return nf.format(value)
}
