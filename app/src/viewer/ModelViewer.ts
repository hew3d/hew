/**
 * The read-only 3D viewer, for the Library and for other websites
 * (docs/design/model-viewer.md). No framework: it owns a canvas, a
 * `SceneRenderer`, a `CameraRig`, three's `OrbitControls`, a scene in the
 * viewer kernel and its own controls. Its two hosts are the `<hew-viewer>`
 * element and the Library's React wrapper.
 *
 * ## Hosting it
 *
 * Construct it with an element or shadow root to fill; the viewer is as large
 * as that container, which must have a size of its own. It starts in
 * `loading`. Then call `load(bytes)`. A host that fetches the file itself
 * calls `setLoading()` first and `showError('fetch')` if the fetch fails.
 * The latest of `load`, `setLoading` and `showError` wins. The "idle"
 * placeholder an embed shows before its first click is the host's.
 *
 * The host owns the live settings: it calls `setTheme`, `setLength`,
 * `setStrings` and `setRealisticMaterials` when they change, and `dispose()` when the viewer closes,
 * which frees the kernel scene and releases the WebGL context.
 *
 * ## Focus, keyboard and the page
 *
 * The viewer takes focus on pointer-down, and for a finger on a tap, so the
 * start of a swipe does not take it. With `yieldsToPage` (the embed), the
 * wheel and a finger's drag are the page's until the viewer has focus: a
 * click or a tap gives it (and selects, as any other does), and one outside
 * takes it back. Without it (the Library) both are always the viewer's.
 *
 * While the viewer is inside a group or
 * component, an Escape that reaches its root leaves one level and goes no
 * further. At the top level the event passes through. A host whose own
 * handler sees an Escape that never reached the viewer (focus on one of the
 * host's controls) calls `handleEscape()` and acts only when it returns
 * false. Keys pressed during IME composition are ignored.
 *
 * ## What a test can read
 *
 * The root element (`element`) carries `data-state`, `data-error`,
 * `data-render-mode` (`shaded` or `xray`), `data-context` (entered node
 * keys, outermost first), `data-selection` (a node key, or
 * `member:<instance>:<object>`) and, after each frame, `data-camera`: JSON
 * with `projection`, `eye`, `target`, `up`, `fov`, `zoom`, `width` and
 * `height`.
 *
 * Nothing here reaches the app's kernel, settings or failure handlers. A
 * fault inside the viewer ends in its own error state.
 */

import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { isComposingKey } from '../input/keyboard'
import { collectLeafIds, nodeKey, nodeRefFromJs } from '../panels/nodeModel'
import { formatLengthWith, type LengthFormat, type Precision } from '../units/lengthFormat'
import { dynamicClipPlanes, targetAtDepth, zoomFloorFor } from '../viewport/cameraDepth'
import { CameraRig, DEFAULT_FOV_DEG } from '../viewport/cameraRig'
import { createFatLineContext, type FatLineContext } from '../viewport/fatLine'
import { HOME_EYE_OFFSET, MOUNT_LIMITS, orthoZoomBounds, zoomExtentsViewLimits, type CameraViewLimits } from '../viewport/math'
import { MultiClickTracker } from '../viewport/multiClick'
import { stopInertia } from '../viewport/orbitDragSwitch'
import { RenderScheduler } from '../viewport/renderScheduler'
import { CANVAS_CLEAR_COLOR, MODEL_LIGHT_RIG, MODEL_SUN_POSITION, REFLECTION_STRENGTH } from '../viewport/sceneLook'
import { SceneRenderer } from '../viewport/SceneRenderer'
import { createReflectionEnvironment, type ReflectionEnvironment } from '../viewport/studioEnvironment'
import { expandByVisibleObject } from '../viewport/visibleBounds'
import { Chrome, type ViewerState, type ViewerStrings } from './chrome'
import {
  clickPick,
  computeHidden,
  contextScope,
  doubleClickPick,
  initialContextState,
  leaveLevel,
  type ViewerContextState,
  type ViewerPick,
} from './context'
import { loadErrorKind, loadErrorNeedsHew, partCard, sniffFormat, type PartCard, type ViewerErrorKind } from './inspect'
import { loadViewerKernel, type ViewerKernel, type ViewerScene } from './loadViewerKernel'

export type { ViewerState, ViewerStrings } from './chrome'
export type { ViewerErrorKind } from './inspect'
export { isViewerEvent, VIEWER_ROOT_ATTRIBUTE } from './viewerRoot'

/** How lengths are written (D28). */
export interface ViewerLength {
  format: LengthFormat
  /** Absent: the format's default. */
  precision?: Precision
  /** A BCP 47 tag; it decides the decimal separator. */
  locale: string
}

/** The SketchUp viewer kernel (design D18). */
export type SkpViewerScene = ViewerScene & {
  load_skp_begin(bytes: Uint8Array): string
  load_skp_step(): string
  load_skp_cancel(): void
}
export interface SkpViewerKernel {
  createScene(): SkpViewerScene
}
export interface SkpKernelSource {
  /** The page's current skp kernel. */
  load(): Promise<SkpViewerKernel>
  /** After a trap; a no-op when `kernel` is no longer current. */
  discard(kernel: SkpViewerKernel): void
}
/** What `ModelViewer.load` resolves to (design D18). */
export interface ViewerLoadResult {
  state: 'ready' | 'empty' | 'error' | 'superseded'
  error?: ViewerErrorKind
  format?: 'hew' | 'skp'
  sketchupVersion?: string
}

export interface ModelViewerOptions {
  /** What the viewer fills. */
  container: HTMLElement | ShadowRoot
  strings: ViewerStrings
  /** Already resolved: a host that follows the system passes the result. */
  theme: 'light' | 'dark'
  length: ViewerLength
  /** Draw materials that have metallic or roughness set with reflections.
   *  Already resolved, like the theme. Default: no. */
  realisticMaterials?: boolean
  /** The opening view: fitted (the default), or the camera saved in the
   *  file where it has one (D37). "Fit" always fits. */
  view?: 'fit' | 'saved'
  /** Draws the "Hew" link in the lower right (D43). Default: no. */
  hewLink?: boolean
  /** Given, an error shows "Try again", which calls this. */
  onRetry?: () => void
  /** The wheel and finger drags scroll the page unless the viewer has focus
   *  (D19, D39), for a viewer that sits in a scrolling page. Default: no. */
  yieldsToPage?: boolean
  /** Whether to skip animation. Default: the system's preference. */
  reducedMotion?: () => boolean
  /** Where the kernel module is, when the script is not bundled with it.
   *  The first load on the page decides (`loadViewerKernel`). */
  wasmUrl?: URL | string
  onStateChange?: (state: ViewerState) => void
  /** Absent: SketchUp bytes show `not-hew` (design D18). */
  skpKernel?: SkpKernelSource
}

