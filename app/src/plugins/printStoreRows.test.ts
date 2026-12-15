// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the print store's rows, fields, saved values and the
 * "Drawing pages" box (work package W4-tests; M5-PLAN D16, D18, D24, D26),
 * and for the follow-up round (M5-FOLLOWUP-PLAN P7 to P9 store side, P13 to
 * P23): the governing orientation, the amended "Drawing pages" rule and the
 * limits a select choice puts on another option.
 *
 * Choices this file pins where the design is open:
 * - `setOption` is the commit a field makes when it loses focus: it clamps a
 *   number or length to `min`..`max`, turns an empty value (`''` or NaN for
 *   a number) into the default, cuts a text at 1,024 characters, and replaces
 *   a select value that is not a choice by the default.
 * - A field with no `default` starts at: check false, text '', number and
 *   length `min` (else 0), select its first choice.
 * - A saved value whose type or range no longer fits is replaced by the
 *   default (not clamped); a saved value for a field that is gone is not
 *   sent to the plugin.
 * - The "Drawing pages" box returns to its default whenever it comes back
 *   after being hidden, and whenever the dialog is reopened. The default is on,
 *   and off while a checked, not stopped set has `area: "paper"` (P13).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPluginPrintStore, type PluginPrintStore } from './printStore'
import { getPrintPrefs, setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import { deferred, fakeHost, flush, keyOf, ok, setSource, standardHandler, type FakeHost } from './printStoreFake'

const CONFIG = { open: true, paper: { w: 210, h: 297 }, drawing: { x: 12, y: 12, w: 186, h: 250 }, titleBlock: true }
const SET = setSource()
const KEY = keyOf(SET)

beforeEach(() => {
  vi.useFakeTimers()
  localStorage.clear()
  setPrintPrefs(structuredClone(DEFAULT_PRINT_PREFS))
  URL.createObjectURL = vi.fn(() => 'blob:x')
  URL.revokeObjectURL = vi.fn()
})
afterEach(() => {
  vi.useRealTimers()
})

function open(host: FakeHost): PluginPrintStore {
  const store = createPluginPrintStore(host)
  store.configure(CONFIG)
  return store
}
const row = (s: PluginPrintStore, key = KEY) => s.snapshot().rows.find((r) => r.key === key)!
const field = (s: PluginPrintStore, id: string, key = KEY) => row(s, key).fields.find((f) => f.id === id)!
const lastOptions = (host: FakeHost) => host.to('sheet-count').at(-1)!.params.options as Record<string, unknown>

const OPTIONS = [
  { id: 'cols', kind: 'number' as const, label: 'Columns', default: 3, min: 1, max: 9, step: 1 },
  { id: 'gap', kind: 'length' as const, label: 'Gap', default: 0.01, min: 0, max: 0.1, step: 0.001 },
  { id: 'frame', kind: 'check' as const, label: 'Frame', default: true },
  { id: 'note', kind: 'text' as const, label: 'Note', default: 'hi' },
  { id: 'font', kind: 'select' as const, label: 'Font', default: 'serif', choices: [{ value: 'serif', label: 'Serif' }, { value: 'mono', label: 'Mono' }] },
]
const WITH_OPTIONS = setSource({ options: OPTIONS })

describe('D16 rows', () => {
  it('the text is "<label> (<plugin name>)", both through cleanText', () => {
    const host = fakeHost([setSource({ label: '  Part \u0007 Labels\n', pluginName: 'Box​   Tools ' })])
    const store = open(host)
    expect(store.snapshot().rows[0].text).toBe('Part Labels (Box Tools)')
  })

  it('the waiting reason uses the cleaned words as well', async () => {
    const host = fakeHost([setSource({ label: ' A\u0007  B ', pluginName: 'C\n D' })], () => new Promise(() => undefined))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(store.snapshot().blocking).toBe('Waiting for A B from C D')
  })

  it('rows come in the host\'s order and carry the key "<plugin id>/<page id>"', () => {
    const a = setSource({ plugin: 'a.b', id: 'x' })
    const b = setSource({ plugin: 'a.b', id: 'y' })
    const c = setSource({ plugin: 'c.d', id: 'z' })
    const store = open(fakeHost([a, b, c]))
    expect(store.snapshot().rows.map((r) => r.key)).toEqual(['a.b/x', 'a.b/y', 'c.d/z'])
  })

  it('fields appear only while the row is checked and not stopped', async () => {
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    expect(row(store).fields).toEqual([])
    store.setChecked(KEY, true)
    expect(row(store).fields.map((f) => f.id)).toEqual(['cols', 'gap', 'frame', 'note', 'font']) // pending
    await flush()
    expect(row(store).fields).toHaveLength(5) // ready
    store.setChecked(KEY, false)
    expect(row(store).fields).toEqual([])
    store.setChecked(KEY, true)
    host.setSets([setSource({ ...WITH_OPTIONS, state: 'crashed' })])
    expect(row(store).fields).toEqual([])
  })

  it('fields stay while the set is empty or unavailable', async () => {
    const host = fakeHost([WITH_OPTIONS], () => ({ ok: false, why: 'failed' }))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).fields).toHaveLength(5)
  })

  it('a field carries kind, label, value, bounds and choices', () => {
    const store = open(fakeHost([WITH_OPTIONS]))
    store.setChecked(KEY, true)
    expect(field(store, 'cols')).toEqual({ id: 'cols', kind: 'number', label: 'Columns', value: 3, min: 1, max: 9, step: 1 })
    expect(field(store, 'gap')).toMatchObject({ kind: 'length', value: 0.01, min: 0, max: 0.1, step: 0.001 })
    expect(field(store, 'frame')).toMatchObject({ kind: 'check', value: true })
    expect(field(store, 'note')).toMatchObject({ kind: 'text', value: 'hi' })
    expect(field(store, 'font')).toEqual({ id: 'font', kind: 'select', label: 'Font', value: 'serif', choices: [{ value: 'serif', label: 'Serif' }, { value: 'mono', label: 'Mono' }] })
  })

  it('field labels and choice labels are cleaned', () => {
    const set = setSource({ options: [{ id: 'f', kind: 'select', label: ' A\u0007  B ', default: 'a', choices: [{ value: 'a', label: 'X\n Y' }] }] })
    const store = open(fakeHost([set]))
    store.setChecked(KEY, true)
    expect(field(store, 'f').label).toBe('A B')
    expect(field(store, 'f').choices).toEqual([{ value: 'a', label: 'X Y' }])
  })

  it('a field with no default starts at false, empty, the minimum or 0, and the first choice', () => {
    const set = setSource({
      options: [
        { id: 'c', kind: 'check', label: 'C' },
        { id: 't', kind: 'text', label: 'T' },
        { id: 'n', kind: 'number', label: 'N', min: 2, max: 8 },
        { id: 'l', kind: 'length', label: 'L' },
        { id: 's', kind: 'select', label: 'S', choices: [{ value: 'one', label: 'One' }, { value: 'two', label: 'Two' }] },
      ],
    })
    const store = open(fakeHost([set]))
    store.setChecked(KEY, true)
    expect(['c', 't', 'n', 'l', 's'].map((id) => field(store, id).value)).toEqual([false, '', 2, 0, 'one'])
  })

  it('the options the plugin gets are every field with its value', async () => {
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(lastOptions(host)).toEqual({ cols: 3, gap: 0.01, frame: true, note: 'hi', font: 'serif' })
  })
})

