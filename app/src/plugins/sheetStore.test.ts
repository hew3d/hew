/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the plugin sheet store (M5-PLAN D42, D44 to D48; work
 * package W7). The module is `app/src/plugins/sheetStore.ts`. The store has
 * no realm, no React and no wasm: everything outside it is injected.
 *
 * The factory, which this spec fixes (the design names the store's
 * interface, `PluginSheetStore` in D44, but not how it is made):
 *
 *   createPluginSheetStore(deps: SheetStoreDeps): PluginSheetStore & {
 *     refresh(plugin: string, sheet: string): void   // hew.ui.sheet.refresh
 *     dispose(): void                                // clears every timer
 *   }
 *
 *   interface SheetStoreDeps {
 *     contributions: ContributionStore       // enabled plugins: manifest,
 *                                            // state, blocked, names
 *     callCommand(plugin, command, params): Promise<CallResult<unknown>>
 *                                            // PluginHost.callCommand (D1)
 *     resolveEntity(publicId: string): NodeRef | null
 *                                            // wasm node_for_public_id, with
 *                                            // nodeRefFromJs applied; null for
 *                                            // an id that names no object,
 *                                            // group or instance
 *     hasDocument(): boolean                 // read at each menuRows() call
 *     locale(plugin: string): string         // first tag of the plugin's
 *                                            // chain, read at each ask
 *     onUnitsChange(fn): () => void          // display units changed
 *     onLanguageChange(fn): () => void       // any plugin's chain changed
 *     console(plugin: string, text: string): void
 *                                            // a line for the plugin's
 *                                            // console (D4's hostConsole)
 *   }
 *
 * Timers are `setTimeout`; the spec uses fake timers.
 *
 * Choices this spec pins where D41 to D48 are silent (each is open to a
 * veto in W7-tests-report.md):
 * - The ask on open is itself debounced: rows are asked for 300 ms after
 *   open, not at once. Every trigger (open, units, language, refresh) shares
 *   one debounce, so several in a row make one call.
 * - A re-ask while the sheet is ready keeps the old rows in view until the
 *   answer comes (no flash of "Getting list..."). Only the first ask of an
 *   open sheet is `pending`.
 * - `callCommand` answers map to states: `ok` with a list that passes
 *   `checkSheetRows` is ready; `busy` stays pending and asks again after
 *   500 ms (D6); `unavailable` is stopped; `failed`, `not_read_only` and a
 *   result that fails `checkSheetRows` are unavailable. `callCommand`
 *   writes its own console line for a failed call (D4); the store writes one
 *   only for a result that fails the list checks.
 * - A plugin that stops while its sheet is open makes it `stopped`, with no
 *   rows; when the plugin is enabled again the rows are asked for again.
 * - A plugin that leaves the contributions (turned off, removed) closes its
 *   open sheet at the next publish.
 * - (Ruling Q6) Over-limit text is cut, not refused; the store writes one
 *   console line per cut field (`checkSheetRows(...).cuts`, "<field> (<limit>)"),
 *   no toast. Ids, counts, types and unknown keys still make the list
 *   unavailable, with a console line.
 * - An answer that arrives after the sheet closed or after a newer ask
 *   began is dropped.
 * - The ready list's `message` is null with rows, and the `empty` text or
 *   "Nothing to show" with none; `peek` is the model's peek or "n rows".
 * - `current()` returns the same object until something about it changes.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { NodeRef } from '../panels/treeModel'
import { requiresPreview } from '../test/requiresPreview'
import { createContributionStore, type ContributionsSnapshot, type ContributionStore } from './contributionStore'
import type { CallResult } from './hostCore'
import { createPluginSheetStore, type PluginSheetStore } from './sheetStore'
import type { PluginManifest } from './types'

const P = 'com.example.parts'
const Q = 'com.example.other'

const manifest = (id = P, name = 'Part Labels', sheets?: unknown[]): PluginManifest =>
  ({
    id,
    name,
    version: '1.0.0',
    permissions: ['model.read'],
    contributes: {
      commands: [
        { id: 'rows', class: 'read_only', summary: 'Rows.' },
        { id: 'rows2', class: 'read_only', summary: 'More rows.' },
        { id: 'on_row', class: 'read_only', summary: 'A tap.' },
      ],
      sheets: sheets ?? [
        { id: 'list', title: 'Label list', rows: 'rows', onRow: 'on_row' },
        { id: 'plain', title: 'Plain list', rows: 'rows2' },
      ],
    },
  }) as PluginManifest

