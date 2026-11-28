/**
 * The numeric core of length display: the formats, their default precisions,
 * and the meters-to-text conversion. Pure — no saved setting, no i18n state:
 * the caller passes the format, the precision and the locale. The app's
 * setting (`settings/units.ts`) and the embeddable viewer both format
 * through here.
 */

import { formatNumberIn } from './numberFormat'

/** The unit/format a length is displayed and parsed in. */
export type LengthFormat = 'm' | 'cm' | 'mm' | 'arch' | 'frac_in' | 'dec_in'

/** The two unit systems; each format belongs to exactly one. */
export type LengthSystem = 'metric' | 'imperial'

/** Which system each format belongs to. The single source of truth for the
 * system × format grouping used by the Settings UI. */
export const LENGTH_SYSTEM_OF: Record<LengthFormat, LengthSystem> = {
  m: 'metric',
  cm: 'metric',
  mm: 'metric',
  arch: 'imperial',
  frac_in: 'imperial',
  dec_in: 'imperial',
}

/** Meters-per-unit conversion factors (metric formats; imperial formats use
 * the feet-inch-fraction grammar in `parseLengthToMeters` instead). */
export const METERS_PER_UNIT: Record<'m' | 'cm' | 'mm', number> = {
  m: 1,
  cm: 0.01,
  mm: 0.001,
}

/** Exact meters-per-inch / meters-per-foot — never approximate these. */
export const METERS_PER_INCH = 0.0254
export const METERS_PER_FOOT = 0.3048
export const INCHES_PER_FOOT = 12

export const UNIT_SUFFIX: Record<LengthFormat, string> = {
  m: 'm',
  cm: 'cm',
  mm: 'mm',
  arch: '', // composite (feet + inches) — no single suffix
  frac_in: '"',
  dec_in: '"',
}

/** What a readout rounds to.
 *   - `'exact'`: the digits the value needs (with a ceiling), never rounded.
 *   - `'foot'`: the nearest 12" (`frac_in` / `arch` only).
 *   - a number, by format: decimals of the display unit for `m`, `cm`, `mm`
 *     and `dec_in` (0 to 6); the fraction denominator for `frac_in` and
 *     `arch` (1 = whole inches, 2 = halves, ... 64). */
export type Precision = 'exact' | 'foot' | number

export const DECIMAL_PRECISIONS: Precision[] = ['exact', 0, 1, 2, 3, 4, 5, 6]
export const FRACTION_PRECISIONS: Precision[] = ['exact', 'foot', 1, 2, 4, 8, 16, 32, 64]

/** Precision choices per format, in display order; the first is Exact. */
export const PRECISION_OPTIONS: Record<LengthFormat, Precision[]> = {
  m: DECIMAL_PRECISIONS,
  cm: DECIMAL_PRECISIONS,
  mm: DECIMAL_PRECISIONS,
  dec_in: DECIMAL_PRECISIONS,
  frac_in: FRACTION_PRECISIONS,
  arch: FRACTION_PRECISIONS,
}

/** The rounding each format always had before Precision existed. */
export const DEFAULT_PRECISION: Record<LengthFormat, Precision> = {
  m: 3,
  cm: 2,
  mm: 1,
  dec_in: 3,
  frac_in: 16,
  arch: 16,
}

/** Micrometer: the tolerance for "the value is unchanged" in both Exact
 * round-tripping and the `~` decision. */
const ROUND_TRIP_METERS = 1e-6
/** Exact ceilings: decimals of the display unit (metric) and decimal inches
 * for the imperial fallback. */
const EXACT_METRIC_MAX_DECIMALS = 6
const EXACT_INCH_MAX_DECIMALS = 5
/** Finest fraction Exact will use for imperial. */
const EXACT_MAX_DENOMINATOR = 64
const EXACT_FRACTION_TOLERANCE_IN = 1e-6

/** True when `v` is a precision offered for `format`. */
export function isValidPrecision(format: LengthFormat, v: unknown): v is Precision {
  return (PRECISION_OPTIONS[format] as unknown[]).includes(v)
}

// ---------------------------------------------------------------------------
// Fraction helpers (imperial display)
// ---------------------------------------------------------------------------

function gcd(a: number, b: number): number {
  let x = Math.abs(a)
  let y = Math.abs(b)
  while (y !== 0) {
    ;[x, y] = [y, x % y]
  }
  return x === 0 ? 1 : x
}

// ---------------------------------------------------------------------------
// Display
// ---------------------------------------------------------------------------

/** Shortest count of decimals (0..maxDecimals) at which `value` (in display
 * units, `metersPerUnit` meters each) is within a micrometer of itself. */
export function shortestDecimals(value: number, metersPerUnit: number, maxDecimals: number): number {
  for (let d = 0; d < maxDecimals; d++) {
    const r = Math.round(value * 10 ** d) / 10 ** d
    if (Math.abs(r - value) * metersPerUnit <= ROUND_TRIP_METERS) return d
  }
  return maxDecimals
}

/** `ticks / 10^decimals` as trimmed decimal text, sign-free (ticks >= 0). */
function ticksToDecimalText(ticks: number, decimals: number, locale: string): string {
  // Grouping off: a length reads "1234.5 m", never "1,234.5 m".
  return formatNumberIn(locale, ticks / 10 ** decimals, { maxFractionDigits: decimals, grouping: false })
}

/** The inch grid a value is rounded to: `perInch` ticks per inch, and
 * `decimals` when the ticks are shown as a decimal (null = as a fraction). */
interface InchGrid {
  perInch: number
  decimals: number | null
}

/** Smallest power-of-two denominator up to 1/64 that holds `inches` exactly
 * (within 1e-6 in), or null. */
