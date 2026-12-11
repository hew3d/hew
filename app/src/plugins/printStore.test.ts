// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the print store's state machine (work package
 * W4-tests; docs/design/plugins/impl/M5-PLAN.md D15, D17, D6, D19 limits,
 * section 5).
 *
 * The store is `createPluginPrintStore(host)` in `printStore.ts`, built on an
 * injected `PrintHostFacade` (see `test/printStoreFake.ts` and the report):
 * the tests need no realm. Choices this file pins where the design is open:
 * - Opening the dialog, or checking a set, asks at once; the 300 ms
 *   debounce is for CHANGES. A changed set is pending at once.
 * - Page numbers in console lines are 0-based, as the plugin's `index` is.
 * - A stopped row cannot be checked or unchecked (it is disabled); it keeps
 *   the check mark saved before, which these tests put in the preferences.
 * - A failed call writes nothing from the store (the host's `callCommand`
 *   already wrote its line, D4); the store writes a line for the limits it
 *   checks itself (count, `checkPage`, PNG decode).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { checkPage } from './printItems'
import { createPluginPrintStore, type PluginPrintStore } from './printStore'
import { getPrintPrefs, setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import { PLUGIN, PNG_1X1, deferred, fail, fakeHost, flush, keyOf, LINE_PAGE, ok, setSource, standardHandler, type Call, type FakeHost } from './printStoreFake'

const PAPER = { w: 210, h: 297 }
const DRAWING = { x: 12, y: 12, w: 186, h: 250 }
const CONFIG = { open: true, paper: PAPER, drawing: DRAWING, titleBlock: true }

const SET = setSource()
const KEY = keyOf(SET)

let urls = 0
let revoked: string[] = []

beforeEach(() => {
  vi.useFakeTimers()
  localStorage.clear()
  setPrintPrefs(structuredClone(DEFAULT_PRINT_PREFS))
  urls = 0
  revoked = []
  URL.createObjectURL = vi.fn(() => `blob:plugin-${urls++}`)
  URL.revokeObjectURL = vi.fn((u: string) => void revoked.push(u))
})
afterEach(() => {
  vi.useRealTimers()
})

function open(host: FakeHost, extra: Partial<typeof CONFIG> = {}): PluginPrintStore {
  const store = createPluginPrintStore(host)
  store.configure({ ...CONFIG, ...extra })
  return store
}

/** A check mark saved earlier, as a stopped row keeps it. */
const saveChecked = (key = KEY) => setPrintPrefs({ ...getPrintPrefs(), plugins: { [key]: { on: true, values: {} } } })

const row = (s: PluginPrintStore, key = KEY) => s.snapshot().rows.find((r) => r.key === key)!

describe('D15 state table', () => {
  it('a set that is not checked is not asked and shows no state', async () => {
    const host = fakeHost([SET])
    const store = open(host)
    await flush()
    expect(host.calls).toEqual([])
    expect(row(store)).toMatchObject({ checked: false, status: '', spinner: false, disabled: false, title: null })
    expect(store.snapshot().blocking).toBeNull()
  })

  it('nothing is asked while the dialog is closed, and checking is remembered', async () => {
    const host = fakeHost([SET])
    const store = createPluginPrintStore(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.calls).toEqual([])
    store.configure(CONFIG)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
  })

  it('pending: spinner, "Getting pages…", and the waiting reason that blocks Print', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], () => hold.promise)
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store)).toMatchObject({ checked: true, status: 'Getting pages…', spinner: true, disabled: false })
    expect(store.snapshot().blocking).toBe('Waiting for Labels from Part Labels')
    expect(store.snapshot().pages).toEqual([])
    hold.resolve(ok({ pages: 0 }))
    await flush()
    expect(store.snapshot().blocking).toBeNull()
  })

  it('a pending set stays pending until count and EVERY page have answered', async () => {
    const page0 = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 2 }) : c.params.index === 0 ? page0.promise : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Getting pages…')
    page0.resolve(ok(LINE_PAGE))
    await flush()
    expect(row(store)).toMatchObject({ status: '2 pages', spinner: false })
  })

  it('ready with n pages: "n pages", no block, the pages in order', async () => {
    const host = fakeHost([SET], standardHandler(3))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('3 pages')
    expect(store.snapshot().blocking).toBeNull()
    const pages = store.snapshot().pages
    expect(pages).toHaveLength(3)
    expect(pages[0]).toMatchObject({ area: 'drawing', images: [], rgb: [] })
    expect(pages[0].items[0]).toMatchObject({ kind: 'line', role: 'plugin' })
  })

  it('ready with one page says "1 page"', async () => {
    const host = fakeHost([SET], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('1 page')
  })

  it('ready with no pages: "No pages", no block, no pages', async () => {
    const host = fakeHost([SET], standardHandler(0))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store)).toMatchObject({ status: 'No pages', spinner: false })
    expect(store.snapshot().blocking).toBeNull()
    expect(store.snapshot().pages).toEqual([])
    expect(host.to('sheet-page')).toEqual([])
  })

  it('unavailable: a failed count says so, does not block, adds no pages', async () => {
    const host = fakeHost([SET], () => fail('failed'))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store)).toMatchObject({ status: 'Part Labels could not make these pages', spinner: false })
    expect(store.snapshot().blocking).toBeNull()
    expect(store.snapshot().pages).toEqual([])
  })

  it.each(['unavailable', 'not_read_only'] as const)('unavailable: a call that answers %s is unavailable too', async (why) => {
    const host = fakeHost([SET], () => fail(why))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
  })

  it('one failed page makes the whole set unavailable and discards its other pages; later pages are not asked', async () => {
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 3 }) : c.params.index === 1 ? fail('failed') : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().pages).toEqual([])
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0, 1])
  })

  it('a failed set does not hold back another set', async () => {
    const other = setSource({ id: 'other', label: 'Tags', count: 'o-count', page: 'o-page' })
    const host = fakeHost([SET, other], (c) => (c.command.startsWith('sheet') ? fail('failed') : c.command === 'o-count' ? ok({ pages: 1 }) : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    store.setChecked(keyOf(other), true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(row(store, keyOf(other)).status).toBe('1 page')
    expect(store.snapshot().pages).toHaveLength(1)
  })

  it('stopped (crashed): row disabled with the existing title, check mark kept, no fields, not asked, no block', async () => {
    saveChecked()
    const host = fakeHost([setSource({ state: 'crashed', options: [{ id: 'n', kind: 'check', label: 'X' }] })])
    const store = open(host)
    await flush()
    expect(row(store)).toMatchObject({ checked: true, disabled: true, title: 'This plugin stopped working', fields: [] })
    expect(host.calls).toEqual([])
    expect(store.snapshot().blocking).toBeNull()
    expect(store.snapshot().pages).toEqual([])
  })

  it('stopped (blocked): the other existing title', async () => {
    saveChecked()
    const host = fakeHost([setSource({ state: 'blocked' })])
    const store = open(host)
    expect(row(store)).toMatchObject({ disabled: true, title: 'This plugin is blocked and cannot run now' })
  })

  it('a ready set whose plugin stops: pages leave, row disabled', async () => {
    const host = fakeHost([SET], standardHandler(2))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(store.snapshot().pages).toHaveLength(2)
    host.setSets([setSource({ state: 'crashed' })])
    expect(store.snapshot().pages).toEqual([])
    expect(row(store)).toMatchObject({ disabled: true, checked: true })
  })

  it('a pending set whose plugin stops: no longer blocks', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], () => hold.promise)
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    host.setSets([setSource({ state: 'crashed' })])
    expect(store.snapshot().blocking).toBeNull()
    hold.resolve(ok({ pages: 4 }))
    await flush()
    expect(store.snapshot().pages).toEqual([])
    expect(host.to('sheet-page')).toEqual([])
  })

  it('returning from stopped: enabled again, check mark kept, asked again (after the debounce)', async () => {
    saveChecked()
    const host = fakeHost([setSource({ state: 'crashed' })], standardHandler(1))
    const store = open(host)
    await flush()
    host.setSets([SET])
    expect(row(store)).toMatchObject({ disabled: false, title: null, checked: true, status: 'Getting pages…' })
    await vi.advanceTimersByTimeAsync(299)
    expect(host.calls).toEqual([])
    await vi.advanceTimersByTimeAsync(1)
    await flush()
    expect(row(store).status).toBe('1 page')
  })

  it('unchecking drops the set\'s pages and its pending answer', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], () => hold.promise)
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.setChecked(KEY, false)
    hold.resolve(ok({ pages: 2 }))
    await flush()
    expect(store.snapshot().pages).toEqual([])
    expect(store.snapshot().blocking).toBeNull()
    expect(host.to('sheet-page')).toEqual([])
  })

  it('closing: answers that arrive later are dropped, nothing more is asked, no block remains', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? hold.promise : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.configure({ ...CONFIG, open: false })
    expect(store.snapshot().blocking).toBeNull()
    hold.resolve(ok({ pages: 3 }))
    await flush()
    expect(host.to('sheet-page')).toEqual([])
    expect(store.snapshot().pages).toEqual([])
    expect(host.hostConsole).not.toHaveBeenCalled()
  })

  it('reopening asks again from the saved check mark', async () => {
    const host = fakeHost([SET], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.configure({ ...CONFIG, open: false })
    store.configure(CONFIG)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(2)
    expect(row(store).status).toBe('1 page')
  })
})