describe('D16 a field never holds an invalid value', () => {
  function setup() {
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    return { host, store }
  }

  it.each([
    [999, 9],
    [-5, 1],
    [4, 4],
  ])('number: %j is committed as %j', (typed, kept) => {
    const { store } = setup()
    store.setOption(KEY, 'cols', typed)
    expect(field(store, 'cols').value).toBe(kept)
  })

  it('length: clamped to min and max in meters', () => {
    const { store } = setup()
    store.setOption(KEY, 'gap', 5)
    expect(field(store, 'gap').value).toBe(0.1)
    store.setOption(KEY, 'gap', -1)
    expect(field(store, 'gap').value).toBe(0)
  })

  it.each([[''], [Number.NaN], [Number.POSITIVE_INFINITY]])('number: %j returns to the default', (typed) => {
    const { store } = setup()
    store.setOption(KEY, 'cols', 7)
    store.setOption(KEY, 'cols', typed)
    expect(field(store, 'cols').value).toBe(3)
  })

  it('text: an empty value is the default, a long one is cut at 1,024 characters', () => {
    const { store } = setup()
    store.setOption(KEY, 'note', '')
    expect(field(store, 'note').value).toBe('hi')
    store.setOption(KEY, 'note', 'x'.repeat(2000))
    expect(field(store, 'note').value).toBe('x'.repeat(1024))
  })

  it('select: a value that is not a choice becomes the default', () => {
    const { store } = setup()
    store.setOption(KEY, 'font', 'mono')
    expect(field(store, 'font').value).toBe('mono')
    store.setOption(KEY, 'font', 'comic')
    expect(field(store, 'font').value).toBe('serif')
  })

  it('check: a boolean is kept', () => {
    const { store } = setup()
    store.setOption(KEY, 'frame', false)
    expect(field(store, 'frame').value).toBe(false)
  })

  it('what the plugin is asked is the committed value, never the typed one', async () => {
    const { host, store } = setup()
    await flush()
    store.setOption(KEY, 'cols', 999)
    store.setOption(KEY, 'gap', -3)
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(lastOptions(host)).toMatchObject({ cols: 9, gap: 0 })
  })

  it('an option for a field that does not exist is ignored', () => {
    const { store } = setup()
    store.setOption(KEY, 'nope', 5)
    expect(row(store).fields.map((f) => f.id)).toEqual(['cols', 'gap', 'frame', 'note', 'font'])
    expect(getPrintPrefs().plugins[KEY]?.values.nope).toBeUndefined()
  })
})

describe('D26 saved values', () => {
  it('checking and options are saved in the print preferences under "<plugin id>/<page id>"', () => {
    const store = open(fakeHost([WITH_OPTIONS]))
    store.setChecked(KEY, true)
    store.setOption(KEY, 'cols', 5)
    store.setOption(KEY, 'frame', false)
    expect(getPrintPrefs().plugins[KEY]).toEqual({ on: true, values: expect.objectContaining({ cols: 5, frame: false }) })
    store.setChecked(KEY, false)
    expect(getPrintPrefs().plugins[KEY].on).toBe(false)
    expect(getPrintPrefs().plugins[KEY].values).toMatchObject({ cols: 5 })
  })

  it('a saved check mark and values are in force when the rows are built, and the set is asked on open', async () => {
    setPrintPrefs({ ...getPrintPrefs(), plugins: { [KEY]: { on: true, values: { cols: 7, note: 'saved' } } } })
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    expect(row(store)).toMatchObject({ checked: true })
    await flush()
    expect(lastOptions(host)).toMatchObject({ cols: 7, note: 'saved', frame: true })
  })

  it('a saved value of the wrong type or out of range is replaced by the default', async () => {
    setPrintPrefs({ ...getPrintPrefs(), plugins: { [KEY]: { on: true, values: { cols: 'many', gap: 5, frame: 'yes', note: 4, font: 'comic' } } } })
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    await flush()
    expect(lastOptions(host)).toEqual({ cols: 3, gap: 0.01, frame: true, note: 'hi', font: 'serif' })
    expect(field(store, 'cols').value).toBe(3)
  })

  it('a saved value for a field that no longer exists is not sent', async () => {
    setPrintPrefs({ ...getPrintPrefs(), plugins: { [KEY]: { on: true, values: { old: 1, cols: 2 } } } })
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    open(host)
    await flush()
    expect(Object.keys(lastOptions(host)).sort()).toEqual(['cols', 'font', 'frame', 'gap', 'note'])
  })
})

