/**
 * What `hew.units` rests on: the area, volume and parse code of the Units
 * setting, moved under `units/` with the format, precision and locale passed
 * in, and the `format` and `parse` a plugin gets from them.
 *
 *  - `lengthParse.ts`: `parseLengthWith(text, format, locale)` and
 *    `parseBareNumberWith(text, locale)`.
 *  - `measureFormat.ts`: `formatAreaWith` and `formatVolumeWith`
 *    `(value, format, precision, locale)`.
 *  - `unitsApi.ts`: `formatUnits(value, state, opts?)` and
 *    `parseUnits(text, state)`, with `state` the `units` message's fields.
 *
 * The oracle for "as the app did it" is `test/unitsAsBefore.ts`, a frozen
 * copy of the code as it stood in `settings/units.ts`. The app's own
 * functions are held to the same copy here.
 */

import { readFileSync, readdirSync, existsSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { i18n } from '@lingui/core'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { SHIPPED_LOCALES } from '../i18n/locales'
import { intlLocale } from '../i18n/format'
import {
  DEFAULT_PRECISION,
  formatAreaIn,
  formatLengthIn,
  formatVolumeIn,
  parseDimensionsToMeters,
  parseLengthToMeters,
  setPrecision,
  typedReadout,
} from '../settings/units'
import { formatAreaBefore, formatVolumeBefore, parseLengthBefore } from '../test/unitsAsBefore'
import { formatLengthWith, PRECISION_OPTIONS, type LengthFormat, type Precision } from './lengthFormat'
import { parseBareNumberWith, parseLengthWith } from './lengthParse'
import { formatAreaWith, formatVolumeWith } from './measureFormat'
import { formatUnits, parseUnits, type UnitsState } from './unitsApi'

const FORMATS: LengthFormat[] = ['m', 'cm', 'mm', 'arch', 'frac_in', 'dec_in']

/** The tags `intlLocale()` gives for the shipped languages. */
const LOCALES = SHIPPED_LOCALES.map((l) => (l === 'ar' ? 'ar-u-nu-latn' : l))

const SEED = 0x48657755

/** mulberry32: the same sequence on every run. */
function rng(seed: number): () => number {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}

const INCH = 0.0254

/** Lengths in meters: fixed edges (carries into the next foot or meter, a
 *  sub-inch value, thousands) and seeded ones over many sizes, on grids a
 *  readout holds exactly and off them, of both signs. */
function lengths(seed: number, count: number): number[] {
  const next = rng(seed)
  const out = [0, 1, -1, 0.5, 1234.5, -12345.678, 0.9999999, 11.97 * INCH, 12 * INCH, 11.999999 * INCH, 0.75 * INCH, -0.5 * INCH, 12.75 * INCH, 63.015625 * INCH, 0.000001, 1.0000014, -0.00000001]
  for (let i = 0; i < count; i++) {
    const sign = next() < 0.25 ? -1 : 1
    const size = 10 ** (Math.floor(next() * 7) - 3)
    const raw = next() * size * 10
    const kind = i % 4
    const v = kind === 0 ? raw : kind === 1 ? Math.round(raw * 1000) / 1000 : kind === 2 ? (Math.round((raw / INCH) * 64) / 64) * INCH : (Math.round((raw / INCH) * 1000) / 1000) * INCH
    out.push(sign * v)
  }
  return out
}

/** How far a readout at `precision` may be from the length it shows. */
function tolerance(format: LengthFormat, precision: Precision): number {
  const slack = 1e-9
  if (precision === 'exact') return 1e-6 + slack
  if (precision === 'foot') return 6 * INCH + slack
  if (format === 'm' || format === 'cm' || format === 'mm') {
    const unit = format === 'm' ? 1 : format === 'cm' ? 0.01 : 0.001
    return unit / 10 ** precision / 2 + slack
  }
  if (format === 'dec_in') return INCH / 10 ** precision / 2 + slack
  return INCH / precision / 2 + slack
}

const unmarked = (text: string): string => text.replace(/^~/, '')

const state = (format: LengthFormat, precision: Precision, locale: string): UnitsState => ({ format, precision, locale })

// The comparisons with the old code are synchronous CPU over thousands of
// values: about 1.5 s each on an idle machine, and past the 5 s default when
// the machine gives the run a fifth of a core.
vi.setConfig({ testTimeout: 30_000 })

describe('parseUnits(formatUnits(x)) over every format, precision and shipped locale', () => {
  it('covers German, whose decimal separator is a comma', () => {
    expect(LOCALES).toContain('de')
    expect(formatUnits(1.5, state('m', 3, 'de'))).toBe('1,5 m')
  })

  for (const locale of LOCALES) {
    for (const format of FORMATS) {
      it(`reads back what it writes: ${format}, ${locale}`, () => {
        const failures: string[] = []
        for (const precision of PRECISION_OPTIONS[format]) {
          const s = state(format, precision, locale)
          for (const x of lengths(SEED + FORMATS.indexOf(format), 250)) {
            const text = formatUnits(x, s)
            const back = parseUnits(text, s)
            const where = `precision ${precision}: ${x} -> ${JSON.stringify(text)} -> ${back}`
            if (back === null || !(Math.abs(back - x) <= tolerance(format, precision))) failures.push(where)
            // A rounded value is on the grid: it reads the same, unmarked.
            // (Exact may shorten once more, within its micrometer.)
            else if (precision !== 'exact' && formatUnits(back, s) !== unmarked(text)) failures.push(`${where} -> ${formatUnits(back, s)}`)
          }
        }
        expect(failures.slice(0, 10), `seed ${SEED}`).toEqual([])
      })
    }
  }
})

describe('formatUnits', () => {
  it('writes a length as the app writes it, in the state it is given', () => {
    for (const locale of LOCALES) {
      for (const format of FORMATS) {
        for (const precision of PRECISION_OPTIONS[format]) {
          for (const x of lengths(SEED, 40)) {
            const want = formatLengthWith(x, format, precision, locale)
            expect(formatUnits(x, state(format, precision, locale))).toBe(want)
            expect(formatUnits(x, state(format, precision, locale), { kind: 'length' })).toBe(want)
          }
        }
      }
    }
  })

  it("takes a call's precision over the state's, and keeps the state's when the call's is not offered for the format", () => {
    const s = state('m', 1, 'en')
    expect(formatUnits(1.23456, s)).toBe('~1.2 m')
    expect(formatUnits(1.23456, s, { precision: 4 })).toBe('~1.2346 m')
    expect(formatUnits(1.23456, s, { precision: 'foot' })).toBe('~1.2 m')
    expect(formatUnits(1.23456, s, { precision: 99 })).toBe('~1.2 m')
    expect(formatUnits(1.23456, s, { kind: 'area', precision: 3 })).toBe(formatAreaBefore(1.23456, 'm', 3, 'en'))
    expect(formatUnits(1.23456, s, { kind: 'volume' })).toBe(formatVolumeBefore(1.23456, 'm', 1, 'en'))
  })

  it('writes areas and volumes as the app did', () => {
    for (const locale of LOCALES) {
      for (const format of FORMATS) {
        for (const precision of PRECISION_OPTIONS[format]) {
          for (const x of lengths(SEED, 40)) {
            const s = state(format, precision, locale)
            expect(formatUnits(x, s, { kind: 'area' })).toBe(formatAreaBefore(x, format, precision, locale))
            expect(formatUnits(x, s, { kind: 'volume' })).toBe(formatVolumeBefore(x, format, precision, locale))
          }
        }
      }
    }
  })
})

describe('formatUnits with plain: true, for exports', () => {
  it('uses a neutral locale and no ~', () => {
    const de = state('m', 2, 'de')
    expect(formatUnits(1234.5678, de)).toBe('~1234,57 m')
    expect(formatUnits(1234.5678, de, { plain: true })).toBe('1234.57 m')
    expect(formatUnits(-1.23456, de, { plain: true })).toBe('-1.23 m')
    expect(formatUnits(1.23456, de, { kind: 'area', plain: true })).toBe('1.23 m²')
    expect(formatUnits(1.23456, de, { kind: 'volume', plain: true })).toBe('1.23 m³')
    expect(formatUnits(60.06 * INCH, state('arch', 16, 'de'), { plain: true })).toBe('5\' 0-1/16"')
    expect(formatUnits(1.23456, de, { plain: true, precision: 4 })).toBe('1.2346 m')
    expect(formatUnits(1.5, de, { plain: false })).toBe('1,5 m')
  })

  it('is the unmarked English text for every locale, format, precision and kind, and still reads back', () => {
    for (const locale of LOCALES) {
      for (const format of FORMATS) {
        for (const precision of PRECISION_OPTIONS[format]) {
          const s = state(format, precision, locale)
          for (const x of lengths(SEED + 1, 30)) {
            const length = formatUnits(x, s, { plain: true })
            expect(length).toBe(unmarked(formatLengthWith(x, format, precision, 'en')))
            expect(Math.abs((parseUnits(length, s) as number) - x), length).toBeLessThanOrEqual(tolerance(format, precision))
            expect(formatUnits(x, s, { kind: 'area', plain: true })).toBe(unmarked(formatAreaBefore(x, format, precision, 'en')))
            expect(formatUnits(x, s, { kind: 'volume', plain: true })).toBe(unmarked(formatVolumeBefore(x, format, precision, 'en')))
          }
        }
      }
    }
  })
})

describe('parseUnits', () => {
  it('takes a bare number in the display format', () => {
    const want: Record<LengthFormat, number> = { m: 12, cm: 0.12, mm: 0.012, arch: 12 * INCH, frac_in: 12 * INCH, dec_in: 12 * INCH }
    for (const format of FORMATS) {
      for (const locale of LOCALES) {
        const s = state(format, DEFAULT_PRECISION[format], locale)
        expect(parseUnits('12', s), `${format} ${locale}`).toBeCloseTo(want[format], 12)
        expect(parseUnits('-12', s)).toBeCloseTo(-want[format], 12)
        expect(parseUnits('3 1/2', s)).toBeCloseTo((want[format] / 12) * 3.5, 12)
      }
    }
  })

  it('takes an explicit unit over the display format', () => {
    for (const format of FORMATS) {
      const s = state(format, DEFAULT_PRECISION[format], 'de')
      expect(parseUnits('25 mm', s)).toBeCloseTo(0.025, 12)
      expect(parseUnits('2,5 cm', s)).toBeCloseTo(0.025, 12)
      expect(parseUnits('2.5cm', s)).toBeCloseTo(0.025, 12)
      expect(parseUnits('2"', s)).toBeCloseTo(2 * INCH, 12)
    }
  })

  it("accepts the locale's decimal separator and '.', and only the one separator", () => {
    const de = state('m', 3, 'de')
    expect(parseUnits('1,5', de)).toBe(1.5)
    expect(parseUnits('1.5', de)).toBe(1.5)
    expect(parseUnits('~-1,5 m', de)).toBe(-1.5)
    expect(parseUnits(',5', de)).toBe(0.5)
    expect(parseUnits('5\' 3,5"', de)).toBeCloseTo(63.5 * INCH, 12)
    expect(parseUnits('2,25"', de)).toBeCloseTo(2.25 * INCH, 12)
    for (const bad of ['1.000,5', '1,000.5', '1,2,3', '1,,5', ',', '1, 5', '']) expect(parseUnits(bad, de), bad).toBeNull()
    for (const locale of ['en', 'ar-u-nu-latn']) {
      expect(parseUnits('1,5', state('m', 3, locale)), locale).toBe(1.5)
      expect(parseUnits('1,5 cm', state('mm', 1, locale)), locale).toBeCloseTo(0.015, 12)
    }
  })

  it('answers null for text that is not a length', () => {
    for (const text of ['', ' ', '~', 'abc', '24-', '3 1/', '1/0', '1 m 2', '5\'-6"', 'Infinity', 'NaN']) {
      for (const format of FORMATS) expect(parseUnits(text, state(format, DEFAULT_PRECISION[format], 'de')), text).toBeNull()
    }
  })
})

/** Seeded strings from the characters a length is typed with. */
function typed(seed: number, count: number): string[] {
  const next = rng(seed)
  const parts = ['0', '1', '2', '5', '12', '64', '3', '.', ',', ' ', '-', '/', "'", '"', '~', 'm', 'cm', 'mm', 'km', 'ft', 'in', 'x']
  return Array.from({ length: count }, () => Array.from({ length: 1 + Math.floor(next() * 7) }, () => parts[Math.floor(next() * parts.length)]).join(''))
}

describe('the moved functions', () => {
  it("parseLengthWith in English reads exactly what the app's parser read", () => {
    const corpus = [...typed(SEED, 20_000), ...lengths(SEED, 200).flatMap((x) => FORMATS.map((f) => formatLengthWith(x, f, DEFAULT_PRECISION[f], 'en')))]
    let read = 0
    for (const text of corpus) {
      for (const format of FORMATS) {
        const want = parseLengthBefore(text.replaceAll(',', '.'), format)
        if (want !== null) read++
        expect(parseLengthWith(text, format, 'en'), `${JSON.stringify(text)} ${format}`).toBe(want)
      }
    }
    // The corpus is not all refusals.
    expect(read).toBeGreaterThan(5_000)
  })

  it('parseLengthWith in German reads a comma as English reads a point, and a point as before', () => {
    for (const text of typed(SEED + 2, 20_000)) {
      if (text.includes(',')) continue
      for (const format of FORMATS) {
        const want = parseLengthBefore(text, format)
        expect(parseLengthWith(text, format, 'de'), text).toBe(want)
        expect(parseLengthWith(text.replaceAll('.', ','), format, 'de'), text.replaceAll('.', ',')).toBe(want)
      }
    }
  })

  it('parseBareNumberWith gives the number in display units, not meters', () => {
    expect(parseBareNumberWith('60.5', 'en')).toBe(60.5)
    expect(parseBareNumberWith('-6-3/4', 'en')).toBe(-6.75)
    expect(parseBareNumberWith('60,5', 'de')).toBe(60.5)
    expect(parseBareNumberWith('60,5', 'en')).toBe(60.5)
    expect(parseBareNumberWith('60 cm', 'en')).toBeNull()
  })

  it('formatAreaWith and formatVolumeWith write what the app wrote, a missing or foreign precision meaning the default', () => {
    // Collected, then asserted once: an expect() per value is most of the
    // time this test takes, and it is over the time limit on a loaded machine.
    const wrong: string[] = []
    const values = [...lengths(SEED + 3, 400), 0.0999999999, 999.999e-4, 144 * INCH * INCH, 1728 * INCH ** 3, NaN, Infinity, -Infinity]
    const check = (what: string, got: string, was: string, args: unknown[]) => {
      if (got !== was) wrong.push(`${what}(${args.join(', ')}): ${got}, was ${was}`)
    }
    for (const locale of LOCALES) {
      for (const format of FORMATS) {
        for (const precision of [...PRECISION_OPTIONS[format], undefined, 99 as Precision]) {
          const effective = precision !== undefined && PRECISION_OPTIONS[format].includes(precision) ? precision : DEFAULT_PRECISION[format]
          for (const x of values) {
            check('formatAreaWith', formatAreaWith(x, format, precision, locale), formatAreaBefore(x, format, effective, locale), [x, format, precision, locale])
            check('formatVolumeWith', formatVolumeWith(x, format, precision, locale), formatVolumeBefore(x, format, effective, locale), [x, format, precision, locale])
          }
        }
      }
    }
    expect(wrong).toEqual([])
  })
})

describe("the app's own functions, in the app's language", () => {
  afterEach(() => {
    i18n.activate('en')
    for (const f of FORMATS) setPrecision(DEFAULT_PRECISION[f], f)
  })

  for (const language of ['en', 'de']) {
    it(`format and parse as before in ${language}`, () => {
      // The numbers follow the language; its catalog is not needed here.
      if (language !== 'en') i18n.load(language, {})
      i18n.activate(language)
      expect(intlLocale()).toBe(language)
      for (const format of FORMATS) {
        for (const saved of PRECISION_OPTIONS[format]) {
          setPrecision(saved, format)
          for (const x of lengths(SEED + 4, 25)) {
            expect(formatLengthIn(x, format)).toBe(formatLengthWith(x, format, saved, language))
            expect(formatAreaIn(x, format)).toBe(formatAreaBefore(x, format, saved, language))
            expect(formatVolumeIn(x, format, 99)).toBe(formatVolumeBefore(x, format, saved, language))
          }
        }
        for (const text of typed(SEED + 5, 1_000)) expect(parseLengthToMeters(text, format), text).toBe(parseLengthBefore(text.replaceAll(',', '.'), format))
      }
      // A comma separates a typed pair, and is a decimal mark in one value.
      expect(parseLengthToMeters('1,5', 'm')).toBe(1.5)
      expect(parseDimensionsToMeters('1,5', 'm')).toEqual([1, 5])
      expect(typedReadout('1,5', 'm')).toBe('1,5 m')
      expect(typedReadout('1.5', 'm')).toBe('1.5 m')
    })
  }
})

describe('the modules a plugin realm imports', () => {
  const UNITS = dirname(fileURLToPath(import.meta.url))
  const SRC = resolve(UNITS, '..')

  /** Every module `entry` imports or re-exports from, itself included,
   *  following relative paths. */
  function reach(entry: string): { files: string[]; packages: string[] } {
    const files = new Set<string>()
    const packages = new Set<string>()
    const visit = (file: string): void => {
      if (files.has(file)) return
      files.add(file)
      const source = readFileSync(file, 'utf8')
      const specifiers = [...source.matchAll(/(?:\bfrom\s*|\bimport\s*\(\s*|^\s*import\s+)['"]([^'"]+)['"]/gm)].map((m) => m[1])
      for (const spec of specifiers) {
        if (!spec.startsWith('.')) {
          packages.add(spec)
          continue
        }
        const base = resolve(dirname(file), spec)
        const found = [base, `${base}.ts`, `${base}.tsx`, join(base, 'index.ts')].find((p) => /\.tsx?$/.test(p) && existsSync(p))
        if (found === undefined) throw new Error(`${file}: cannot follow ${spec}`)
        visit(found)
      }
    }
    visit(entry)
    return { files: [...files].map((f) => relative(SRC, f).replaceAll('\\', '/')), packages: [...packages] }
  }

  const own = [...new Set(['lengthParse.ts', 'measureFormat.ts', 'unitsApi.ts', ...readdirSync(UNITS).filter((f) => f.endsWith('.ts') && !f.endsWith('.test.ts'))])]

  for (const name of own) {
    it(`units/${name} reaches neither settings/ nor i18n/`, () => {
      const { files, packages } = reach(join(UNITS, name))
      expect(files.filter((f) => /(^|\/)(settings|i18n)\//.test(f))).toEqual([])
      expect(packages.filter((p) => p.startsWith('@lingui/'))).toEqual([])
    })
  }
})