describe('what the plugin is asked (D13)', () => {
  it('count gets paper, area, options and locale; page adds the 0-based index', async () => {
    const host = fakeHost([setSource({ options: [{ id: 'cols', kind: 'number', label: 'Columns', default: 3, min: 1, max: 9 }, { id: 'frame', kind: 'check', label: 'Frame', default: true }] })], standardHandler(2))
    host.locale.mockReturnValue('de')
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    const base = { paper: PAPER, area: DRAWING, options: { cols: 3, frame: true }, locale: 'de' }
    expect(host.to('sheet-count')[0]).toMatchObject({ plugin: PLUGIN, params: base })
    expect(host.to('sheet-page').map((c) => c.params)).toEqual([{ ...base, index: 0 }, { ...base, index: 1 }])
  })

  it('area "paper" gets the whole sheet from the top-left', async () => {
    const host = fakeHost([setSource({ area: 'paper' })], standardHandler(1))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.to('sheet-count')[0].params.area).toEqual({ x: 0, y: 0, w: 210, h: 297 })
    expect(store.snapshot().pages[0].area).toBe('paper')
  })

  it('sets are asked in parallel; the pages of one set one at a time, in index order', async () => {
    const other = setSource({ id: 'other', count: 'o-count', page: 'o-page' })
    const gates: Record<string, ReturnType<typeof deferred<ReturnType<typeof ok>>>> = {}
    const gate = (k: string) => (gates[k] ??= deferred())
    const host = fakeHost([SET, other], async (c) => {
      if (c.command.endsWith('-count')) return gate(c.command).promise
      return gate(`${c.command}#${c.params.index}`).promise
    })
    const store = open(host)
    store.setChecked(KEY, true)
    store.setChecked(keyOf(other), true)
    await flush()
    // Both counts are out before either has answered.
    expect(host.calls.map((c) => c.command)).toEqual(['sheet-count', 'o-count'])
    gate('sheet-count').resolve(ok({ pages: 3 }))
    await flush()
    // Only page 0 of the first set; nothing ran ahead.
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0])
    gate('sheet-page#0').resolve(ok(LINE_PAGE))
    await flush()
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0, 1])
    gate('o-count').resolve(ok({ pages: 1 }))
    await flush()
    expect(host.to('o-page').map((c) => c.params.index)).toEqual([0])
  })

  it('the waiting reason names the first pending set in row order', async () => {
    const other = setSource({ id: 'other', label: 'Tags', count: 'o-count', page: 'o-page' })
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET, other], () => hold.promise)
    const store = open(host)
    store.setChecked(keyOf(other), true)
    store.setChecked(KEY, true)
    await flush()
    expect(store.snapshot().blocking).toBe('Waiting for Labels from Part Labels')
    host.handler = () => ok({ pages: 0 })
    hold.resolve(ok({ pages: 0 }))
    await flush()
    expect(store.snapshot().blocking).toBeNull()
  })

  it('ready pages of several sets come out in row order, whatever order the answers came in', async () => {
    const a = setSource({ id: 'a', count: 'a-count', page: 'a-page' })
    const b = setSource({ id: 'b', count: 'b-count', page: 'b-page' })
    const slowA = deferred<ReturnType<typeof ok>>()
    const mark = (n: number) => ({ items: [{ kind: 'text', x: n, y: 5, size: 3, text: `p${n}` }] })
    const host = fakeHost([a, b], (c) => {
      if (c.command === 'a-count') return slowA.promise
      if (c.command === 'b-count') return ok({ pages: 1 })
      return ok(c.command === 'a-page' ? mark(1) : mark(2))
    })
    const store = open(host)
    store.setChecked(keyOf(a), true)
    store.setChecked(keyOf(b), true)
    await flush()
    slowA.resolve(ok({ pages: 1 }))
    await flush()
    const texts = store.snapshot().pages.map((p) => (p.items[0] as { text: string }).text)
    expect(texts).toEqual(['p1', 'p2'])
  })
})