describe('D18 which plugins have rows', () => {
  it('a plugin turned off or removed has no row; saved values stay in the preferences', async () => {
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    store.setOption(KEY, 'cols', 6)
    await flush()
    host.setSets([])
    expect(store.snapshot().rows).toEqual([])
    expect(store.snapshot().pages).toEqual([])
    expect(store.snapshot().blocking).toBeNull()
    expect(getPrintPrefs().plugins[KEY]).toEqual({ on: true, values: expect.objectContaining({ cols: 6 }) })
  })

  it('a pending set whose plugin is removed no longer blocks, and its late answer is dropped', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], () => hold.promise)
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    host.setSets([])
    expect(store.snapshot().blocking).toBeNull()
    hold.resolve(ok({ pages: 1 }))
    await flush()
    expect(store.snapshot().pages).toEqual([])
  })

  it('the row comes back with its saved check mark and values when the plugin returns', async () => {
    const host = fakeHost([WITH_OPTIONS], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    store.setOption(KEY, 'cols', 6)
    host.setSets([])
    host.setSets([WITH_OPTIONS])
    expect(row(store).checked).toBe(true)
    expect(field(store, 'cols').value).toBe(6)
  })

  it('a row appears with the dialog closed, too', () => {
    const host = fakeHost([])
    const store = createPluginPrintStore(host)
    host.setSets([SET])
    expect(store.snapshot().rows.map((r) => r.key)).toEqual([KEY])
    expect(host.calls).toEqual([])
  })

  it('a new language re-reads labels and asks checked sets again', async () => {
    const host = fakeHost([SET], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    host.calls.length = 0
    host.setSets([setSource({ label: 'Etiketten', pluginName: 'Teilebeschriftung' })], 'language')
    expect(row(store).text).toBe('Etiketten (Teilebeschriftung)')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
  })
})

describe('D24 the "Drawing pages" box', () => {
  const box = (s: PluginPrintStore) => s.snapshot().drawingPagesBox

  it('is hidden with no sets, with unchecked sets, and with the dialog closed', () => {
    const host = fakeHost([SET])
    const store = createPluginPrintStore(host)
    expect(box(store)).toBe('hidden')
    store.configure(CONFIG)
    expect(box(store)).toBe('hidden')
  })

  // P13 replaced D24's "on by default": it now holds only while no set is
  // paper-live. SET is a drawing-area set; the whole-paper cases are below.
  it('is on, by default, while a checked drawing-area set is not stopped (pending, ready, empty and unavailable all count) (P13)', async () => {
    const host = fakeHost([SET], () => ({ ok: false, why: 'failed' }))
    const store = open(host)
    store.setChecked(KEY, true)
    expect(box(store)).toBe('on') // pending
    await flush()
    expect(row(store).status).toContain('could not')
    expect(box(store)).toBe('on') // unavailable
    host.handler = standardHandler(0)
    host.emit('units')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(row(store).status).toBe('No pages')
    expect(box(store)).toBe('on') // empty
  })

  it('setDrawingPages(false) turns it off, true turns it on', () => {
    const store = open(fakeHost([SET]))
    store.setChecked(KEY, true)
    store.setDrawingPages(false)
    expect(box(store)).toBe('off')
    store.setDrawingPages(true)
    expect(box(store)).toBe('on')
  })

  it('is not saved: not in the preferences or in storage, and back to on for a drawing-area set when the dialog reopens (P13)', () => {
    const store = open(fakeHost([SET]))
    store.setChecked(KEY, true)
    const before = JSON.stringify(getPrintPrefs())
    store.setDrawingPages(false)
    expect(JSON.stringify(getPrintPrefs())).toBe(before)
    expect(localStorage.getItem('hew.settings.print') ?? '').not.toMatch(/drawing/i)
    store.configure({ ...CONFIG, open: false })
    store.configure(CONFIG)
    expect(box(store)).toBe('on')
  })

  it('disappears when the last checked drawing-area set is unchecked, and is on when it comes back (P13: D24\'s rules stay)', () => {
    const store = open(fakeHost([SET]))
    store.setChecked(KEY, true)
    store.setDrawingPages(false)
    store.setChecked(KEY, false)
    expect(box(store)).toBe('hidden')
    store.setChecked(KEY, true)
    expect(box(store)).toBe('on')
  })

  it('stays while another set is still checked', () => {
    const other = setSource({ id: 'other' })
    const store = open(fakeHost([SET, other]))
    store.setChecked(KEY, true)
    store.setChecked(keyOf(other), true)
    store.setDrawingPages(false)
    store.setChecked(KEY, false)
    expect(box(store)).toBe('off')
  })

  it('disappears when the last checked set stops, and a stopped set does not count', () => {
    const host = fakeHost([SET])
    const store = open(host)
    store.setChecked(KEY, true)
    store.setDrawingPages(false)
    host.setSets([setSource({ state: 'crashed' })])
    expect(box(store)).toBe('hidden')
    host.setSets([SET])
    expect(box(store)).toBe('on')
  })

  it('a stopped set that is checked does not show the box on its own', () => {
    setPrintPrefs({ ...getPrintPrefs(), plugins: { [KEY]: { on: true, values: {} } } })
    const store = open(fakeHost([setSource({ state: 'blocked' })]))
    expect(row(store).checked).toBe(true)
    expect(box(store)).toBe('hidden')
  })

  it('disappears when the plugin is removed', () => {
    const host = fakeHost([SET])
    const store = open(host)
    store.setChecked(KEY, true)
    host.setSets([])
    expect(box(store)).toBe('hidden')
  })
})

// ---------------------------------------------------------------------------
// M5-FOLLOWUP-PLAN. Sets and helpers.

/** A whole-paper set that declares portrait. */
const LABELS = setSource({ id: 'labels', label: 'Labels', area: 'paper', orientation: 'portrait', count: 'labels-count', page: 'labels-page' })
/** A second whole-paper set, later in order, that declares landscape. */
const WIDE = setSource({ id: 'wide', label: 'Wide labels', area: 'paper', orientation: 'landscape', count: 'wide-count', page: 'wide-page' })
/** A whole-paper set with no `orientation`. */
const PLAIN = setSource({ id: 'plain', label: 'Plain', area: 'paper', count: 'plain-count', page: 'plain-page' })
/** A drawing-area set. */
const DIAGRAM = setSource({ id: 'diagram', label: 'Cutting diagram', count: 'diagram-count', page: 'diagram-page' })

const box = (s: PluginPrintStore) => s.snapshot().drawingPagesBox
const governed = (s: PluginPrintStore) => s.snapshot().orientation
const note = (s: PluginPrintStore, set: { plugin: string; id: string }) => row(s, keyOf(set)).note
const BY_LABELS = 'Labels (Part Labels)'

