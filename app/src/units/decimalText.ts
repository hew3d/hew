/**
 * Text between what a person types or sees and what the parsers read, for a
 * given decimal mark. Pure: the caller passes the mark. It imports nothing,
 * since modules under units/ must not reach settings/ or i18n/.
 */

type DecimalMark = '.' | ','

/** Field text as the parsers read it, or null when the mark makes it
 *  unreadable (a `;` in the Comma setting: every field takes one value). */
export function fieldText(text: string, mark: DecimalMark): string | null {
  if (mark === '.') return text.replace(/;/g, ',')
  return text.includes(';') ? null : text.replace(/,/g, '.')
}

/** A canonical buffer as the Measurements box shows it. */
export function displayBuffer(buf: string, mark: DecimalMark): string {
  if (mark === '.') return buf
  return buf.replace(/[.,]/g, (c) => (c === '.' ? ',' : ';'))
}

/** The character between the values of a list: `,`, or `;` when the comma is
 *  the decimal mark. */
export function valueListSeparator(mark: DecimalMark): ',' | ';' {
  return mark === ',' ? ';' : ','
}