/** The device pixel ratio the canvas is drawn at, at most. */
const MAX_PIXEL_RATIO = 2
/** How far the pointer may travel and still click, in CSS pixels. */
const CLICK_SLOP_PX = 4
const TOUCH_CLICK_SLOP_PX = 10
/** The margin "Fit" leaves around the model, as Zoom Extents does. */
const FIT_MARGIN = 1.2
const FIT_ANIMATION_MS = 300
/** The least polar angle of a free orbit: the main view's. */
const ORBIT_POLE_MARGIN = Math.atan(0.001)

type Vec3 = [number, number, number]

interface Pose {
  eye: THREE.Vector3
  target: THREE.Vector3
  up: THREE.Vector3
  fov: number
}

/** A finger that is down and may turn out to be tapping the viewer. */
interface Tap {
  pointerId: number
  x: number
  y: number
}

/** A canvas and what draws on it; gone when its WebGL context is. */
interface Graphics {
  gl: THREE.WebGLRenderer
  canvas: HTMLCanvasElement
  rig: CameraRig
  controls: OrbitControls
  fatLines: FatLineContext
  /** What reflective materials reflect, built when one first asks. */
  environment: ReflectionEnvironment
  detach: () => void
}

/** A loaded file. */
interface Model {
  scene: ViewerScene
  three: THREE.Scene
  renderer: SceneRenderer
  ambient: THREE.AmbientLight
  sun: THREE.DirectionalLight
}

/** The pointer press that may turn out to be a click. */
interface Press {
  /** 2 for the second press of a double-click or double-tap. */
  count: number
  pointerId: number
  x: number
  y: number
  slop: number
  moved: boolean
}

/** Whether a finger lifted close enough to where it went down to have
 *  tapped. */
function isTapRelease(tap: Tap, ev: PointerEvent): boolean {
  return Math.hypot(ev.clientX - tap.x, ev.clientY - tap.y) <= TOUCH_CLICK_SLOP_PX
}

function prefersReducedMotion(): boolean {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- a media query
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches
}

/** Lets the spinner reach the screen before a load blocks the thread. */
function nextPaint(): Promise<void> {
  return new Promise((resolve) => {
    // The timer alone covers a hidden tab, where no frame comes.
    const fallback = setTimeout(resolve, 100)
    requestAnimationFrame(() => {
      setTimeout(() => {
        clearTimeout(fallback)
        resolve()
      }, 0)
    })
  })
}

/** What `load_skp_begin` and `load_skp_step` answer, as JSON (design D21). */
interface SkpProgress {
  phase: 'idle' | 'shapes' | 'objects' | 'finishing' | 'done' | 'failed'
  done: number
  total: number
  reason?: 'not-skp' | 'version' | 'damaged' | 'empty' | 'too-large'
  version?: string
}

/** How long a run of steps may hold the thread before the viewer lets the
 *  page paint (design D21). */
const STEP_BATCH_MS = 50

/** The share of the whole import a phase has done (design D23). */
function overallProgress(progress: SkpProgress): number {
  const fraction = progress.total > 0 ? Math.min(1, Math.max(0, progress.done / progress.total)) : 0
  switch (progress.phase) {
    case 'shapes':
      return fraction * 0.5
    case 'objects':
      return 0.5 + fraction * 0.45
    case 'finishing':
      return 0.95
    default:
      return 0
  }
}

/** A trap of the kernel's instance, or running out of memory in it. */
function isTrap(error: unknown): boolean {
  return error instanceof WebAssembly.RuntimeError || error instanceof RangeError
}

const SUPERSEDED: ViewerLoadResult = { state: 'superseded' }

/** A world-space ray through a point in normalized device coordinates. */
function makeWorldRay(ndcX: number, ndcY: number, camera: THREE.Camera): { origin: Vec3; direction: Vec3 } {
  const near = new THREE.Vector3(ndcX, ndcY, -1).unproject(camera)
  const far = new THREE.Vector3(ndcX, ndcY, 1).unproject(camera)
  const dir = far.sub(near).normalize()
  return { origin: [near.x, near.y, near.z], direction: [dir.x, dir.y, dir.z] }
}

/** The `up` a stored camera should leave on the camera: the world's, except
 *  looking straight up or down, where the stored one fixes the heading. */
function levelledUp(eye: THREE.Vector3, target: THREE.Vector3, up: THREE.Vector3): THREE.Vector3 {
  const dir = target.clone().sub(eye)
  const length = dir.length()
  if (length === 0 || Math.abs(dir.z) / length > 0.9995) return up.clone()
  return new THREE.Vector3(0, 0, 1)
}

const round = (n: number): number => Math.round(n * 1e6) / 1e6
const triple = (v: THREE.Vector3): Vec3 => [round(v.x), round(v.y), round(v.z)]

export class ModelViewer {
  /** The viewer's root element, a child of the container. */
  readonly element: HTMLDivElement

  private readonly options: ModelViewerOptions
  private readonly chrome: Chrome
  private readonly reducedMotion: () => boolean
  private strings: ViewerStrings
  private theme: 'light' | 'dark'
  private length: ViewerLength
  private realisticMaterials: boolean

  private currentState: ViewerState = { kind: 'loading' }
  private graphics: Graphics | null = null
  private model: Model | null = null
  private session: ViewerContextState = initialContextState()
  private card: PartCard | null = null
  private insideName: string | null = null
  private xray = false
  private worldLimits: CameraViewLimits = { ...MOUNT_LIMITS, minDistance: zoomFloorFor(MOUNT_LIMITS.far) }
  /** Raised by everything that supersedes a load in flight. */
  private generation = 0
  private disposed = false
  /** The SketchUp scene being built; the viewer's until it is shown or
   *  dropped (design D21). */
  private pending: SkpViewerScene | null = null
  private loadedFormat: 'hew' | 'skp' | undefined
  private loadedVersion: string | undefined

  private readonly scheduler: RenderScheduler
  private readonly resizeObserver: ResizeObserver | null
  private tween: { from: Pose; to: Pose; start: number; limits: CameraViewLimits } | null = null
  /** The opening fit ran before the container had a size. */
  private refitOnResize = false
  private press: Press | null = null
  private tap: Tap | null = null
  /** A touch that started here while another document element had focus. */
  private outsideTap: Tap | null = null
  private readonly pointers = new Set<number>()
  private readonly clicks = new MultiClickTracker()

