/**
 * The Print dialog's brain (docs/design/printing.md §4), shared by the
 * desktop dialog (`panels/PrintDialog.tsx`) and the phone sheet
 * (`shop/PrintSheet.tsx`): options + preferences, the planned job, the
 * debounced preview renders, vector Line-art drawings, cut-list pages, and
 * the two actions (Print… → the shell's PrintHost, Save PDF… → Hew's own
 * PDF). Pure state and effects — no markup — so the two surfaces can look
 * entirely different and behave identically.
 */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { flushSync } from 'react-dom'
import { plural, t } from '@lingui/core/macro'
import type { ViewportApi } from '../viewport/Viewport'
import type { RenderMode } from '../viewport/SceneRenderer'
import type { Scene as WasmScene } from '../wasm/loader'
import { lineArtSvgForTile, projectAnnotationOverlay, requestLineDrawing, type AnnotationOverlay, type LineArtResult, type LineDrawingData } from './lineArt'
import { buildPrintPdf } from './pdf'
import { blankTile, cutListPageFurniture, cutListRows, cutListRowsPerPage } from './cutList'
import { titleBlockItems } from './furniture'
import type { ExtraPage, ExtraPagesStore, ExtraPagesView, PrintRow } from './extraRows'
import { waitForPrintImages, type PrintPageModel } from './PrintDocument'
import { MANY_PAGES_WARNING, PREVIEW_DPI, pageCountText, type PrintLayout } from './layout'
import { matchNamedPaper, paperLabel, paperSize, orient, type PaperSpec } from './paper'
import { defaultPrintOptions, fitScaleFor, planPrintJob, printDocName, type PrintJob, type PrintOptions, type PrintPlan, type PrintPlanContext, type SceneSource } from './printJob'
import { parseCustomScale, relabelScale, sameScale, scaleDisplay, scalePresetsFor, scaleRatio, type PrintScale } from './scale'
import type { PrintHost } from './printHost'
import { getPrintPrefs, setPrintPrefs, type PrintPrefs } from '../settings/print'
import { getLengthUnit, type LengthFormat } from '../settings/units'
import { regionFromLocale } from '../shop/localeUnits'
import { intlLocale } from '../i18n/format'
import { effectiveDecimalMark, subscribeEffectiveDecimalMark } from '../settings/decimalMark'
import { todayText } from './todayText'
import { defaultPaperForRegion } from './paper'

export interface PrintControllerProps {
  getViewportApi: () => ViewportApi | null
  /** The live kernel scene (vector Line art asks it for the hidden-line drawing). */
  getScene: () => WasmScene | null
  /** The document's Scenes, resolved (for Pages: Each Scene); empty when none. */
  getScenes: () => SceneSource[]
  documentName: string
  /** Active, undrifted Scene name, or null. */
  sceneName: string | null
  printHost: PrintHost
  /** Save PDF…: write the bytes through the shell's file host. Resolves true
   * when saved, false when the user cancelled. */
  savePdf: (bytes: Uint8Array, suggestedName: string) => Promise<boolean>
  /** Test seam: called with the final page models right before the host is
   * invoked (the harness records these). */
  onPagesReady?: (pages: PrintPageModel[], plan: PrintPlan) => void
  /** Phone: no Selection extent (the phone is read-only; isolate is what's
   * visible), no Each Scene, no custom paper. */
  compact?: boolean
  /** Extra page sets and their rows (M5 D29): given only where the preview
   * build wires one; null or absent draws and changes nothing. */
  pluginPrint?: ExtraPagesStore | null
}

/** What the dialogs draw for the extra page sets, in neutral words. */
export interface ExtraPages {
  rows: PrintRow[]
  drawingPagesBox: ExtraPagesView['drawingPagesBox']
  setChecked: (key: string, on: boolean) => void
  setOption: (key: string, field: string, value: boolean | string | number) => void
  setDrawingPages: (on: boolean) => void
}

export type PrintStatus = 'idle' | 'rendering' | 'sent' | 'saved' | 'error'

/** One page in the preview, in job order: drawing pages then cut-list pages. */
export interface PreviewPage {
  /** Global 0-based index. */
  index: number
  layout: PrintLayout
  /** Scene name under Pages = Each Scene, else null. */
  group: string | null
  page: PrintPageModel
}

export interface PrintController {
  opts: PrintOptions
  setOpts: (update: (o: PrintOptions) => PrintOptions) => void
  format: LengthFormat
  compact: boolean
  /** The whole planned job (null before the viewport is ready). */
  job: PrintJob | null
  /** The first (or only) segment — what single-plan controls read. */
  plan: PrintPlan | null
  scenes: SceneSource[]
  hasSelection: boolean
  status: PrintStatus
  progress: { done: number; total: number } | null
  error: string | null
  /** `error` is why Save PDF failed, not why Print did. */
  saveFailed: boolean
  busy: boolean
  canPrint: boolean
  /** Every page of the job for the preview, drawing pages then cut list. */
  previewPages: PreviewPage[]
  /** Number of appended cut-list pages. */
  cutPageCount: number
  /** Rows, options and the "Drawing pages" box; null when nothing supplies them. */
  extras: ExtraPages | null
  /** Whether the "Cut list page" box is ticked (C5: the saved setting, or the per-job choice while a whole-paper set is live). */
  cutListOn: boolean
  /** Ticks or unticks "Cut list page", writing the choice where the box's state lives (C5). */
  setCutList: (on: boolean) => void
  /** The orientation a checked set holds the whole job to, and the name of
   * that set; null when the person's own choice applies. */
  orientationLock: ExtraPagesView['orientation']
  /** Why Print and Save PDF wait or have nothing to print, else null. */
  blockedReason: string | null
  /** The job has nothing visible and the drawing pages are in it. */
  nothingVisible: boolean
  /** Set when the drawing needs more pages than one job can print (idle only). */
  overCeiling: { pagesNeeded: number } | null
  /** Pages that will print: drawing, cut list and extra pages (undefined before the job exists). */
  pageCount: number | undefined
  /** Whole-job vector Line art (else raster). */
  vectorPages: boolean
  /** Why a Line-art job fell back to raster, or what a vector one leaves out. */
  vectorNote: string | null
  /** The footer summary for the idle state ("6 pages (3 × 2) · Letter portrait · 1:1 (1 cm = 1 cm) · print at 100 %"). */
  summary: string
  /** Job title = default PDF file name ("Café table — 1:10"). */
  jobTitle: string
  /** The name the last Save PDF… wrote (for "Saved “….pdf”"). */
  savedName: string | null
  /** Print… : render at print resolution, mount the print root, hand off. */
  doPrint: () => Promise<void>
  /** Save PDF… : Hew's own PDF through the shell's file host. */
  doSavePdf: () => Promise<void>
  /** Largest ladder scale that fits one page; resets the nudge. */
  fit: () => void
  /** Move the tile grid by paper mm (Scaled, tiled). */
  nudge: (dx: number, dy: number) => void
  centerNudge: () => void
  isNudged: boolean
  /** Apply a custom scale from two typed lengths; returns an error string
   * or null when applied. */
  applyCustomScale: (paperText: string, modelText: string) => string | null
  /** Set a custom paper size (mm); returns an error string or null. */
  applyCustomPaper: (wMm: number, hMm: number) => string | null
  switchMode: (mode: PrintOptions['mode']) => void
  presets: PrintScale[]
  /** Index of the current scale in `presets`, or -1 (custom). */
  presetIndex: number
  /** The print root's content once a job was rendered (mount `PrintRoot`). */
  printed: { pages: PrintPageModel[]; layout: PrintLayout; title: string } | null
  /** Set by the desktop dialog when the OS print dialog isn't reachable
   * (`printHost.fallback`) so the view can offer the browser dialog. */
  hasPrintFallback: boolean
  /** Print through the fallback host (browser dialog), when there is one. */
  doPrintFallback: () => Promise<void>
  /** CSS scale that makes 1 paper mm one real millimetre on THIS display
   * (1 when the platform can't say — the CSS 96 dpi rule). */
  trueSizeScale: number
  /** Ask for preview bitmaps at about this many dots per paper inch (the
   * view derives it from the on-screen page size); clamped and rounded. */
  setPreviewDpi: (dpi: number) => void
  /** Ask for ONE page's bitmap at a sharper dpi (the 100 % view) — rendered
   * on its own so the rest of the grid is left alone; null clears it. */
  setInspect: (req: { index: number; dpi: number } | null) => void
  /** The inspect bitmap once it lands (job page index → object URL). */
  inspectImage: { index: number; url: string } | null
}