/** Check marks saved earlier. */
function saveOn(...sets: { plugin: string; id: string }[]) {
  setPrintPrefs({ ...getPrintPrefs(), plugins: Object.fromEntries(sets.map((s) => [keyOf(s), { on: true, values: {} }])) })
}

describe('P7 the governing set', () => {
  it('nothing governs with nothing checked, and no row has a note', () => {
    const store = open(fakeHost([LABELS, WIDE]))
    expect(governed(store)).toBeNull()
    expect(store.snapshot().rows.map((r) => r.note)).toEqual([null, null])
  })

  it('a checked set without orientation, drawing-area or whole-paper, never governs', () => {
    const store = open(fakeHost([PLAIN, DIAGRAM]))
    store.setChecked(keyOf(PLAIN), true)
    store.setChecked(keyOf(DIAGRAM), true)
    expect(governed(store)).toBeNull()
    expect([note(store, PLAIN), note(store, DIAGRAM)]).toEqual([null, null])
  })

  it.each([
    ['portrait', LABELS, BY_LABELS],
    ['landscape', WIDE, 'Wide labels (Part Labels)'],
  ] as const)('checking a set that declares %s governs with it, by the row\'s text; unchecking ends it', (value, set, by) => {
    const store = open(fakeHost([set]))
    store.setChecked(keyOf(set), true)
    expect(governed(store)).toEqual({ value, by })
    expect(note(store, set)).toBeNull()
    store.setChecked(keyOf(set), false)
    expect(governed(store)).toBeNull()
  })

  it('"by" is the cleaned row text', () => {
    const set = setSource({ ...LABELS, label: '  Part \u0007 Labels\n', pluginName: 'Box​   Tools ' })
    const store = open(fakeHost([set]))
    store.setChecked(keyOf(set), true)
    expect(governed(store)).toEqual({ value: 'portrait', by: 'Part Labels (Box Tools)' })
  })

  it('the first declaring set in row order governs, not the one checked first; the other row says so (matrix 587)', () => {
    const store = open(fakeHost([LABELS, WIDE]))
    store.setChecked(keyOf(WIDE), true)
    expect(governed(store)).toEqual({ value: 'landscape', by: 'Wide labels (Part Labels)' })
    store.setChecked(keyOf(LABELS), true)
    expect(governed(store)).toEqual({ value: 'portrait', by: BY_LABELS })
    expect(note(store, WIDE)).toBe('Prints in portrait, set by Labels (Part Labels)')
    expect(note(store, LABELS)).toBeNull()
  })

  it('unchecking the governing set hands over to the next declaring set and drops its note (matrix 584)', () => {
    const store = open(fakeHost([LABELS, WIDE]))
    store.setChecked(keyOf(LABELS), true)
    store.setChecked(keyOf(WIDE), true)
    store.setChecked(keyOf(LABELS), false)
    expect(governed(store)).toEqual({ value: 'landscape', by: 'Wide labels (Part Labels)' })
    expect(note(store, WIDE)).toBeNull()
    expect(note(store, LABELS)).toBeNull()
  })

  it('a note under a landscape governor says landscape', () => {
    const store = open(fakeHost([WIDE, LABELS]))
    store.setChecked(keyOf(WIDE), true)
    store.setChecked(keyOf(LABELS), true)
    expect(note(store, LABELS)).toBe('Prints in landscape, set by Wide labels (Part Labels)')
  })

  it('no note for the same orientation, for a set without one, or for an unchecked set', () => {
    const same = setSource({ ...WIDE, orientation: 'portrait' })
    const store = open(fakeHost([LABELS, same, PLAIN, setSource({ ...WIDE, id: 'off' })]))
    store.setChecked(keyOf(LABELS), true)
    store.setChecked(keyOf(same), true)
    store.setChecked(keyOf(PLAIN), true)
    expect(store.snapshot().rows.map((r) => r.note)).toEqual([null, null, null, null])
  })

  it('a set earlier in order without orientation does not stop a later one governing', () => {
    const store = open(fakeHost([PLAIN, LABELS]))
    store.setChecked(keyOf(PLAIN), true)
    store.setChecked(keyOf(LABELS), true)
    expect(governed(store)).toEqual({ value: 'portrait', by: BY_LABELS })
    expect(note(store, PLAIN)).toBeNull()
  })

  it.each(['crashed', 'blocked'] as const)('a %s set does not govern and has no note; it governs again when it returns (matrix 586)', (state) => {
    const host = fakeHost([LABELS, WIDE])
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setChecked(keyOf(WIDE), true)
    host.setSets([setSource({ ...LABELS, state }), WIDE])
    expect(governed(store)).toEqual({ value: 'landscape', by: 'Wide labels (Part Labels)' })
    expect([note(store, LABELS), note(store, WIDE)]).toEqual([null, null])
    host.setSets([LABELS, setSource({ ...WIDE, state })])
    expect(governed(store)).toEqual({ value: 'portrait', by: BY_LABELS })
    expect(note(store, WIDE)).toBeNull()
    host.setSets([LABELS, WIDE])
    expect(governed(store)).toEqual({ value: 'portrait', by: BY_LABELS })
    expect(note(store, WIDE)).toBe('Prints in portrait, set by Labels (Part Labels)')
  })

  it('a removed or disabled plugin stops governing at once, and governs again when it returns (matrix 586)', () => {
    const host = fakeHost([LABELS])
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    host.setSets([])
    expect(governed(store)).toBeNull()
    host.setSets([LABELS])
    expect(governed(store)).toEqual({ value: 'portrait', by: BY_LABELS })
  })

  it('a new language renames "by" and the note', () => {
    const host = fakeHost([LABELS, WIDE])
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setChecked(keyOf(WIDE), true)
    host.setSets([setSource({ ...LABELS, label: 'Etiketten', pluginName: 'Teile' }), WIDE], 'language')
    expect(governed(store)).toEqual({ value: 'portrait', by: 'Etiketten (Teile)' })
    expect(note(store, WIDE)).toBe('Prints in portrait, set by Etiketten (Teile)')
  })

  it('the paper the store is configured with does not change who governs (matrix 583)', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    store.configure({ ...CONFIG, paper: { w: 297, h: 210 } })
    expect(governed(store)).toEqual({ value: 'portrait', by: BY_LABELS })
  })

  // Guard (P6): the two new manifest fields add no key to what a plugin gets.
  it('count and page get the same keys as before (P6)', async () => {
    const host = fakeHost([LABELS], standardHandler(1))
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    await flush()
    expect(Object.keys(host.to('labels-count')[0].params).sort()).toEqual(['area', 'locale', 'options', 'paper'])
    expect(Object.keys(host.to('labels-page')[0].params).sort()).toEqual(['area', 'index', 'locale', 'options', 'paper'])
  })
})

