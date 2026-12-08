/* oxlint-disable lingui/no-unlocalized-strings -- plugin print rows and console text; English only. */
/**
 * The per-set state of plugin print pages (docs/design/plugins/impl/M5-PLAN.md
 * D13 to D19, D29). The Print dialog and Shop's print sheet reach it through
 * `usePrintController`, which sees only the neutral shapes of
 * `print/extraRows.ts`; every word a row shows is made here.
 *
 * A set is checked by the person, asked (`count`, then each `page`, one at a
 * time) through the host's `callCommand`, and is then pending, ready,
 * unavailable or stopped. Each ask carries a generation number: an answer
 * from an older one is dropped and nothing is cancelled (D17). Pages are
 * checked by `checkPage` and their images decoded before anything is drawn;
 * object URLs are made once per page and revoked when the pages go.
 */
import { checkPage, pngPixels } from './printItems'
import { cleanText } from './pluginText'
import type { CallResult } from './hostCore'
import type { ExtraPage, ExtraPagesStore, ExtraPagesView, OptionKind, PrintField, PrintRow, RectMm } from '../print/extraRows'
import { getPrintPrefs, setPrintPrefs } from '../settings/print'

export type SetState = 'running' | 'crashed' | 'blocked'
export interface PrintOptionSource { id: string; kind: OptionKind; label: string; default?: boolean | string | number | null; min?: number | null; max?: number | null; step?: number | null; choices?: { value: string; label: string }[] }
export interface PrintSetSource { plugin: string; pluginName: string; id: string; label: string; area: 'drawing' | 'paper'; count: string; page: string; state: SetState; options: PrintOptionSource[] }
export type PrintHostChange = 'sets' | 'units' | 'language'
export interface PrintHostFacade {
  sets(): PrintSetSource[]
  callCommand(plugin: string, command: string, params: unknown): Promise<CallResult<unknown>>
  /** `key` is what the host's one-line-per-10-seconds limit counts:
   *  `<command>:<reason>`, never words the plugin wrote. */
  hostConsole(plugin: string, text: string, key: string): void
  locale(plugin: string): string
  subscribe(fn: (change: PrintHostChange) => void): () => void
  decodePng?(png: Uint8Array): Promise<void>
}
export type { OptionKind, PrintField, PrintRow, RectMm }
export type PluginPage = ExtraPage
export type PluginPrintView = ExtraPagesView
export type PluginPrintStore = ExtraPagesStore
type Val = boolean | string | number
interface SetRun { state: 'idle' | 'pending' | 'ready' | 'unavailable'; gen: number; pages: PluginPage[]; timer: ReturnType<typeof setTimeout> | null; n: number }

/** Decoded pixels of the distinct images of one set, at most (review M04). */
const IMAGE_BUDGET = 32_000_000
const STOPPED_WORDS = { crashed: 'This plugin stopped working', blocked: 'This plugin is blocked and cannot run now' } as const

/** A cheap hash of bytes, to find a repeated image before comparing it whole. */
function hashOf(b: Uint8Array): string {
  let h = 0x811c9dc5
  for (let i = 0; i < b.length; i++) h = Math.imul(h ^ b[i], 0x01000193)
  return `${b.length}:${h >>> 0}`
}
const sameBytes = (a: Uint8Array, b: Uint8Array) => a.length === b.length && a.every((v, i) => v === b[i])

/** Rejects when the bytes are not an image the browser decodes (the PDF path decodes the same way). */
async function decodeWithBrowser(png: Uint8Array): Promise<void> {
  if (typeof createImageBitmap !== 'function') return
  const bitmap = await createImageBitmap(new Blob([new Uint8Array(png)], { type: 'image/png' }))
  bitmap.close?.()
}