/** Preview bitmaps are rendered for at most this many drawing pages per
 * job; later pages keep their furniture but show no image. */
export const PREVIEW_IMAGE_BUDGET = 24
/** Sharpest preview bitmap (the 100 % view on a dense display). */
export const PREVIEW_DPI_MAX = 220
const CUSTOM_PAPER_MIN_MM = 50
const CUSTOM_PAPER_MAX_MM = 1200
/** The custom-size and custom-scale error texts, resolved when shown. */
function customPaperError(): string {
  const min = CUSTOM_PAPER_MIN_MM
  const max = CUSTOM_PAPER_MAX_MM
  return t`Paper must be between ${min} mm and ${max} mm.`
}
function customPaperParseError(): string {
  return t`Enter sizes like “216 mm” or “11 in”.`
}
function customScaleParseError(): string {
  return t`Enter a length like “1 cm”, “1in” or “3/8″”.`
}
function customScaleRangeError(): string {
  return t`Scale must be between 1:1000 and 20:1.`
}

function lineArtBitmapNote(reason: string): string {
  return t`Line art printed as a bitmap (${reason})`
}

function prefsToOptions(prefs: PrintPrefs, format: LengthFormat): PrintOptions {
  const base = defaultPrintOptions(format, prefs.paper)
  const mode = prefs.lastMode
  const scaled = prefs.scaled
  return {
    ...base,
    mode,
    paper: prefs.paper,
    orientation: prefs.orientation,
    margin: prefs.margin,
    style: mode === 'standard' ? prefs.standard.style : scaled.style,
    includeGuides: mode === 'standard' ? prefs.standard.includeGuides : scaled.includeGuides,
    includeGridAxes: prefs.standard.includeGridAxes,
    zoom: prefs.standard.zoom,
    titleBlock: mode === 'standard' ? prefs.standard.titleBlock : scaled.titleBlock,
    marks: scaled.marks,
    overlap: scaled.overlap,
    scaleBar: scaled.scaleBar,
    hiddenDashed: scaled.hiddenDashed,
    cutList: prefs.cutList,
    // A stored scale carries its label from whenever it was saved; label it
    // as it reads today (the two lengths are what is stored).
    scale: relabel(scaled.scale ?? base.scale, format),
    extent: scaled.extent,
    view: scaled.view,
  }
}

function relabel(scale: PrintScale, format: LengthFormat): PrintScale {
  if (scale.kind !== 'preset') return relabelScale(scale, format)
  const match = scalePresetsFor(format).find((p) => sameScale(p, scale))
  return match ?? scale
}

function optionsToPrefs(prev: PrintPrefs, o: PrintOptions): PrintPrefs {
  const std = o.mode === 'standard'
  return {
    ...prev,
    paper: o.paper,
    // A hand-picked paper ends the one-time OS/locale seeding.
    paperSeeded: prev.paperSeeded || JSON.stringify(o.paper) !== JSON.stringify(prev.paper),
    orientation: o.orientation,
    margin: o.margin,
    lastMode: o.mode,
    cutList: o.cutList,
    standard: std ? { style: o.style, includeGuides: o.includeGuides, includeGridAxes: o.includeGridAxes, titleBlock: o.titleBlock, zoom: o.zoom } : { ...prev.standard, includeGridAxes: o.includeGridAxes, zoom: o.zoom },
    scaled: std
      ? { ...prev.scaled, scale: o.scale, extent: o.extent, view: o.view, marks: o.marks, overlap: o.overlap, scaleBar: o.scaleBar, hiddenDashed: o.hiddenDashed }
      : { style: o.style, includeGuides: o.includeGuides, hiddenDashed: o.hiddenDashed, overlap: o.overlap, marks: o.marks, scaleBar: o.scaleBar, titleBlock: o.titleBlock, scale: o.scale, extent: o.extent, view: o.view },
  }
}

/** Seed the paper from the locale the first time; on desktop the OS default
 * (`PrintHost.defaults`) replaces that seed asynchronously below, still only
 * while nothing was chosen by hand. */
function seededPrefs(): PrintPrefs {
  const p = getPrintPrefs()
  if (p.paperSeeded) return p
  const region = typeof navigator === 'undefined' ? null : regionFromLocale(navigator.language)
  const next: PrintPrefs = { ...p, paper: defaultPaperForRegion(region), paperSeeded: false }
  setPrintPrefs(next)
  return next
}

function switchModeOpts(o: PrintOptions, mode: PrintOptions['mode']): PrintOptions {
  if (o.mode === mode) return o
  const prefs = getPrintPrefs()
  const src = mode === 'standard' ? prefs.standard : prefs.scaled
  return { ...o, mode, style: src.style, includeGuides: src.includeGuides, titleBlock: src.titleBlock }
}

