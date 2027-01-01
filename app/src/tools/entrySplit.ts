/**
 * entrySplit — how a typed buffer divides into values, per box kind and
 * decimal mark. Buffers are canonical: where the comma is the decimal mark, a
 * typed comma has arrived as `.` and a typed `;` as `,`.
 *
 * Pure; `tools/typedEntry.ts` re-exports it and classes buffers with it.
 */

import type { DecimalMark } from '../settings/decimalMark'
import { parseLengthWith } from '../units/lengthParse'
import type { LengthFormat } from '../units/lengthFormat'
import { SOURCE_LOCALE } from '../i18n/locales'

/** The kind of box a buffer belongs to: which grammar reads it and how many
 *  values it takes. A Scale grip or Fillet profile can change during an
 *  entry, so this is asked for each time. */
export type EntryBox =
  | 'length'
  | 'angle'
  | 'polygon'
  | 'shape'
  | 'lengthOrShape'
  | 'rectangle'
  | 'scaleEdge'
  | 'scaleFace'
  | 'scaleCorner'
  | 'chamfer'
  | 'filletRound'
  | 'array'
  | 'pathArray'
  | 'positionTexture'
  | 'fov'

/** The number of values a box takes, where it is not one. */
const LIST_COUNTS: Partial<Record<EntryBox, readonly number[]>> = {
  rectangle: [1, 2],
  scaleEdge: [1, 2],
  scaleCorner: [1, 3],
  chamfer: [1, 2],
}

/** The values in canonical buffer `buf`, each with its decimal mark written
 *  `.`, or null when the number of separators is not one the box accepts.
 *  The parts are not judged. An array entry keeps its own grammar and comes
 *  back whole. */
export function splitEntry(buf: string, box: EntryBox, mark: DecimalMark, format: LengthFormat): string[] | null {
  if (box === 'array') return [buf]
  const text = buf.trim()
  // Both scales of a ramp may carry a decimal comma: it is no list.
  if (box === 'pathArray' && mark === '.' && /→|>/.test(text)) return [text.replace(/,/g, '.')]
  const counts = LIST_COUNTS[box] ?? [1]
  let parts = text.split(box === 'rectangle' ? /\s*[,xX]\s*/ : /\s*,\s*/)
  // Rectangle also takes a space between two values, where the text is not
  // one length ("1 cm", "3 1/2").
  if (box === 'rectangle' && parts.length === 1 && parseLengthWith(text, format, SOURCE_LOCALE) === null) {
    const spaced = text.split(/\s+/)
    if (spaced.length === 2) parts = spaced
  }
  if (parts.length === 1) return parts
  if (counts.includes(parts.length)) return parts
  // Where the comma is the mark only outside a list: one comma, no period.
  // Rectangle's comma is always a separator.
  if (box !== 'rectangle' && mark === '.' && text.indexOf(',') === text.lastIndexOf(',') && text.includes(',') && !text.includes('.')) {
    return [text.replace(',', '.')]
  }
  return null
}

/** True when `text`, a one-value entry, holds a comma that cannot be its
 *  decimal mark: where the comma is the mark, it was typed as `;`. */
export function hasStrayListComma(text: string, mark: DecimalMark): boolean {
  return mark === ',' && text.includes(',')
}