  constructor(options: ModelViewerOptions) {
    this.options = options
    this.strings = options.strings
    this.theme = options.theme
    this.length = options.length
    this.realisticMaterials = options.realisticMaterials === true
    this.reducedMotion = options.reducedMotion ?? prefersReducedMotion

    const retry = options.onRetry
    this.chrome = new Chrome(
      options.container,
      {
        back: () => this.guard(() => void this.handleEscape()),
        toggleXray: () => this.setXray(!this.xray),
        fit: () => this.fit(),
        retry: retry === undefined ? undefined : () => this.callHost(retry),
      },
      {
        hewLink: options.hewLink === true,
        reducedMotion: this.reducedMotion(),
        yieldsToPage: options.yieldsToPage === true,
      },
    )
    this.element = this.chrome.root

    this.scheduler = new RenderScheduler(
      {
        requestFrame: (callback) => requestAnimationFrame(callback),
        cancelFrame: (handle) => cancelAnimationFrame(handle),
      },
      () => this.guard(() => this.scheduler.onFrame(this.renderFrame())),
    )
    this.scheduler.setVisible(!document.hidden)
    document.addEventListener('visibilitychange', this.onVisibility)

    this.element.addEventListener('keydown', this.onKeyDown)
    this.element.addEventListener('pointerdown', this.onPointerDownCapture, true)
    this.element.addEventListener('pointerdown', this.onPointerDownDone)
    this.element.addEventListener('pointerup', this.onTapUp)
    this.element.addEventListener('pointercancel', this.onTapCancel)
    if (options.yieldsToPage === true) {
      // Not every touch browser moves focus for a tap on plain page content.
      document.addEventListener('pointerdown', this.onDocumentPointerDown, true)
      document.addEventListener('pointerup', this.onDocumentPointerUp, true)
    }
    // Capture on the root runs before OrbitControls' listener on the canvas,
    // bubble after it.
    this.element.addEventListener('wheel', this.onWheelCapture, { capture: true, passive: true })
    this.element.addEventListener('wheel', this.onWheelDone, { passive: true })

    this.resizeObserver = typeof ResizeObserver === 'function' ? new ResizeObserver(() => this.guard(() => this.resize())) : null
    this.resizeObserver?.observe(this.element)

    this.updateChrome()
    this.publishState()
  }

  // ---------------------------------------------------------------- the host

  get state(): ViewerState {
    return this.currentState
  }

  /** The format of what is shown or was last loaded, set before the state
   *  turns `ready` or `empty` and cleared when a load starts. */
  get format(): 'hew' | 'skp' | undefined {
    return this.loadedFormat
  }

  /** The SketchUp version a `.skp` was saved by ("SketchUp 2019"), when the
   *  file says. */
  get sketchupVersion(): string | undefined {
    return this.loadedVersion
  }

  /**
   * Shows a `.hew` file or, with a `skpKernel` option, a SketchUp file,
   * replacing whatever is shown, from the opening view with x-ray off. The
   * first four bytes decide which, not the name (design D17). Resolves once
   * the viewer has reached `ready`, `empty` or `error`, or the load has been
   * superseded. Never rejects. The main thread blocks while a large model
   * loads; a SketchUp file yields to the page between batches.
   */
  async load(bytes: Uint8Array): Promise<ViewerLoadResult> {
    if (this.disposed) return SUPERSEDED
    const format = sniffFormat(bytes)
    const skp = this.options.skpKernel
    if (format === 'unknown' || (format === 'skp' && skp === undefined)) {
      this.showError('not-hew')
      return { state: 'error', error: 'not-hew' }
    }
    this.setLoading()
    const generation = this.generation
    const superseded = (): boolean => this.disposed || generation !== this.generation
    if (format === 'skp') return this.loadSkp(bytes, skp as SkpKernelSource, superseded)

    let kernel: ViewerKernel
    try {
      kernel = await loadViewerKernel(this.options.wasmUrl)
    } catch (error) {
      console.warn('[hew viewer] the kernel did not load', error)
      if (superseded()) return SUPERSEDED
      this.setState({ kind: 'error', error: 'fetch' })
      return { state: 'error', error: 'fetch' }
    }
    await nextPaint()
    if (superseded()) return SUPERSEDED

    let graphics: Graphics
    try {
      graphics = this.ensureGraphics()
    } catch (error) {
      console.warn('[hew viewer] no WebGL', error)
      this.setState({ kind: 'error', error: 'webgl' })
      return { state: 'error', error: 'webgl' }
    }

    let scene: ViewerScene | null = null
    try {
      scene = kernel.createScene()
      scene.load(bytes)
    } catch (error) {
      console.warn('[hew viewer] the file did not load', error)
      this.free(scene)
      const needsHew = loadErrorNeedsHew(error)
      const kind = loadErrorKind(error)
      this.setState({ kind: 'error', error: kind, ...(needsHew !== null ? { needsHew } : {}) })
      return { state: 'error', error: kind }
    }

    this.loadedFormat = 'hew'
    try {
      this.show(graphics, scene)
    } catch (error) {
      // `show` makes `scene` the model's as soon as it can fail.
      this.fault(error)
    }
    return this.resultOfState()
  }

  /** The result the state the viewer is in stands for. */
  private resultOfState(): ViewerLoadResult {
    const state = this.currentState
    if (state.kind === 'error') return { state: 'error', error: state.error }
    if (state.kind === 'ready' || state.kind === 'empty') {
      return {
        state: state.kind,
        ...(this.loadedFormat !== undefined ? { format: this.loadedFormat } : {}),
        ...(this.loadedVersion !== undefined ? { sketchupVersion: this.loadedVersion } : {}),
      }
    }
    return SUPERSEDED
  }

  /** The order of design D21: WebGL, kernel, scene, one paint, then the file
   *  in batches. */
  private async loadSkp(
    bytes: Uint8Array,
    source: SkpKernelSource,
    superseded: () => boolean,
  ): Promise<ViewerLoadResult> {
    let graphics: Graphics
    try {
      graphics = this.ensureGraphics()
    } catch (error) {
      console.warn('[hew viewer] no WebGL', error)
      this.setState({ kind: 'error', error: 'webgl' })
      return { state: 'error', error: 'webgl' }
    }

    let kernel: SkpViewerKernel
    try {
      kernel = await source.load()
    } catch (error) {
      console.warn('[hew viewer] the SketchUp kernel did not load', error)
      if (superseded()) return SUPERSEDED
      this.setState({ kind: 'error', error: 'fetch' })
      return { state: 'error', error: 'fetch' }
    }
    if (superseded()) return SUPERSEDED

    let scene: SkpViewerScene
    try {
      scene = kernel.createScene()
    } catch (error) {
      return this.skpFailed(error, kernel, source, null)
    }
    this.pending = scene
    await nextPaint()
    if (superseded()) return SUPERSEDED

    let progress: SkpProgress
    try {
      progress = JSON.parse(scene.load_skp_begin(bytes)) as SkpProgress
    } catch (error) {
      return this.skpFailed(error, kernel, source, scene)
    }
    let batchStart = performance.now()
    let shown = 0
    while (progress.phase !== 'done' && progress.phase !== 'failed') {
      try {
        progress = JSON.parse(scene.load_skp_step()) as SkpProgress
      } catch (error) {
        return this.skpFailed(error, kernel, source, scene)
      }
      if (progress.phase === 'done' || progress.phase === 'failed') break
      if (performance.now() - batchStart >= STEP_BATCH_MS) {
        shown = Math.max(shown, overallProgress(progress))
        this.setState({ kind: 'loading', progress: shown })
        await nextPaint()
        if (superseded()) return SUPERSEDED
        batchStart = performance.now()
      }
    }

    if (progress.phase === 'failed') {
      this.dropPending()
      switch (progress.reason) {
        case 'empty':
          this.loadedFormat = 'skp'
          this.setState({ kind: 'empty' })
          return this.resultOfState()
        case 'version':
          return this.skpError('skp-unsupported')
        case 'too-large':
          return this.skpError('too-large')
        case 'not-skp':
          return this.skpError('not-hew')
        default:
          return this.skpError('damaged')
      }
    }

    // The pending scene is the shown one's replacement from here on.
    this.pending = null
    this.loadedFormat = 'skp'
    this.loadedVersion = progress.version
    try {
      this.show(graphics, scene as unknown as ViewerScene)
    } catch (error) {
      this.fault(error)
    }
    return this.resultOfState()
  }

