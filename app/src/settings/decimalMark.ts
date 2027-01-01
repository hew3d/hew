/**
 * The decimal mark setting: Automatic, Period or Comma, kept per machine.
 * `effectiveDecimalMark` is the one accessor every reader and readout uses.
 *
 * The setting itself is a makeSetting singleton in settings/view.ts; this
 * module adds the effective mark on top of it.
 */

import { i18n } from '@lingui/core'
import { intlLocale } from '../i18n/format'
import { formatNumberIn, type FormatNumberOptions } from '../units/numberFormat'
import {
  getDecimalMarkSetting,
  setDecimalMarkSetting,
  subscribeDecimalMarkSetting,
} from './view'

export type DecimalMarkSetting = 'auto' | 'period' | 'comma'
export type DecimalMark = '.' | ','

export { getDecimalMarkSetting, setDecimalMarkSetting, subscribeDecimalMarkSetting }

let automaticCache: { locale: string; mark: DecimalMark } | null = null

/** Automatic: the mark Intl shows for 1.5 in Hew's language. */
export function automaticMark(): DecimalMark {
  const locale = intlLocale()
  if (automaticCache?.locale === locale) return automaticCache.mark
  const mark: DecimalMark = new Intl.NumberFormat(locale).format(1.5).includes(',') ? ',' : '.'
  automaticCache = { locale, mark }
  return mark
}

export function effectiveDecimalMark(): DecimalMark {
  const setting = getDecimalMarkSetting()
  if (setting === 'period') return '.'
  if (setting === 'comma') return ','
  return automaticMark()
}

/** Fires when the effective mark changes (setting, or language under auto). */
export function subscribeEffectiveDecimalMark(cb: (m: DecimalMark) => void): () => void {
  let last = effectiveDecimalMark()
  const check = (): void => {
    const next = effectiveDecimalMark()
    if (next === last) return
    last = next
    cb(next)
  }
  const offSetting = subscribeDecimalMarkSetting(check)
  const offLanguage = i18n.on('change', check)
  return () => {
    offSetting()
    offLanguage()
  }
}

/** The locale every readout of a measurement formats with: one that yields
 *  the effective mark with Latin digits. */
export function readoutLocale(): string {
  const mark = effectiveDecimalMark()
  // The language's own tag where it agrees, so its sign and digit details
  // stay; otherwise a tag that only supplies the mark.
  if (automaticMark() === mark) return intlLocale()
  return mark === ',' ? 'de' : 'en'
}

/** A measurement as a number in `readoutLocale`, never grouped. Counts of
 *  things use `i18n/format.ts`'s `formatNumber` instead. */
export function formatReadoutNumber(value: number, opts: Omit<FormatNumberOptions, 'grouping'> = {}): string {
  return formatNumberIn(readoutLocale(), value, { ...opts, grouping: false })
}
