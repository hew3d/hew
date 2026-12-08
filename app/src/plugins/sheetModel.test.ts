/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the checks on a sheet's `rows` result (M5-PLAN D41;
 * work package W7). The module is `app/src/plugins/sheetModel.ts`, pure, no
 * React, no host.
 *
 * Names this spec fixes (the design leaves them open):
 *
 *   checkSheetRows(value: unknown): SheetCheck
 *     SheetCheck = { ok: true; list: SheetListModel } | { ok: false; why: string }
 *     SheetListModel = { peek: string | null; empty: string | null;
 *                        sections: { id; title; rows: SheetRow[] }[] }
 *     SheetRow = { id; label; detail: string; qty: number | null; entity: string | null }
 *   headerLine(list): string      the peek line, or "n rows"
 *   emptyLine(list): string       `empty`, or "Nothing to show"
 *   rowSubtitle(row): string      "×n" (n above 1) before the detail
 *   SHEET_LIMITS                  the numbers of D41
 *
 * Choices this spec pins where D41 is silent:
 * - (Ruling Q6) Text past its limit is CUT with `cleanText(text, max)`'s
 *   ellipsis, not refused: peek 40, empty 120, title 64, label 64, detail
 *   120. The result is `{ ok: true, list, cuts }` where `cuts: string[]`
 *   holds one entry per FIELD that was cut (not per string), each naming the
 *   field and the limit as `"<field> (<limit>)"`, field one of `peek`,
 *   `empty`, `title`, `label`, `detail`; the store writes one console line
 *   per entry. No cut: `cuts` is `[]`. Still `ok: false`: ids outside 1 to
 *   64 characters or not unique, the counts (50 sections, 2,000 rows), wrong
 *   types, and unknown keys anywhere. A count past its limit (50 sections,
 *   2,000 rows) fails the same way.
 * - `why` names the limit by a word (matched below), as `checkPage`'s does.
 * - `qty` that is present must be an integer of at least 1; anything else
 *   fails the list. Absent, null and 1 all draw nothing.
 * - "1 row" is the singular of "n rows".
 * - A missing `detail` is the empty string; a missing `qty` is null; a
 *   missing `entity` is null. Empty `peek` or `empty` after cleaning count
 *   as absent.
 * - Ids are cleaned like every string; an id that is empty after cleaning
 *   fails the list.
 */
import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { checkSheetRows, emptyLine, headerLine, rowSubtitle, SHEET_LIMITS } from './sheetModel'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const row = (id: string, over: Record<string, unknown> = {}) => ({ id, label: `Label ${id}`, ...over })
const section = (id: string, rows: unknown[], over: Record<string, unknown> = {}) => ({ id, title: `Title ${id}`, rows, ...over })
const list = (sections: unknown[], over: Record<string, unknown> = {}) => ({ sections, ...over })
const ok = (value: unknown) => {
  const r = checkSheetRows(value)
  if (!r.ok) throw new Error(`expected ok, got: ${r.why}`)
  return r.list
}
const cutsOf = (value: unknown): string[] => {
  const r = checkSheetRows(value)
  if (!r.ok) throw new Error(`expected ok, got: ${r.why}`)
  return r.cuts
}
const ELL = '\u2026'

const why = (value: unknown): string => {
  const r = checkSheetRows(value)
  if (r.ok) throw new Error('expected a failure')
  return r.why
}

