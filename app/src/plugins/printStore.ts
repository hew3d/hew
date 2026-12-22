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
 *
 * Which set governs the job's orientation, whether "Drawing pages" starts on,
 * and the limits one option puts on another
 * (docs/design/plugins/impl/M5-FOLLOWUP-PLAN.md P7 to P23) are read from the
 * saved check marks, the plugin's state and the manifest, never from what a
 * set answered, so the first view after opening is already right.
 */
import { i18n } from '@lingui/core'
import { msg, plural } from '@lingui/core/macro'
import { checkPage, pngPixels } from './printItems'
import { cleanText } from './pluginText'
import type { CallResult } from './hostCore'
import type { ExtraPage, ExtraPagesStore, ExtraPagesView, OptionKind, PrintField, PrintRow, RectMm } from '../print/extraRows'
import type { OptionLimit } from './types'
import { getPrintPrefs, setPrintPrefs } from '../settings/print'

export type SetState = 'running' | 'crashed' | 'blocked'
export interface PrintOptionSource { id: string; kind: OptionKind; label: string; default?: boolean | string | number | null; min?: number | null; max?: number | null; step?: number | null; choices?: { value: string; label: string; limits?: Record<string, OptionLimit> }[] }
export interface PrintSetSource { plugin: string; pluginName: string; id: string; label: string; area: 'drawing' | 'paper'; orientation?: 'portrait' | 'landscape'; count: string; page: string; state: SetState; blockedLine?: string; options: PrintOptionSource[] }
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
interface SetRun { state: 'idle' | 'pending' | 'ready' | 'unavailable'; gen: number; pages: PluginPage[]; timer: ReturnType<typeof setTimeout> | null; wake: (() => void) | null; n: number }

/** Decoded pixels of the distinct images of one set, at most (review M04). */
const IMAGE_BUDGET = 32_000_000
const STOPPED_WORDS = { crashed: msg`This plugin stopped working`, blocked: msg`This plugin is blocked and cannot run now` } as const