function renderOptions(opts: PrintOptions, plan: PrintPlan, dpi: number, format: 'image/png' | 'image/jpeg', quality: number) {
  return {
    hiddenOverride: plan.scene?.hidden ?? null,
    sectionOverride: plan.scene !== null && plan.scene.section !== undefined ? plan.scene.section : undefined,
    style: opts.style,
    includeGuides: opts.includeGuides,
    includeGridAxes: opts.mode === 'standard' && opts.includeGridAxes,
    includeAnnotations: opts.includeDimensions,
    restrictTo: plan.restrictTo,
    dpi,
    format,
    quality,
  }
}

/** "6 pages (3 × 2) · Letter portrait · 1:1 (1 cm = 1 cm) · print at 100 %". */
export function summaryText(job: PrintJob, plan: PrintPlan, opts: PrintOptions, extraPages = 0, remainingPages?: number): string {
  const pageTotal = job.totalPages
  const sceneCount = job.plans.length
  // Drawing pages left out: the line names what remains, with no scale.
  if (remainingPages !== undefined) {
    const paper = paperLabel(opts.paper)
    const sheet = plan.layout.page.orientation === 'portrait' ? t`${paper} portrait` : t`${paper} landscape`
    return [plural(remainingPages, { one: '# page', other: '# pages' }), sheet].join(' · ')
  }
  const count =
    job.plans.length === 1
      ? pageCountText(plan.layout)
      : `${plural(pageTotal, { one: '# page', other: '# pages' })} · ${plural(sceneCount, { one: '# Scene', other: '# Scenes' })}`
  const paper = paperLabel(opts.paper)
  const sheet = plan.layout.page.orientation === 'portrait' ? t`${paper} portrait` : t`${paper} landscape`
  const parts = [extraPages > 0 ? t`${count} + ${extraPages} cut list` : count, sheet]
  if (plan.scaleText !== null) parts.push(plan.scaleText, t`print at 100 %`)
  return parts.join(' · ')
}

/** Name of the one selected part, for the title block; null when the
 * selection is empty, plural, or unnamed. */
function selectionName(scene: WasmScene | null, sel: { objects: bigint[]; instances: bigint[] }): string | null {
  if (scene === null) return null
  const n = sel.objects.length + sel.instances.length
  if (n !== 1) return null
  try {
    if (sel.objects.length === 1) return scene.object_name(sel.objects[0]) ?? null
    const id = sel.instances[0]
    const own = scene.instance_name(id)
    if (own !== undefined && own !== '') return own
    const def = scene.instance_def(id)
    return def === undefined ? null : (scene.component_name(def) ?? null)
  } catch {
    return null
  }
}

/** True when the window is in X-ray or Wireframe: the vector line drawing
 *  knows nothing of either, so the job prints as a bitmap of what is shown.
 *  An api without `getRenderMode` (older or fake) is normal rendering. */
export function modeForcesBitmap(api: { getRenderMode?: () => RenderMode }): boolean {
  const mode = api.getRenderMode?.()
  return mode !== undefined && mode !== 'shaded'
}

/**
 * The plan context. The date is read afresh each time the context
 * recomputes, as it always was, and the UI language is one of the
 * dependencies (docs/design/pdf-fonts.md decision 26).
 */
export function usePlanContext({
  documentName,
  sceneName,
  unitFormat,
  selectionName,
  uiLocale,
}: Omit<PrintPlanContext, 'dateText' | 'selectionName'> & { selectionName: string | null; uiLocale: string }): PrintPlanContext {
  return useMemo<PrintPlanContext>(
    () => ({
      documentName,
      sceneName,
      unitFormat,
      dateText: todayText(new Date(), uiLocale, typeof navigator === 'undefined' ? [] : navigator.languages),
      selectionName,
    }),
    [documentName, sceneName, unitFormat, selectionName, uiLocale],
  )
}

const NO_VIEW: ExtraPagesView = { rows: [], pages: [], blocking: null, drawingPagesBox: 'hidden', cutListBox: 'saved', orientation: null }
const noSubscribe = (): (() => void) => () => undefined
const noSnapshot = (): ExtraPagesView => NO_VIEW