describe('P8 governing reads only the saved check mark, the state and the manifest', () => {
  it('governs from a saved check mark before the dialog opens, on the first frame, and after it closes', () => {
    saveOn(LABELS)
    const store = createPluginPrintStore(fakeHost([LABELS]))
    const want = { value: 'portrait', by: BY_LABELS }
    expect(governed(store)).toEqual(want)
    store.configure(CONFIG)
    expect(governed(store)).toEqual(want)
    store.configure({ ...CONFIG, open: false })
    expect(governed(store)).toEqual(want)
  })

  it('a set that is pending, has no pages, or is unavailable still governs, and a failed one is not asked again by itself (matrix 585)', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([LABELS], () => hold.promise)
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    const want = { value: 'portrait', by: BY_LABELS }
    expect(governed(store)).toEqual(want) // pending
    hold.resolve(ok({ pages: 0 }))
    await flush()
    expect(row(store, keyOf(LABELS)).status).toBe('No pages')
    expect(governed(store)).toEqual(want)
    host.handler = () => ({ ok: false, why: 'failed' })
    host.emit('units')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(row(store, keyOf(LABELS)).status).toContain('could not')
    expect(governed(store)).toEqual(want)
    host.calls.length = 0
    await vi.advanceTimersByTimeAsync(2000)
    expect(host.calls).toEqual([])
  })
})

describe('P13 to P16 "Drawing pages" with a whole-paper set', () => {
  it.each([
    ['declares an orientation', LABELS],
    ['declares none (P14)', PLAIN],
  ])('checking a whole-paper set that %s starts the box off, with no frame showing it on (matrix 595)', (_n, set) => {
    const store = open(fakeHost([set]))
    const seen: string[] = []
    store.subscribe(() => seen.push(store.snapshot().drawingPagesBox))
    store.setChecked(keyOf(set), true)
    expect(box(store)).toBe('off')
    expect(seen.length).toBeGreaterThan(0)
    expect(seen.filter((b) => b !== 'off')).toEqual([])
  })

  it('a dialog opened with a saved whole-paper check mark is off from the first frame (matrix 591)', async () => {
    saveOn(LABELS)
    const store = createPluginPrintStore(fakeHost([LABELS]))
    const seen: string[] = []
    store.subscribe(() => seen.push(store.snapshot().drawingPagesBox))
    expect(box(store)).toBe('off')
    store.configure(CONFIG)
    expect(box(store)).toBe('off')
    await flush()
    expect(seen.length).toBeGreaterThan(0)
    expect(seen.filter((b) => b !== 'off')).toEqual([])
  })

  it('an unavailable or empty whole-paper set still holds the box off (P15, matrix 597)', async () => {
    const host = fakeHost([LABELS], () => ({ ok: false, why: 'failed' }))
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    await flush()
    expect(row(store, keyOf(LABELS)).status).toContain('could not')
    expect(box(store)).toBe('off')
    host.handler = standardHandler(0)
    host.emit('units')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(row(store, keyOf(LABELS)).status).toBe('No pages')
    expect(box(store)).toBe('off')
  })

  it('the person\'s tick holds while a whole-paper set stays checked, through other changes (matrix 593)', async () => {
    const host = fakeHost([LABELS, PLAIN, DIAGRAM], standardHandler(1))
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setDrawingPages(true)
    expect(box(store)).toBe('on')
    store.setChecked(keyOf(PLAIN), true) // a second paper set
    store.setChecked(keyOf(DIAGRAM), true)
    store.setChecked(keyOf(DIAGRAM), false)
    store.setChecked(keyOf(LABELS), false) // PLAIN is still paper-live
    store.configure({ ...CONFIG, paper: { w: 216, h: 279 } })
    host.emit('units')
    host.setSets([LABELS, PLAIN, DIAGRAM], 'language')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(box(store)).toBe('on')
    store.setDrawingPages(false)
    expect(box(store)).toBe('off')
  })

  it('the tick is forgotten when the dialog closes and when it opens again, and is never saved (P13)', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    const before = JSON.stringify(getPrintPrefs())
    store.setDrawingPages(true)
    expect(box(store)).toBe('on')
    expect(JSON.stringify(getPrintPrefs())).toBe(before)
    store.configure({ ...CONFIG, open: false })
    expect(box(store)).toBe('off')
    store.configure(CONFIG)
    expect(box(store)).toBe('off')
  })

  it.each([true, false])('checking a whole-paper set resets a drawing-area tick of %s to off (P13, matrix 595)', (tick) => {
    const store = open(fakeHost([LABELS, DIAGRAM]))
    store.setChecked(keyOf(DIAGRAM), true)
    store.setDrawingPages(tick)
    store.setChecked(keyOf(LABELS), true)
    expect(box(store)).toBe('off')
  })

  it.each([true, false])('unchecking the last whole-paper set, a drawing-area set still checked, puts the box on whatever the tick was (%s) (matrix 594)', (tick) => {
    const store = open(fakeHost([LABELS, DIAGRAM]))
    store.setChecked(keyOf(DIAGRAM), true)
    store.setChecked(keyOf(LABELS), true)
    store.setDrawingPages(tick)
    store.setChecked(keyOf(LABELS), false)
    expect(box(store)).toBe('on')
  })

  it('unchecking the only checked whole-paper set hides the box, and checking it again starts off', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    store.setDrawingPages(true)
    store.setChecked(keyOf(LABELS), false)
    expect(box(store)).toBe('hidden')
    store.setChecked(keyOf(LABELS), true)
    expect(box(store)).toBe('off')
  })

  it.each([
    ['crashes', [setSource({ ...LABELS, state: 'crashed' }), DIAGRAM]],
    ['is blocked', [setSource({ ...LABELS, state: 'blocked' }), DIAGRAM]],
    ['is disabled or removed', [DIAGRAM]],
  ])('when the only whole-paper set\'s plugin %s the box goes on, and off again with the tick reset when it returns (P16, matrix 596)', (_n, gone) => {
    const host = fakeHost([LABELS, DIAGRAM])
    const store = open(host)
    store.setChecked(keyOf(DIAGRAM), true)
    store.setChecked(keyOf(LABELS), true)
    host.setSets(gone)
    expect(box(store)).toBe('on')
    host.setSets([LABELS, DIAGRAM])
    expect(box(store)).toBe('off')
    store.setDrawingPages(true)
    host.setSets(gone)
    host.setSets([LABELS, DIAGRAM])
    expect(box(store)).toBe('off')
  })

  it('with nothing else checked, a stopped whole-paper set hides the box and returns off (P16)', () => {
    const host = fakeHost([LABELS])
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setDrawingPages(true)
    host.setSets([setSource({ ...LABELS, state: 'crashed' })])
    expect(box(store)).toBe('hidden')
    host.setSets([LABELS])
    expect(box(store)).toBe('off')
  })

  it('a stopped whole-paper set that is checked does not turn a drawing-area box off', () => {
    saveOn(LABELS, DIAGRAM)
    const store = open(fakeHost([setSource({ ...LABELS, state: 'blocked' }), DIAGRAM]))
    expect(box(store)).toBe('on')
  })
})