describe('the limits of D41', () => {
  it('are the numbers the design gives', () => {
    expect(SHEET_LIMITS).toMatchObject({ sections: 50, rows: 2000, title: 64, label: 64, detail: 120, id: 64, peek: 40, empty: 120 })
  })

  it('accepts every limit exactly', () => {
    const sections = Array.from({ length: 50 }, (_, i) => section(`s${i}`, i === 0 ? Array.from({ length: 1951 }, (_, j) => row(`r${j}`)) : [row(`o${i}`)]))
    expect(sections.reduce((n, s) => n + s.rows.length, 0)).toBe(2000)
    ok(list(sections))
    ok(
      list([section('i'.repeat(64), [row('j'.repeat(64), { label: 'l'.repeat(64), detail: 'd'.repeat(120) })], { title: 't'.repeat(64) })], {
        peek: 'p'.repeat(40),
        empty: 'e'.repeat(120),
      }),
    )
  })

  it('refuses 51 sections', () => {
    expect(why(list(Array.from({ length: 51 }, (_, i) => section(`s${i}`, []))))).toMatch(/sections/i)
  })

  it('refuses 2,001 rows in total, counted across sections', () => {
    const a = section('a', Array.from({ length: 1000 }, (_, i) => row(`a${i}`)))
    const b = section('b', Array.from({ length: 1001 }, (_, i) => row(`b${i}`)))
    expect(why(list([a, b]))).toMatch(/rows/i)
  })

  it.each([
    ['a section id of 65 characters', list([section('i'.repeat(65), [])]), /id/i],
    ['a row id of 65 characters', list([section('a', [row('i'.repeat(65))])]), /id/i],
    ['an empty section id', list([section('', [])]), /id/i],
    ['an empty row id', list([section('a', [row('')])]), /id/i],
  ])('refuses %s', (_name, value, word) => {
    expect(why(value)).toMatch(word)
  })

  it.each([
    ['title', 64, (t: string) => list([section('a', [], { title: t })]), (l: ReturnType<typeof ok>) => l.sections[0].title],
    ['label', 64, (t: string) => list([section('a', [row('r', { label: t })])]), (l: ReturnType<typeof ok>) => l.sections[0].rows[0].label],
    ['detail', 120, (t: string) => list([section('a', [row('r', { detail: t })])]), (l: ReturnType<typeof ok>) => l.sections[0].rows[0].detail],
    ['peek', 40, (t: string) => list([], { peek: t }), (l: ReturnType<typeof ok>) => l.peek],
    ['empty', 120, (t: string) => list([], { empty: t }), (l: ReturnType<typeof ok>) => l.empty],
  ])('cuts a %s of limit+1 characters to the limit with an ellipsis, and reports it', (field, max, build, read) => {
    const value = build('x'.repeat(max + 1))
    const l = ok(value)
    expect(read(l)).toBe('x'.repeat(max - 1) + ELL)
    expect(cutsOf(value)).toEqual([`${field} (${max})`])
  })

  it('a text of exactly the limit is not cut and reports nothing', () => {
    expect(cutsOf(list([section('a', [row('r', { label: 'l'.repeat(64) })])]))).toEqual([])
  })

  it('a 70-character label is ready with the cut label ending in an ellipsis', () => {
    const l = ok(list([section('a', [row('r', { label: 'L'.repeat(70) })])]))
    const label = l.sections[0].rows[0].label
    expect(Array.from(label)).toHaveLength(64)
    expect(label.endsWith(ELL)).toBe(true)
  })

  it('reports each cut field once however many strings were cut', () => {
    const rows = [row('1', { label: 'a'.repeat(70) }), row('2', { label: 'b'.repeat(80) }), row('3', { detail: 'd'.repeat(130) })]
    expect(cutsOf(list(rows.length ? [section('a', rows)] : [])).sort()).toEqual(['detail (120)', 'label (64)'])
  })

  it('measures text in characters, not UTF-16 units', () => {
    expect(cutsOf(list([section('a', [row('r', { label: '\u{1F9F1}'.repeat(64) })])]))).toEqual([])
    const l = ok(list([section('a', [row('r', { label: '\u{1F9F1}'.repeat(65) })])]))
    expect(Array.from(l.sections[0].rows[0].label)).toHaveLength(64)
  })

  it('still refuses an id of 65 characters, though text is cut', () => {
    expect(checkSheetRows(list([section('i'.repeat(65), [row('r', { label: 'x'.repeat(70) })])])).ok).toBe(false)
  })

  it('measures text after cleaning, so removed characters do not count', () => {
    ok(list([section('a', [row('r', { label: `${'l'.repeat(64)}‮\u0007​` })])]))
  })

  it('refuses a section id used twice, and a row id used twice anywhere in the sheet', () => {
    expect(why(list([section('a', []), section('a', [])]))).toMatch(/duplicate|unique|twice/i)
    expect(why(list([section('a', [row('r')]), section('b', [row('r')])]))).toMatch(/duplicate|unique|twice/i)
    expect(why(list([section('a', [row('r'), row('r')])]))).toMatch(/duplicate|unique|twice/i)
  })

  it('lets a section and a row share an id (they are unique in their own kind)', () => {
    ok(list([section('same', [row('same')])]))
  })

  it('refuses ids that differ only before cleaning', () => {
    expect(why(list([section('a', [row('r​'), row('r')])]))).toMatch(/duplicate|unique|twice/i)
  })
})