describe('D6: a held document is "not yet"', () => {
  it('busy keeps the set pending and asks the same call again every 500 ms', async () => {
    let n = 0
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' && ++n < 4 ? fail('busy') : c.command === 'sheet-count' ? ok({ pages: 0 }) : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
    expect(row(store).status).toBe('Getting pages…')
    await vi.advanceTimersByTimeAsync(499)
    expect(host.to('sheet-count')).toHaveLength(1)
    await vi.advanceTimersByTimeAsync(1)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(2)
    await vi.advanceTimersByTimeAsync(500)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(3)
    await vi.advanceTimersByTimeAsync(500)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(4)
    expect(row(store).status).toBe('No pages')
    // Answered: no more retries.
    await vi.advanceTimersByTimeAsync(5000)
    expect(host.to('sheet-count')).toHaveLength(4)
  })

  it('busy on a page retries that page, not the count', async () => {
    let tries = 0
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 2 }) : c.params.index === 1 && ++tries === 1 ? fail('busy') : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0, 1])
    await vi.advanceTimersByTimeAsync(500)
    await flush()
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0, 1, 1])
    expect(host.to('sheet-count')).toHaveLength(1)
    expect(row(store).status).toBe('2 pages')
  })

  it('busy is never unavailable, however long it lasts, and writes no console line', async () => {
    const host = fakeHost([SET], () => fail('busy'))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    await vi.advanceTimersByTimeAsync(60_000)
    await flush()
    expect(row(store).status).toBe('Getting pages…')
    expect(host.hostConsole).not.toHaveBeenCalled()
  })

  it('closing stops the retries', async () => {
    const host = fakeHost([SET], () => fail('busy'))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.configure({ ...CONFIG, open: false })
    const before = host.calls.length
    await vi.advanceTimersByTimeAsync(10_000)
    expect(host.calls).toHaveLength(before)
  })

  it('a change while busy makes the old retry stale: only the new generation is asked', async () => {
    const host = fakeHost([setSource({ options: [{ id: 'n', kind: 'number', label: 'N', default: 1, min: 0, max: 99 }] })], () => fail('busy'))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.setOption(KEY, 'n', 5)
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    const last = host.calls[host.calls.length - 1]
    expect((last.params.options as { n: number }).n).toBe(5)
    host.calls.length = 0
    await vi.advanceTimersByTimeAsync(500)
    await flush()
    expect(host.calls.every((c) => (c.params.options as { n: number }).n === 5)).toBe(true)
    expect(host.calls).toHaveLength(1)
  })
})

