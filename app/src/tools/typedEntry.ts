/**
 * typedEntry — the rule every measurements-box buffer follows on top of its
 * own grammar: a character that would change what a typed number means is
 * never dropped on its way to the parser.
 *
 * Each `edit*Buffer` function knows which keys its grammar can use and leaves
 * the buffer alone for the rest. Applied on its own that can rewrite an entry
 * already under way: "2;5" becomes "25", "3yd" becomes "3", "48s" becomes
 * "48". Here such a key is kept as typed, so the buffer no longer parses, and
 * Enter refuses it (`refusalFor`) rather than committing something else.
 * Backspace removes it like any other character.
 *
 * Two things the grammars ignore stay ignored, because dropping them changes
 * nothing: a key that would only OPEN an entry (a stray press), and a space,
 * or the hyphen of "5'-6\"", used as punctuation.
 *
 * Which keys reach a tool is not decided here: key routing is each tool's
 * `capturesKey`, so shortcuts keep working.
 *
 * No three.js or DOM imports; testable in plain Node.
 */

import { t } from '@lingui/core/macro'
import { effectiveDecimalMark, type DecimalMark } from '../settings/decimalMark'
import {
  getLengthUnit,
  parseLengthToMeters,
  typedLengthReadout as rawLengthReadout,
  typedPairReadout as rawPairReadout,
  typedReadout as rawReadout,
  type LengthFormat,
} from '../settings/units'
import { displayBuffer, valueListSeparator } from '../units/decimalText'
import type { BlockedEntry, OnMeasurement } from './types'
import { SOURCE_LOCALE } from '../i18n/locales'
import { splitEntry, type EntryBox } from './entrySplit'
import { parseLengthWith } from '../units/lengthParse'
import {
  editDimsBuffer,
  editLengthBuffer,
  parseArraySpec,
  parseDistance,
  parsePolygonSideCount,
  stripDegreeMark,
} from './moveInput'

export { splitEntry, type EntryBox }

/** True when `key` belongs to the entry in `buf`: everything the grammar
 *  takes (`isGrammarKey`), and any other printable character once an entry is
 *  under way. Named keys (Enter, Shift, arrows) are never part of an entry. */
export function isEntryKey(buf: string, key: string, isGrammarKey: (key: string) => boolean): boolean {
  return isGrammarKey(key) || extendsEntry(buf, key)
}

/** True for a printable key arriving at an entry already under way, whether
 *  or not it was captured: an idle tool still receives a key no shortcut is
 *  bound to, and has to keep it. */
export function extendsEntry(buf: string, key: string): boolean {
  return buf !== '' && key.length === 1 && key !== ' '
}

/** `extendsEntry` for a box that leaves unclaimed letters alone: only digits,
 *  punctuation and symbols are kept. */
export function isSymbolEntryKey(buf: string, key: string): boolean {
  return extendsEntry(buf, key) && !/^\p{L}$/u.test(key)
}

/** Set by an attempt to use the entry (Enter, or a click that refuses it),
 *  and cleared by the next key that edits a buffer. */
let attempted = false

/** Note an attempt to use the typed entry. Whatever is still in the box at
 *  the next edit is a value that was refused. */
export function noteTypedAttempt(): void {
  attempted = true
}

type BufferEdit = (buf: string, key: string) => string

const editLength: BufferEdit = (buf, key) => editLengthBuffer(buf, key, 'm')

/** True when `key`, a sign or a decimal mark, appended to `buf` could never be
 *  read, and `edit`'s box can open a new entry with it. `edit` is the box's
 *  editor: it says where a mark separates two values and where a sign toggles.
 */
function onlyOpensAnEntry(buf: string, key: string, edit: BufferEdit): boolean {
  if (edit('', key) !== key) return false
  const next = edit(buf, key)
  if (key === '-') {
    // A box that toggles the sign: "30" becomes "-30".
    if (next === `-${buf}` || `-${next}` === buf) return false
    // Feet and inches ("5'-3"), the sign of a second value ("3,-4"), a ramp
    // ("100%->40%"), and a hyphen typed as spacing ("3 -1/2" reads "3 1/2").
    return !/'|[,xX*%]\s*$|[\d"]\s+$/.test(buf)
  }
  // The editor rejects a second mark in one number; a fraction takes none.
  return next === buf || /\/\s*$/.test(buf) || (key === '.' && /\.\d*$/.test(buf))
}