type Row = { id: string; label: string; detail?: string; qty?: number; entity?: string }
const ok = (sections: { id: string; title: string; rows: Row[] }[], over: Record<string, unknown> = {}): CallResult<unknown> => ({ ok: true, value: { sections, ...over } })
const TWO: CallResult<unknown> = ok([
  { id: 's1', title: 'Parts', rows: [{ id: 'r1', label: 'Left side', detail: '400 mm', entity: 'obj_1' }, { id: 'r2', label: 'Tapped', qty: 3 }] },
  { id: 's2', title: 'Hardware', rows: [{ id: 'r3', label: 'Screws', entity: 'obj_gone' }] },
])

type Call = { plugin: string; command: string; params: unknown }

interface Kit {
  store: ReturnType<typeof createPluginSheetStore>
  contributions: ContributionStore
  calls: Call[]
  /** Answers every ask with this (a function sees the call). */
  answer: { value: CallResult<unknown> | ((c: Call) => CallResult<unknown> | Promise<CallResult<unknown>>) }
  consoleLines: [string, string][]
  /** The limiter key of each console line, in order. */
  consoleKeys: (string | undefined)[]
  /** The document's revision as `revision()` reads it; bump it for a scene change. */
  rev: { value: number }
  doc: { open: boolean }
  lang: { tag: string }
  fire: { units(): void; language(): void }
  resolved: string[]
  nodes: Record<string, NodeRef | null>
  publish(plugins?: { id: string; name?: string; state?: 'enabled' | 'crashed' | 'blocked'; sheets?: unknown[] }[]): void
  asks(command?: string): Call[]
  /** Moves time, with the promises each timer starts settled. */
  advance(ms: number): Promise<void>
  /** Opens `list` and lets the first answer in. */
  openReady(): Promise<void>
  notified: () => number
}

function kit(initial: Parameters<Kit['publish']>[0] = [{ id: P }]): Kit {
  const contributions = createContributionStore()
  const calls: Call[] = []
  const answer: Kit['answer'] = { value: TWO }
  const consoleLines: [string, string][] = []
  const consoleKeys: (string | undefined)[] = []
  const rev = { value: 0 }
  const doc = { open: true }
  const lang = { tag: 'en' }
  const listeners = { units: new Set<() => void>(), language: new Set<() => void>() }
  const resolved: string[] = []
  const nodes: Kit['nodes'] = { obj_1: { kind: 'object', id: 7n }, obj_gone: null }
  const publish: Kit['publish'] = (plugins = [{ id: P }]) => {
    const snapshot = {
      plugins: plugins.map((p) => ({ id: p.id, manifest: manifest(p.id, p.name ?? (p.id === P ? 'Part Labels' : 'Other Plugin'), p.sheets), state: p.state ?? 'enabled', blocked: p.state === 'blocked' ? 'permissions' : null, icons: new Map() })),
      names: new Map(plugins.map((p) => [p.id, p.name ?? (p.id === P ? 'Part Labels' : 'Other Plugin')])),
      langs: new Map(),
    } as unknown as ContributionsSnapshot
    contributions.publish(snapshot)
  }
  publish(initial)
  const store = createPluginSheetStore({
    contributions,
    callCommand: async (plugin, command, params) => {
      const call = { plugin, command, params }
      calls.push(call)
      const a = answer.value
      return typeof a === 'function' ? a(call) : a
    },
    resolveEntity: (id) => {
      resolved.push(id)
      return nodes[id] ?? null
    },
    hasDocument: () => doc.open,
    locale: () => lang.tag,
    onUnitsChange: (fn) => {
      listeners.units.add(fn)
      return () => listeners.units.delete(fn)
    },
    onLanguageChange: (fn) => {
      listeners.language.add(fn)
      return () => listeners.language.delete(fn)
    },
    console: (plugin, text, key) => {
      consoleLines.push([plugin, text])
      consoleKeys.push(key)
    },
    revision: () => rev.value,
  })
  let count = 0
  store.subscribe(() => count++)
  const advance = async (ms: number) => {
    await vi.advanceTimersByTimeAsync(ms)
  }
  return {
    store,
    contributions,
    calls,
    answer,
    consoleLines,
    consoleKeys,
    rev,
    doc,
    lang,
    fire: { units: () => [...listeners.units].forEach((f) => f()), language: () => [...listeners.language].forEach((f) => f()) },
    resolved,
    nodes,
    publish,
    asks: (command) => calls.filter((c) => command === undefined || c.command === command),
    advance,
    async openReady() {
      store.open(`sheet:${P}:list`)
      await advance(300)
    },
    notified: () => count,
  }
}

let k: Kit
beforeEach((ctx) => {
  requiresPreview(ctx, 'plugins')
  vi.useFakeTimers()
})
afterEach(() => {
  k?.store.dispose()
  vi.useRealTimers()
})

const LIST = `sheet:${P}:list`
const PLAIN = `sheet:${P}:plain`