/** The page's word for the orientation a governing set names. */
const orientationWord = (o: 'portrait' | 'landscape'): string => (o === 'landscape' ? i18n._(msg`landscape`) : i18n._(msg`portrait`))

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
  // The person's own "Drawing pages" tick; null means not chosen (P13).
  let drawingChoice: boolean | null = null
  // The person's own "Cut list page" tick while a whole-paper set is live; null means not chosen (C2).
  let cutListChoice: boolean | null = null
  const runs = new Map<string, SetRun>()
  const subs = new Set<() => void>()
  let view: PluginPrintView | null = null
  const keyOf = (s: PrintSetSource) => `${s.plugin}/${s.id}`
  /** Ends a pending delay or busy wait now; a wait that is ended resolves, so its ask reaches its liveness check. */
  const stopWait = (r: SetRun) => { if (r.timer) clearTimeout(r.timer); r.timer = null; const w = r.wake; r.wake = null; w?.() }
  const run = (k: string) => { let r = runs.get(k); if (!r) { r = { state: 'idle', gen: 0, pages: [], timer: null, wake: null, n: 0 }; runs.set(k, r) } return r }
  const changed = () => { view = null; for (const f of [...subs]) f() }
  const saved = (k: string) => getPrintPrefs().plugins[k] ?? { on: false, values: {} }
  const isStopped = (s: PrintSetSource) => s.state !== 'running'
  const checkedAndRunning = (s: PrintSetSource) => saved(keyOf(s)).on && !isStopped(s)
  const nameOf = (s: PrintSetSource) => `${cleanText(s.label, 64)} (${cleanText(s.pluginName, 64)})`
  const anyPaperLive = () => sets.some((s) => s.area === 'paper' && checkedAndRunning(s))
  let paperLive = anyPaperLive()
  /** Forgets the tick when whole-paper sets come or go, and when the box hides (P13, D24). */
  function settleDrawingChoice() {
    const now = anyPaperLive()
    if (now !== paperLive || !sets.some(checkedAndRunning)) { drawingChoice = null; cutListChoice = null }
    paperLive = now
  }
  const stoppedWords = (s: PrintSetSource) => (s.state === 'running' ? null : (s.blockedLine ?? i18n._(STOPPED_WORDS[s.state])))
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
  /** The option's static bounds, each replaced by the one a select's current choice puts on it (P18). */
  function rangeOf(s: PrintSetSource, o: PrintOptionSource): { min?: number; max?: number } {
    let min = o.min ?? undefined
    let max = o.max ?? undefined
    if (o.kind === 'number' || o.kind === 'length') {
      for (const sel of s.options) {
        if (sel.kind !== 'select') continue
        const chosen = valueOf(s, sel)
        const limit = sel.choices?.find((c) => c.value === chosen)?.limits?.[o.id]
        min = limit?.min ?? min
        max = limit?.max ?? max
      }
    }
    return { min, max }
  }
  const clamp = (n: number, { min, max }: { min?: number; max?: number }) => Math.min(max ?? Infinity, Math.max(min ?? -Infinity, n))
  /** What a field shows and the plugin gets. The stored value is not rewritten (P19). */
  function valueOf(s: PrintSetSource, o: PrintOptionSource): Val {
    const stored = saved(keyOf(s)).values[o.id]
    const v = fits(o, stored) ? stored : dflt(o)
    return (o.kind === 'number' || o.kind === 'length') && typeof v === 'number' ? clamp(v, rangeOf(s, o)) : v
  }
  const optionsOf = (s: PrintSetSource) => Object.fromEntries(s.options.map((o) => [o.id, valueOf(s, o)]))

  // While a Print holds the pages handed out, their URLs are revoked only
  // when the last hold is released (review M25).
  let holds = 0
  let held: string[] = []
  const revokeUrl = (u: string) => { if (holds > 0) held.push(u); else URL.revokeObjectURL(u) }
  function revoke(r: SetRun) { for (const p of r.pages) for (const u of p.images) revokeUrl(u); r.pages = [] }
  function drop(k: string) { const r = run(k); r.gen++; stopWait(r); revoke(r); r.state = 'idle' }
  const active = (s: PrintSetSource) => cfg.open && saved(keyOf(s)).on && !isStopped(s)

  function ask(s: PrintSetSource, delay: number) {
    const k = keyOf(s); const r = run(k)
    r.gen++; stopWait(r)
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
      await new Promise<void>((resolve) => { const w = run(keyOf(s)); w.wake = resolve; w.timer = setTimeout(() => { w.wake = null; resolve() }, 500) })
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
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
      if (typeof n !== 'number' || !Number.isInteger(n) || n < 0) return fail(`${s.id}: count must be an integer from 0 to 200, got ${JSON.stringify(n)}`, `${s.count}:count`)
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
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
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
        if (!chk.ok) return fail(`${s.id}: page ${i}: ${chk.why}`, `${s.page}:${chk.code}`)
        // A text cut to its limit leaves the set ready; each cut is one console line.
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
        for (const cut of chk.cuts) host.hostConsole(s.plugin, `${s.id}: page ${i}: ${cut}`, `${s.page}:cut:text`)
        const rgb = chk.images.map((png) => {
          const h = hashOf(png); const same = distinct.get(h) ?? []
          const found = same.find((b) => sameBytes(b, png))
          if (found !== undefined) return found
          same.push(png); distinct.set(h, same); pixels += pngPixels(png)
          return png
        })
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
        if (pixels > IMAGE_BUDGET) return fail(`${s.id}: page ${i}: the images of this set are over 32,000,000 pixels in all`, `${s.page}:images`)
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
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
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- console line for the plugin author, English
      try { fail(`${s.id}: the host could not make these pages`, `${s.page}:host`) } catch { /* the line is lost; the state stands */ }
    }
  }
  function reaskAll(delay: number) { for (const s of sets) if (active(s)) { ask(s, delay) } ; changed() }
  function pagesOf(n: number): string { return i18n._(msg`${plural(n, { one: '1 page', other: '# pages' })}`) }

  function build(): PluginPrintView {
    settleDrawingChoice()
    const rows: PrintRow[] = []; const pages: PluginPage[] = []; let blocking: string | null = null; let any = false
    // The first checked, running set in row order that declares an orientation governs the job (P7).
    const governor = sets.find((s) => s.orientation && checkedAndRunning(s))
    const orientation = governor?.orientation ? { value: governor.orientation, by: nameOf(governor) } : null
    for (const s of sets) {
      const k = keyOf(s); const sv = saved(k); const r = run(k); const stopped = isStopped(s)
      const st = !cfg.open || !sv.on || stopped ? 'idle' : r.state
      if (sv.on && !stopped) any = true
      let status = ''
      // A stopped set says why on its row, in the title's words (review M15).
      if (s.state !== 'running') status = stoppedWords(s) ?? ''
      else if (st === 'pending') status = i18n._(msg`Getting pages…`)
      else if (st === 'ready') status = r.n === 0 ? i18n._(msg`No pages`) : pagesOf(r.n)
      else if (st === 'unavailable') { const plugin = cleanText(s.pluginName, 64); status = i18n._(msg`${plugin} could not make these pages`) }
      if (st === 'pending' && blocking === null) { const label = cleanText(s.label, 64); const plugin = cleanText(s.pluginName, 64); blocking = i18n._(msg`Waiting for ${label} from ${plugin}`) }
      if (st === 'ready') pages.push(...r.pages)
      const fields: PrintField[] = sv.on && !stopped ? s.options.map((o) => {
        const { min, max } = rangeOf(s, o)
        return { id: o.id, kind: o.kind, label: cleanText(o.label, 64), value: valueOf(s, o), ...(min !== undefined ? { min } : {}), ...(max !== undefined ? { max } : {}), ...(o.step != null ? { step: o.step } : {}), ...(o.kind === 'select' ? { choices: (o.choices ?? []).map((c) => ({ value: c.value, label: cleanText(c.label, 64) })) } : {}) }
      }) : []
      const overruled = orientation !== null && sv.on && !stopped && s.orientation !== undefined && s.orientation !== orientation.value
      const word = orientation === null ? '' : orientationWord(orientation.value)
      const by = orientation?.by ?? ''
      const note = overruled ? i18n._(msg`Prints in ${word}, set by ${by}`) : null
      rows.push({ key: k, text: nameOf(s), checked: sv.on, disabled: stopped, title: stoppedWords(s), status, spinner: st === 'pending', note, fields })
    }
    const cutListBox = !paperLive ? 'saved' : (cutListChoice ?? false) ? 'on' : 'off'
    return { rows, pages, blocking, drawingPagesBox: !any ? 'hidden' : (drawingChoice ?? !paperLive) ? 'on' : 'off', cutListBox, orientation }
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
      settleDrawingChoice()
    } else reaskAll(300)
    changed()
  })
  return {
    subscribe: (fn) => { subs.add(fn); return () => subs.delete(fn) },
    snapshot: () => (view ??= build()),
    configure(input) {
      const was = cfg
      cfg = { ...input }
      if (was.open !== input.open) { drawingChoice = null; cutListChoice = null }
      settleDrawingChoice()
      if (!input.open) { if (was.open) { for (const s of sets) drop(keyOf(s)); changed() } return }
      if (!was.open) { for (const s of sets) ask(s, 0); changed(); return }
      if (JSON.stringify(was) !== JSON.stringify(input)) reaskAll(300)
    },
    setChecked(key, on) {
      const s = sets.find((x) => keyOf(x) === key); if (!s || isStopped(s)) return
      const cur = saved(key)
      setPrintPrefs({ ...getPrintPrefs(), plugins: { ...getPrintPrefs().plugins, [key]: { ...cur, on } } })
      if (on) ask(s, 0); else drop(key)
      settleDrawingChoice()
      changed()
    },
    setOption(key, field, value) {
      const s = sets.find((x) => keyOf(x) === key); const o = s?.options.find((x) => x.id === field); if (!s || !o) return
      let v: Val = value
      if (o.kind === 'number' || o.kind === 'length') { v = typeof value === 'number' && Number.isFinite(value) ? clamp(value, rangeOf(s, o)) : dflt(o) }
      else if (o.kind === 'text') { v = typeof value === 'string' && value !== '' ? value.slice(0, 1024) : dflt(o) }
      else if (!fits(o, value)) v = dflt(o)
      const cur = saved(key)
      setPrintPrefs({ ...getPrintPrefs(), plugins: { ...getPrintPrefs().plugins, [key]: { ...cur, values: { ...cur.values, [field]: v } } } })
      ask(s, 300); changed()
    },
    setDrawingPages(on) { settleDrawingChoice(); drawingChoice = on; changed() },
    setCutListPage(on) { settleDrawingChoice(); if (!paperLive) return; cutListChoice = on; changed() },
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