// ---------------------------------------------------------------------------
// M5-CUTLIST-PLAN C1 to C4, C9: the "Cut list page" box with a whole-paper set.

const cutBox = (s: PluginPrintStore) => s.snapshot().cutListBox

describe('C1 to C4 "Cut list page" with a whole-paper set', () => {
  it('is saved with nothing checked, and with only a drawing-area set checked (matrix 360, 361)', () => {
    const store = open(fakeHost([LABELS, DIAGRAM]))
    expect(cutBox(store)).toBe('saved')
    store.setChecked(keyOf(DIAGRAM), true)
    expect(cutBox(store)).toBe('saved')
  })

  it.each([
    ['declares an orientation', LABELS],
    ['declares none', PLAIN],
  ])('checking a whole-paper set that %s starts the box off, with no frame showing another value (C3)', (_n, set) => {
    const store = open(fakeHost([set]))
    const seen: string[] = []
    store.subscribe(() => seen.push(cutBox(store)))
    store.setChecked(keyOf(set), true)
    expect(cutBox(store)).toBe('off')
    expect(seen.length).toBeGreaterThan(0)
    expect(seen.filter((b) => b !== 'off')).toEqual([])
  })

  it('a dialog opened with a saved whole-paper check mark is off from the first frame (C3)', async () => {
    saveOn(LABELS)
    const store = createPluginPrintStore(fakeHost([LABELS]))
    const seen: string[] = []
    store.subscribe(() => seen.push(cutBox(store)))
    expect(cutBox(store)).toBe('off')
    store.configure(CONFIG)
    expect(cutBox(store)).toBe('off')
    await flush()
    expect(seen.length).toBeGreaterThan(0)
    expect(seen.filter((b) => b !== 'off')).toEqual([])
  })

  it('setCutListPage turns the box on and off, notifies, and saves nothing (C4, C8)', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    const before = JSON.stringify(getPrintPrefs())
    const fn = vi.fn()
    store.subscribe(fn)
    store.setCutListPage(true)
    expect(cutBox(store)).toBe('on')
    expect(fn).toHaveBeenCalled()
    expect(JSON.stringify(getPrintPrefs())).toBe(before)
    store.setCutListPage(false)
    expect(cutBox(store)).toBe('off')
    expect(JSON.stringify(getPrintPrefs())).toBe(before)
  })

  it('setCutListPage does nothing when no set is paper-live, and leaves no choice behind (C4)', () => {
    const store = open(fakeHost([LABELS, DIAGRAM]))
    const fn = vi.fn()
    store.subscribe(fn)
    store.setCutListPage(true)
    expect(cutBox(store)).toBe('saved')
    store.setChecked(keyOf(DIAGRAM), true)
    store.setCutListPage(true)
    expect(cutBox(store)).toBe('saved')
    store.setChecked(keyOf(LABELS), true)
    expect(cutBox(store)).toBe('off')
    // the last whole-paper set is unchecked, then a late click lands
    store.setChecked(keyOf(LABELS), false)
    store.setCutListPage(true)
    store.setChecked(keyOf(LABELS), true)
    expect(cutBox(store)).toBe('off')
  })

  it('the tick and the "Drawing pages" tick are independent (matrix 367)', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    store.setDrawingPages(true)
    expect(cutBox(store)).toBe('on')
    expect(box(store)).toBe('on')
    store.setDrawingPages(false)
    expect(cutBox(store)).toBe('on')
    store.setCutListPage(false)
    store.setDrawingPages(true)
    expect(cutBox(store)).toBe('off')
    expect(box(store)).toBe('on')
  })

  it('the tick holds while a whole-paper set stays checked, through other changes (matrix 368)', async () => {
    const host = fakeHost([LABELS, PLAIN, DIAGRAM], standardHandler(1))
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    store.setChecked(keyOf(PLAIN), true) // a second paper set
    store.setChecked(keyOf(DIAGRAM), true)
    store.setChecked(keyOf(DIAGRAM), false)
    store.setChecked(keyOf(LABELS), false) // PLAIN is still paper-live
    store.configure({ ...CONFIG, paper: { w: 216, h: 279 } })
    host.emit('units')
    host.setSets([LABELS, PLAIN, DIAGRAM], 'language')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(cutBox(store)).toBe('on')
  })

  it('the tick is forgotten when the dialog closes and when it opens again, and is never saved (C2, C8)', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    store.configure({ ...CONFIG, open: false })
    expect(cutBox(store)).toBe('off')
    store.configure(CONFIG)
    expect(cutBox(store)).toBe('off')
  })

  it('opening the dialog forgets a tick made while it was closed (C2)', () => {
    const store = createPluginPrintStore(fakeHost([LABELS]))
    store.configure({ ...CONFIG, open: false })
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    store.configure(CONFIG)
    expect(cutBox(store)).toBe('off')
  })

  it('unchecking the last whole-paper set gives saved back, with the tick forgotten (matrix 369)', () => {
    const store = open(fakeHost([LABELS, DIAGRAM]))
    store.setChecked(keyOf(DIAGRAM), true)
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    store.setChecked(keyOf(LABELS), false)
    expect(cutBox(store)).toBe('saved')
    store.setChecked(keyOf(LABELS), true)
    expect(cutBox(store)).toBe('off')
  })

  it('unchecking the only checked set gives saved, and checking it again starts off', () => {
    const store = open(fakeHost([LABELS]))
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    store.setChecked(keyOf(LABELS), false)
    expect(cutBox(store)).toBe('saved')
    store.setChecked(keyOf(LABELS), true)
    expect(cutBox(store)).toBe('off')
  })

  it('a tick made with only a drawing-area set does not leak into a later whole-paper check (C2, matrix 370)', () => {
    const store = open(fakeHost([LABELS, DIAGRAM]))
    store.setChecked(keyOf(DIAGRAM), true)
    store.setCutListPage(true)
    expect(cutBox(store)).toBe('saved')
    store.setChecked(keyOf(LABELS), true)
    expect(cutBox(store)).toBe('off')
  })

  it.each([
    ['crashes', [setSource({ ...LABELS, state: 'crashed' }), DIAGRAM]],
    ['is blocked', [setSource({ ...LABELS, state: 'blocked' }), DIAGRAM]],
    ['is disabled or removed', [DIAGRAM]],
  ])('when the only whole-paper set\'s plugin %s the box shows saved, and off again with the tick reset when it returns (C9, matrix 372)', (_n, gone) => {
    const host = fakeHost([LABELS, DIAGRAM])
    const store = open(host)
    store.setChecked(keyOf(DIAGRAM), true)
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    host.setSets(gone)
    expect(cutBox(store)).toBe('saved')
    host.setSets([LABELS, DIAGRAM])
    expect(cutBox(store)).toBe('off')
    store.setCutListPage(true)
    host.setSets(gone)
    host.setSets([LABELS, DIAGRAM])
    expect(cutBox(store)).toBe('off')
  })

  it('with nothing else checked, a stopped whole-paper set gives saved and returns off (C9)', () => {
    const host = fakeHost([LABELS])
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setCutListPage(true)
    host.setSets([setSource({ ...LABELS, state: 'crashed' })])
    expect(cutBox(store)).toBe('saved')
    host.setSets([LABELS])
    expect(cutBox(store)).toBe('off')
  })

  it('with two whole-paper sets checked, one stopping keeps the tick (C9, matrix 382)', () => {
    const host = fakeHost([LABELS, PLAIN])
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    store.setChecked(keyOf(PLAIN), true)
    store.setCutListPage(true)
    host.setSets([setSource({ ...LABELS, state: 'crashed' }), PLAIN])
    expect(cutBox(store)).toBe('on')
    host.setSets([LABELS, PLAIN])
    expect(cutBox(store)).toBe('on')
  })

  it('an unavailable or empty whole-paper set still holds the rule in force, tick included (P15, matrix 373)', async () => {
    const host = fakeHost([LABELS], () => ({ ok: false, why: 'failed' }))
    const store = open(host)
    store.setChecked(keyOf(LABELS), true)
    await flush()
    expect(row(store, keyOf(LABELS)).status).toContain('could not')
    expect(cutBox(store)).toBe('off')
    store.setCutListPage(true)
    host.handler = standardHandler(0)
    host.emit('units')
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(row(store, keyOf(LABELS)).status).toBe('No pages')
    expect(cutBox(store)).toBe('on')
  })

  it('a stopped whole-paper set that is checked does not hold the cut list off while a drawing-area set is checked', () => {
    saveOn(LABELS, DIAGRAM)
    const store = open(fakeHost([setSource({ ...LABELS, state: 'blocked' }), DIAGRAM]))
    expect(cutBox(store)).toBe('saved')
  })
})