export function createPluginPrintStore(host: PrintHostFacade): PluginPrintStore {
  const decode = host.decodePng ?? decodeWithBrowser
  let cfg = { open: false, paper: { w: 0, h: 0 }, drawing: { x: 0, y: 0, w: 0, h: 0 }, titleBlock: true }
  let sets = host.sets()
  let drawingOn = true
  const runs = new Map<string, SetRun>()
  const subs = new Set<() => void>()
  let view: PluginPrintView | null = null
  const keyOf = (s: PrintSetSource) => `${s.plugin}/${s.id}`
  const run = (k: string) => { let r = runs.get(k); if (!r) { r = { state: 'idle', gen: 0, pages: [], timer: null, n: 0 }; runs.set(k, r) } return r }
  const changed = () => { view = null; for (const f of [...subs]) f() }
  const saved = (k: string) => getPrintPrefs().plugins[k] ?? { on: false, values: {} }
  const isStopped = (s: PrintSetSource) => s.state !== 'running'
  const dflt = (o: PrintOptionSource): Val => {
    const d = o.default
    switch (o.kind) {
      case 'check': return typeof d === 'boolean' ? d : false
      case 'text': return typeof d === 'string' ? d : ''
      case 'select': return typeof d === 'string' && o.choices?.some((c) => c.value === d) ? d : (o.choices?.[0]?.value ?? '')
      default: return typeof d === 'number' ? d : (o.min ?? 0)
    }
  }
  const fits = (o: PrintOptionSource, v: unknown): v is Val => {
    switch (o.kind) {
      case 'check': return typeof v === 'boolean'
      case 'text': return typeof v === 'string' && v.length <= 1024
      case 'select': return typeof v === 'string' && !!o.choices?.some((c) => c.value === v)
      default: return typeof v === 'number' && Number.isFinite(v) && (o.min == null || v >= o.min) && (o.max == null || v <= o.max)
    }
  }
  const valueOf = (k: string, o: PrintOptionSource): Val => { const v = saved(k).values[o.id]; return fits(o, v) ? v : dflt(o) }
  const optionsOf = (s: PrintSetSource) => Object.fromEntries(s.options.map((o) => [o.id, valueOf(keyOf(s), o)]))

  // While a Print holds the pages handed out, their URLs are revoked only
  // when the last hold is released (review M25).
  let holds = 0
  let held: string[] = []
  const revokeUrl = (u: string) => { if (holds > 0) held.push(u); else URL.revokeObjectURL(u) }
  function revoke(r: SetRun) { for (const p of r.pages) for (const u of p.images) revokeUrl(u); r.pages = [] }
  function drop(k: string) { const r = run(k); r.gen++; if (r.timer) clearTimeout(r.timer); r.timer = null; revoke(r); r.state = 'idle' }
  const active = (s: PrintSetSource) => cfg.open && saved(keyOf(s)).on && !isStopped(s)

  function ask(s: PrintSetSource, delay: number) {
    const k = keyOf(s); const r = run(k)
    r.gen++; if (r.timer) clearTimeout(r.timer); r.timer = null
    revoke(r)
    if (!active(s)) { r.state = 'idle'; return }
    r.state = 'pending'
    const gen = r.gen
    const go = () => { r.timer = null; void work(s, gen) }
    if (delay > 0) r.timer = setTimeout(go, delay); else go()
  }
  const live = (k: string, gen: number) => cfg.open && run(k).gen === gen
  async function call(s: PrintSetSource, gen: number, command: string, params: Record<string, unknown>): Promise<CallResult<unknown> | null> {
    for (;;) {
      const res = await host.callCommand(s.plugin, command, params)
      if (!live(keyOf(s), gen)) return null
      if (res.ok || res.why !== 'busy') return res
      await new Promise<void>((resolve) => { run(keyOf(s)).timer = setTimeout(resolve, 500) })
      if (!live(keyOf(s), gen)) return null
    }
  }
  async function work(s: PrintSetSource, gen: number) {
    const k = keyOf(s); const r = run(k)
    // URLs made for this ask that no view has yet: revoked at once on every early end.
    const made: string[] = []
    const unmake = () => { for (const u of made.splice(0)) URL.revokeObjectURL(u) }
    const fail = (text?: string, key?: string) => {
      unmake()
      if (!live(k, gen)) return
      revoke(r); r.state = 'unavailable'; changed()
      if (text) host.hostConsole(s.plugin, text, key ?? `${s.page}:failed`)
    }
    try {
      const base = { paper: { ...cfg.paper }, area: s.area === 'paper' ? { x: 0, y: 0, w: cfg.paper.w, h: cfg.paper.h } : { ...cfg.drawing }, options: optionsOf(s), locale: host.locale(s.plugin) }
      const c = await call(s, gen, s.count, base)
      if (c === null) return
      if (!c.ok) return fail()
      const n = (c.value as { pages?: unknown } | null)?.pages
      if (typeof n !== 'number' || !Number.isInteger(n) || n < 0) return fail(`${s.id}: count must be an integer from 0 to 200, got ${JSON.stringify(n)}`, `${s.count}:count`)
      if (n > 200) return fail(`${s.id}: count ${n} is over the limit of 200 pages`, `${s.count}:count`)
      const pages: PluginPage[] = []
      // The distinct images of this set by hash; one bytes object each, shared by every page that uses it.
      const distinct = new Map<string, Uint8Array[]>()
      let pixels = 0
      for (let i = 0; i < n; i++) {
        const res = await call(s, gen, s.page, { ...base, index: i })
        if (res === null) return unmake()
        if (!res.ok) return fail()
        const chk = checkPage(res.value, cfg.paper)
        if (!chk.ok) return fail(`${s.id}: page ${i}: ${chk.why}`, `${s.page}:${chk.code}`)
        // A text cut to its limit leaves the set ready; each cut is one console line.
        for (const cut of chk.cuts) host.hostConsole(s.plugin, `${s.id}: page ${i}: ${cut}`, `${s.page}:cut:text`)
        const rgb = chk.images.map((png) => {
          const h = hashOf(png); const same = distinct.get(h) ?? []
          const found = same.find((b) => sameBytes(b, png))
          if (found !== undefined) return found
          same.push(png); distinct.set(h, same); pixels += pngPixels(png)
          return png
        })
        if (pixels > IMAGE_BUDGET) return fail(`${s.id}: page ${i}: the images of this set are over 32,000,000 pixels in all`, `${s.page}:images`)
        try { for (const png of chk.images) await decode(png) } catch { return fail(`${s.id}: page ${i}: image does not decode`, `${s.page}:decode`) }
        if (!live(k, gen)) return unmake()
        const images: string[] = []
        for (const png of rgb) { const u = URL.createObjectURL(new Blob([new Uint8Array(png)], { type: 'image/png' })); images.push(u); made.push(u) }
        pages.push({ area: s.area, items: chk.items, images, rgb })
      }
      if (!live(k, gen)) return unmake()
      made.length = 0
      r.pages = pages; r.state = 'ready'; r.n = n; changed()
    } catch {
      // Something the host did not expect (a call that rejected, a URL that
      // could not be made): the set ends unavailable, never pending (review M24).
      try { fail(`${s.id}: the host could not make these pages`, `${s.page}:host`) } catch { /* the line is lost; the state stands */ }
    }
  }
  function reaskAll(delay: number) { for (const s of sets) if (active(s)) { ask(s, delay) } ; changed() }
  function plural(n: number) { return n === 1 ? '1 page' : `${n} pages` }

  function build(): PluginPrintView {
    const rows: PrintRow[] = []; const pages: PluginPage[] = []; let blocking: string | null = null; let any = false
    for (const s of sets) {
      const k = keyOf(s); const sv = saved(k); const r = run(k); const stopped = isStopped(s)
      const st = !cfg.open || !sv.on || stopped ? 'idle' : r.state
      if (sv.on && !stopped) any = true
      let status = ''
      // A stopped set says why on its row, in the title's words (review M15).
      if (s.state !== 'running') status = STOPPED_WORDS[s.state]
      else if (st === 'pending') status = 'Getting pages…'
      else if (st === 'ready') status = r.n === 0 ? 'No pages' : plural(r.n)
      else if (st === 'unavailable') status = `${cleanText(s.pluginName, 64)} could not make these pages`
      if (st === 'pending' && blocking === null) blocking = `Waiting for ${cleanText(s.label, 64)} from ${cleanText(s.pluginName, 64)}`
      if (st === 'ready') pages.push(...r.pages)
      const fields: PrintField[] = sv.on && !stopped ? s.options.map((o) => ({ id: o.id, kind: o.kind, label: cleanText(o.label, 64), value: valueOf(k, o), ...(o.min != null ? { min: o.min } : {}), ...(o.max != null ? { max: o.max } : {}), ...(o.step != null ? { step: o.step } : {}), ...(o.kind === 'select' ? { choices: (o.choices ?? []).map((c) => ({ value: c.value, label: cleanText(c.label, 64) })) } : {}) })) : []
      rows.push({ key: k, text: `${cleanText(s.label, 64)} (${cleanText(s.pluginName, 64)})`, checked: sv.on, disabled: stopped, title: s.state === 'running' ? null : STOPPED_WORDS[s.state], status, spinner: st === 'pending', fields })
    }
    return { rows, pages, blocking, drawingPagesBox: !any ? 'hidden' : drawingOn ? 'on' : 'off' }
  }
  host.subscribe((change) => {
    if (change === 'sets' || change === 'language') {
      const prev = new Map(sets.map((s) => [keyOf(s), s]))
      sets = host.sets()
      const now = new Set(sets.map(keyOf))
      for (const k of prev.keys()) if (!now.has(k)) drop(k)
      for (const s of sets) {
        const p = prev.get(keyOf(s))
        if (p && !isStopped(p) && isStopped(s)) drop(keyOf(s))
        // Back from stopped, a language change, or a set that first appears
        // while the dialog is open (a plugin that finished loading, review M23).
        else if ((p && isStopped(p) && !isStopped(s)) || (change === 'language' && p) || (!p && active(s))) ask(s, 300)
      }
      if (!sets.some((s) => saved(keyOf(s)).on && !isStopped(s))) drawingOn = true
    } else reaskAll(300)
    changed()
  })
  return {
    subscribe: (fn) => { subs.add(fn); return () => subs.delete(fn) },
    snapshot: () => (view ??= build()),
    configure(input) {
      const was = cfg
      cfg = { ...input }
      if (!input.open) { if (was.open) { for (const s of sets) drop(keyOf(s)); drawingOn = true; changed() } return }
      if (!was.open) { drawingOn = true; for (const s of sets) ask(s, 0); changed(); return }
      if (JSON.stringify(was) !== JSON.stringify(input)) reaskAll(300)
    },
    setChecked(key, on) {
      const s = sets.find((x) => keyOf(x) === key); if (!s || isStopped(s)) return
      const cur = saved(key)
      setPrintPrefs({ ...getPrintPrefs(), plugins: { ...getPrintPrefs().plugins, [key]: { ...cur, on } } })
      if (on) ask(s, 0); else drop(key)
      if (!sets.some((x) => saved(keyOf(x)).on && !isStopped(x))) drawingOn = true
      changed()
    },
    setOption(key, field, value) {
      const s = sets.find((x) => keyOf(x) === key); const o = s?.options.find((x) => x.id === field); if (!s || !o) return
      let v: Val = value
      if (o.kind === 'number' || o.kind === 'length') { v = typeof value === 'number' && Number.isFinite(value) ? Math.min(o.max ?? Infinity, Math.max(o.min ?? -Infinity, value)) : dflt(o) }
      else if (o.kind === 'text') { v = typeof value === 'string' && value !== '' ? value.slice(0, 1024) : dflt(o) }
      else if (!fits(o, value)) v = dflt(o)
      const cur = saved(key)
      setPrintPrefs({ ...getPrintPrefs(), plugins: { ...getPrintPrefs().plugins, [key]: { ...cur, values: { ...cur.values, [field]: v } } } })
      ask(s, 300); changed()
    },
    setDrawingPages(on) { drawingOn = on; changed() },
    hold() {
      holds++
      let done = false
      return () => {
        if (done) return
        done = true
        if (--holds === 0) for (const u of held.splice(0)) URL.revokeObjectURL(u)
      }
    },
  }
}