  private skpError(error: ViewerErrorKind): ViewerLoadResult {
    this.setState({ kind: 'error', error })
    return { state: 'error', error }
  }

  /** A throw from the SketchUp kernel. A trap or an out-of-memory means its
   *  instance cannot be trusted: the pending scene is dropped without a call
   *  into it, and the page's source is told to start a fresh instance (design
   *  D22). Anything else is a damaged file. */
  private skpFailed(
    error: unknown,
    kernel: SkpViewerKernel,
    source: SkpKernelSource,
    scene: SkpViewerScene | null,
  ): ViewerLoadResult {
    console.warn('[hew viewer] the SketchUp file did not load', error)
    if (isTrap(error)) {
      this.pending = null
      source.discard(kernel)
      return this.skpError('too-large')
    }
    if (scene !== null) this.dropPending()
    return this.skpError('damaged')
  }

  /** Cancels the SketchUp import in flight, if any, and frees its scene. */
  private dropPending(): void {
    const scene = this.pending
    this.pending = null
    if (scene === null) return
    try {
      scene.load_skp_cancel()
    } catch (error) {
      console.warn('[hew viewer] cancel failed', error)
    }
    this.free(scene)
  }

  /** Drops the model and shows the spinner: the host is fetching a file. */
  setLoading(): void {
    if (this.disposed) return
    this.generation += 1
    this.clearModel()
    this.loadedFormat = undefined
    this.loadedVersion = undefined
    this.setState({ kind: 'loading' })
  }

  /** Drops the model and shows an error the host found: `fetch`. */
  showError(error: ViewerErrorKind): void {
    if (this.disposed) return
    this.generation += 1
    this.clearModel()
    this.loadedFormat = undefined
    this.loadedVersion = undefined
    this.setState({ kind: 'error', error })
  }

  setTheme(theme: 'light' | 'dark'): void {
    if (this.disposed || theme === this.theme) return
    this.theme = theme
    this.guard(() => {
      this.graphics?.gl.setClearColor(CANVAS_CLEAR_COLOR[theme])
      if (this.model !== null) {
        this.lightModel(this.model)
        this.model.renderer.setReflectionStrength(REFLECTION_STRENGTH[theme])
        this.model.renderer.setEdgeTheme(theme)
        if (this.session.context.length > 0) this.model.renderer.refreshThemeDependentIsolation()
      }
      this.updateChrome()
      this.scheduler.request()
    })
  }

  /** The Realistic Materials setting changed. */
  setRealisticMaterials(on: boolean): void {
    if (this.disposed || on === this.realisticMaterials) return
    this.realisticMaterials = on
    this.guard(() => {
      this.model?.renderer.setRealisticMaterials(on)
      this.scheduler.request()
    })
  }

  /** The unit, precision or number locale changed. */
  setLength(length: ViewerLength): void {
    if (this.disposed) return
    this.length = length
    this.guard(() => {
      this.model?.renderer.refreshAnnotations()
      this.updateChrome()
      this.scheduler.request()
    })
  }

  /** The language changed. */
  setStrings(strings: ViewerStrings): void {
    if (this.disposed) return
    this.strings = strings
    this.guard(() => {
      this.readSession()
      this.updateChrome()
    })
  }

  /** The fitted view from the home direction (D20). Keeps the context and
   *  the selection. */
  fit(): void {
    if (this.currentState.kind !== 'ready') return
    this.guard(() => this.fitView(!this.reducedMotion()))
  }

  setXray(on: boolean): void {
    if (this.currentState.kind !== 'ready') return
    this.guard(() => {
      this.xray = on
      this.model?.renderer.setRenderMode(on ? 'xray' : 'shaded')
      this.element.setAttribute('data-render-mode', on ? 'xray' : 'shaded')
      this.updateChrome()
      this.scheduler.request()
    })
  }

  /** Whether an Escape now would leave a level, not go to the host. */
  get consumesEscape(): boolean {
    return this.currentState.kind === 'ready' && this.session.context.length > 0
  }

  /** Leaves one level, if the viewer is inside one. Returns whether it did. */
  handleEscape(): boolean {
    if (!this.consumesEscape || this.model === null) return false
    const { scene } = this.model
    this.guard(() => this.setSession(leaveLevel(scene, this.session)))
    return true
  }

  focus(): void {
    this.element.focus({ preventScroll: true })
  }

  /** Frees the kernel scene, releases the WebGL context and removes the
   *  viewer from its container. Safe to call twice. */
  dispose(): void {
    if (this.disposed) return
    this.disposed = true
    this.generation += 1
    this.resizeObserver?.disconnect()
    document.removeEventListener('visibilitychange', this.onVisibility)
    this.element.removeEventListener('keydown', this.onKeyDown)
    this.element.removeEventListener('pointerdown', this.onPointerDownCapture, true)
    this.element.removeEventListener('pointerdown', this.onPointerDownDone)
    this.element.removeEventListener('pointerup', this.onTapUp)
    this.element.removeEventListener('pointercancel', this.onTapCancel)
    document.removeEventListener('pointerdown', this.onDocumentPointerDown, true)
    document.removeEventListener('pointerup', this.onDocumentPointerUp, true)
    this.element.removeEventListener('wheel', this.onWheelCapture, { capture: true })
    this.element.removeEventListener('wheel', this.onWheelDone)
    this.clearModel()
    this.disposeGraphics()
    this.chrome.dispose()
  }

  // ------------------------------------------------------------------- state

  /** A listener must not throw: the page's own failure handlers would take a
   *  viewer's fault for the host's. */
  private guard(run: () => void): void {
    try {
      run()
    } catch (error) {
      this.fault(error)
    }
  }

  private fault(error: unknown): void {
    console.warn('[hew viewer] fault', error)
    if (this.disposed) return
    this.showError('damaged')
  }

  private callHost(run: () => void): void {
    try {
      run()
    } catch (error) {
      console.warn('[hew viewer] a host callback threw', error)
    }
  }

