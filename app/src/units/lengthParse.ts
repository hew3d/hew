/**
 * Reading typed length text, the counterpart of `lengthFormat.ts`. Pure — no
 * saved setting, no i18n state: the caller passes the display format and the
 * locale. The app's setting (`settings/units.ts`) and `hew.units.parse` in a
 * plugin both read through here.
 */

import {
  INCHES_PER_FOOT,
  METERS_PER_FOOT,
  METERS_PER_INCH,
  METERS_PER_UNIT,
  type LengthFormat,
} from './lengthFormat'
import { formatNumberIn } from './numberFormat'

// A plain decimal number, matching what the numeric VCB buffers can produce
// (leading '-', trailing '.', leading '.').
const BARE_NUMBER_RE = /^-?(?:\d+\.?\d*|\.\d+)$/

// A bare fraction with an optional whole part — "1/2", "3 1/2", "6-3/4" —
// and an optional leading '-' that negates the whole value. Accepted as a
// bare number in EVERY display mode, so "3 1/2" means 3.5 of the display
// unit (3.5 m in meters mode, 3.5" in the imperial modes).
const BARE_FRACTION_RE = /^(-)?(?:(\d+)(?:\s+|-))?(\d+)\/(\d+)$/

/** `text` with its decimal marks written as `.`, the only one the grammar
 * below reads: the separator of `locale`, and a comma in every language (no
 * single length is a list, so a comma can mean nothing else). */
function pointDecimals(text: string, locale: string): string {
  const separator = formatNumberIn(locale, 1.5, { fractionDigits: 1 }).charAt(1)
  return text.split(separator).join('.').split(',').join('.')
}

/** Parse a bare number in display units: a plain decimal ("60", "-3.5",
 * ".5") or a fraction ("1/2", "3 1/2", "-6-3/4"). Returns the raw number
 * (NOT meters), or null if the string is neither. */
export function parseBareNumberWith(input: string, locale: string): number | null {
  return parseBareNumber(pointDecimals(input, locale))
}

function parseBareNumber(text: string): number | null {
  if (BARE_NUMBER_RE.test(text)) {
    const n = parseFloat(text)
    return isFinite(n) ? n : null
  }
  const m = BARE_FRACTION_RE.exec(text)
  if (m === null) return null
  const den = parseFloat(m[4])
  if (den === 0) return null
  const value = (m[2] !== undefined ? parseFloat(m[2]) : 0) + parseFloat(m[3]) / den
  return m[1] !== undefined ? -value : value
}

// Explicit unit suffixes accepted in typed input regardless of the current
// display format — "1cm", "100 mm", "2.5m", "3km", "5ft", "6in". The display
// format only governs how a BARE number is interpreted; an explicit suffix
// always wins. Case-insensitive.
const EXPLICIT_SUFFIX_METERS: Record<string, number> = {
  km: 1000,
  cm: 0.01,
  mm: 0.001,
  m: 1,
  ft: METERS_PER_FOOT,
  in: METERS_PER_INCH,
}

// number (optional sign, ".5"/"3." tolerated, matching what the VCB buffers
// can produce) + optional whitespace + one explicit unit word. Longer
// suffixes listed first so "mm"/"cm"/"km" are never truncated to "m".
const EXPLICIT_SUFFIX_RE = /^(-?(?:\d+\.?\d*|\.\d+))\s*(km|cm|mm|m|ft|in)$/i