describe('menuRows (D45)', () => {
  it('has one row per sheet of each enabled plugin, "<title> (<plugin name>)", in plugin and manifest order', () => {
    k = kit([{ id: Q }, { id: P }])
    expect(k.store.menuRows()).toEqual([
      { id: `sheet:${Q}:list`, text: 'Label list (Other Plugin)', disabled: false, title: null },
      { id: `sheet:${Q}:plain`, text: 'Plain list (Other Plugin)', disabled: false, title: null },
      { id: LIST, text: 'Label list (Part Labels)', disabled: false, title: null },
      { id: PLAIN, text: 'Plain list (Part Labels)', disabled: false, title: null },
    ])
  })

  it('has none while no document is open, and reads that at each call', () => {
    k = kit()
    k.doc.open = false
    expect(k.store.menuRows()).toEqual([])
    k.doc.open = true
    expect(k.store.menuRows()).toHaveLength(2)
  })

  it('has none for a plugin that is disabled or uninstalled (not in the contributions), or that declares no sheet', () => {
    k = kit([{ id: P }, { id: Q, sheets: [] }])
    expect(k.store.menuRows().map((r) => r.id)).toEqual([LIST, PLAIN])
    k.publish([{ id: Q, sheets: [] }])
    expect(k.store.menuRows()).toEqual([])
  })

  it('disables a plugin that stopped, with the title the other menus use', () => {
    k = kit([{ id: P, state: 'crashed' }])
    expect(k.store.menuRows().map((r) => [r.disabled, r.title])).toEqual([
      [true, 'This plugin stopped working'],
      [true, 'This plugin stopped working'],
    ])
    k.publish([{ id: P, state: 'blocked' }])
    expect(k.store.menuRows().map((r) => [r.disabled, r.title])).toEqual([
      [true, 'This plugin is blocked and cannot run now'],
      [true, 'This plugin is blocked and cannot run now'],
    ])
    k.publish([{ id: P, state: 'enabled' }])
    expect(k.store.menuRows().every((r) => !r.disabled && r.title === null)).toBe(true)
  })

  it('cleans the title and the name', () => {
    k = kit([{ id: P, name: 'Part‮ Labels\n', sheets: [{ id: 'list', title: 'Label\u0007 list', rows: 'rows' }] }])
    expect(k.store.menuRows()[0].text).toBe('Label list (Part Labels)')
  })

  it('tells subscribers when the contributions change (the menu draws again)', () => {
    k = kit()
    const before = k.notified()
    k.publish([{ id: P, state: 'crashed' }])
    expect(k.notified()).toBeGreaterThan(before)
  })
})