export function usePrintController({ getViewportApi, getScene, getScenes, documentName, sceneName, printHost, savePdf, onPagesReady, compact = false, pluginPrint = null }: PrintControllerProps): PrintController {
  const format = getLengthUnit()
  const store = pluginPrint
  // The store's own changes reach the view at once (an answer, a click), but
  // not while this hook is itself inside `configure`, which runs in an effect
  // where React cannot flush on demand.
  const configuring = useRef(false)
  const subscribe = useCallback(
    (onChange: () => void) => (store === null ? noSubscribe() : store.subscribe(() => (configuring.current ? onChange() : flushSync(onChange)))),
    [store],
  )
  const view = useSyncExternalStore(subscribe, store === null ? noSnapshot : store.snapshot)
  const drawingOn = view.drawingPagesBox !== 'off'
  const extraPageCount = view.pages.length
  const [opts, setOptsState] = useState<PrintOptions>(() => {
    const o = prefsToOptions(seededPrefs(), format)
    // The phone has no Selection extent (read-only; isolate is what is
    // visible): a desktop-persisted 'selection' falls back to Model here.
    return compact && o.extent === 'selection' ? { ...o, extent: 'model' } : o
  })
  const [revision, setRevision] = useState(0)
  const [previewUrls, setPreviewUrls] = useState<(string | null)[]>([])
  const [status, setStatus] = useState<PrintStatus>('idle')
  const statusRef = useRef(status)
  statusRef.current = status
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null)
  const [error, setError] = useState<string | null>(null)
  // The failure in `error` was Save PDF's, not Print's.
  const [saveFailed, setSaveFailed] = useState(false)
  const [savedName, setSavedName] = useState<string | null>(null)
  /** The print root's content, captured when the job was rendered — never
   * the live plan, which may have moved on. */
  const [printed, setPrinted] = useState<{ pages: PrintPageModel[]; layout: PrintLayout; title: string } | null>(null)
  const [trueSizeScale, setTrueSizeScale] = useState(1)
  useEffect(() => {
    if (printHost.screenMmPerPx === undefined) return
    let cancelled = false
    void printHost.screenMmPerPx().then((mmPerPx) => {
      if (cancelled || mmPerPx === null) return
      // CSS lays out 1 mm as 96/25.4 px; the display really shows 1/mmPerPx px per mm.
      setTrueSizeScale(1 / mmPerPx / (96 / 25.4))
    })
    return () => {
      cancelled = true
    }
  }, [printHost])
  const printUrlsRef = useRef<string[]>([])
  const previewUrlsRef = useRef<string[]>([])
  const mountedRef = useRef(true)

  const api = getViewportApi()
  const selection = useMemo(() => api?.getSelectedIds() ?? { objects: [], instances: [] }, [api, revision])
  const hasSelection = selection.objects.length + selection.instances.length > 0
  // The dialog is modal, but the selection can still change under it (⌘A
  // reaches the app's global handler; a Scene switch elsewhere). Re-read it
  // after any key or pointer release and re-plan when it differs.
  const selectionKeyRef = useRef('')
  selectionKeyRef.current = `${selection.objects.join(',')}|${selection.instances.join(',')}`
  useEffect(() => {
    if (api === null) return
    const check = (): void => {
      // The job is frozen while pages render (see setOpts).
      if (statusRef.current === 'rendering') return
      const s = api.getSelectedIds()
      const key = `${s.objects.join(',')}|${s.instances.join(',')}`
      if (key !== selectionKeyRef.current) setRevision((r) => r + 1)
    }
    window.addEventListener('keyup', check, true)
    window.addEventListener('pointerup', check, true)
    return () => {
      window.removeEventListener('keyup', check, true)
      window.removeEventListener('pointerup', check, true)
    }
  }, [api])
  const selName = useMemo(() => selectionName(getScene(), selection), [getScene, selection])

  const ctx = usePlanContext({ documentName, sceneName, unitFormat: format, selectionName: selName, uiLocale: intlLocale() })

  const setOpts = useCallback((update: (o: PrintOptions) => PrintOptions) => {
    // While pages are rendering the job is frozen: an option change would
    // re-plan under the running pass (and re-measure the extent through the
    // scene's print-pass seams). Controls are disabled then too; this is the
    // belt to that brace (keyboard shortcuts, arrow-key nudge).
    if (statusRef.current === 'rendering') return
    setOptsState((o) => {
      const next = update(o)
      setPrintPrefs(optionsToPrefs(getPrintPrefs(), next))
      return next
    })
    // A change after a handoff starts a fresh job: back to the summary line.
    setStatus((st) => (st === 'sent' || st === 'saved' || st === 'error' ? 'idle' : st))
    // Re-read the viewport (selection, hidden set, section plane, Scenes) on
    // every option change — the dialog is modal, so this is when it matters.
    setRevision((r) => r + 1)
  }, [])

  // The "Cut list page" box writes to the store while a whole-paper set is live (C5), else to the saved setting.
  const setCutList = useCallback(
    (on: boolean) => {
      if (store !== null && view.cutListBox !== 'saved') {
        if (statusRef.current === 'rendering') return
        store.setCutListPage(on)
        return
      }
      setOpts((o) => ({ ...o, cutList: on }))
    },
    [store, view.cutListBox, setOpts],
  )

  // ---- plan (pure, cheap): every option change and every viewport read.
  // Resolved once per open (and per `revision`), NOT per render — App
  // re-renders often and a fresh array would re-plan and re-render previews.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const scenes = useMemo(() => (compact ? [] : getScenes()), [revision])
  // Losing the selection falls Extent back to Model (§4).
  useEffect(() => {
    if (opts.mode === 'scaled' && opts.extent === 'selection' && !hasSelection) setOptsState((o) => ({ ...o, extent: 'model' }))
  }, [hasSelection, opts.mode, opts.extent])
  // The effective "Cut list page" value (C5): the saved setting, unless a whole-paper set is live.
  const cutListOn = view.cutListBox === 'saved' ? opts.cutList : view.cutListBox === 'on'
  // Cut-list rows (when on) — their page count feeds the job's numbering.
  // Their lengths are written with the decimal mark, so it rebuilds them.
  const decimalMark = useSyncExternalStore(subscribeEffectiveDecimalMark, effectiveDecimalMark)
  const cutRows = useMemo(() => {
    if (!cutListOn) return []
    const scene = getScene()
    return scene === null ? [] : cutListRows(scene, format)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cutListOn, format, decimalMark, revision])
  // Planning can fail transiently: a Selection extent or a Scene's hidden
  // set measures through a print pass on the scene, and a preview render's
  // own pass may be mid-flight at that instant (passes are exclusive). Such
  // a failure is retried shortly, not left as a dead dialog.
  const planFailedRef = useRef(false)
  // A set that holds the job to an orientation wins over the preference,
  // which stays as the person left it. Else, with "Drawing pages" off, an
  // automatic orientation is portrait, not the model's shape (D24).
  const governed = view.orientation?.value
  const planOpts = useMemo<PrintOptions>(() => {
    if (governed !== undefined) return { ...opts, orientation: governed }
    return drawingOn || opts.orientation !== 'auto' ? opts : { ...opts, orientation: 'portrait' }
  }, [opts, drawingOn, governed])
  const job = useMemo<PrintJob | null>(() => {
    if (api === null) return null
    try {
      // Plan once to learn the real page geometry (a tiled Scaled job's
      // drawing area is shorter by the overlap band), size the cut list on
      // THAT layout, then re-plan with the appended pages counted into
      // "Page x of y" — so the reservation and the rendered cut-list pages
      // agree by construction.
      const first = planPrintJob(planOpts, api, ctx, scenes, undefined, 0)
      planFailedRef.current = false
      if ((cutRows.length === 0 && extraPageCount === 0) || first.plans.length === 0) return first
      const n = cutRows.length === 0 ? 0 : Math.ceil(cutRows.length / cutListRowsPerPage(first.plans[0].layout))
      return planPrintJob(planOpts, api, ctx, scenes, undefined, n + extraPageCount)
    } catch {
      planFailedRef.current = true
      return null
    }
    // `revision` forces a re-plan when the viewport moved without an option change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, planOpts, ctx, scenes, cutRows, extraPageCount, revision])
  useEffect(() => {
    if (job !== null || api === null || !planFailedRef.current) return
    const t = setTimeout(() => setRevision((r) => r + 1), 150)
    return () => clearTimeout(t)
  }, [job, api, revision])
  const plan: PrintPlan | null = job?.plans[0] ?? null

  // Vector Line art (Scaled + Line art): one hidden-line drawing per plan
  // (per Scene under Each Scene), sliced per tile into SVG. Falls back to
  // raster (with a note) when the kernel refuses the model as too complex.
  type VectorSeg = { svgs: (string | null)[]; drawing: LineDrawingData | null; annotations: AnnotationOverlay | null; fallbackNote: string | null }
  const vectors = useMemo<(VectorSeg | null)[]>(() => {
    if (job === null || api === null || opts.mode !== 'scaled' || opts.style !== 'lineart' || job.empty || !drawingOn) return []
    const scene = getScene()
    if (scene === null) return []
    return job.plans.map((plan): VectorSeg | null => {
      const first = plan.pages[0]?.request.camera
      if (first === undefined || first.kind !== 'ortho') return null
      const sc = plan.scene
      const liveSection = api.getSectionState()
      const sectionState = sc !== null && sc.section !== undefined ? sc.section : liveSection
      const hidden = sc?.hidden ?? api.getHiddenIds()
      // The vector drawing is a hidden-line projection of the edges and knows
      // nothing of X-ray or Wireframe, so those modes print as a bitmap of
      // what is on screen.
      if (modeForcesBitmap(api)) {
        return { svgs: [], drawing: null, annotations: null, fallbackNote: t`Line art printed as a bitmap — X-ray and Wireframe print as shown on screen.` }
      }
      // A Scene with nothing to show is a blank page, not a reason to print
      // every other page as a bitmap.
      const res: LineArtResult = plan.empty ? { kind: 'ok', drawing: { coords: new Float64Array(0), kinds: new Uint8Array(0), sids: new BigUint64Array(0), bounds: null } } : requestLineDrawing({
        scene,
        camera: first,
        section: sectionState !== null && sectionState.active ? { origin: sectionState.origin, normal: sectionState.normal } : null,
        hidden,
        hiddenAuthoritative: sc?.hidden !== null && sc?.hidden !== undefined,
        only: plan.restrictTo === null ? null : { objects: [...plan.restrictTo.objects], instances: [...plan.restrictTo.instances] },
        includeHidden: opts.hiddenDashed,
        bitmapFallback: true,
      })
      if (res.kind !== 'ok') {
        return { svgs: [], drawing: null, annotations: null, fallbackNote: res.kind === 'too-complex' ? t`Line art printed as a bitmap — the model is too complex for vector line work.` : lineArtBitmapNote(res.message) }
      }
      const annotations = opts.includeDimensions ? projectAnnotationOverlay(api.collectAnnotationDrawing(), first) : null
      const ratio = scaleRatio(opts.scale)
      const svgs = plan.pages.map((p) => lineArtSvgForTile(res.drawing, p.tile, plan.layout, ratio, { hiddenDashed: opts.hiddenDashed, annotations }))
      return { svgs, drawing: res.drawing, annotations, fallbackNote: null }
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [job, api, opts.mode, opts.style, opts.hiddenDashed, opts.includeDimensions, revision, drawingOn])
  /** True when every segment rendered vector (else the whole job is raster). */
  const vectorPages = vectors.length > 0 && vectors.every((v) => v !== null && v.drawing !== null)
  // The line drawing has no guides in it: say so rather than drop them unsaid,
  // unless the document is known to have none.
  const vectorNote = vectors.find((v) => v !== null && v.fallbackNote !== null)?.fallbackNote ?? (vectorPages && opts.includeGuides && (getScene()?.guide_ids?.().length ?? 1) > 0 ? t`Guides are not drawn in line art.` : null)
  /** SVG for global page index `i` (vector jobs). */
  const vectorSvgAt = useCallback(
    (i: number): string | null => {
      if (job === null || !vectorPages) return null
      let k = i
      for (let p = 0; p < job.plans.length; p++) {
        const n = job.plans[p].pages.length
        if (k < n) return vectors[p]?.svgs[k] ?? null
        k -= n
      }
      return null
    },
    [job, vectorPages, vectors],
  )

  // Cut-list pages appended after the drawing pages (furniture only).
  const cutPages = useMemo<PrintPageModel[]>(() => {
    if (job === null || plan === null || cutRows.length === 0) return []
    const per = cutListRowsPerPage(plan.layout)
    const n = Math.ceil(cutRows.length / per)
    // With the drawing pages left out the rest are numbered from 1.
    const lead = drawingOn ? job.totalPages : 0
    const total = lead + n + extraPageCount
    return Array.from({ length: n }, (_, i) => {
      const pageIndex = lead + i
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- cut-list page id, not shown as copy
      const tile = blankTile(plan.layout, pageIndex, `CL${i + 1}`)
      const furniture = cutListPageFurniture(plan.layout, cutRows, i, {
        documentName: printDocName(documentName),
        pageNumber: pageIndex + 1,
        totalPages: total,
        dateText: ctx.dateText,
        titleBlock: opts.titleBlock,
      })
      return { tile, furniture, imageUrl: null, blank: true }
    })
  }, [job, plan, cutRows, documentName, ctx.dateText, format, opts.titleBlock, drawingOn, extraPageCount])

  // Extra pages (M5 D14): furniture-only pages after the cut list. A page for
  // the drawing area carries Hew's title block and page line; a whole-paper
  // page carries only its own items.
  const extraModels = useMemo<PrintPageModel[]>(() => {
    if (job === null || plan === null || view.pages.length === 0) return []
    const lead = (drawingOn ? job.totalPages : 0) + cutPages.length
    const total = lead + view.pages.length
    return view.pages.map((page: ExtraPage, k): PrintPageModel => {
      const pageIndex = lead + k
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- extra page id, not shown as copy
      const tile = blankTile(plan.layout, pageIndex, `X${k + 1}`)
      const furniture = [...page.items]
      if (page.area === 'drawing' && opts.titleBlock) {
        const pageNumber = pageIndex + 1
        furniture.push(
          ...titleBlockItems(plan.layout, {
            documentName: printDocName(documentName),
            subtitle: '',
            centerMain: null,
            centerSub: null,
            showScaleBar: false,
            tileId: null,
            pageText: t`Page ${pageNumber} of ${total}`,
            dateText: ctx.dateText,
          }).filter((it) => !(it.kind === 'text' && it.role === 'title-view' && it.text === '')),
        )
      }
      return { tile, furniture, imageUrl: null, blank: true, images: page.images }
    })
  }, [job, plan, view.pages, cutPages.length, documentName, ctx.dateText, opts.titleBlock, drawingOn])

  // ---- preview: debounced re-render at `previewDpi` (the view sets it from
  // how large the pages are on screen — a big dialog or the 100 % view
  // wants a sharper bitmap than a thumbnail), capped at 24 tiles; the
  // previous images stay until the new ones land.
  const [previewDpi, setPreviewDpiState] = useState(PREVIEW_DPI)
  const setPreviewDpi = useCallback((dpi: number) => {
    const d = Math.max(PREVIEW_DPI, Math.min(PREVIEW_DPI_MAX, Math.round(dpi / 10) * 10))
    setPreviewDpiState((cur) => (cur === d ? cur : d))
  }, [])
  useEffect(() => {
    if (api === null || job === null || job.empty || status === 'rendering' || !drawingOn) return
    if (vectorPages) {
      setPreviewUrls([])
      return
    }
    let cancelled = false
    const t = setTimeout(() => {
      void (async () => {
        const urls: (string | null)[] = []
        let budget = PREVIEW_IMAGE_BUDGET
        try {
          for (const plan of job.plans) {
            const scale = previewDpi / plan.layout.dpi
            const take = Math.min(plan.pages.length, Math.max(0, budget))
            budget -= take
            const requests = plan.pages.slice(0, take).map((p) => ({
              camera: p.request.camera,
              widthPx: Math.max(1, Math.round(p.request.widthPx * scale)),
              heightPx: Math.max(1, Math.round(p.request.heightPx * scale)),
            }))
            const blobs = requests.length === 0 ? [] : await api.renderPrintPages(requests, renderOptions(opts, plan, previewDpi, 'image/jpeg', 0.88))
            if (cancelled || !mountedRef.current) {
              for (const u of urls) if (u !== null) URL.revokeObjectURL(u)
              return
            }
            for (let i = 0; i < plan.pages.length; i++) urls.push(blobs[i] !== undefined ? URL.createObjectURL(blobs[i]) : null)
          }
          for (const u of previewUrlsRef.current) URL.revokeObjectURL(u)
          previewUrlsRef.current = urls.filter((u): u is string => u !== null)
          setPreviewUrls(urls)
        } catch {
          if (!cancelled && mountedRef.current) setPreviewUrls([])
        }
      })()
    }, 150)
    return () => {
      cancelled = true
      clearTimeout(t)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, job, status, vectorPages, previewDpi, drawingOn])

  // ---- inspect: one page at a sharper dpi, rendered on its own.
  const [inspectReq, setInspectReqState] = useState<{ index: number; dpi: number } | null>(null)
  const setInspect = useCallback((req: { index: number; dpi: number } | null) => {
    setInspectReqState((cur) => {
      if (req === null) return cur === null ? cur : null
      const dpi = Math.max(PREVIEW_DPI, Math.min(PREVIEW_DPI_MAX, Math.round(req.dpi / 10) * 10))
      return cur !== null && cur.index === req.index && cur.dpi === dpi ? cur : { index: req.index, dpi }
    })
  }, [])
  const [inspectImage, setInspectImage] = useState<{ index: number; url: string } | null>(null)
  const inspectUrlRef = useRef<string | null>(null)
  useEffect(() => {
    if (api === null || job === null || job.empty || status === 'rendering' || inspectReq === null || vectorPages || !drawingOn) {
      if (inspectReq === null || vectorPages || !drawingOn) {
        if (inspectUrlRef.current !== null) URL.revokeObjectURL(inspectUrlRef.current)
        inspectUrlRef.current = null
        setInspectImage(null)
      }
      return
    }
    const jp = job.pages[inspectReq.index]
    if (jp === undefined) return
    const plan = job.plans[jp.plan]
    let cancelled = false
    const t = setTimeout(() => {
      void (async () => {
        try {
          const scale = inspectReq.dpi / plan.layout.dpi
          const req = { camera: jp.page.request.camera, widthPx: Math.max(1, Math.round(jp.page.request.widthPx * scale)), heightPx: Math.max(1, Math.round(jp.page.request.heightPx * scale)) }
          const blobs = await api.renderPrintPages([req], renderOptions(opts, plan, inspectReq.dpi, 'image/jpeg', 0.9))
          if (cancelled || !mountedRef.current || blobs[0] === undefined) return
          const url = URL.createObjectURL(blobs[0])
          if (inspectUrlRef.current !== null) URL.revokeObjectURL(inspectUrlRef.current)
          inspectUrlRef.current = url
          setInspectImage({ index: inspectReq.index, url })
        } catch {
          /* the grid bitmap stands */
        }
      })()
    }, 100)
    return () => {
      cancelled = true
      clearTimeout(t)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, job, status, vectorPages, inspectReq, drawingOn])
  useEffect(
    () => () => {
      if (inspectUrlRef.current !== null) URL.revokeObjectURL(inspectUrlRef.current)
      inspectUrlRef.current = null
    },
    [],
  )

  // Desktop: the OS default paper seeds the preference once (never over a
  // hand-picked paper; the locale seed stands until this answers).
  useEffect(() => {
    if (getPrintPrefs().paperSeeded) return
    if (printHost.defaults === undefined) {
      setPrintPrefs({ ...getPrintPrefs(), paperSeeded: true })
      return
    }
    let cancelled = false
    void printHost.defaults().then((d) => {
      if (cancelled || getPrintPrefs().paperSeeded) return
      const prefs = getPrintPrefs()
      if (d !== null) {
        const named = matchNamedPaper(d.paperWmm, d.paperHmm)
        const paper: PaperSpec = named ?? { w_mm: Math.min(d.paperWmm, d.paperHmm), h_mm: Math.max(d.paperWmm, d.paperHmm) }
        setPrintPrefs({ ...prefs, paper, paperSeeded: true })
        setOptsState((o) => ({ ...o, paper }))
      } else {
        setPrintPrefs({ ...prefs, paperSeeded: true })
      }
    })
    return () => {
      cancelled = true
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      for (const u of previewUrlsRef.current) URL.revokeObjectURL(u)
      for (const u of printUrlsRef.current) URL.revokeObjectURL(u)
      previewUrlsRef.current = []
      printUrlsRef.current = []
    }
  }, [])

  const extras = useMemo<ExtraPages | null>(
    () =>
      store === null
        ? null
        : {
            rows: view.rows,
            drawingPagesBox: view.drawingPagesBox,
            setChecked: (key, on) => store.setChecked(key, on),
            setOption: (key, field, value) => store.setOption(key, field, value),
            setDrawingPages: (on) => store.setDrawingPages(on),
          },
    [store, view.rows, view.drawingPagesBox],
  )
  // Tell the store what the pages are made for: the paper as oriented, the
  // drawing rectangle and the title block. Closed again when the dialog goes.
  const configured = useRef<Parameters<ExtraPagesStore['configure']>[0] | null>(null)
  const paperNow = plan === null ? null : orient(paperSize(opts.paper), plan.layout.page.orientation)
  const drawingRect = plan?.layout.page.drawing ?? null
  useEffect(() => {
    if (store === null || paperNow === null || drawingRect === null) return
    const input = { open: true, paper: { w: paperNow.w, h: paperNow.h }, drawing: { x: drawingRect.x, y: drawingRect.y, w: drawingRect.w, h: drawingRect.h }, titleBlock: opts.titleBlock }
    configured.current = input
    configuring.current = true
    try {
      store.configure(input)
    } finally {
      configuring.current = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [store, paperNow?.w, paperNow?.h, drawingRect?.x, drawingRect?.y, drawingRect?.w, drawingRect?.h, opts.titleBlock])
  useEffect(
    () => () => {
      if (store !== null && configured.current !== null) {
        configuring.current = true
        try {
          store.configure({ ...configured.current, open: false })
        } finally {
          configuring.current = false
        }
      }
      configured.current = null
    },
    [store],
  )

  const busy = status === 'rendering'
  const leftOut = !drawingOn
  const pageCount = job === null ? undefined : (leftOut ? 0 : job.totalPages) + cutPages.length + extraModels.length
  const nothingVisible = drawingOn && job !== null && job.empty
  // The drawing needs more pages than one job can print: nothing is printed or saved until the scale or paper changes.
  const overCeiling = drawingOn && job !== null && status === 'idle' ? job.overCeiling : null
  // The reason under the buttons: a set still being asked, or no page left (D15, D24).
  const blockedReason: string | null = view.blocking ?? (leftOut && pageCount === 0 ? t`Nothing to print` : null)
  const canPrint = job !== null && !nothingVisible && !(drawingOn && job.overCeiling !== null) && !busy && blockedReason === null

  /** Render every drawing page of the job at print resolution (per segment,
   * with that Scene's hidden/section), returning blobs in job page order. */
  const renderJobRasters = useCallback(
    async (j: PrintJob, onProgress: (done: number, total: number) => void): Promise<Blob[]> => {
      if (api === null) throw new Error('viewport not ready')
      const out: Blob[] = []
      if (!drawingOn) return out
      let done = 0
      for (const plan of j.plans) {
        const blobs = await api.renderPrintPages(
          plan.pages.map((p) => p.request),
          renderOptions(opts, plan, plan.layout.dpi, opts.style === 'lineart' ? 'image/png' : 'image/jpeg', 0.92),
          (d) => onProgress(done + d, j.totalPages),
        )
        done += plan.pages.length
        out.push(...blobs)
      }
      return out
    },
    [api, opts, drawingOn],
  )

  const printWith = useCallback(
    async (host: PrintHost) => {
      if (api === null || job === null || !canPrint) return
      // The extra pages' object URLs stay alive until the print job is done,
      // even if the store drops their set meanwhile (review M25).
      const release = store?.hold?.() ?? null
      setStatus('rendering')
      setError(null)
      setSaveFailed(false)
      const drawingTotal = drawingOn ? job.totalPages : 0
      setProgress({ done: 0, total: drawingTotal })
      try {
        let models: PrintPageModel[] = []
        if (!drawingOn) {
          // The drawing pages are left out: nothing is rendered.
        } else if (vectorPages) {
          models = job.pages.map((jp, i) => ({ tile: jp.page.tile, furniture: jp.page.furniture, imageUrl: null, vectorSvg: vectorSvgAt(i) }))
        } else {
          const blobs = await renderJobRasters(job, (done, total) => setProgress({ done, total }))
          for (const u of printUrlsRef.current) URL.revokeObjectURL(u)
          const urls = blobs.map((b) => URL.createObjectURL(b))
          printUrlsRef.current = urls
          models = job.pages.map((jp, i) => ({ tile: jp.page.tile, furniture: jp.page.furniture, imageUrl: urls[i] ?? null }))
        }
        models = [...models, ...cutPages, ...extraModels]
        if (!mountedRef.current) {
          // Closed mid-render: nothing goes to the OS dialog (it would print
          // the live DOM, not the pages), and the bitmaps are released.
          for (const u of printUrlsRef.current) URL.revokeObjectURL(u)
          printUrlsRef.current = []
          return
        }
        const layout = job.plans[0].layout
        setPrinted({ pages: models, layout, title: job.jobTitle })
        onPagesReady?.(models, job.plans[0])
        // Let React commit the print root, then wait for the images to decode.
        await new Promise<void>((r) => setTimeout(r, 0))
        await waitForPrintImages()
        if (!mountedRef.current) return
        const paper = orient(paperSize(opts.paper), layout.page.orientation)
        await host.print({ paperWmm: paper.w, paperHmm: paper.h, landscape: layout.page.orientation === 'landscape', jobTitle: job.jobTitle })
        if (mountedRef.current) setStatus('sent')
      } catch (err) {
        console.error('[print] failed:', err)
        if (mountedRef.current) {
          setStatus('error')
          setError(err instanceof Error ? err.message : String(err))
        }
      } finally {
        release?.()
        if (mountedRef.current) setProgress(null)
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, job, canPrint, drawingOn, opts, onPagesReady, vectors, vectorPages, cutPages, extraModels, renderJobRasters, vectorSvgAt, store],
  )
  const printNow = useCallback(() => printWith(printHost), [printWith, printHost])
  const printFallbackNow = useCallback(async () => {
    if (printHost.fallback !== undefined) await printWith(printHost.fallback)
  }, [printWith, printHost])

  const saveNow = useCallback(async () => {
    if (api === null || job === null || !canPrint) return
    setStatus('rendering')
    setError(null)
    setProgress({ done: 0, total: drawingOn ? job.totalPages : 0 })
    try {
      const rasters: (Blob | null)[] = !drawingOn || vectorPages ? job.pages.map(() => null) : await renderJobRasters(job, (done, total) => setProgress({ done, total }))
      const ratio = scaleRatio(opts.scale)
      const bytes = await buildPrintPdf({
        pages: [
          ...(drawingOn ? job.pages : []).map((jp, i) => {
            const v = vectorPages ? vectors[jp.plan] : null
            return {
              tile: jp.page.tile,
              furniture: jp.page.furniture,
              layout: job.plans[jp.plan].layout,
              raster: rasters[i] ?? null,
              vector: v !== null && v !== undefined && v.drawing !== null ? { drawing: v.drawing, ratio, hiddenDashed: opts.hiddenDashed, annotations: v.annotations } : null,
            }
          }),
          ...cutPages.map((p) => ({ tile: p.tile, furniture: p.furniture, layout: job.plans[0].layout, raster: null, vector: null, blank: true })),
          ...extraModels.map((p, k) => ({ tile: p.tile, furniture: p.furniture, layout: job.plans[0].layout, raster: null, vector: null, blank: true, images: view.pages[k].rgb })),
        ],
        title: job.jobTitle,
      })
      if (!mountedRef.current) return // closed mid-render: no file appears unasked
      const name = job.jobTitle.replace(/[\\/:*?"<>|]/g, '-')
      const ok = await savePdf(bytes, name)
      if (mountedRef.current) {
        setSavedName(ok ? name : null)
        setStatus(ok ? 'saved' : 'idle')
      }
    } catch (err) {
      console.error('[print] save pdf failed:', err)
      if (mountedRef.current) {
        setStatus('error')
        setSaveFailed(true)
        setError(err instanceof Error ? err.message : String(err))
      }
    } finally {
      if (mountedRef.current) setProgress(null)
    }
  }, [api, job, canPrint, drawingOn, opts, savePdf, vectors, vectorPages, cutPages, extraModels, view.pages, renderJobRasters])

  // A click on Print or Save PDF while a field still has focus (review M12):
  // the buttons keep the focus on mousedown, so the click lands; the click
  // then commits the field by blurring it. That may make a set pending, so
  // the action waits for the next render and goes ahead once nothing waits;
  // it is dropped if Print is then blocked for another reason.
  const [queued, setQueued] = useState<'print' | 'fallback' | 'pdf' | null>(null)
  const commitThen = useCallback((action: 'print' | 'fallback' | 'pdf', now: () => Promise<void>): Promise<void> => {
    const el = typeof document === 'undefined' ? null : document.activeElement
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement) {
      el.blur()
      setQueued(action)
      return Promise.resolve()
    }
    return now()
  }, [])
  // A change of the decimal mark rewrites the chosen scale's label.
  useEffect(
    () => subscribeEffectiveDecimalMark(() => setOptsState((o) => ({ ...o, scale: relabel(o.scale, format) }))),
    [format],
  )

  const doPrint = useCallback(() => commitThen('print', printNow), [commitThen, printNow])
  const doPrintFallback = useCallback(() => commitThen('fallback', printFallbackNow), [commitThen, printFallbackNow])
  const doSavePdf = useCallback(() => commitThen('pdf', saveNow), [commitThen, saveNow])
  useEffect(() => {
    if (queued === null) return
    if (canPrint) {
      setQueued(null)
      void (queued === 'print' ? printNow() : queued === 'fallback' ? printFallbackNow() : saveNow())
    } else if (view.blocking === null) setQueued(null)
  }, [queued, canPrint, view.blocking, printNow, printFallbackNow, saveNow])

  const presets = useMemo(() => scalePresetsFor(format), [format])
  const presetIndex = presets.findIndex((p) => sameScale(p, opts.scale))

  const applyCustomScale = useCallback(
    (paperText: string, modelText: string): string | null => {
      const s = parseCustomScale(paperText, modelText, format)
      if (s === null) {
        // Distinguish "unparseable" from "out of range" for the message.
        const probe = parseCustomScale(paperText, modelText, format, { unbounded: true })
        return probe === null ? customScaleParseError() : customScaleRangeError()
      }
      setOpts((o) => ({ ...o, scale: s }))
      return null
    },
    [format, setOpts],
  )

  const applyCustomPaper = useCallback(
    (wMm: number, hMm: number): string | null => {
      if (!isFinite(wMm) || !isFinite(hMm)) return customPaperParseError()
      if (wMm < CUSTOM_PAPER_MIN_MM || hMm < CUSTOM_PAPER_MIN_MM || wMm > CUSTOM_PAPER_MAX_MM || hMm > CUSTOM_PAPER_MAX_MM) return customPaperError()
      setOpts((o) => ({ ...o, paper: { w_mm: Math.min(wMm, hMm), h_mm: Math.max(wMm, hMm) } }))
      return null
    },
    [setOpts],
  )

  const fit = useCallback((): void => {
    if (plan === null) return
    const s = fitScaleFor(plan, format)
    if (s !== null) setOpts((o) => ({ ...o, scale: s, nudgeMm: { dx: 0, dy: 0 } }))
  }, [plan, format, setOpts])

  const nudge = useCallback((dx: number, dy: number) => setOpts((o) => ({ ...o, nudgeMm: { dx: o.nudgeMm.dx + dx, dy: o.nudgeMm.dy + dy } })), [setOpts])
  const centerNudge = useCallback(() => setOpts((o) => ({ ...o, nudgeMm: { dx: 0, dy: 0 } })), [setOpts])
  const switchMode = useCallback((mode: PrintOptions['mode']) => setOpts((o) => switchModeOpts(o, mode)), [setOpts])

  const previewPages = useMemo<PreviewPage[]>(() => {
    if (job === null || plan === null || nothingVisible) return []
    const drawn = drawingOn ? job.pages : []
    const out: PreviewPage[] = drawn.map((jp, i) => ({
      index: i,
      layout: job.plans[jp.plan].layout,
      group: job.plans[jp.plan].scene?.name ?? null,
      page: { tile: jp.page.tile, furniture: jp.page.furniture, imageUrl: previewUrls[i] ?? null, vectorSvg: vectorSvgAt(i) },
    }))
    cutPages.forEach((page, k) => out.push({ index: drawn.length + k, layout: plan.layout, group: null, page }))
    extraModels.forEach((page, k) => out.push({ index: drawn.length + cutPages.length + k, layout: plan.layout, group: null, page }))
    return out
  }, [job, plan, previewUrls, vectorSvgAt, cutPages, extraModels, drawingOn, nothingVisible])

  const summary = job === null || plan === null ? '' : summaryText(job, plan, opts, cutPages.length, drawingOn ? undefined : pageCount)
  const isNudged = plan !== null && (plan.layout.nudgeMm.dx !== 0 || plan.layout.nudgeMm.dy !== 0)

  return {
    opts,
    setOpts,
    format,
    compact,
    job,
    plan,
    scenes,
    hasSelection,
    status,
    progress,
    error,
    saveFailed,
    busy,
    canPrint,
    previewPages,
    cutPageCount: cutPages.length,
    extras,
    cutListOn,
    setCutList,
    orientationLock: view.orientation,
    blockedReason,
    nothingVisible,
    overCeiling,
    pageCount,
    vectorPages,
    vectorNote,
    summary,
    jobTitle: job?.jobTitle ?? '',
    savedName,
    doPrint,
    doSavePdf,
    fit,
    nudge,
    centerNudge,
    isNudged,
    applyCustomScale,
    applyCustomPaper,
    switchMode,
    presets,
    presetIndex,
    printed,
    hasPrintFallback: printHost.fallback !== undefined,
    doPrintFallback,
    trueSizeScale,
    setPreviewDpi,
    setInspect,
    inspectImage,
  }
}

/** For Print and Save PDF: pressing the button leaves the focus where it
 *  is, so a field being edited is committed by the click, not by a blur
 *  that could disable the button under the pointer (review M12). */
export function keepFieldFocus(e: { preventDefault(): void }): void {
  e.preventDefault()
}

export { MANY_PAGES_WARNING, scaleDisplay }