describe('D17: asking again', () => {
  const NUM = setSource({ options: [{ id: 'n', kind: 'number', label: 'N', default: 1, min: 0, max: 99 }] })

  async function ready(host: FakeHost): Promise<PluginPrintStore> {
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    host.calls.length = 0
    return store
  }

  it('an option change makes the set pending at once and asks once, 300 ms later', async () => {
    const host = fakeHost([NUM], standardHandler(1))
    const store = await ready(host)
    store.setOption(KEY, 'n', 4)
    expect(row(store)).toMatchObject({ status: 'Getting pages…', spinner: true })
    expect(store.snapshot().blocking).toBe('Waiting for Labels from Part Labels')
    await vi.advanceTimersByTimeAsync(299)
    expect(host.calls).toEqual([])
    await vi.advanceTimersByTimeAsync(1)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
    expect((host.to('sheet-count')[0].params.options as { n: number }).n).toBe(4)
    expect(row(store).status).toBe('1 page')
  })

  it('changes within the window are one ask, and each change restarts the window', async () => {
    const host = fakeHost([NUM], standardHandler(1))
    const store = await ready(host)
    store.setOption(KEY, 'n', 2)
    await vi.advanceTimersByTimeAsync(200)
    store.setOption(KEY, 'n', 3)
    await vi.advanceTimersByTimeAsync(200)
    expect(host.calls).toEqual([])
    await vi.advanceTimersByTimeAsync(100)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
    expect((host.to('sheet-count')[0].params.options as { n: number }).n).toBe(3)
  })

  const triggers: [string, (store: PluginPrintStore, host: FakeHost) => void][] = [
    ['paper', (s) => s.configure({ ...CONFIG, paper: { w: 216, h: 279 } })],
    ['orientation', (s) => s.configure({ ...CONFIG, paper: { w: 297, h: 210 } })],
    ['margin', (s) => s.configure({ ...CONFIG, drawing: { x: 6, y: 6, w: 198, h: 262 } })],
    ['title block', (s) => s.configure({ ...CONFIG, titleBlock: false })],
    ['units', (_s, h) => h.emit('units')],
    ['language', (_s, h) => h.emit('language')],
  ]
  it.each(triggers)('%s changes: asked again after 300 ms, not before', async (_name, change) => {
    const host = fakeHost([NUM], standardHandler(1))
    const store = await ready(host)
    change(store, host)
    expect(row(store).status).toBe('Getting pages…')
    await vi.advanceTimersByTimeAsync(299)
    expect(host.calls).toEqual([])
    await vi.advanceTimersByTimeAsync(1)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
    expect(row(store).status).toBe('1 page')
  })

  it('the new paper and area reach the plugin', async () => {
    const host = fakeHost([NUM], standardHandler(1))
    const store = await ready(host)
    store.configure({ ...CONFIG, paper: { w: 297, h: 210 }, drawing: { x: 6, y: 6, w: 285, h: 198 } })
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(host.to('sheet-count')[0].params).toMatchObject({ paper: { w: 297, h: 210 }, area: { x: 6, y: 6, w: 285, h: 198 } })
  })

  it('a configure that changes nothing asks nothing', async () => {
    const host = fakeHost([NUM], standardHandler(1))
    const store = await ready(host)
    store.configure({ ...CONFIG, paper: { ...PAPER }, drawing: { ...DRAWING } })
    await vi.advanceTimersByTimeAsync(2000)
    expect(host.calls).toEqual([])
    expect(row(store).status).toBe('1 page')
  })

  it('a change that arrives while a set is unavailable asks it again', async () => {
    let healthy = false
    const host = fakeHost([NUM], (c) => (healthy ? standardHandler(1)(c) : fail('failed')))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    healthy = true
    store.setOption(KEY, 'n', 2)
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(row(store).status).toBe('1 page')
  })

  it('an unchecked set is not asked by a trigger', async () => {
    const host = fakeHost([NUM], standardHandler(1))
    const store = open(host)
    store.configure({ ...CONFIG, titleBlock: false })
    host.emit('units')
    await vi.advanceTimersByTimeAsync(1000)
    expect(host.calls).toEqual([])
    expect(store.snapshot().rows).toHaveLength(1)
  })

  it('an answer from an older generation is dropped (and never starts page calls)', async () => {
    const first = deferred<ReturnType<typeof ok>>()
    let n = 0
    const host = fakeHost([NUM], (c) => {
      if (c.command === 'sheet-count') return ++n === 1 ? first.promise : ok({ pages: 1 })
      return ok(LINE_PAGE)
    })
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.setOption(KEY, 'n', 9)
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(row(store).status).toBe('1 page')
    const pageCallsBefore = host.to('sheet-page').length
    first.resolve(ok({ pages: 7 }))
    await flush()
    expect(row(store).status).toBe('1 page')
    expect(store.snapshot().pages).toHaveLength(1)
    expect(host.to('sheet-page')).toHaveLength(pageCallsBefore)
  })

  it('a stale page answer does not land in the new generation, and nothing is cancelled', async () => {
    const stalePage = deferred<ReturnType<typeof ok>>()
    const mark = (text: string) => ({ items: [{ kind: 'text', x: 5, y: 5, size: 3, text }] })
    let gen = 0
    const calls: Call[] = []
    const host = fakeHost([NUM], (c) => {
      calls.push(c)
      if (c.command === 'sheet-count') {
        gen++
        return ok({ pages: 1 })
      }
      return gen === 1 ? stalePage.promise : ok(mark('new'))
    })
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.setOption(KEY, 'n', 2)
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    stalePage.resolve(ok(mark('old')))
    await flush()
    expect(store.snapshot().pages.map((p) => (p.items[0] as { text: string }).text)).toEqual(['new'])
  })
})