describe('the shape of the result', () => {
  it.each([
    ['null', null],
    ['an array', []],
    ['a string', 'rows'],
    ['no sections', {}],
    ['sections that is not an array', { sections: {} }],
    ['a section that is not an object', list([5])],
    ['a section with no rows array', list([{ id: 'a', title: 'T' }])],
    ['a row that is not an object', list([section('a', ['x'])])],
    ['a row with no label', list([section('a', [{ id: 'r' }])])],
    ['a row id that is a number', list([section('a', [row(1 as unknown as string)])])],
    ['a label that is a number', list([section('a', [row('r', { label: 5 })])])],
    ['a detail that is a number', list([section('a', [row('r', { detail: 5 })])])],
    ['an entity that is a number', list([section('a', [row('r', { entity: 5 })])])],
    ['a peek that is a number', list([], { peek: 5 })],
  ])('refuses %s', (_name, value) => {
    expect(checkSheetRows(value).ok).toBe(false)
  })

  it.each([
    ['zero', 0],
    ['a negative', -2],
    ['a fraction', 1.5],
    ['a string', '2'],
    ['NaN', Number.NaN],
    ['Infinity', Number.POSITIVE_INFINITY],
  ])('refuses a qty that is %s', (_name, qty) => {
    expect(checkSheetRows(list([section('a', [row('r', { qty })])])).ok).toBe(false)
  })

  it('accepts an empty list of sections, and sections with no rows', () => {
    expect(ok(list([])).sections).toEqual([])
    expect(ok(list([section('a', [])])).sections[0].rows).toEqual([])
  })

  it('fills the optional fields: detail "", qty null, entity null, peek null, empty null', () => {
    const l = ok(list([section('a', [row('r')])]))
    expect(l.peek).toBeNull()
    expect(l.empty).toBeNull()
    expect(l.sections[0].rows[0]).toEqual({ id: 'r', label: 'Label r', detail: '', qty: null, entity: null })
  })

  it('keeps qty, detail, entity and the order of sections and rows', () => {
    const l = ok(
      list([section('b', [row('2', { qty: 3, detail: '1.2 m', entity: 'obj_1f' }), row('1')]), section('a', [row('3', { qty: 1, entity: null })])], { peek: '3 parts', empty: 'Nope' }),
    )
    expect(l.peek).toBe('3 parts')
    expect(l.empty).toBe('Nope')
    expect(l.sections.map((s) => s.id)).toEqual(['b', 'a'])
    expect(l.sections[0].rows.map((r) => r.id)).toEqual(['2', '1'])
    expect(l.sections[0].rows[0]).toMatchObject({ qty: 3, detail: '1.2 m', entity: 'obj_1f' })
    expect(l.sections[1].rows[0]).toMatchObject({ qty: 1, entity: null })
  })

  it.each([
    ['the list', { sections: [], hosted: true }],
    ['a section', { sections: [{ id: 'a', title: 'T', rows: [], collapsed: true }] }],
    ['a row', { sections: [{ id: 'a', title: 'T', rows: [{ id: 'r', label: 'L', icon: 'y' }] }] }],
  ])('refuses an unknown key on %s', (_name, value) => {
    expect(checkSheetRows(value).ok).toBe(false)
  })

  it('has exactly the keys of the model on an accepted list', () => {
    const l = ok(list([section('a', [row('r')])]))
    expect(Object.keys(l).sort()).toEqual(['empty', 'peek', 'sections'])
    expect(Object.keys(l.sections[0].rows[0]).sort()).toEqual(['detail', 'entity', 'id', 'label', 'qty'])
  })
})