describe('opening and closing (D44, D45)', () => {
  it('has no sheet until one opens', () => {
    k = kit()
    expect(k.store.current()).toBeNull()
  })

  it('open() shows the sheet at once as pending, with its title, the plugin name, no peek and "Getting list…"', () => {
    k = kit()
    k.store.open(LIST)
    expect(k.store.current()).toEqual({ id: LIST, title: 'Label list', pluginName: 'Part Labels', peek: '', state: 'pending', message: 'Getting list…', sections: [] })
    expect(k.notified()).toBeGreaterThan(0)
  })

  it('asks the plugin\'s rows command 300 ms after open, once, with the language', async () => {
    k = kit()
    k.lang.tag = 'de'
    k.store.open(LIST)
    await k.advance(299)
    expect(k.calls).toEqual([])
    await k.advance(1)
    expect(k.calls).toEqual([{ plugin: P, command: 'rows', params: { locale: 'de' } }])
  })

  it('uses the rows command of the sheet that was opened', async () => {
    k = kit()
    k.store.open(PLAIN)
    await k.advance(300)
    expect(k.calls.map((c) => c.command)).toEqual(['rows2'])
  })

  it('becomes ready with the checked list: peek "n rows", sections, rows, no message', async () => {
    k = kit()
    await k.openReady()
    const sheet = k.store.current()!
    expect(sheet).toMatchObject({ id: LIST, state: 'ready', message: null, peek: '3 rows' })
    expect(sheet.sections.map((s) => [s.id, s.title])).toEqual([['s1', 'Parts'], ['s2', 'Hardware']])
    expect(sheet.sections[0].rows.map((r) => r.id)).toEqual(['r1', 'r2'])
    expect(sheet.sections[0].rows[0]).toMatchObject({ label: 'Left side', detail: '400 mm', qty: null })
    expect(sheet.sections[0].rows[1]).toMatchObject({ label: 'Tapped', detail: '', qty: 3 })
  })

  it('shows the plugin\'s peek line when it gives one', async () => {
    k = kit()
    k.answer.value = ok([{ id: 's', title: 'T', rows: [{ id: 'r', label: 'L' }] }], { peek: '1 label' })
    await k.openReady()
    expect(k.store.current()?.peek).toBe('1 label')
  })

  it('with no rows is ready with the `empty` text, or "Nothing to show"', async () => {
    k = kit()
    k.answer.value = ok([], { empty: 'No parts yet' })
    await k.openReady()
    expect(k.store.current()).toMatchObject({ state: 'ready', message: 'No parts yet', sections: [] })
    k.store.close()
    k.answer.value = ok([])
    await k.openReady()
    expect(k.store.current()).toMatchObject({ state: 'ready', message: 'Nothing to show' })
  })

  it('one sheet is open at a time: opening another replaces it, and a late answer for the first is dropped', async () => {
    k = kit()
    let first!: (r: CallResult<unknown>) => void
    k.answer.value = (c) => (c.command === 'rows' ? new Promise((res) => (first = res)) : ok([{ id: 'x', title: 'Other', rows: [{ id: 'y', label: 'Y' }] }]))
    k.store.open(LIST)
    await k.advance(300)
    k.store.open(PLAIN)
    expect(k.store.current()).toMatchObject({ id: PLAIN, title: 'Plain list', state: 'pending', sections: [] })
    await k.advance(300)
    expect(k.store.current()).toMatchObject({ id: PLAIN, state: 'ready' })
    first(TWO)
    await k.advance(0)
    expect(k.store.current()).toMatchObject({ id: PLAIN, state: 'ready' })
    expect(k.store.current()?.sections.map((s) => s.id)).toEqual(['x'])
  })

  it('choosing the row of the sheet that is open again changes nothing', async () => {
    k = kit()
    await k.openReady()
    const before = k.store.current()
    const notified = k.notified()
    const asked = k.calls.length
    k.store.open(LIST)
    await k.advance(1000)
    expect(k.store.current()).toBe(before)
    expect(k.notified()).toBe(notified)
    expect(k.calls).toHaveLength(asked)
  })

  it('also changes nothing while it is still pending (no restarted debounce)', async () => {
    k = kit()
    k.store.open(LIST)
    await k.advance(200)
    k.store.open(LIST)
    await k.advance(100)
    expect(k.asks()).toHaveLength(1)
  })

  it('ignores an id that names no sheet, a plugin that is not enabled, and an open with no document', () => {
    k = kit()
    k.store.open(`sheet:${P}:nope`)
    k.store.open(`sheet:${Q}:list`)
    k.store.open('sheet:')
    k.store.open('parts')
    expect(k.store.current()).toBeNull()
    k.doc.open = false
    k.store.open(LIST)
    expect(k.store.current()).toBeNull()
  })

  it('close() returns to no sheet, tells subscribers, and drops a late answer', async () => {
    k = kit()
    let late!: (r: CallResult<unknown>) => void
    k.answer.value = () => new Promise((res) => (late = res))
    k.store.open(LIST)
    await k.advance(300)
    const notified = k.notified()
    k.store.close()
    expect(k.store.current()).toBeNull()
    expect(k.notified()).toBeGreaterThan(notified)
    const after = k.notified()
    late(TWO)
    await k.advance(0)
    expect(k.store.current()).toBeNull()
    expect(k.notified()).toBe(after)
  })

  it('close() with nothing open does nothing, and a timer waiting for the debounce is cleared', async () => {
    k = kit()
    const n = k.notified()
    k.store.close()
    expect(k.notified()).toBe(n)
    k.store.open(LIST)
    k.store.close()
    await k.advance(1000)
    expect(k.calls).toEqual([])
  })

  it('opening again after a close starts over as pending', async () => {
    k = kit()
    await k.openReady()
    k.store.close()
    k.store.open(LIST)
    expect(k.store.current()).toMatchObject({ state: 'pending', sections: [], peek: '' })
  })

  it('gives the same object from current() until something changes, and lets a subscriber leave', async () => {
    k = kit()
    await k.openReady()
    expect(k.store.current()).toBe(k.store.current())
    const fn = vi.fn()
    const off = k.store.subscribe(fn)
    off()
    k.store.close()
    expect(fn).not.toHaveBeenCalled()
  })
})

