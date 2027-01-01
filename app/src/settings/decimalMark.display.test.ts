// @vitest-environment jsdom
/**
 * Readouts carry the effective mark, are never grouped, and read back: the
 * number shown, typed as shown, gives the value shown.
 */
import { afterEach, describe, expect, it } from 'vitest'
import { i18n } from '@lingui/core'
import { formatNumber } from '../i18n/format'
import { fieldText } from '../units/decimalText'
import { formatNumberIn } from '../units/numberFormat'
import { translateTypedKey } from '../viewport/shiftEntryKey'
import { formatReadoutNumber, readoutLocale, setDecimalMarkSetting, type DecimalMark } from './decimalMark'
import { formatAreaIn, formatLengthIn, formatVolumeIn, parseLengthToMeters, type LengthFormat } from './units'

const language = (locale: string) => {
  if (locale !== 'en') i18n.load(locale, {})
  i18n.activate(locale)
}

const use = (mark: DecimalMark) => setDecimalMarkSetting(mark === ',' ? 'comma' : 'period')

afterEach(() => {
  try {
    setDecimalMarkSetting('auto')
  } finally {
    language('en')
  }
})

/** `text` as the key path would leave it in a buffer. */
const typed = (text: string, mark: DecimalMark) =>
  [...text]
    .map((key) => translateTypedKey({ key, code: '', shiftKey: false, ctrlKey: false, metaKey: false, altKey: false }, mark))
    .join('')

const MARKS: DecimalMark[] = ['.', ',']
const VALUES = [0.5, 1000, 1234.5, 0.001]

/** The expected text with a period, per value. */
const LENGTH: Record<'m' | 'mm', string[]> = {
  m: ['0.5 m', '1000 m', '1234.5 m', '0.001 m'],
  mm: ['500 mm', '1000000 mm', '1234500 mm', '1 mm'],
}
const AREA = ['5000 cm²', '1000 m²', '1234.5 m²', '10 cm²']
const VOLUME = ['500000 cm³', '1000 m³', '1234.5 m³', '1000 cm³']

// A language whose own mark agrees with the setting, and one that does not.
describe.each(['en', 'de', 'ar'])('under %s', (locale) => {
  describe.each(MARKS)('with the mark "%s"', (mark) => {
    const marked = (s: string) => s.replace('.', mark)

    it.each(VALUES.map((v, i) => [v, i] as const))('length %s', (v, i) => {
      language(locale)
      use(mark)
      for (const format of ['m', 'mm'] as LengthFormat[]) {
        const shown = formatLengthIn(v, format)
        expect(shown).toBe(marked(LENGTH[format as 'm' | 'mm'][i]))
        const number = shown.split(' ')[0]
        for (const text of [typed(number, mark), fieldText(number, mark)!]) {
          const meters = parseLengthToMeters(text, format)!
          expect(meters).toBeCloseTo(v, 9)
          expect(formatLengthIn(meters, format)).toBe(shown)
        }
      }
    })

    it.each(VALUES.map((v, i) => [v, i] as const))('area, volume and number %s', (v, i) => {
      language(locale)
      use(mark)
      expect(formatAreaIn(v, 'm')).toBe(marked(AREA[i]))
      expect(formatVolumeIn(v, 'm')).toBe(marked(VOLUME[i]))
      const number = formatReadoutNumber(v, { maxFractionDigits: 3 })
      expect(number).toBe(marked(String(v)))
      expect(Number(fieldText(number, mark))).toBe(v)
      expect(formatNumberIn(readoutLocale(), v, { maxFractionDigits: 3, grouping: false })).toBe(number)
    })
  })
})

describe('counts', () => {
  it('keep the language\'s format whatever the mark', () => {
    language('en')
    use(',')
    expect(formatNumber(1234)).toBe('1,234')
  })
})