// Feet-inch-fraction grammar (SketchUp style), UNSIGNED — the caller
// (`parseFeetInchesToMeters`) strips one optional leading '-' and applies it
// to the WHOLE value, so "-5'6\"" is -66" (not -60" + 6") and "-1/2\"" is
// -0.5" (the minus is never mistaken for the inch-fraction separator).
//   5'            -> feet only
//   3"            -> inches only
//   5'3"  5' 3"   -> feet + inches (space optional)
//   5' 3-1/2"  5' 3 1/2"   -> feet + inches + fraction (hyphen or space)
//   3 1/2"  3-1/2"         -> inches + fraction
//   1/2"  5/8"             -> fraction only
//   60  60.125              -> bare number, interpreted as inches
// A hyphen is ONLY valid as the digit-fraction separator ("3-1/2"): dangling
// or doubled hyphens ("24-", "3--1/2") do not match, so incomplete input is
// rejected instead of silently committing.
// The feet and inches components each also accept a leading-dot decimal
// with no integer part ("-.5\"", ".75\""), parsed exactly as "0.75" would
// be — matching what a numeric VCB buffer can produce. A bare "." (no
// digits at all) is not a number and is rejected, same as today.
// Groups: 1 = feet, 2 = inches, 3/4 = fraction after inches, 5/6 = fraction
// with no inches part.
const FEET_INCHES_RE =
  /^(?:(\d+\.?\d*|\.\d+)\s*'\s*)?(?:(?:(\d+\.?\d*|\.\d+)(?:(?:\s+|-)(\d+)\/(\d+))?|(\d+)\/(\d+))\s*"?)?\s*$/

/** Parse the feet-inch-fraction grammar to meters, or null if it doesn't
 * match. Shared by the explicit-mark path (any mode) and the imperial
 * bare-grammar fallback in `parseLengthToMeters`. One optional leading '-'
 * negates the whole value; the grammar itself is unsigned, so interior
 * signs ("5'-6\"") and non-fraction hyphens ("24-") are rejected. */
function parseFeetInchesToMeters(input: string): number | null {
  let trimmed = input.trim()
  let sign = 1
  if (trimmed.startsWith('-')) {
    sign = -1
    trimmed = trimmed.slice(1).trimStart()
  }
  const m = FEET_INCHES_RE.exec(trimmed)
  if (m === null) return null
  const [, feetStr, inchStr, fracNumA, fracDenA, fracNumB, fracDenB] = m
  const fracNumStr = fracNumA ?? fracNumB
  const fracDenStr = fracDenA ?? fracDenB
  // Reject a match with no actual tokens (e.g. blank/whitespace-only, or a
  // lone `-` with no digits at all).
  if (feetStr === undefined && inchStr === undefined && fracNumStr === undefined) return null

  const feet = feetStr !== undefined ? parseFloat(feetStr) : 0
  let inches = inchStr !== undefined ? parseFloat(inchStr) : 0
  if (fracNumStr !== undefined && fracDenStr !== undefined) {
    const den = parseFloat(fracDenStr)
    if (den === 0) return null
    inches += parseFloat(fracNumStr) / den
  }

  const totalInches = feet * INCHES_PER_FOOT + inches
  return sign * totalInches * METERS_PER_INCH
}

/** Trim `input` and drop one leading `~` (the "rounded readout" mark), so a
 * value copied from a readout can be typed back in. */
export function stripApproxPrefix(input: string): string {
  const t = input.trim()
  return t.startsWith('~') ? t.slice(1).trimStart() : t
}

/**
 * Parse a typed length string to meters, or null if it is not a length.
 *
 * Explicit units are accepted in ANY display mode — `format` only decides
 * how a BARE number is interpreted:
 *   - explicit suffix: "1cm", "100 mm", "2.5m", "3km", "5ft", "6in"
 *     (case-insensitive, optional space before the suffix);
 *   - explicit feet/inch marks: "5'", "23\"", "5'6\"", "5/8\"", "2-1/4\"",
 *     "5' 2-1/4\"" — anything containing a `'` or `"` goes through the
 *     feet-inch-fraction grammar;
 *   - bare number: interpreted in `format` (m/cm/mm for metric formats;
 *     inches for imperial formats). Bare fractions ("1/2", "3 1/2",
 *     "6-3/4") are accepted as bare numbers in EVERY display mode, so
 *     "3 1/2" is 3.5 m in meters mode and 3.5" in the imperial modes.
 * A leading-dot decimal with no integer part (".75", ".75\"", "-.5",
 * ".5cm") parses exactly as "0.75"/"0.5" would, in every one of the forms
 * above — a plain "." with no digits at all is still not a number.
 * Returns null on empty/invalid input — including a dangling fraction
 * hyphen ("24-"), which is incomplete input and must not silently commit
 * as 24. Sign convention: ONE optional leading '-' negates the WHOLE value
 * ("-5'6\"" is -66", "-1/2\"" is -0.5"); interior signs are rejected.
 *
 * `locale` is a BCP 47 tag and decides only which decimal separator is read
 * beside `.` and `,`, so the text a readout wrote in that locale reads back.
 */
export function parseLengthWith(text: string, format: LengthFormat, locale: string): number | null {
  const meters = readLength(text, format, locale)
  // A number too large to hold (or to scale to meters) is not a length.
  return meters === null || isFinite(meters) ? meters : null
}

function readLength(text: string, format: LengthFormat, locale: string): number | null {
  const trimmed = stripApproxPrefix(pointDecimals(text, locale))
  if (trimmed === '') return null

  // Explicit unit suffix — honored in any mode.
  const suffixMatch = EXPLICIT_SUFFIX_RE.exec(trimmed)
  if (suffixMatch !== null) {
    const n = parseFloat(suffixMatch[1])
    if (!isFinite(n)) return null
    return n * EXPLICIT_SUFFIX_METERS[suffixMatch[2].toLowerCase()]
  }

  // Explicit feet/inch marks — honored in any mode.
  if (trimmed.includes("'") || trimmed.includes('"')) {
    return parseFeetInchesToMeters(trimmed)
  }

  if (format === 'm' || format === 'cm' || format === 'mm') {
    // Bare number — plain decimal OR fraction ("3 1/2" = 3.5) — in the
    // active metric unit.
    const n = parseBareNumber(trimmed)
    if (n === null) return null
    return n * METERS_PER_UNIT[format]
  }

  // Imperial: bare-number fast path first (covers "60", "60.125", "-3.5",
  // "-.5" — including forms the feet/inch regex below would also accept,
  // but parseFloat is simpler and exact for this common case).
  if (/^-?(?:\d+\.?\d*|\.\d+)$/.test(trimmed)) {
    const n = parseFloat(trimmed)
    return n * METERS_PER_INCH
  }

  // Imperial: mark-less feet-inch-fraction forms, e.g. "3 1/2".
  return parseFeetInchesToMeters(trimmed)
}