describe('the states (D42, D6)', () => {
  const MESSAGE = 'Part Labels could not make this list'

  it.each([
    ['failed', 'unavailable'],
    ['not_read_only', 'unavailable'],
    ['unavailable', 'stopped'],
  ] as const)('a call that failed with "%s" is %s, with the line, and no rows', async (why, state) => {
    k = kit()
    k.answer.value = { ok: false, why }
    await k.openReady()
    expect(k.store.current()).toMatchObject({ state, message: MESSAGE, sections: [] })
  })

  it('a result past a hard limit (an id of 65 characters) is unavailable, with a console line for the plugin that names the problem', async () => {
    k = kit()
    k.answer.value = ok([{ id: 's', title: 'T', rows: [{ id: 'x'.repeat(65), label: 'L' }] }])
    await k.openReady()
    expect(k.store.current()).toMatchObject({ state: 'unavailable', message: MESSAGE, sections: [] })
    expect(k.consoleLines).toHaveLength(1)
    expect(k.consoleLines[0][0]).toBe(P)
    expect(k.consoleLines[0][1]).toMatch(/rows/)
    expect(k.consoleLines[0][1]).toMatch(/id/i)
  })

  it('a label of 70 characters is cut with an ellipsis, the list is ready, and one console line names the field and the limit', async () => {
    k = kit()
    k.answer.value = ok([{ id: 's', title: 'T', rows: [{ id: 'r', label: 'x'.repeat(70) }, { id: 'q', label: 'y'.repeat(90) }] }])
    await k.openReady()
    const sheet = k.store.current()!
    expect(sheet).toMatchObject({ state: 'ready', message: null })
    const label = sheet.sections[0].rows[0].label
    expect(Array.from(label)).toHaveLength(64)
    expect(label.endsWith('\u2026')).toBe(true)
    expect(k.consoleLines).toHaveLength(1)
    expect(k.consoleLines[0][0]).toBe(P)
    expect(k.consoleLines[0][1]).toMatch(/label/i)
    expect(k.consoleLines[0][1]).toMatch(/64/)
  })

  it('a cut on each of several fields is one console line per field, and none when nothing is cut', async () => {
    k = kit()
    k.answer.value = ok([{ id: 's', title: 'T'.repeat(70), rows: [{ id: 'r', label: 'L', detail: 'd'.repeat(130) }] }], { peek: 'p'.repeat(50) })
    await k.openReady()
    expect(k.store.current()?.state).toBe('ready')
    expect(k.consoleLines.map((l) => l[1]).join('\n')).toMatch(/title[^]*detail|detail[^]*title/i)
    expect(k.consoleLines).toHaveLength(3)
    k.consoleLines.length = 0
    k.answer.value = TWO
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.consoleLines).toEqual([])
  })

  it('keys each console line on the command and the reason, never on the plugin\'s text (one line per command and reason)', async () => {
    k = kit()
    k.answer.value = ok([{ id: 's', title: 'T', rows: [{ id: 'r', label: 'x'.repeat(70) }] }])
    await k.openReady()
    expect(k.consoleKeys).toEqual(['rows:cut:label'])
    k.consoleKeys.length = 0
    k.answer.value = ok([{ id: 's', title: 'T', rows: [{ id: 'plugin-text-'.repeat(8), label: 'L' }] }])
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.consoleKeys).toEqual(['rows:refused'])
  })

  it('a result that is not a list at all is unavailable too', async () => {
    k = kit()
    k.answer.value = { ok: true, value: 'rows' }
    await k.openReady()
    expect(k.store.current()).toMatchObject({ state: 'unavailable', message: MESSAGE })
    expect(k.consoleLines).toHaveLength(1)
  })

  it('writes no console line of its own for a call that failed (callCommand wrote it)', async () => {
    k = kit()
    k.answer.value = { ok: false, why: 'failed' }
    await k.openReady()
    expect(k.consoleLines).toEqual([])
  })

  it('"busy" keeps it pending and asks again every 500 ms until the call answers', async () => {
    k = kit()
    let busy = 3
    k.answer.value = () => (busy-- > 0 ? { ok: false, why: 'busy' } : TWO)
    k.store.open(LIST)
    await k.advance(300)
    expect(k.asks()).toHaveLength(1)
    expect(k.store.current()).toMatchObject({ state: 'pending', message: 'Getting list…' })
    await k.advance(499)
    expect(k.asks()).toHaveLength(1)
    await k.advance(1)
    expect(k.asks()).toHaveLength(2)
    expect(k.store.current()?.state).toBe('pending')
    await k.advance(500)
    expect(k.asks()).toHaveLength(3)
    await k.advance(500)
    expect(k.asks()).toHaveLength(4)
    expect(k.store.current()).toMatchObject({ state: 'ready' })
    await k.advance(5000)
    expect(k.asks()).toHaveLength(4)
    expect(k.consoleLines).toEqual([])
  })

  it('stops asking when the sheet closes during "busy"', async () => {
    k = kit()
    k.answer.value = { ok: false, why: 'busy' }
    k.store.open(LIST)
    await k.advance(300)
    k.store.close()
    await k.advance(5000)
    expect(k.asks()).toHaveLength(1)
  })

  it('a re-ask that is busy keeps the rows already shown', async () => {
    k = kit()
    await k.openReady()
    k.answer.value = { ok: false, why: 'busy' }
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.store.current()).toMatchObject({ state: 'ready' })
    expect(k.store.current()?.sections).toHaveLength(2)
    k.answer.value = ok([{ id: 'n', title: 'New', rows: [] }])
    await k.advance(500)
    expect(k.store.current()?.sections.map((s) => s.id)).toEqual(['n'])
  })

  it('a re-ask that fails replaces the rows with the line', async () => {
    k = kit()
    await k.openReady()
    k.answer.value = { ok: false, why: 'failed' }
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.store.current()).toMatchObject({ state: 'unavailable', message: MESSAGE, sections: [] })
  })

  it('a plugin that stops while its sheet is open: the list is replaced by the line, and close works', async () => {
    k = kit()
    await k.openReady()
    k.publish([{ id: P, state: 'crashed' }])
    expect(k.store.current()).toMatchObject({ id: LIST, state: 'stopped', message: MESSAGE, sections: [] })
    k.store.close()
    expect(k.store.current()).toBeNull()
  })

  it('a plugin that is blocked while its sheet is open is stopped as well', async () => {
    k = kit()
    await k.openReady()
    k.publish([{ id: P, state: 'blocked' }])
    expect(k.store.current()).toMatchObject({ state: 'stopped', message: MESSAGE })
  })

  it('a stopped plugin that is enabled again is asked again', async () => {
    k = kit()
    await k.openReady()
    k.publish([{ id: P, state: 'crashed' }])
    const asked = k.asks().length
    k.publish([{ id: P, state: 'enabled' }])
    await k.advance(300)
    expect(k.asks()).toHaveLength(asked + 1)
    expect(k.store.current()).toMatchObject({ state: 'ready' })
  })

  it('a stopped plugin is not asked while the sheet is open', async () => {
    k = kit()
    await k.openReady()
    k.publish([{ id: P, state: 'crashed' }])
    const asked = k.asks().length
    k.fire.units()
    k.store.refresh(P, 'list')
    await k.advance(2000)
    expect(k.asks()).toHaveLength(asked)
  })

  it('opening a sheet of a plugin that is stopped does nothing (its menu row is disabled)', () => {
    k = kit([{ id: P, state: 'crashed' }])
    k.store.open(LIST)
    expect(k.store.current()).toBeNull()
  })

  it('a plugin that leaves the contributions closes its open sheet at the next publish', async () => {
    k = kit([{ id: P }, { id: Q }])
    await k.openReady()
    k.publish([{ id: Q }])
    expect(k.store.current()).toBeNull()
  })

  it('a sheet its plugin no longer declares closes at the next publish', async () => {
    k = kit()
    await k.openReady()
    k.publish([{ id: P, sheets: [{ id: 'plain', title: 'Plain list', rows: 'rows2' }] }])
    expect(k.store.current()).toBeNull()
  })

  it('a publish that changes nothing about the open sheet leaves it, and asks nothing', async () => {
    k = kit()
    await k.openReady()
    const before = k.store.current()
    const asked = k.asks().length
    k.publish([{ id: P }, { id: Q }])
    await k.advance(1000)
    expect(k.store.current()).toBe(before)
    expect(k.asks()).toHaveLength(asked)
  })
})