/** The text `key` edits: `buf`, or nothing when `key` follows a refused value
 *  and starts a new one. A digit always does; a sign or a decimal mark does
 *  where appending it could never be read. Every buffer editor reads its
 *  buffer through this, passing itself where it is not the length grammar. */
export function keptEntry(buf: string, key: string, edit: BufferEdit = editLength): string {
  // Named keys other than Backspace edit nothing.
  if (key.length !== 1 && key !== 'Backspace') return buf
  const replace =
    attempted && /\d/.test(buf) && (/^[0-9]$/.test(key) || (/^[-.,]$/.test(key) && onlyOpensAnEntry(buf, key, edit)))
  attempted = false
  return replace ? '' : buf
}

/** `edit` applied to `buf`, keeping a printable key the grammar ignored. */
export function typeInto(entry: string, key: string, edit: (buf: string, key: string) => string): string {
  const buf = keptEntry(entry, key, edit)
  const next = edit(buf, key)
  if (next !== buf || !extendsEntry(buf, key)) return next
  // "5'-6\"" and "5' - 6\"": a hyphen after the foot mark, or after a
  // spaced-out value, only separates. After "," or "x" it is a sign and is
  // kept.
  if (key === '-' && /(?:'|(?:\d|['"])\s+)$/.test(buf)) return buf
  return buf + key
}

/** `typeInto` for a two-value (width, depth) box. A leading separator or
 *  sign does open an entry here: ",5", "-3,5" and "x3" would otherwise commit
 *  a different size. */
export function typeDims(buf: string, key: string): string {
  if (buf === '' && /^[,xX-]$/.test(key)) return key
  return typeInto(buf, key, editDimsBuffer)
}

/** The grammar of the plain number buffers (angles). */
export function isNumericInputKey(key: string): boolean {
  return key === 'Backspace' || /^[0-9.,-]$/.test(key)
}

/** The grammar of Position Texture's rotate and scale buffer. */
export function isScaleOrRotateKey(key: string): boolean {
  return isNumericInputKey(key) || key === 'x' || key === 'X'
}

/** A typed angle in degrees: a number, optionally followed by a degree mark
 *  or word. */
export function parseAngle(buf: string): number | null {
  return parseDistance(stripDegreeMark(buf))
}

/** A canonical buffer as the box shows it, with the effective decimal mark. */
export function shownEntry(buf: string): string {
  return displayBuffer(buf, effectiveDecimalMark())
}

/** A buffer that is a list, as the box shows it: its values joined with the
 *  setting's list separator. */
export function shownList(buf: string): string {
  const separator = `${valueListSeparator(effectiveDecimalMark())} `
  return buf.split(',').map((part) => shownEntry(part.trim())).join(separator)
}

// The readouts of settings/units, which read the canonical buffer, shown with
// the effective mark. The unit suffixes and `×` they add hold no mark.

export function typedReadout(buf: string, format: LengthFormat = getLengthUnit()): string {
  return shownEntry(rawReadout(buf, format))
}

export function typedLengthReadout(buf: string, format: LengthFormat = getLengthUnit()): string {
  return shownEntry(rawLengthReadout(buf, format))
}

export function typedPairReadout(buf: string, format: LengthFormat = getLengthUnit()): string {
  return shownEntry(rawPairReadout(buf, format))
}

/** The readout of an angle buffer: the degree sign unless one was typed. */
export function angleReadout(buf: string): string {
  const shown = shownEntry(buf)
  return stripDegreeMark(buf) !== buf.trim() ? shown : `${shown}°`
}

/** The refusal for an entry that does not parse. */
export function unreadableEntry(value: string): string {
  return t`Couldn’t read “${value}”, so nothing was changed.`
}

/** The refusal to show for an unparsed entry, or null when it holds no digit:
 *  there is no typed number in it that could have been lost. */
export function refusalFor(value: string): string | null {
  return /\d/.test(value) ? unreadableEntry(value) : null
}

/** The refusal for a size that reads but is zero or negative. */
export function notPositive(buf: string): string {
  const value = shownEntry(buf)
  return t`“${value}” needs a size greater than zero, so nothing was changed.`
}

/** Whether the open or opening Field of View entry takes `key`. A leading
 *  digit, '.' or ',' opens it; once open it takes every printable key, so that
 *  none is dropped and the number changed ("3;5" read as 35). A Cmd or Ctrl
 *  chord is never part of it. */
export function isFovEntryKey(open: boolean, key: string, chord: boolean): boolean {
  if (chord && key.length === 1) return false
  if (/^[0-9.,]$/.test(key)) return true
  if (!open) return false
  return key === 'Enter' || key === 'Escape' || key === 'Backspace' || key.length === 1
}

export type TextureSize =
  | { kind: 'ok'; width: number; height: number }
  | { kind: 'unreadable'; value: string }
  | { kind: 'notPositive' }

/** The two world-size boxes of a new texture: a bare number is in `unit`,
 *  and a unit typed in the box wins. An empty box is a missing size, not
 *  unreadable text. */
export function readTextureSize(widthText: string, heightText: string, unit: LengthFormat): TextureSize {
  const width = parseLengthToMeters(widthText, unit)
  const height = parseLengthToMeters(heightText, unit)
  if (width === null && widthText.trim() !== '') return { kind: 'unreadable', value: widthText }
  if (height === null && heightText.trim() !== '') return { kind: 'unreadable', value: heightText }
  if (width === null || height === null || width <= 0 || height <= 0) return { kind: 'notPositive' }
  return { kind: 'ok', width, height }
}

export type EntryClass = 'readable' | 'unfinished' | 'invalid'

// oxlint-disable lingui/no-unlocalized-strings -- regex source, not copy
const NUMBER = String.raw`(?:\d+\.?\d*|\.\d+)`
const SHAPE_RE = new RegExp(`^(?:-?${NUMBER}(?:°|deg|d|%)?|\\d+s)$`)
const PATH_ARRAY_RE = new RegExp(
  `^(?:\\d+\\s*[x*]?|[x*]\\s*\\d+|-?${NUMBER}\\s*%\\s*(?:→|->|>)\\s*-?${NUMBER}\\s*%)$`,
  'i',
)
const FACTOR_X_RE = new RegExp(`^-?${NUMBER}x$`, 'i')
const FACETS_RE = /^\d+\s*s$/i
const FOV_RE = new RegExp(`^${NUMBER}\\s*(?:deg|°|mm)?$`, 'i')
// oxlint-enable lingui/no-unlocalized-strings

/** Whether the grammar of `box` reads the value at `index` of a split
 *  buffer. The value it gives is not judged. */
function readsPart(part: string, box: EntryBox, index: number, format: LengthFormat): boolean {
  const length = (): boolean => parseLengthWith(part, format, SOURCE_LOCALE) !== null
  const shape = (): boolean => SHAPE_RE.test(part)
  switch (box) {
    case 'length':
    case 'rectangle':
      return length()
    case 'angle':
      return parseAngle(part) !== null
    case 'polygon':
      return parsePolygonSideCount(part) !== null || length()
    case 'shape':
      return shape()
    case 'lengthOrShape':
      return shape() || length()
    case 'scaleEdge':
    case 'scaleFace':
    case 'scaleCorner':
      return parseDistance(part.trim().replace(/\s*x$/i, '')) !== null || length()
    case 'chamfer':
      return length() || (index === 1 && /^-?(?:\d+\.?\d*|\.\d+)\s*(?:°|deg)$/i.test(part))
    case 'filletRound':
      return FACETS_RE.test(part) || length()
    case 'array':
      return parseArraySpec(part) !== null
    case 'pathArray':
      return PATH_ARRAY_RE.test(part)
    case 'positionTexture':
      return FACTOR_X_RE.test(part) || parseAngle(part) !== null
    case 'fov':
      return FOV_RE.test(part)
  }
}

function reads(buf: string, box: EntryBox, mark: DecimalMark, format: LengthFormat): boolean {
  const parts = splitEntry(buf, box, mark, format)
  // A facet count alone, never one half of a chamfer's pair.
  if (box === 'chamfer' && parts?.length === 1 && FACETS_RE.test(parts[0].trim())) return true
  return parts !== null && parts.every((part, i) => readsPart(part.trim(), box, i, format))
}

/** Text that finishes some unfinished entry: digits, fraction and unit
 *  endings, the rest of a degree word or a ramp, and further list values. */
// oxlint-disable lingui/no-unlocalized-strings -- grammar endings, not copy
const COMPLETIONS = [
  '0', '1', '/2', '1/2', '"', 'm', 't', 'n', '%', 's', 'x', '1x',
  'g', 'eg', 'ee', 'e', 'ree', '1%', '>1%', '->1%', ',1', ',1,1', '1,1',
]
// oxlint-enable lingui/no-unlocalized-strings

/** Whether `buf` already reads, could still read with more typing, or never
 *  can. Judges grammar only, not value. */
export function classifyEntry(buf: string, box: EntryBox, mark: DecimalMark, format: LengthFormat): EntryClass {
  if (reads(buf, box, mark, format)) return 'readable'
  return COMPLETIONS.some((more) => reads(buf + more, box, mark, format)) ? 'unfinished' : 'invalid'
}

/** Whether a refused entry keeps its text: it holds a digit and does not
 *  read. A lone sign or mark is cleared on Enter as it always was, and a
 *  value refusal (a reading entry) clears too. */
export function keepsUnreadable(buf: string, box: EntryBox, mark: DecimalMark, format: LengthFormat): boolean {
  return /\d/.test(buf) && classifyEntry(buf, box, mark, format) !== 'readable'
}

/** The red entry for `buf`: the one sentence every box shows for text it
 *  cannot read, quoting what the box shows. Use it directly only where a
 *  parser refuses text its grammar reads and the tool has no message of its
 *  own; every other report goes through `typedEntryBlocked`. */
export function cantReadEntry(buf: string): BlockedEntry {
  const shown = shownEntry(buf)
  return { code: 'TypedValueUnused', reason: t`Can't read “${shown}”.` }
}

/** What a report of the typed buffer `buf` passes as `blocked`, or undefined
 *  when it is not red: invalid text is red on the keystroke; unfinished text
 *  with a digit is red once an attempt has used it (`noteTypedAttempt`) and
 *  until the next key that edits a buffer. A click that would use the value
 *  calls `noteTypedAttempt`, then commits nothing if this returns an entry. */
export function typedEntryBlocked(buf: string, box: EntryBox, format: LengthFormat = getLengthUnit()): BlockedEntry | undefined {
  if (buf === '') return undefined
  const cls = classifyEntry(buf, box, effectiveDecimalMark(), format)
  if (cls === 'readable' || (cls === 'unfinished' && !(attempted && /\d/.test(buf)))) return undefined
  return cantReadEntry(buf)
}

/** A tool's `typedEntryClass`: null with no entry open, and null for an
 *  unfinished entry that holds no digit (`-`, `.`), which Enter treats as it
 *  always has. */
export function openEntryClass(buf: string, box: EntryBox, format: LengthFormat = getLengthUnit()): EntryClass | null {
  if (buf === '') return null
  const cls = classifyEntry(buf, box, effectiveDecimalMark(), format)
  return cls === 'unfinished' && !/\d/.test(buf) ? null : cls
}

/** Report a typed buffer's readout, red when `blocked` is given. */
export function reportTypedEntry(report: OnMeasurement, text: string, blocked: BlockedEntry | undefined): void {
  if (blocked === undefined) report(text)
  else report(text, { blocked })
}