  private free(wrapper: { free(): void } | null | undefined): void {
    try {
      wrapper?.free()
    } catch (error) {
      // After a kernel fault the wrapper may refuse; there is nothing to do.
      console.warn('[hew viewer] free failed', error)
    }
  }

  private setState(state: ViewerState): void {
    if (this.disposed) return
    this.currentState = state
    if (this.graphics !== null) this.graphics.canvas.style.visibility = state.kind === 'ready' ? 'visible' : 'hidden'
    this.updateChrome()
    this.publishState()
    this.callHost(() => this.options.onStateChange?.(state))
  }

  private publishState(): void {
    const state = this.currentState
    this.element.setAttribute('data-state', state.kind)
    if (state.kind === 'error') this.element.setAttribute('data-error', state.error)
    else this.element.removeAttribute('data-error')
    if (state.kind !== 'ready') {
      this.element.removeAttribute('data-camera')
      this.element.removeAttribute('data-render-mode')
      this.publishSession()
    }
  }

  private publishSession(): void {
    const { context, selection } = this.session
    if (context.length > 0) this.element.setAttribute('data-context', context.map(nodeKey).join(' '))
    else this.element.removeAttribute('data-context')
    if (selection === null) this.element.removeAttribute('data-selection')
    else {
      this.element.setAttribute(
        'data-selection',
        selection.kind === 'node' ? nodeKey(selection.node) : `member:${selection.instance}:${selection.object}`,
      )
    }
  }

  private updateChrome(): void {
    const card = this.card
    this.chrome.update({
      state: this.currentState,
      strings: this.strings,
      theme: this.theme,
      locale: this.length.locale,
      xray: this.xray,
      inside: this.insideName,
      card:
        card === null
          ? null
          : { name: card.name, size: card.size === null ? null : card.size.map((m) => this.formatLength(m)).join(' × ') },
    })
  }

  private formatLength(meters: number): string {
    return formatLengthWith(meters, this.length.format, this.length.precision, this.length.locale)
  }

  /** Reads the card and the entered container's name from the kernel. */
  private readSession(): void {
    const scene = this.model?.scene
    const { context, selection } = this.session
    const container = context[context.length - 1]
    const name = this.strings.unnamed
    this.card = scene === undefined ? null : partCard(scene, selection, name)
    this.insideName =
      scene === undefined || container === undefined
        ? null
        : (partCard(scene, { kind: 'node', node: container }, name)?.name ?? null)
  }

  /** Moves to `next`: the pick scope and dimming, the highlight, the card. */
  private setSession(next: ViewerContextState): void {
    const model = this.model
    if (model === null || next === this.session) return
    const contextChanged = next.context.map(nodeKey).join() !== this.session.context.map(nodeKey).join()
    this.session = next
    if (contextChanged) this.applyContext(model)
    this.applySelection(model)
    this.readSession()
    this.publishSession()
    this.updateChrome()
    this.scheduler.request()
  }

  private applyContext({ scene, renderer }: Model): void {
    const scope = contextScope(scene, this.session.context)
    if (scope === null) {
      scene.clear_pick_scope()
      renderer.setActiveContext(null, null)
      return
    }
    scene.set_pick_scope(BigUint64Array.from(scope.objects), BigUint64Array.from(scope.instances), false)
    renderer.setActiveContext(new Set(scope.objects), scope.instances.length > 0 ? new Set(scope.instances) : null)
  }

  private applySelection({ scene, renderer }: Model): void {
    const { selection } = this.session
    let objects: bigint[] = []
    let instances: bigint[] = []
    if (selection?.kind === 'node') {
      const leaves = collectLeafIds(selection.node, (group) => scene.group_members(group).map(nodeRefFromJs))
      objects = leaves.objectIds
      instances = leaves.instanceIds
    }
    renderer.setSelected(objects)
    renderer.setSelectedInstances(instances)
    if (selection?.kind === 'member') renderer.setSelectedInstanceMembers(selection.instance, [selection.object])
    else renderer.setSelectedInstanceMembers(null, [])
  }

  // ------------------------------------------------------------------- model

  private lightModel({ ambient, sun }: Model): void {
    ambient.intensity = MODEL_LIGHT_RIG[this.theme].ambient
    sun.intensity = MODEL_LIGHT_RIG[this.theme].directional
  }

  /** Builds the picture of a loaded scene, in the order of D21. Takes the
   *  scene over. */
  private show(graphics: Graphics, scene: ViewerScene): void {
    const three = new THREE.Scene()
    const ambient = new THREE.AmbientLight(0xffffff)
    const sun = new THREE.DirectionalLight(0xffffff)
    sun.position.set(...MODEL_SUN_POSITION)
    three.add(ambient, sun)
    let renderer: SceneRenderer
    try {
      renderer = new SceneRenderer(three, scene, {
        theme: () => this.theme,
        formatLength: (meters) => this.formatLength(meters),
        reducedMotion: this.reducedMotion,
        imprintOverlay: false,
        // A sketch drawn on a solid's face is part of that solid's
        // drawing, which the viewer leaves out (it shows the model, not
        // the work in progress on it).
        attachedSketches: false,
        fatLines: graphics.fatLines,
        reflectionEnvironment: graphics.environment.get,
        onTextureLoaded: () => this.scheduler.request(),
      })
    } catch (error) {
      this.free(scene)
      throw error
    }
    const model: Model = { scene, three, renderer, ambient, sun }
    this.model = model
    this.lightModel(model)
    renderer.setReflectionStrength(REFLECTION_STRENGTH[this.theme])
    // Before the first `refresh`, so the faces are built once.
    renderer.setRealisticMaterials(this.realisticMaterials)

    const hidden = computeHidden(scene)
    scene.set_hidden(BigUint64Array.from(hidden.objectIds), BigUint64Array.from(hidden.instanceIds))
    renderer.setHidden(hidden.objectIds, hidden.instanceIds)
    renderer.refresh()
    renderer.refreshAllSketches()
    renderer.refreshAnnotations()

    if (this.visibleBox() === null) {
      this.clearModel()
      this.setState({ kind: 'empty' })
      return
    }
    this.element.setAttribute('data-render-mode', 'shaded')
    this.openingView()
    this.setState({ kind: 'ready' })
    this.resize()
  }

  private clearModel(): void {
    this.dropPending()
    const model = this.model
    this.model = null
    this.session = initialContextState()
    this.card = null
    this.insideName = null
    this.xray = false
    this.tween = null
    this.refitOnResize = false
    this.press = null
    this.clicks.reset()
    this.scheduler.cancel()
    if (model === null) return
    try {
      model.renderer.dispose()
    } catch (error) {
      console.warn('[hew viewer] renderer dispose failed', error)
    }
    this.free(model.scene)
  }

  // ---------------------------------------------------------------- graphics