describe('asking again (D48)', () => {
  it('asks again when the display units change, debounced 300 ms', async () => {
    k = kit()
    await k.openReady()
    k.fire.units()
    await k.advance(299)
    expect(k.asks()).toHaveLength(1)
    await k.advance(1)
    expect(k.asks()).toHaveLength(2)
  })

  it('asks again when the language chain changes, with the new first tag', async () => {
    k = kit()
    await k.openReady()
    k.lang.tag = 'fr'
    k.fire.language()
    await k.advance(300)
    expect(k.calls.at(-1)).toEqual({ plugin: P, command: 'rows', params: { locale: 'fr' } })
  })

  it('makes one call for several triggers inside the debounce', async () => {
    k = kit()
    await k.openReady()
    k.fire.units()
    await k.advance(100)
    k.fire.language()
    await k.advance(100)
    k.store.refresh(P, 'list')
    await k.advance(299)
    expect(k.asks()).toHaveLength(1)
    await k.advance(1)
    expect(k.asks()).toHaveLength(2)
    await k.advance(2000)
    expect(k.asks()).toHaveLength(2)
  })

  it('a change on open shares the open\'s debounce', async () => {
    k = kit()
    k.store.open(LIST)
    await k.advance(100)
    k.fire.units()
    await k.advance(200)
    expect(k.asks()).toHaveLength(0)
    await k.advance(100)
    expect(k.asks()).toHaveLength(1)
  })

  it('asks nothing when no sheet is open', async () => {
    k = kit()
    k.fire.units()
    k.fire.language()
    k.store.refresh(P, 'list')
    await k.advance(2000)
    expect(k.calls).toEqual([])
  })

  it('refresh() from the plugin asks again for the open sheet, and only for that one', async () => {
    k = kit()
    await k.openReady()
    k.store.refresh(P, 'plain')
    k.store.refresh(Q, 'list')
    await k.advance(1000)
    expect(k.asks()).toHaveLength(1)
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.asks()).toHaveLength(2)
  })

  it('shows the new rows, with the old ones in view until they come', async () => {
    k = kit()
    await k.openReady()
    let answer!: (r: CallResult<unknown>) => void
    k.answer.value = () => new Promise((res) => (answer = res))
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.store.current()).toMatchObject({ state: 'ready', message: null })
    expect(k.store.current()?.sections).toHaveLength(2)
    answer(ok([{ id: 'n', title: 'New', rows: [{ id: 'm', label: 'M' }] }]))
    await k.advance(0)
    expect(k.store.current()?.sections.map((s) => s.id)).toEqual(['n'])
    expect(k.store.current()?.peek).toBe('1 row')
  })

  it('drops an older answer that arrives after a newer one', async () => {
    k = kit()
    const waiting: ((r: CallResult<unknown>) => void)[] = []
    k.answer.value = () => new Promise((res) => waiting.push(res))
    k.store.open(LIST)
    await k.advance(300)
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(waiting).toHaveLength(2)
    waiting[1](ok([{ id: 'new', title: 'New', rows: [] }]))
    await k.advance(0)
    waiting[0](ok([{ id: 'old', title: 'Old', rows: [] }]))
    await k.advance(0)
    expect(k.store.current()?.sections.map((s) => s.id)).toEqual(['new'])
  })

  it('dispose() cancels the waiting timers and stops listening', async () => {
    k = kit()
    k.store.open(LIST)
    k.store.dispose()
    k.fire.units()
    await k.advance(2000)
    expect(k.calls).toEqual([])
    expect(k.fire.units).not.toThrow()
  })
})