describe('D19 limits and the console', () => {
  const consoleText = (host: FakeHost) => host.hostConsole.mock.calls.map((c) => String(c[1]))

  it('200 pages is the most a set may have', async () => {
    const host = fakeHost([SET], standardHandler(200))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('200 pages')
    expect(store.snapshot().pages).toHaveLength(200)
  })

  it('a count over 200 makes the set unavailable, with a console line naming the count and the limit, and asks no page', async () => {
    const host = fakeHost([SET], standardHandler(201))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(host.to('sheet-page')).toEqual([])
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
    expect(host.hostConsole.mock.calls[0][0]).toBe(PLUGIN)
    expect(consoleText(host)[0]).toMatch(/201/)
    expect(consoleText(host)[0]).toMatch(/200/)
  })

  it.each([[-1], [1.5], ['3'], [null], [Number.NaN]])('a count of %j is unavailable with a console line', async (pages) => {
    const host = fakeHost([SET], () => ok({ pages }))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
  })

  it.each([[{}], [null], [[]], ['x']])('a count result of %j is unavailable with a console line', async (value) => {
    const host = fakeHost([SET], () => ok(value))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
  })

  it('a page that breaks a checkPage limit makes the set unavailable; the line carries checkPage\'s own words and the 0-based page', async () => {
    const bad = { items: [LINE_PAGE.items[0], { kind: 'line', x1: 0, y1: 0, x2: 1, y2: 1, width: 99 }] }
    const expected = checkPage(bad, PAPER)
    expect(expected.ok).toBe(false)
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 3 }) : c.params.index === 1 ? ok(bad) : ok(LINE_PAGE)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().pages).toEqual([])
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
    expect(host.hostConsole.mock.calls[0][0]).toBe(PLUGIN)
    const line = consoleText(host)[0]
    expect(line).toContain((expected as { why: string }).why)
    expect(line).toMatch(/page 1\b/)
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0, 1])
  })

  it('a text over 200 characters is cut, not refused: the set stays ready and one console line names the cut (Q6)', async () => {
    const long = { items: [{ kind: 'text', x: 5, y: 5, size: 3, text: 'x'.repeat(300) }] }
    const host = fakeHost([SET], standardHandler(1, long))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('1 page')
    expect(store.snapshot().pages).toHaveLength(1)
    const shown = (store.snapshot().pages[0].items[0] as { text: string }).text
    expect(shown.length).toBeLessThanOrEqual(200)
    expect(shown.endsWith('\u2026')).toBe(true)
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
    expect(host.hostConsole.mock.calls[0][0]).toBe(PLUGIN)
    expect(consoleText(host)[0]).toMatch(/page 0\b/)
    expect(consoleText(host)[0]).toMatch(/item 0\b/)
    expect(consoleText(host)[0]).toMatch(/200/)
  })

  it('two cut texts write two lines', async () => {
    const t = (x: number) => ({ kind: 'text', x, y: 5, size: 3, text: 'y'.repeat(250) })
    const host = fakeHost([SET], standardHandler(1, { items: [t(1), t(2)] }))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('1 page')
    expect(host.hostConsole).toHaveBeenCalledTimes(2)
  })

  it.each([
    ['a size of 500', { items: [{ kind: 'text', x: 5, y: 5, size: 500, text: 'hi' }] }],
    ['2,001 items', { items: Array.from({ length: 2001 }, () => LINE_PAGE.items[0]) }],
  ])('a structural violation (%s) still makes the set unavailable', async (_n, page) => {
    const host = fakeHost([SET], standardHandler(1, page))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().pages).toEqual([])
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
  })

  it('a failed call writes no line from the store (the host already did)', async () => {
    const host = fakeHost([SET], () => fail('failed'))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.hostConsole).not.toHaveBeenCalled()
    expect(row(store).status).toBe('Part Labels could not make these pages')
  })

  it('a ready set writes no console line', async () => {
    const host = fakeHost([SET], standardHandler(2))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.hostConsole).not.toHaveBeenCalled()
  })
})