  /** The canvas and its WebGL context, made on first need.
   *  @throws when the browser gives no context. */
  private ensureGraphics(): Graphics {
    if (this.graphics !== null) return this.graphics
    const gl = new THREE.WebGLRenderer({ antialias: true })
    gl.setClearColor(CANVAS_CLEAR_COLOR[this.theme])
    const canvas = gl.domElement
    canvas.style.visibility = 'hidden'
    this.chrome.mountCanvas(canvas)

    const onContextLost = (): void => {
      if (this.graphics?.canvas !== canvas) return
      this.showError('webgl')
      this.disposeGraphics()
    }
    const down = (ev: PointerEvent): void => this.guard(() => this.onCanvasPointerDown(ev))
    const move = (ev: PointerEvent): void => this.onCanvasPointerMove(ev)
    const up = (ev: PointerEvent): void => this.guard(() => this.onCanvasPointerUp(ev))
    const cancel = (ev: PointerEvent): void => this.onCanvasPointerCancel(ev)
    // A middle press would otherwise start the browser's autoscroll.
    const mouseDown = (ev: MouseEvent): void => {
      if (ev.button === 1) ev.preventDefault()
    }
    canvas.addEventListener('webglcontextlost', onContextLost)
    canvas.addEventListener('pointerdown', down)
    canvas.addEventListener('pointermove', move)
    canvas.addEventListener('pointerup', up)
    canvas.addEventListener('pointercancel', cancel)
    canvas.addEventListener('mousedown', mouseDown)

    const rig = new CameraRig(1, MOUNT_LIMITS.near, MOUNT_LIMITS.far)
    rig.perspective.up.set(0, 0, 1)
    rig.perspective.position.set(...HOME_EYE_OFFSET)
    rig.perspective.lookAt(0, 0, 0)
    this.graphics = {
      gl,
      canvas,
      rig,
      controls: this.makeControls(rig, canvas, new THREE.Vector3()),
      fatLines: createFatLineContext(),
      environment: createReflectionEnvironment(gl),
      detach: () => {
        canvas.removeEventListener('webglcontextlost', onContextLost)
        canvas.removeEventListener('pointerdown', down)
        canvas.removeEventListener('pointermove', move)
        canvas.removeEventListener('pointerup', up)
        canvas.removeEventListener('pointercancel', cancel)
        canvas.removeEventListener('mousedown', mouseDown)
      },
    }
    this.resize()
    return this.graphics
  }

  private disposeGraphics(): void {
    const graphics = this.graphics
    if (graphics === null) return
    this.graphics = null
    this.pointers.clear()
    this.scheduler.cancel()
    graphics.detach()
    try {
      graphics.controls.dispose()
      graphics.environment.dispose()
      graphics.gl.dispose()
      // Browsers cap live contexts, and collection is too late to free one.
      if (!graphics.gl.getContext().isContextLost()) graphics.gl.forceContextLoss()
    } catch (error) {
      console.warn('[hew viewer] WebGL dispose failed', error)
    }
    graphics.canvas.remove()
  }

  private makeControls(rig: CameraRig, canvas: HTMLCanvasElement, target: THREE.Vector3): OrbitControls {
    const camera = rig.active
    // OrbitControls fixes the axis it turns about from `up` when it is made.
    const up = camera.up.clone()
    camera.up.set(0, 0, 1)
    const controls = new OrbitControls(camera, canvas)
    camera.up.copy(up)
    // Shift (or Ctrl) turns either orbit button into a pan.
    controls.mouseButtons = { LEFT: THREE.MOUSE.ROTATE, MIDDLE: THREE.MOUSE.ROTATE, RIGHT: THREE.MOUSE.PAN }
    controls.zoomToCursor = true
    controls.enableDamping = !this.reducedMotion()
    controls.dampingFactor = 0.08
    controls.screenSpacePanning = true
    controls.minPolarAngle = ORBIT_POLE_MARGIN
    controls.maxPolarAngle = Math.PI - ORBIT_POLE_MARGIN
    this.limitControls(controls)
    controls.target.copy(target)
    controls.addEventListener('change', () => this.scheduler.request())
    controls.addEventListener('start', () => {
      this.tween = null
    })
    return controls
  }

  private limitControls(controls: OrbitControls): void {
    controls.minDistance = this.worldLimits.minDistance
    controls.maxDistance = this.worldLimits.maxDistance
    const { minZoom, maxZoom } = orthoZoomBounds(this.worldLimits.minDistance, this.worldLimits.maxDistance)
    controls.minZoom = minZoom
    controls.maxZoom = maxZoom
  }

  private setViewLimits(limits: CameraViewLimits): void {
    this.worldLimits = { ...limits, minDistance: zoomFloorFor(limits.far) }
    if (this.graphics !== null) this.limitControls(this.graphics.controls)
  }

  /** Makes `projection` the live one, keeping the view at the target. */
  private setProjection(graphics: Graphics, projection: 'perspective' | 'parallel'): void {
    if (graphics.rig.projection === projection) return
    const target = graphics.controls.target.clone()
    graphics.rig.toggleProjection(target)
    // An OrbitControls instance is bound to one camera for life.
    graphics.controls.dispose()
    graphics.controls = this.makeControls(graphics.rig, graphics.canvas, target)
  }

  private resize(): void {
    const graphics = this.graphics
    if (graphics === null) return
    const width = this.element.clientWidth
    const height = this.element.clientHeight
    if (width <= 0 || height <= 0) return
    graphics.gl.setPixelRatio(Math.min(window.devicePixelRatio || 1, MAX_PIXEL_RATIO))
    graphics.gl.setSize(width, height, false)
    graphics.rig.setAspect(width / height)
    graphics.fatLines.updateResolutions(width, height)
    if (this.currentState.kind !== 'ready') return
    if (this.refitOnResize) this.fitView(false)
    // Drawn now: a resized canvas is blank until it is.
    this.scheduler.onFrame(this.renderFrame())
  }

  private renderFrame(): boolean {
    const graphics = this.graphics
    const model = this.model
    if (graphics === null || model === null || this.currentState.kind !== 'ready') return false
    const width = this.element.clientWidth
    const height = this.element.clientHeight
    if (width <= 0 || height <= 0) return false
    const now = performance.now()
    const fading = model.renderer.tickFades(now)
    const tweening = this.stepTween(graphics, now)
    const moving = graphics.controls.update()
    this.applyClipPlanes(graphics)
    const camera = graphics.rig.active
    camera.updateMatrixWorld()
    model.renderer.updateAnnotationBillboards(camera, width, height, this.theme)
    graphics.gl.render(model.three, camera)
    this.element.setAttribute(
      'data-camera',
      JSON.stringify({
        projection: graphics.rig.projection,
        eye: triple(camera.position),
        target: triple(graphics.controls.target),
        up: triple(camera.up),
        fov: round(graphics.rig.fovDeg),
        zoom: round(camera.zoom),
        width,
        height,
      }),
    )
    return fading || tweening || moving
  }