describe('entity rows (D46)', () => {
  it('resolves each row\'s entity when the rows arrive: a NodeRef, or none', async () => {
    k = kit()
    await k.openReady()
    expect(k.resolved.sort()).toEqual(['obj_1', 'obj_gone'])
    const rows = k.store.current()!.sections.flatMap((s) => s.rows)
    expect(rows.find((r) => r.id === 'r1')?.node).toEqual({ kind: 'object', id: 7n })
    expect(rows.find((r) => r.id === 'r2')?.node).toBeNull()
    expect(rows.find((r) => r.id === 'r3')?.node).toBeNull()
  })

  it('does not resolve a row that has no entity', async () => {
    k = kit()
    k.answer.value = ok([{ id: 's', title: 'T', rows: [{ id: 'r', label: 'L' }] }])
    await k.openReady()
    expect(k.resolved).toEqual([])
  })

  it('resolves again each time rows arrive, so a part that appeared later is found', async () => {
    k = kit()
    k.nodes.obj_gone = null
    await k.openReady()
    expect(k.store.current()!.sections[1].rows[0].node).toBeNull()
    k.nodes.obj_gone = { kind: 'instance', id: 9n }
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.store.current()!.sections[1].rows[0].node).toEqual({ kind: 'instance', id: 9n })
  })

  it('keeps the plugin\'s order of sections and rows', async () => {
    k = kit()
    await k.openReady()
    expect(k.store.current()!.sections.flatMap((s) => s.rows.map((r) => r.id))).toEqual(['r1', 'r2', 'r3'])
  })
})