describe('images: decoded once, blob URLs made once, revoked on teardown', () => {
  const IMAGE_PAGE = {
    items: [
      { kind: 'image', x: 10, y: 10, w: 20, h: 20, png: PNG_1X1 },
      { kind: 'image', x: 40, y: 10, w: 20, h: 20, png: PNG_1X1 },
    ],
  }

  it('a page with two images: both decoded once, two blob URLs made, the png bytes and the URLs on the page', async () => {
    const host = fakeHost([SET], standardHandler(1, IMAGE_PAGE))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.decodePng).toHaveBeenCalledTimes(2)
    expect(URL.createObjectURL).toHaveBeenCalledTimes(2)
    const page = store.snapshot().pages[0]
    expect(page.images).toEqual(['blob:plugin-0', 'blob:plugin-1'])
    expect(page.rgb).toHaveLength(2)
    expect(page.rgb[0]).toBeInstanceOf(Uint8Array)
    expect(page.items.every((i) => i.kind === 'image')).toBe(true)
    expect(page.items.map((i) => (i as { image: number }).image)).toEqual([0, 1])
  })

  it('snapshots, other sets\' changes and subscriber notifications do not decode or make URLs again', async () => {
    const other = setSource({ id: 'other', count: 'o-count', page: 'o-page' })
    const host = fakeHost([SET, other], (c) => (c.command.startsWith('sheet') ? standardHandler(1, IMAGE_PAGE)(c) : standardHandler(0)(c)))
    const store = open(host)
    const seen = vi.fn()
    store.subscribe(seen)
    store.setChecked(KEY, true)
    await flush()
    store.snapshot()
    store.setChecked(keyOf(other), true)
    await flush()
    store.snapshot()
    expect(seen).toHaveBeenCalled()
    expect(host.decodePng).toHaveBeenCalledTimes(2)
    expect(URL.createObjectURL).toHaveBeenCalledTimes(2)
    expect(revoked).toEqual([])
  })

  it('a PNG that does not decode makes the set unavailable at check time, with a console line naming the page; no URL is left', async () => {
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 2 }) : ok(c.params.index === 1 ? IMAGE_PAGE : LINE_PAGE)))
    host.decodePng.mockRejectedValue(new Error('bad image'))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().pages).toEqual([])
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
    expect(String(host.hostConsole.mock.calls[0][1])).toMatch(/page 1\b/)
    const made = (URL.createObjectURL as ReturnType<typeof vi.fn>).mock.calls.length
    expect(revoked).toHaveLength(made)
  })

  it('closing revokes every URL it made', async () => {
    const host = fakeHost([SET], standardHandler(2, IMAGE_PAGE))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(URL.createObjectURL).toHaveBeenCalledTimes(4)
    store.configure({ ...CONFIG, open: false })
    expect([...revoked].sort()).toEqual(['blob:plugin-0', 'blob:plugin-1', 'blob:plugin-2', 'blob:plugin-3'])
    expect(store.snapshot().pages).toEqual([])
  })

  it('asking again replaces the pages and revokes the old URLs', async () => {
    const host = fakeHost([setSource({ options: [{ id: 'n', kind: 'number', label: 'N', default: 1, min: 0, max: 9 }] })], standardHandler(1, IMAGE_PAGE))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.setOption(KEY, 'n', 2)
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(store.snapshot().pages[0].images).toEqual(['blob:plugin-2', 'blob:plugin-3'])
    expect([...revoked].sort()).toEqual(['blob:plugin-0', 'blob:plugin-1'])
  })

  it('a plugin that stops revokes its URLs', async () => {
    const host = fakeHost([SET], standardHandler(1, IMAGE_PAGE))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    host.setSets([setSource({ state: 'crashed' })])
    expect(revoked).toHaveLength(2)
  })

  it('an answer that arrives after closing makes no URL', async () => {
    const hold = deferred<ReturnType<typeof ok>>()
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 1 }) : hold.promise))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    store.configure({ ...CONFIG, open: false })
    hold.resolve(ok(IMAGE_PAGE))
    await flush()
    expect(URL.createObjectURL).not.toHaveBeenCalled()
  })
})