function exactDenominator(inches: number): number | null {
  for (let den = 1; den <= EXACT_MAX_DENOMINATOR; den *= 2) {
    if (Math.abs(inches * den - Math.round(inches * den)) / den <= EXACT_FRACTION_TOLERANCE_IN) return den
  }
  return null
}

/**
 * Pure formatting helper — convert meters to `format` and render as text.
 *
 * A `precision` that is absent, or not offered for `format`, means the
 * format's default. `locale` is a BCP 47 tag and decides only the decimal
 * separator. Exact
 * shows the digits the value needs (metric: shortest decimal within 1 µm,
 * at most 6 decimals; imperial: the smallest power-of-two fraction up to
 * 1/64 that is exact, else decimal inches, at most 5 decimals) and never
 * carries `~`. A coarser precision rounds to its grid and prefixes `~` when
 * the rounding moved the value by more than 1 µm. The prefix leads the whole
 * text, ahead of any minus sign.
 */
export function formatLengthWith(
  meters: number,
  format: LengthFormat,
  precision: Precision | undefined,
  locale: string,
): string {
  const system = LENGTH_SYSTEM_OF[format]
  const p = precision !== undefined && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format]

  if (system === 'metric') {
    const unit = METERS_PER_UNIT[format as 'm' | 'cm' | 'mm']
    const converted = meters / unit
    const decimals = p === 'exact' ? shortestDecimals(converted, unit, EXACT_METRIC_MAX_DECIMALS) : (p as number)
    const ticks = Math.round(Math.abs(converted) * 10 ** decimals)
    const rounded = ticks / 10 ** decimals
    const changed = p !== 'exact' && Math.abs(rounded * unit - Math.abs(meters)) > ROUND_TRIP_METERS
    const sign = meters < 0 && ticks !== 0 ? '-' : ''
    return `${changed ? '~' : ''}${sign}${ticksToDecimalText(ticks, decimals, locale)} ${UNIT_SUFFIX[format]}`
  }

  const absInches = Math.abs(meters) / METERS_PER_INCH
  let grid: InchGrid
  if (p === 'exact') {
    const den = format === 'dec_in' ? null : exactDenominator(absInches)
    if (den !== null) {
      grid = { perInch: EXACT_MAX_DENOMINATOR, decimals: null }
    } else {
      const decimals = shortestDecimals(absInches, METERS_PER_INCH, EXACT_INCH_MAX_DECIMALS)
      grid = { perInch: 10 ** decimals, decimals }
    }
  } else {
    // dec_in counts decimals; the fractional formats pick a denominator
    // (1 = whole inches, 'foot' = whole inches in steps of 12).
    grid =
      format === 'dec_in'
        ? { perInch: 10 ** (p as number), decimals: p as number }
        : { perInch: p === 'foot' ? 1 : (p as number), decimals: null }
  }

  // Round to the grid ONCE; every digit (including the foot/inch carry) is
  // derived from the same integer tick count.
  const { perInch } = grid
  const ticks = p === 'foot' ? Math.round(absInches / INCHES_PER_FOOT) * INCHES_PER_FOOT : Math.round(absInches * perInch)
  const changed = p !== 'exact' && Math.abs(ticks / perInch - absInches) * METERS_PER_INCH > ROUND_TRIP_METERS
  const sign = meters < 0 && ticks !== 0 ? '-' : ''
  const tilde = changed ? '~' : ''

  const wholeInches = Math.floor(ticks / perInch)
  const rem = ticks - wholeInches * perInch // ticks past the whole inch

  // Part after the whole inch, '' when zero: reduced fraction or decimal digits.
  const isDec = grid.decimals !== null
  let fracText = ''
  if (rem !== 0) {
    if (grid.decimals === null) {
      const g = gcd(rem, perInch)
      fracText = `${rem / g}/${perInch / g}`
    } else {
      const digits = Math.round((rem * 10 ** grid.decimals) / perInch)
      fracText = String(digits).padStart(grid.decimals, '0').replace(/0+$/, '')
    }
  }

  if (format === 'dec_in' || format === 'frac_in') {
    let body: string
    if (isDec) body = formatNumberIn(locale, ticks / perInch, { maxFractionDigits: grid.decimals as number, grouping: false })
    else if (fracText === '') body = `${wholeInches}`
    else body = wholeInches === 0 ? fracText : `${wholeInches}-${fracText}`
    return `${tilde}${sign}${body}"`
  }

  // arch: feet + inches (+ fraction). Feet and inches come from the rounded
  // tick count, so 11.97" carries to 1' rather than rounding twice.
  const feet = Math.floor(wholeInches / INCHES_PER_FOOT)
  const inches = wholeInches - feet * INCHES_PER_FOOT
  const feetPart = feet > 0 ? `${feet}'` : ''
  if (feet > 0 && inches === 0 && rem === 0) return `${tilde}${sign}${feetPart}`
  let inchesPart: string
  if (isDec) {
    inchesPart = `${formatNumberIn(locale, inches + rem / perInch, { maxFractionDigits: grid.decimals as number, grouping: false })}"`
  } else if (rem === 0) {
    inchesPart = `${inches}"`
  } else if (feet === 0 && inches === 0) {
    // Standalone sub-inch value reads `3/4"`, not `0-3/4"`. Inside a
    // composite (`1' 0-3/4"`) the zero is the whole-inch count and stays.
    inchesPart = `${fracText}"`
  } else {
    inchesPart = `${inches}-${fracText}"`
  }
  return feet === 0 ? `${tilde}${sign}${inchesPart}` : `${tilde}${sign}${feetPart} ${inchesPart}`
}