describe('rowTapped (D47)', () => {
  it('calls on_row with { sheet, section, row, kind: "tap" } for a plain row', async () => {
    k = kit()
    await k.openReady()
    k.store.rowTapped('r2')
    await k.advance(0)
    expect(k.calls.at(-1)).toEqual({ plugin: P, command: 'on_row', params: { sheet: 'list', section: 's1', row: 'r2', kind: 'tap' } })
  })

  it('calls it for a row whose entity named nothing (it is plain)', async () => {
    k = kit()
    await k.openReady()
    k.store.rowTapped('r3')
    await k.advance(0)
    expect(k.calls.at(-1)).toEqual({ plugin: P, command: 'on_row', params: { sheet: 'list', section: 's2', row: 'r3', kind: 'tap' } })
  })

  it('never calls it for an entity row', async () => {
    k = kit()
    await k.openReady()
    const asked = k.calls.length
    k.store.rowTapped('r1')
    await k.advance(0)
    expect(k.calls).toHaveLength(asked)
  })

  it('does nothing for an unknown row, for a sheet with no on_row, and before the list is ready', async () => {
    k = kit()
    k.store.open(LIST)
    k.store.rowTapped('r2')
    await k.advance(0)
    expect(k.calls).toEqual([])
    await k.advance(300)
    const asked = k.calls.length
    k.store.rowTapped('nope')
    await k.advance(0)
    expect(k.calls).toHaveLength(asked)
    k.store.close()
    k.store.open(PLAIN)
    await k.advance(300)
    const plainAsked = k.calls.length
    k.store.rowTapped('r2')
    await k.advance(0)
    expect(k.calls).toHaveLength(plainAsked)
  })

  it('does nothing when no sheet is open', async () => {
    k = kit()
    k.store.rowTapped('r2')
    await k.advance(0)
    expect(k.calls).toEqual([])
  })

  it('ignores the result: a failure, a refusal as not read-only, or a throw leaves the sheet as it was', async () => {
    k = kit()
    await k.openReady()
    const before = k.store.current()
    const notified = k.notified()
    for (const why of ['failed', 'not_read_only', 'unavailable', 'busy'] as const) {
      k.answer.value = { ok: false, why }
      k.store.rowTapped('r2')
      await k.advance(0)
    }
    k.answer.value = () => Promise.reject(new Error('boom'))
    k.store.rowTapped('r2')
    await k.advance(0)
    await k.advance(2000)
    expect(k.store.current()).toBe(before)
    expect(k.notified()).toBe(notified)
    expect(k.consoleLines).toEqual([])
  })

  it('does not ask for rows itself afterwards: the plugin calls hew.ui.sheet.refresh if it wants a change shown', async () => {
    k = kit()
    await k.openReady()
    k.store.rowTapped('r2')
    await k.advance(3000)
    expect(k.asks('rows')).toHaveLength(1)
  })

  it('a handler that refreshes has its change shown', async () => {
    k = kit()
    await k.openReady()
    k.answer.value = (c) => {
      if (c.command === 'on_row') {
        k.store.refresh(P, 'list')
        return { ok: true, value: {} }
      }
      return ok([{ id: 's1', title: 'Parts', rows: [{ id: 'r2', label: 'Tapped', detail: '1 time' }] }])
    }
    k.store.rowTapped('r2')
    await k.advance(300)
    expect(k.store.current()!.sections[0].rows[0].detail).toBe('1 time')
  })
})

describe('review fixes (M29, M31)', () => {
  const MESSAGE = 'Part Labels could not make this list'

  it('an "unavailable" answer while the plugin runs is stopped, and a refresh asks again', async () => {
    k = kit()
    k.answer.value = { ok: false, why: 'unavailable' }
    await k.openReady()
    expect(k.store.current()).toMatchObject({ state: 'stopped', message: MESSAGE })
    k.answer.value = TWO
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.asks('rows')).toHaveLength(2)
    expect(k.store.current()).toMatchObject({ state: 'ready', message: null })
  })

  it('an "unavailable" answer is asked again on a change of units', async () => {
    k = kit()
    k.answer.value = { ok: false, why: 'unavailable' }
    await k.openReady()
    k.answer.value = TWO
    k.fire.units()
    await k.advance(300)
    expect(k.store.current()?.state).toBe('ready')
  })

  it('an "unavailable" answer is asked again when the contributions publish the plugin running (replaced, reloaded)', async () => {
    k = kit()
    k.answer.value = { ok: false, why: 'unavailable' }
    await k.openReady()
    expect(k.store.current()?.state).toBe('stopped')
    k.answer.value = TWO
    k.publish([{ id: P }])
    await k.advance(300)
    expect(k.asks('rows')).toHaveLength(2)
    expect(k.store.current()?.state).toBe('ready')
  })

  it('a plugin the store saw crash stays stopped on a refresh until it runs again', async () => {
    k = kit()
    await k.openReady()
    k.publish([{ id: P, state: 'crashed' }])
    k.store.refresh(P, 'list')
    await k.advance(300)
    expect(k.asks('rows')).toHaveLength(1)
    expect(k.store.current()?.state).toBe('stopped')
  })

  it('a row whose part is deleted after the rows arrived has no node once the document changes', async () => {
    k = kit()
    await k.openReady()
    const before = k.store.current()!.sections[0].rows[0]
    expect(before.node).toEqual({ kind: 'object', id: 7n })
    k.nodes.obj_1 = null
    k.rev.value++
    expect(k.store.current()!.sections[0].rows[0].node).toBeNull()
    // A row object a sheet already drew answers for the document as it is now.
    expect(before.node).toBeNull()
    // It is a plain row now: a tap goes to on_row.
    k.store.rowTapped('r1')
    await k.advance(0)
    expect(k.calls.at(-1)).toEqual({ plugin: P, command: 'on_row', params: { sheet: 'list', section: 's1', row: 'r1', kind: 'tap' } })
  })

  it('resolves nothing again while the document has not changed', async () => {
    k = kit()
    await k.openReady()
    const n = k.resolved.length
    for (let i = 0; i < 3; i++) k.store.current()!.sections.flatMap((s) => s.rows).forEach((r) => r.node)
    expect(k.resolved).toHaveLength(n)
  })
})