describe('snapshots and subscriptions', () => {
  it('snapshot() is the same object until something changes (useSyncExternalStore needs it)', async () => {
    const host = fakeHost([SET], standardHandler(1))
    const store = open(host)
    const a = store.snapshot()
    expect(store.snapshot()).toBe(a)
    store.setChecked(KEY, true)
    const b = store.snapshot()
    expect(b).not.toBe(a)
    expect(store.snapshot()).toBe(b)
    await flush()
    const c = store.snapshot()
    expect(c).not.toBe(b)
    expect(store.snapshot()).toBe(c)
  })

  it('subscribers hear each change; an unsubscribed one does not', async () => {
    const host = fakeHost([SET], standardHandler(1))
    const store = open(host)
    const a = vi.fn()
    const b = vi.fn()
    const offA = store.subscribe(a)
    store.subscribe(b)
    store.setChecked(KEY, true)
    expect(a).toHaveBeenCalled()
    offA()
    a.mockClear()
    b.mockClear()
    await flush()
    expect(a).not.toHaveBeenCalled()
    expect(b).toHaveBeenCalled()
  })
})

// ------------------------------------------------------------ review fixes

/** A PNG header only (the store's fake decode accepts it): `w` x `h`, told apart by `tag`. */
function pngHeader(w: number, h: number, tag: number): string {
  const b = new Uint8Array(33)
  b.set([137, 80, 78, 71, 13, 10, 26, 10])
  const dv = new DataView(b.buffer)
  dv.setUint32(8, 13)
  b.set([73, 72, 68, 82], 12)
  dv.setUint32(16, w)
  dv.setUint32(20, h)
  b.set([8, 6, 0, 0, 0], 24)
  dv.setUint32(29, tag)
  return Buffer.from(b).toString('base64')
}
const imagesPage = (pngs: string[]) => ({ items: pngs.map((png, i) => ({ kind: 'image', x: i, y: 0, w: 5, h: 5, png })) })

describe('review M05: console lines are keyed by command and reason, never by plugin text', () => {
  const keys = (host: FakeHost) => host.hostConsole.mock.calls.map((c) => c[2] as unknown)

  it('a cut is keyed <page command>:cut:text', async () => {
    const long = { items: [{ kind: 'text', x: 5, y: 5, size: 3, text: 'x'.repeat(300) }, { kind: 'text', x: 9, y: 5, size: 3, text: 'z'.repeat(300) }] }
    const host = fakeHost([SET], standardHandler(1, long))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(keys(host)).toEqual(['sheet-page:cut:text', 'sheet-page:cut:text'])
  })

  it('a refused page is keyed <page command>:<reason code>, whatever the plugin wrote', async () => {
    const host = fakeHost([SET], standardHandler(1, { items: [{ kind: 'circle-plugin-text' }] }))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(keys(host)).toEqual(['sheet-page:kind'])
  })

  it('a bad count is keyed <count command>:count', async () => {
    const host = fakeHost([SET], standardHandler(201))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(keys(host)).toEqual(['sheet-count:count'])
  })
})

describe('review M24: an unexpected throw ends the set as unavailable, not pending', () => {
  it('a callCommand that rejects', async () => {
    const host = fakeHost([SET], () => Promise.reject(new Error('boom')))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().blocking).toBeNull()
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
  })

  it('a createObjectURL that throws, with the URLs made before it revoked', async () => {
    const host = fakeHost([SET], standardHandler(2, imagesPage([PNG_1X1])))
    let n = 0
    URL.createObjectURL = vi.fn(() => {
      if (n === 1) throw new Error('no memory')
      return `blob:plugin-${n++}`
    })
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().blocking).toBeNull()
    expect(revoked).toEqual(['blob:plugin-0'])
  })
})