describe('cleanText on every string', () => {
  const dirty = 'a‮b\n\t c\u0007​'

  it('cleans the title, label, detail, peek, empty and the ids', () => {
    const l = ok(list([section(dirty, [row(dirty, { label: dirty, detail: dirty })], { title: dirty })], { peek: dirty, empty: dirty }))
    expect(l.peek).toBe('ab c')
    expect(l.empty).toBe('ab c')
    expect(l.sections[0].id).toBe('ab c')
    expect(l.sections[0].title).toBe('ab c')
    expect(l.sections[0].rows[0]).toMatchObject({ id: 'ab c', label: 'ab c', detail: 'ab c' })
  })

  it('cleans the entity id too', () => {
    expect(ok(list([section('a', [row('r', { entity: 'obj_​1f' })])])).sections[0].rows[0].entity).toBe('obj_1f')
  })

  it('treats a peek or empty that is blank after cleaning as absent', () => {
    const l = ok(list([], { peek: ' ​ ', empty: '\n' }))
    expect(l.peek).toBeNull()
    expect(l.empty).toBeNull()
  })

  it('refuses an id that is nothing but removed characters', () => {
    expect(checkSheetRows(list([section('​', [])])).ok).toBe(false)
    expect(checkSheetRows(list([section('a', [row(' ')])])).ok).toBe(false)
  })

  it('leaves markup as text', () => {
    expect(ok(list([section('a', [row('r', { label: '<img src=x onerror=alert(1)>' })])])).sections[0].rows[0].label).toBe('<img src=x onerror=alert(1)>')
  })
})

describe('what the header and the rows say', () => {
  it('the header shows the peek line when there is one', () => {
    expect(headerLine(ok(list([section('a', [row('r')])], { peek: '12 labels' })))).toBe('12 labels')
  })

  it('without a peek the header shows "n rows", counted across sections', () => {
    expect(headerLine(ok(list([section('a', [row('1'), row('2')]), section('b', [row('3')])])))).toBe('3 rows')
    expect(headerLine(ok(list([section('a', [row('1')])])))).toBe('1 row')
    expect(headerLine(ok(list([])))).toBe('0 rows')
  })

  it('counts a row once however much its qty is', () => {
    expect(headerLine(ok(list([section('a', [row('1', { qty: 40 })])])))).toBe('1 row')
  })

  it('with no rows the list shows `empty`, or "Nothing to show"', () => {
    expect(emptyLine(ok(list([], { empty: 'No parts yet' })))).toBe('No parts yet')
    expect(emptyLine(ok(list([])))).toBe('Nothing to show')
    expect(emptyLine(ok(list([section('a', [])])))).toBe('Nothing to show')
  })

  it('a qty above 1 shows as "×n" before the detail', () => {
    const sub = (over: Record<string, unknown>) => rowSubtitle(ok(list([section('a', [row('r', over)])])).sections[0].rows[0])
    expect(sub({ qty: 3 })).toBe('×3')
    const both = sub({ qty: 3, detail: '1.2 m' })
    expect(both.startsWith('×3')).toBe(true)
    expect(both.endsWith('1.2 m')).toBe(true)
    expect(both.indexOf('×3')).toBeLessThan(both.indexOf('1.2 m'))
  })

  it('a qty of 1 or none shows only the detail', () => {
    const sub = (over: Record<string, unknown>) => rowSubtitle(ok(list([section('a', [row('r', over)])])).sections[0].rows[0])
    expect(sub({ qty: 1, detail: '1.2 m' })).toBe('1.2 m')
    expect(sub({ detail: '1.2 m' })).toBe('1.2 m')
    expect(sub({ qty: 1 })).toBe('')
    expect(sub({})).toBe('')
  })
})

describe('text that would draw nothing, and huge quantities (review M30)', () => {
  it('a row label that is empty or invisible after cleaning shows the row id', () => {
    const l = ok(list([section('a', [row('r1', { label: '' }), row('r2', { label: ' ​\u0007 ' }), row('r3', { label: 'Side' })])]))
    expect(l.sections[0].rows.map((r) => r.label)).toEqual(['r1', 'r2', 'Side'])
  })

  it('a section title that is empty or invisible after cleaning shows the section id', () => {
    const l = ok(list([section('s1', [], { title: '' }), section('s2', [], { title: '‮ ' })]))
    expect(l.sections.map((s) => s.title)).toEqual(['s1', 's2'])
  })

  it('a qty above 1,000,000 is held at 1,000,000, so the subtitle never uses an exponent', () => {
    const qtyOf = (qty: number) => ok(list([section('a', [row('r', { qty })])])).sections[0].rows[0].qty
    expect(qtyOf(1_000_000)).toBe(1_000_000)
    expect(qtyOf(1_000_001)).toBe(1_000_000)
    expect(qtyOf(1e21)).toBe(1_000_000)
    expect(qtyOf(1e300)).toBe(1_000_000)
    expect(rowSubtitle(ok(list([section('a', [row('r', { qty: 1e300 })])])).sections[0].rows[0])).toBe('×1000000')
  })
})