// ---------------------------------------------------------------------------
// P18 to P23: a select choice limits another option.

const START = { id: 'start', kind: 'number' as const, label: 'Start', default: 1, min: 1, max: 24, step: 1 }
const COLUMNS = {
  id: 'columns',
  kind: 'select' as const,
  label: 'Columns',
  default: '3',
  choices: [
    { value: '2', label: 'Two', limits: { start: { max: 16 } } },
    { value: '3', label: 'Three' },
  ],
}
const LIMITED = setSource({ options: [COLUMNS, START] })

describe('P18 to P23 limits on a select choice', () => {
  const stored = (id: string) => getPrintPrefs().plugins[KEY]?.values[id]
  const save = (values: Record<string, boolean | string | number>) => setPrintPrefs({ ...getPrintPrefs(), plugins: { [KEY]: { on: true, values } } })
  async function started(set = LIMITED) {
    const host = fakeHost([set], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    return { host, store }
  }
  async function settle() {
    await vi.advanceTimersByTimeAsync(300)
    await flush()
  }
  const sent = (host: FakeHost, id: string) => lastOptions(host)[id]

  it('the field shows the effective range: static under one choice, narrowed under the other, step untouched (P21, P23)', async () => {
    const { store } = await started()
    expect(field(store, 'start')).toMatchObject({ min: 1, max: 24, step: 1 })
    store.setOption(KEY, 'columns', '2')
    expect(field(store, 'start')).toMatchObject({ min: 1, max: 16, step: 1 })
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start')).toMatchObject({ min: 1, max: 24 })
  })

  it('a limit reaches optionsOf: count and page get the clamped value, and the stored one is kept (P19, P22, matrix 599, 600)', async () => {
    save({ columns: '3', start: 20 })
    const { host, store } = await started()
    expect(sent(host, 'start')).toBe(20)
    host.calls.length = 0
    store.setOption(KEY, 'columns', '2')
    expect(field(store, 'start').value).toBe(16)
    expect(row(store).status).toBe('Getting pages…')
    await settle()
    expect(host.calls.map((c) => c.command)).toEqual(['sheet-count', 'sheet-page'])
    expect(host.calls.map((c) => (c.params.options as { start: number }).start)).toEqual([16, 16])
    expect(stored('start')).toBe(20)
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start').value).toBe(20)
    await settle()
    expect(sent(host, 'start')).toBe(20)
  })

  it('a saved value over the limit is clamped on the first ask, and not rewritten (P19)', async () => {
    save({ columns: '2', start: 20 })
    const { host, store } = await started()
    expect(sent(host, 'start')).toBe(16)
    expect(field(store, 'start').value).toBe(16)
    expect(stored('start')).toBe(20)
  })

  it('the default is clamped too, with nothing saved or with a saved value outside the static range (P19)', async () => {
    const set = setSource({ options: [COLUMNS, { ...START, default: 22 }] })
    save({ columns: '2' })
    const { host, store } = await started(set)
    expect(sent(host, 'start')).toBe(16)
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start').value).toBe(22)
    store.configure({ ...CONFIG, open: false })
    save({ columns: '2', start: 999 })
    store.configure(CONFIG)
    await flush()
    expect(sent(host, 'start')).toBe(16)
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start').value).toBe(22)
  })

  it('a typed number is clamped to the effective range and stored clamped (P20, matrix 601)', async () => {
    const { host, store } = await started()
    store.setOption(KEY, 'columns', '2')
    store.setOption(KEY, 'start', 99)
    expect(field(store, 'start').value).toBe(16)
    expect(stored('start')).toBe(16)
    await settle()
    expect(sent(host, 'start')).toBe(16)
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start').value).toBe(16)
  })

  it.each([[''], [Number.NaN]])('a field cleared to %j stores the default and reads clamped (P20, matrix 602)', async (typed) => {
    const { store } = await started(setSource({ options: [COLUMNS, { ...START, default: 20 }] }))
    store.setOption(KEY, 'columns', '2')
    store.setOption(KEY, 'start', typed)
    expect(stored('start')).toBe(20)
    expect(field(store, 'start').value).toBe(16)
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start').value).toBe(20)
  })

  it('a min limit raises the value read and typed; each side replaces only its own bound (P18, P20)', async () => {
    const select = { ...COLUMNS, choices: [{ value: '2', label: 'Two', limits: { start: { min: 5 } } }, { value: '3', label: 'Three', limits: { start: { min: 3, max: 10 } } }] }
    const { host, store } = await started(setSource({ options: [select, START] }))
    expect(field(store, 'start')).toMatchObject({ min: 3, max: 10, value: 3 })
    expect(sent(host, 'start')).toBe(3)
    store.setOption(KEY, 'columns', '2')
    expect(field(store, 'start')).toMatchObject({ min: 5, max: 24, value: 5 })
    store.setOption(KEY, 'start', 2)
    expect(stored('start')).toBe(5)
  })

  it('a length is limited in meters, and a target with no static bounds takes the limit\'s (P2, P18)', async () => {
    const select = { ...COLUMNS, default: '2', choices: [{ value: '2', label: 'Two', limits: { gap: { max: 0.005 }, free: { min: 2 } } }, { value: '3', label: 'Three' }] }
    const gap = { id: 'gap', kind: 'length' as const, label: 'Gap', default: 0.01, min: 0, max: 0.1 }
    const free = { id: 'free', kind: 'number' as const, label: 'Free' }
    const { host, store } = await started(setSource({ options: [select, gap, free] }))
    expect(field(store, 'gap')).toMatchObject({ value: 0.005, min: 0, max: 0.005 })
    expect(field(store, 'free')).toMatchObject({ value: 2, min: 2 })
    expect(field(store, 'free')).not.toHaveProperty('max')
    expect(lastOptions(host)).toMatchObject({ gap: 0.005, free: 2 })
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'gap')).toMatchObject({ value: 0.01, min: 0, max: 0.1 })
    expect(field(store, 'free')).not.toHaveProperty('min')
    expect(field(store, 'free').value).toBe(0)
  })

  // The host sends a bound the manifest leaves out as null, not absent.
  it('a null bound in a limit leaves the static one in force (P2, P18)', async () => {
    const select = { ...COLUMNS, default: '2', choices: [{ value: '2', label: 'Two', limits: { start: { min: null, max: 16 } } }, { value: '3', label: 'Three', limits: { start: { min: 5, max: null } } }] }
    const { store } = await started(setSource({ options: [select, START] }))
    expect(field(store, 'start')).toMatchObject({ min: 1, max: 16 })
    store.setOption(KEY, 'columns', '3')
    expect(field(store, 'start')).toMatchObject({ min: 5, max: 24, value: 5 })
  })

  it('the limit holds when the target comes before the select', async () => {
    save({ columns: '2', start: 20 })
    const { host, store } = await started(setSource({ options: [START, COLUMNS] }))
    expect(sent(host, 'start')).toBe(16)
    expect(field(store, 'start')).toMatchObject({ value: 16, max: 16 })
  })

  it('a saved select value that is no longer a choice falls to the default, and the limits follow it (P18, matrix 603)', async () => {
    save({ columns: '4', start: 20 })
    const { host, store } = await started(setSource({ options: [{ ...COLUMNS, default: '2' }, START] }))
    expect(field(store, 'columns').value).toBe('2')
    expect(field(store, 'start')).toMatchObject({ value: 16, max: 16 })
    expect(sent(host, 'start')).toBe(16)
  })

  it('one set\'s limits do not reach another set with the same option ids', async () => {
    const other = setSource({ id: 'other', options: [{ ...COLUMNS, choices: [{ value: '2', label: 'Two' }, { value: '3', label: 'Three' }] }, START], count: 'o-count', page: 'o-page' })
    const host = fakeHost([LIMITED, other], standardHandler(1))
    save({ columns: '2', start: 20 })
    const store = open(host)
    store.setChecked(keyOf(other), true)
    store.setOption(keyOf(other), 'columns', '2')
    store.setOption(keyOf(other), 'start', 20)
    expect(field(store, 'start', keyOf(other))).toMatchObject({ value: 20, max: 24 })
    expect(field(store, 'start')).toMatchObject({ value: 16, max: 16 })
  })
})