describe('review M22: a set that goes stale during an image decode', () => {
  it('revokes the URLs it made for the earlier pages of that ask', async () => {
    const host = fakeHost([SET], standardHandler(2, imagesPage([PNG_1X1])))
    const hold = deferred<undefined>()
    let decodes = 0
    host.decodePng.mockImplementation(() => (decodes++ === 0 ? Promise.resolve(undefined) : hold.promise))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(URL.createObjectURL).toHaveBeenCalledTimes(1)
    store.setChecked(KEY, false)
    hold.resolve(undefined)
    await flush()
    expect(revoked).toEqual(['blob:plugin-0'])
  })
})

describe('review M23: a set that first appears while the dialog is open', () => {
  it('is asked when its check mark was saved', async () => {
    saveChecked()
    const host = fakeHost([], standardHandler(1))
    const store = open(host)
    await flush()
    host.setSets([SET])
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(host.to('sheet-count')).toHaveLength(1)
    expect(row(store).status).toBe('1 page')
  })

  it('is not asked when it was not checked', async () => {
    const host = fakeHost([], standardHandler(1))
    open(host)
    host.setSets([SET])
    await vi.advanceTimersByTimeAsync(300)
    await flush()
    expect(host.calls).toEqual([])
  })
})

describe('review M04: a budget of 32,000,000 pixels of distinct images per set', () => {
  it('a set of 200 pages over the budget is unavailable with one console line', async () => {
    let tag = 0
    const host = fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 200 }) : ok(imagesPage(Array.from({ length: 8 }, () => pngHeader(1000, 1000, tag++))))))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('Part Labels could not make these pages')
    expect(store.snapshot().pages).toEqual([])
    expect(host.hostConsole).toHaveBeenCalledTimes(1)
    expect(host.hostConsole.mock.calls[0][2]).toBe('sheet-page:images')
    expect(String(host.hostConsole.mock.calls[0][1])).toMatch(/32,000,000/)
    // Page 4 is the one that passes the budget; nothing after it is asked.
    expect(host.to('sheet-page')).toHaveLength(5)
    const made = (URL.createObjectURL as ReturnType<typeof vi.fn>).mock.calls.length
    expect(revoked).toHaveLength(made)
  })

  it('the same image on every page counts once, and every page shares its bytes', async () => {
    const same = Array.from({ length: 8 }, (_, i) => pngHeader(1000, 1000, i))
    const host = fakeHost([SET], standardHandler(200, imagesPage(same)))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(row(store).status).toBe('200 pages')
    const pages = store.snapshot().pages
    expect(pages[0].rgb[3]).toBe(pages[199].rgb[3])
    expect(host.hostConsole).not.toHaveBeenCalled()
  })
})

describe('review M15: a stopped set says so on its row', () => {
  it.each([
    ['crashed', 'This plugin stopped working'],
    ['blocked', 'This plugin is blocked and cannot run now'],
  ] as const)('%s: the status is the title\'s words; the row stays disabled and checked', (state, words) => {
    saveChecked()
    const host = fakeHost([setSource({ state })])
    const store = open(host)
    expect(row(store)).toMatchObject({ status: words, title: words, disabled: true, checked: true, spinner: false })
  })
})

describe('review M25: a Print in progress holds the URLs it was given', () => {
  it('dropping the set while held revokes nothing until the hold is released', async () => {
    const host = fakeHost([SET], standardHandler(1, imagesPage([PNG_1X1])))
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    const release = store.hold!()
    host.setSets([setSource({ state: 'crashed' })])
    expect(revoked).toEqual([])
    release()
    expect(revoked).toEqual(['blob:plugin-0'])
    release()
    expect(revoked).toEqual(['blob:plugin-0'])
  })
})

describe('a cancelled busy wait releases the URLs of the ask it stops', () => {
  // Page 0 makes an object URL; page 1 answers busy and waits 500 ms. The
  // cancel must let that old ask reach its liveness check and revoke the URL.
  const busyOnSecondPage = () => {
    const page0 = imagesPage([PNG_1X1])
    return fakeHost([SET], (c) => (c.command === 'sheet-count' ? ok({ pages: 2 }) : c.params.index === 0 ? ok(page0) : fail('busy')))
  }
  const cancels: [string, (store: PluginPrintStore) => void][] = [
    ['a paper change re-asks', (store) => store.configure({ ...CONFIG, paper: { w: 297, h: 210 } })],
    ['unchecking the set', (store) => store.setChecked(KEY, false)],
    ['closing the dialog', (store) => store.configure({ ...CONFIG, open: false })],
  ]

  it.each(cancels)('%s while page 1 waits on busy: the URL page 0 made is revoked', async (_label, cancel) => {
    const host = busyOnSecondPage()
    const store = open(host)
    store.setChecked(KEY, true)
    await flush()
    expect(host.to('sheet-page').map((c) => c.params.index)).toEqual([0, 1])
    expect(revoked).toEqual([])
    cancel(store)
    await flush()
    expect(revoked).toContain('blob:plugin-0')
  })
})