  /** The clip planes follow the eye (cameraDepth.ts). */
  private applyClipPlanes({ rig, controls }: Graphics): void {
    const camera = rig.active
    const { near, far } =
      rig.projection === 'perspective' ? dynamicClipPlanes(controls.getDistance(), this.worldLimits) : this.worldLimits
    if (camera.near === near && camera.far === far) return
    camera.near = near
    camera.far = far
    camera.updateProjectionMatrix()
  }

  // ------------------------------------------------------------------ camera

  /** The bounds of what is drawn, dimensions aside; null for nothing. */
  private visibleBox(): THREE.Box3 | null {
    if (this.model === null) return null
    const { renderer } = this.model
    const box = new THREE.Box3()
    expandByVisibleObject(box, renderer.objectsGroup)
    expandByVisibleObject(box, renderer.instancesGroup)
    expandByVisibleObject(box, renderer.sketchGroup)
    return box.isEmpty() ? null : box
  }

  /** The fitted view and the distance limits that go with it. */
  private fittedView(graphics: Graphics): { pose: Pose; limits: CameraViewLimits } | null {
    const box = this.visibleBox()
    if (box === null) return null
    const sphere = box.getBoundingSphere(new THREE.Sphere())
    const width = this.element.clientWidth
    const height = this.element.clientHeight
    // The framing distance is for the vertical angle; a view taller than it
    // is wide has the narrower angle across.
    const narrow = width > 0 && height > 0 ? Math.min(1, width / height) : 1
    const tanHalf = Math.tan((DEFAULT_FOV_DEG * Math.PI) / 360)
    let distance = (sphere.radius * FIT_MARGIN) / (tanHalf * narrow)
    // A model with no extent still needs somewhere to stand.
    if (!(distance > 0)) distance = Math.hypot(...HOME_EYE_OFFSET)
    const eye = new THREE.Vector3(...HOME_EYE_OFFSET).setLength(distance).add(sphere.center)
    return {
      pose: { eye, target: sphere.center, up: new THREE.Vector3(0, 0, 1), fov: DEFAULT_FOV_DEG },
      limits: zoomExtentsViewLimits(distance),
    }
  }

  private fitView(animate: boolean): void {
    const graphics = this.graphics
    if (graphics === null) return
    this.refitOnResize = this.element.clientWidth <= 0 || this.element.clientHeight <= 0
    this.setProjection(graphics, 'perspective')
    const fitted = this.fittedView(graphics)
    if (fitted === null) return
    stopInertia(graphics.controls)
    const { pose, limits } = fitted
    if (!animate) {
      this.tween = null
      this.setViewLimits(limits)
      this.applyPose(graphics, pose)
    } else {
      const from: Pose = {
        eye: graphics.rig.active.position.clone(),
        target: graphics.controls.target.clone(),
        up: graphics.rig.active.up.clone(),
        fov: graphics.rig.fovDeg,
      }
      // Wide enough for both ends, so the way there is not clamped.
      const wide = Math.max(from.eye.distanceTo(from.target), pose.eye.distanceTo(pose.target))
      this.setViewLimits(zoomExtentsViewLimits(wide))
      this.tween = { from, to: pose, start: performance.now(), limits }
    }
    this.scheduler.request()
  }

  private stepTween(graphics: Graphics, now: number): boolean {
    const tween = this.tween
    if (tween === null) return false
    const { from, to } = tween
    const t = Math.min(1, Math.max(0, (now - tween.start) / FIT_ANIMATION_MS))
    if (t >= 1) {
      this.tween = null
      this.setViewLimits(tween.limits)
      this.applyPose(graphics, to)
      return false
    }
    const k = t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2
    const target = from.target.clone().lerp(to.target, k)
    const a = from.eye.clone().sub(from.target)
    const b = to.eye.clone().sub(to.target)
    const distance = Math.exp(THREE.MathUtils.lerp(Math.log(a.length()), Math.log(b.length()), k))
    const turn = new THREE.Quaternion().setFromUnitVectors(a.clone().normalize(), b.normalize())
    const direction = a.normalize().applyQuaternion(new THREE.Quaternion().slerp(turn, k))
    this.applyPose(graphics, {
      eye: direction.multiplyScalar(distance).add(target),
      target,
      up: from.up.clone().lerp(to.up, k).normalize(),
      fov: THREE.MathUtils.lerp(from.fov, to.fov, k),
    })
    return true
  }

  private applyPose({ rig, controls }: Graphics, pose: Pose): void {
    rig.setFov(pose.fov)
    rig.active.position.copy(pose.eye)
    rig.active.up.copy(pose.up)
    controls.target.copy(pose.target)
    rig.active.lookAt(pose.target)
    rig.active.updateProjectionMatrix()
    controls.update()
  }

  /** Fitted, or the file's saved camera when the host asked for it (D37). */
  private openingView(): void {
    this.fitView(false)
    const graphics = this.graphics
    if (graphics === null || this.options.view !== 'saved') return
    const saved = this.model?.scene.camera_state()
    if (saved === undefined) return
    let eye: THREE.Vector3
    let target: THREE.Vector3
    let up: THREE.Vector3
    let projection: string
    let fov: number
    let height: number
    try {
      eye = new THREE.Vector3(saved.eye_x(), saved.eye_y(), saved.eye_z())
      target = new THREE.Vector3(saved.target_x(), saved.target_y(), saved.target_z())
      up = new THREE.Vector3(saved.up_x(), saved.up_y(), saved.up_z())
      projection = saved.projection()
      fov = saved.fov_deg()
      height = saved.parallel_height()
    } finally {
      this.free(saved)
    }
    // A view fitted later must not replace this one.
    this.refitOnResize = false
    const fitted = this.fittedView(graphics)
    const reach = Math.max(eye.distanceTo(target), fitted === null ? 0 : fitted.pose.eye.distanceTo(fitted.pose.target))
    this.setViewLimits(zoomExtentsViewLimits(reach))
    const { rig } = graphics
    rig.perspective.position.copy(eye)
    rig.perspective.up.copy(up)
    rig.perspective.lookAt(target)
    rig.perspective.up.copy(levelledUp(eye, target, up))
    rig.setFov(fov)
    graphics.controls.target.copy(target)
    if (projection === 'parallel') {
      this.setProjection(graphics, 'parallel')
      if (Number.isFinite(height) && height > 0) rig.setParallelHeight(height)
    }
    rig.syncInactiveCamera(target)
    graphics.controls.update()
  }

  /** The ray under a client point, or null off a canvas with no size. */
  private rayAt(graphics: Graphics, clientX: number, clientY: number): { origin: Vec3; direction: Vec3 } | null {
    const rect = graphics.canvas.getBoundingClientRect()
    if (rect.width <= 0 || rect.height <= 0) return null
    const camera = graphics.rig.active
    camera.updateMatrixWorld()
    return makeWorldRay(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
      camera,
    )
  }

