/**
 * The check on one `rows` result of a plugin's Shop Mode list
 * (docs/design/plugins/impl/M5-PLAN.md D41). Pure: no React, no host. Display
 * text past its limit is cut with an ellipsis and `qty` is held at its
 * limit, each noted in `cuts`; an id, a count, a type or a key past its rule
 * fails the whole list (the sheet is then unavailable and the store writes
 * `why` to the plugin's console). Text is measured after `cleanText`, in
 * characters.
 */
import { i18n } from '@lingui/core'
import { msg, plural } from '@lingui/core/macro'
import { rowSubtitle } from '../shop/listRows'
import { cleanText } from './pluginText'

export { rowSubtitle }

/** The numbers of D41. */
export const SHEET_LIMITS = { sections: 50, rows: 2000, title: 64, label: 64, detail: 120, id: 64, peek: 40, empty: 120, entity: 128, qty: 1_000_000 } as const

export interface SheetRow {
  id: string
  label: string
  detail: string
  qty: number | null
  entity: string | null
}

export interface SheetSectionModel {
  id: string
  title: string
  rows: SheetRow[]
}

export interface SheetListModel {
  peek: string | null
  empty: string | null
  sections: SheetSectionModel[]
}

/** `cuts`: one entry per field that was cut to its limit, "<field> (<limit>)". */
export type SheetCheck = { ok: true; list: SheetListModel; cuts: string[] } | { ok: false; why: string }

class Refused extends Error {}

const refuse = (message: string): never => {
  throw new Refused(message)
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v)

const cutFields = new Set<string>()
const noExtra = (o: Record<string, unknown>, keys: string[], what: string): void => {
  const extra = Object.keys(o).find((k) => !keys.includes(k))
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (extra !== undefined) refuse(`${what} has an unknown key "${extra}"`)
}

/** A string field: cleaned, then measured. `required` fields must be strings. */
function text(value: unknown, name: string, max: number, required: boolean): string {
  if (value === undefined || value === null) {
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    if (required) refuse(`${name} must be a string`)
    return ''
  }
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (typeof value !== 'string') return refuse(`${name} must be a string`)
  const clean = cleanText(value, Number.MAX_SAFE_INTEGER)
  const length = [...clean].length
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (length > max) refuse(`${name} is ${length} characters; the limit is ${max}`)
  return clean
}

/** Display text: cut to `max` with an ellipsis, and the field noted once. */
function shown(value: unknown, field: string, max: number, required: boolean): string {
  if (value === undefined || value === null) {
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    if (required) refuse(`${field} must be a string`)
    return ''
  }
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (typeof value !== 'string') return refuse(`${field} must be a string`)
  const clean = cleanText(value, Number.MAX_SAFE_INTEGER)
  if ([...clean].length <= max) return clean
  cutFields.add(`${field} (${max})`)
  return cleanText(clean, max)
}

function idOf(value: unknown, name: string): string {
  const id = text(value, name, SHEET_LIMITS.id, true)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (id === '') refuse(`${name} is empty`)
  return id
}

function convert(value: unknown): SheetListModel {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (!isRecord(value)) return refuse('the result must be an object with a sections array')
  const raw = value.sections
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (!Array.isArray(raw)) return refuse('the result must be an object with a sections array')
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  if (raw.length > SHEET_LIMITS.sections) refuse(`too many sections: the limit is ${SHEET_LIMITS.sections}, this list has ${raw.length}`)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
  noExtra(value, ['sections', 'peek', 'empty'], 'the result')
  const peek = shown(value.peek, 'peek', SHEET_LIMITS.peek, false)
  const empty = shown(value.empty, 'empty', SHEET_LIMITS.empty, false)
  const sectionIds = new Set<string>()
  const rowIds = new Set<string>()
  const sections: SheetSectionModel[] = []
  let total = 0
  for (const s of raw) {
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    if (!isRecord(s)) refuse('a section is not an object')
    const section = s as Record<string, unknown>
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    noExtra(section, ['id', 'title', 'rows'], 'a section')
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    const id = idOf(section.id, 'section id')
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    if (sectionIds.has(id)) refuse(`section id "${id}" is used twice (ids must be unique)`)
    sectionIds.add(id)
    // A title or label with nothing to draw after cleaning shows its id.
    const title = shown(section.title, 'title', SHEET_LIMITS.title, true) || id
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    if (!Array.isArray(section.rows)) refuse(`section "${id}" has no rows array`)
    const rawRows = section.rows as unknown[]
    total += rawRows.length
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
    if (total > SHEET_LIMITS.rows) refuse(`too many rows: the limit is ${SHEET_LIMITS.rows} in total`)
    const rows: SheetRow[] = []
    for (const r of rawRows) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
      if (!isRecord(r)) refuse('a row is not an object')
      const row = r as Record<string, unknown>
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
      noExtra(row, ['id', 'label', 'detail', 'qty', 'entity'], 'a row')
      const rid = idOf(row.id, 'row id')
      if (rowIds.has(rid)) refuse(`row id "${rid}" is used twice (ids must be unique)`)
      rowIds.add(rid)
      const label = shown(row.label, 'label', SHEET_LIMITS.label, true) || rid
      const detail = shown(row.detail, 'detail', SHEET_LIMITS.detail, false)
      let qty: number | null = null
      if (row.qty !== undefined && row.qty !== null) {
        if (typeof row.qty !== 'number' || !Number.isInteger(row.qty) || row.qty < 1) refuse(`row "${rid}": qty must be a whole number of at least 1`)
        qty = row.qty as number
        if (qty > SHEET_LIMITS.qty) {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal text for the plugin's console, English
          cutFields.add(`qty (${SHEET_LIMITS.qty})`)
          qty = SHEET_LIMITS.qty
        }
      }
      const entity = text(row.entity, 'row entity', SHEET_LIMITS.entity, false)
      rows.push({ id: rid, label, detail, qty, entity: entity === '' ? null : entity })
    }
    sections.push({ id, title, rows })
  }
  return { peek: peek === '' ? null : peek, empty: empty === '' ? null : empty, sections }
}

/** Checks one `rows` result; the list as the store keeps it, or why not. */
export function checkSheetRows(value: unknown): SheetCheck {
  cutFields.clear()
  try {
    const list = convert(value)
    return { ok: true, list, cuts: [...cutFields] }
  } catch (e) {
    if (e instanceof Refused) return { ok: false, why: e.message }
    throw e
  }
}

const rowCount = (list: SheetListModel): number => list.sections.reduce((n, s) => n + s.rows.length, 0)

/** The header's second line: the plugin's peek, else "n rows". */
export function headerLine(list: SheetListModel): string {
  if (list.peek !== null) return list.peek
  const n = rowCount(list)
  return i18n._(msg`${plural(n, { one: '1 row', other: '# rows' })}`)
}

/** What a list with no rows says. */
export function emptyLine(list: SheetListModel): string {
  return list.empty ?? i18n._(msg`Nothing to show`)
}
