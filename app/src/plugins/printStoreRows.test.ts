// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the print store's rows, fields, saved values and the
 * "Drawing pages" box (work package W4-tests; M5-PLAN D16, D18, D24, D26).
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
 * - The "Drawing pages" box returns to on whenever it comes back after being
 *   hidden, and is on again whenever the dialog is reopened.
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

  it('is on, by default, while a checked set is not stopped (pending, ready, empty and unavailable all count)', async () => {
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

  it('is not saved: not in the preferences or in storage, and on again when the dialog reopens', () => {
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

  it('disappears when the last checked set is unchecked, and is on when it comes back', () => {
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