  /**
   * Puts the orbit target at the depth of the surface under the pointer, along
   * the view axis, so nothing on screen moves and the next orbit, pan or zoom
   * works from there (D19). Over nothing, the target stays.
   */
  private retargetToCursorDepth(clientX: number, clientY: number): void {
    const graphics = this.graphics
    if (graphics === null || this.model === null || this.currentState.kind !== 'ready') return
    const ray = this.rayAt(graphics, clientX, clientY)
    if (ray === null) return
    const { origin: o, direction: d } = ray
    const face = this.model.scene.pick_face_geometry(o[0], o[1], o[2], d[0], d[1], d[2])
    if (face === undefined) return
    let depth: number
    try {
      depth = face.depth()
    } finally {
      face.free()
    }
    const camera = graphics.rig.active
    const view = camera.getWorldDirection(new THREE.Vector3())
    const target = targetAtDepth(
      [camera.position.x, camera.position.y, camera.position.z],
      [view.x, view.y, view.z],
      [o[0] + d[0] * depth, o[1] + d[1] * depth, o[2] + d[2] * depth],
      graphics.controls.minDistance,
    )
    if (target !== null) graphics.controls.target.set(target[0], target[1], target[2])
  }

  private pickAt(clientX: number, clientY: number): ViewerPick | null {
    if (this.graphics === null || this.model === null) return null
    const ray = this.rayAt(this.graphics, clientX, clientY)
    if (ray === null) return null
    const { origin: o, direction: d } = ray
    const face = this.model.scene.pick_face(o[0], o[1], o[2], d[0], d[1], d[2])
    if (face === undefined) return null
    try {
      return { object: face.object(), instance: face.instance() }
    } finally {
      face.free()
    }
  }

  // ------------------------------------------------------------------- input

  private readonly onVisibility = (): void => {
    this.scheduler.setVisible(!document.hidden)
    if (!document.hidden) this.scheduler.request()
  }

  private readonly onKeyDown = (ev: KeyboardEvent): void => {
    if (isComposingKey(ev) || ev.key !== 'Escape') return
    if (!this.handleEscape()) return
    ev.preventDefault()
    ev.stopPropagation()
  }

  /** Whether the page, not the viewer, gets the wheel and finger drags. */
  private get yielding(): boolean {
    return this.options.yieldsToPage === true && !this.element.matches(':focus-within')
  }

  private readonly onPointerDownCapture = (ev: PointerEvent): void => {
    const touch = ev.pointerType === 'touch'
    // A finger may be starting a scroll: it takes focus only by tapping.
    if (touch) this.tap = ev.isPrimary ? { pointerId: ev.pointerId, x: ev.clientX, y: ev.clientY } : null
    const ignored = touch && this.yielding
    if (!touch) this.focus()
    if (ev.target !== this.graphics?.canvas) return
    if (ignored) {
      // Disabled, OrbitControls does not follow this finger.
      this.graphics.controls.enabled = false
      return
    }
    this.guard(() => {
      this.tween = null
      // Before OrbitControls sees the press. A second finger keeps the pivot
      // the first one set.
      if (this.pointers.size === 0 || ev.isPrimary) this.retargetToCursorDepth(ev.clientX, ev.clientY)
    })
  }

  private readonly onPointerDownDone = (): void => {
    if (this.graphics !== null) this.graphics.controls.enabled = true
  }

  private readonly onTapUp = (ev: PointerEvent): void => {
    const tap = this.tap
    if (tap === null || tap.pointerId !== ev.pointerId) return
    this.tap = null
    // A control inside that already has focus keeps it.
    if (isTapRelease(tap, ev) && !this.element.matches(':focus-within')) this.focus()
  }

  private readonly onTapCancel = (ev: PointerEvent): void => {
    if (this.tap?.pointerId === ev.pointerId) this.tap = null
  }

  private readonly onDocumentPointerDown = (ev: PointerEvent): void => {
    if (ev.pointerType !== 'touch') return
    const outside = ev.isPrimary && !ev.composedPath().includes(this.element)
    this.outsideTap = outside ? { pointerId: ev.pointerId, x: ev.clientX, y: ev.clientY } : null
  }

  /** A tap elsewhere on the page gives the page its gestures back. A swipe
   *  there ends in `pointercancel`, or too far away, and takes nothing. */
  private readonly onDocumentPointerUp = (ev: PointerEvent): void => {
    const tap = this.outsideTap
    if (tap === null || tap.pointerId !== ev.pointerId) return
    this.outsideTap = null
    if (!isTapRelease(tap, ev)) return
    const focused = (this.element.getRootNode() as Document | ShadowRoot).activeElement
    if (focused instanceof HTMLElement && this.element.contains(focused)) focused.blur()
  }

  private readonly onWheelCapture = (ev: WheelEvent): void => {
    const graphics = this.graphics
    if (graphics === null || ev.target !== graphics.canvas) return
    // Disabled, OrbitControls leaves the event alone and the page scrolls.
    if (this.yielding) {
      graphics.controls.enableZoom = false
      return
    }
    this.guard(() => {
      this.tween = null
      this.retargetToCursorDepth(ev.clientX, ev.clientY)
    })
  }

  private readonly onWheelDone = (): void => {
    // Two-finger zoom reads the same switch.
    if (this.graphics !== null) this.graphics.controls.enableZoom = true
  }

  private onCanvasPointerDown(ev: PointerEvent): void {
    if (ev.isPrimary) this.pointers.clear()
    this.pointers.add(ev.pointerId)
    if (this.pointers.size > 1 || ev.button !== 0) {
      // A second finger, or another button, is a camera gesture.
      this.press = null
      this.clicks.reset()
      return
    }
    const count = this.clicks.press(ev)
    this.press = {
      count,
      pointerId: ev.pointerId,
      x: ev.clientX,
      y: ev.clientY,
      slop: ev.pointerType === 'touch' ? TOUCH_CLICK_SLOP_PX : CLICK_SLOP_PX,
      moved: false,
    }
  }

  private onCanvasPointerMove(ev: PointerEvent): void {
    const press = this.press
    if (press === null || press.pointerId !== ev.pointerId) return
    if (Math.hypot(ev.clientX - press.x, ev.clientY - press.y) > press.slop) press.moved = true
  }

  private onCanvasPointerUp(ev: PointerEvent): void {
    this.pointers.delete(ev.pointerId)
    const press = this.press
    if (press === null || press.pointerId !== ev.pointerId || ev.button !== 0) return
    this.press = null
    const model = this.model
    if (press.moved || model === null || this.currentState.kind !== 'ready') {
      this.clicks.reset()
      return
    }
    this.clicks.release(ev)
    const pick = this.pickAt(ev.clientX, ev.clientY)
    if (press.count === 2) {
      // A third click starts over.
      this.clicks.reset()
      this.setSession(doubleClickPick(model.scene, this.session, pick))
    } else {
      this.setSession(clickPick(model.scene, this.session, pick))
    }
  }

  private onCanvasPointerCancel(ev: PointerEvent): void {
    this.pointers.delete(ev.pointerId)
    this.press = null
    this.clicks.reset()
  }
}
