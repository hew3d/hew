/**
 * `<hew-viewer>`: a Hew model on someone else's web page, and the entry of
 * the bundle built from it (docs/design/model-viewer.md D36 to D43;
 * vite.viewer.config.ts).
 *
 * The element is a placeholder (poster and "View in 3D") until a visitor
 * asks for the model, so a page fetches nothing but this script and the
 * poster before then. Then it holds a `ModelViewer`, which loads the viewer
 * kernel from `hew-viewer.wasm` beside the script and the model from `src`.
 * Every element on the page shares the one kernel.
 *
 * Nothing reachable from this file may pull in the app: no lingui, React,
 * settings or app kernel (importGraph.test.ts).
 */

import { LENGTH_SYSTEM_OF, type LengthFormat } from '../units/lengthFormat'
import { lengthFormatForLocale } from '../units/localeUnit'
import { isSoftwareRenderer, probeGpuAcceleration } from '../viewport/gpuClassify'
import { CANVAS_CLEAR_COLOR } from '../viewport/sceneLook'
import { EMBED_STRINGS, resolveEmbedLanguage, viewerStringsFrom, type EmbedLanguage } from './embedStrings'
import { loadViewerKernel } from './loadViewerKernel'
import type { ViewerErrorKind } from './inspect'
import { ModelViewer, type ViewerLength, type ViewerLoadResult } from './ModelViewer'
import type { ViewerState } from './chrome'
import { skpKernelSource } from './skpKernelSource'

// The bundle's module sits beside the script. The name is not written inside
// `new URL(...)`: the bundler would take a literal there for a source file to
// inline or copy, and this one exists only in the built folder.
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a file name
const WASM_FILE = 'hew-viewer.wasm'

const TAG = 'hew-viewer'

const hex = (color: number): string => `#${color.toString(16).padStart(6, '0')}`

// `:host` rules lose to any rule of the page's own, so a page that sets a
// height overrides the ratio.
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a style sheet
const CSS = `
:host {
  display: block;
  position: relative;
  width: 100%;
  aspect-ratio: 4 / 3;
  overflow: hidden;
}
:host([hidden]) { display: none; }
.hewe-frame { position: absolute; inset: 0; }
.hewe-idle {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  background: ${hex(CANVAS_CLEAR_COLOR.light)};
}
.hewe-idle[data-theme="dark"] { background: ${hex(CANVAS_CLEAR_COLOR.dark)}; }
.hewe-poster {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.hewe-poster[hidden] { display: none; }
.hewe-start {
  all: unset;
  box-sizing: border-box;
  position: relative;
  padding: 9px 18px;
  border: 1px solid rgba(20, 30, 45, 0.18);
  border-radius: 8px;
  background: rgba(255, 255, 255, 0.94);
  color: #23272e;
  box-shadow: 0 2px 10px rgba(0, 0, 0, 0.18);
  font: 600 14px/1.35 -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif;
  cursor: pointer;
  white-space: nowrap;
}
.hewe-start:hover { background: #e6ebf2; }
.hewe-start:focus-visible { outline: 2px solid #3462dc; outline-offset: 2px; }
.hewe-idle[data-theme="dark"] .hewe-start {
  border-color: rgba(255, 255, 255, 0.16);
  background: rgba(35, 41, 50, 0.94);
  color: #e6e9ee;
}
.hewe-idle[data-theme="dark"] .hewe-start:hover { background: #323a46; }
.hewe-idle[data-theme="dark"] .hewe-start:focus-visible { outline-color: #7aa2ff; }
`

/** A constructed sheet, which a page's `style-src` does not govern; a
 *  `<style>` where there is none to construct. */
function applyStyle(root: ShadowRoot): void {
  if ('adoptedStyleSheets' in root && 'replaceSync' in CSSStyleSheet.prototype) {
    const sheet = new CSSStyleSheet()
    sheet.replaceSync(CSS)
    root.adoptedStyleSheets = [sheet]
    return
  }
  const style = document.createElement('style')
  style.textContent = CSS
  ;(root as ShadowRoot).appendChild(style)
}

function isLengthFormat(value: string | null): value is LengthFormat {
  return value !== null && Object.prototype.hasOwnProperty.call(LENGTH_SYSTEM_OF, value)
}

/** What `load()` takes (design D26). */
type HewViewerSource = Blob | ArrayBuffer | ArrayBufferView

/** The element's state: `idle` until it holds a viewer, then the viewer's. */
type ElementState = 'idle' | 'loading' | 'ready' | 'empty' | 'error'

interface StateDetail {
  state: ElementState
  error?: ViewerErrorKind
  format?: 'hew' | 'skp'
  sketchupVersion?: string
}

// oxlint-disable-next-line lingui/no-unlocalized-strings -- an event name
const STATE_EVENT = 'hew-viewer-state'

function isBlob(value: unknown): value is Blob {
  return typeof Blob !== 'undefined' && value instanceof Blob
}

function isArrayBuffer(value: unknown): value is ArrayBuffer {
  return Object.prototype.toString.call(value) === '[object ArrayBuffer]'
}

/** The bytes of a caller's buffer or view, without a copy. */
function bytesOfSource(source: ArrayBuffer | ArrayBufferView): Uint8Array {
  return ArrayBuffer.isView(source)
    ? new Uint8Array(source.buffer, source.byteOffset, source.byteLength)
    : new Uint8Array(source)
}

interface Idle {
  root: HTMLDivElement
  poster: HTMLImageElement
  start: HTMLButtonElement
}

class HewViewerElement extends HTMLElement {
  static readonly observedAttributes = ['src', 'poster', 'autoload', 'units', 'lang', 'theme', 'view']

  private readonly frame: HTMLDivElement
  private readonly shadow: ShadowRoot
  /** The placeholder, while it shows. */
  private idle: Idle | null = null
  private viewer: ModelViewer | null = null
  /** The fetch in flight. */
  private request: AbortController | null = null
  private darkQuery: MediaQueryList | null = null
  /** Raised by every `load()`; a call that finds it changed is superseded. */
  private loadToken = 0
  /** What the last `load()` was given, kept while the state is `error` so
   *  "Try again" can run it again (design D26). */
  private keptSource: HewViewerSource | null = null
  /** The pair last announced by the `hew-viewer-state` event. */
  private announced: { state: ElementState; error?: ViewerErrorKind } = { state: 'idle' }

  constructor() {
    super()
    this.shadow = this.attachShadow({ mode: 'open' })
    applyStyle(this.shadow)
    this.frame = document.createElement('div')
    this.frame.className = 'hewe-frame'
    this.shadow.appendChild(this.frame)
  }

  /** `idle` while the placeholder shows, else the viewer's state. */
  get state(): ElementState {
    return this.viewer === null ? 'idle' : this.viewer.state.kind
  }

  /**
   * Shows a model the page already holds, in place of any `src` (design
   * D26). Rejects with a `TypeError` for an argument that is none of the
   * three types, and otherwise never rejects: what happened is the result.
   */
  async load(source: HewViewerSource): Promise<ViewerLoadResult> {
    if (!isBlob(source) && !isArrayBuffer(source) && !ArrayBuffer.isView(source)) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- a developer's error
      throw new TypeError('load() takes a Blob, an ArrayBuffer or an ArrayBufferView')
    }
    const token = ++this.loadToken
    this.request?.abort()
    this.request = null
    if (!this.isConnected) return { state: 'superseded' }
    this.activate(false, false)
    const viewer = this.viewer
    if (viewer === null) return { state: 'superseded' }
    this.keptSource = source
    return this.runSource(viewer, source, token)
  }

  /** Reads `source` and hands it to `viewer`. A newer `load()`, a reset or a
   *  removal makes this one `superseded`. */
  private async runSource(viewer: ModelViewer, source: HewViewerSource, token: number): Promise<ViewerLoadResult> {
    const stale = (): boolean => token !== this.loadToken || this.viewer !== viewer
    try {
      viewer.setLoading()
      let bytes: Uint8Array
      if (isBlob(source)) {
        try {
          bytes = new Uint8Array(await source.arrayBuffer())
        } catch (error) {
          if (stale()) return { state: 'superseded' }
          console.warn('[hew viewer] the file was not read', error)
          viewer.showError('fetch')
          return { state: 'error', error: 'fetch' }
        }
      } else {
        bytes = bytesOfSource(source)
      }
      if (stale()) return { state: 'superseded' }
      const result = await viewer.load(bytes)
      return stale() ? { state: 'superseded' } : result
    } catch (error) {
      console.warn('[hew viewer] the model was not shown', error)
      if (stale()) return { state: 'superseded' }
      // The element must end where the result says: error, with Try again.
      viewer.showError('damaged')
      return { state: 'error', error: 'damaged' }
    }
  }

  /** "Try again": the kept source after a `load()`, the `src` fetch
   *  otherwise. */
  private retry(viewer: ModelViewer): void {
    if (this.viewer !== viewer) return
    const source = this.keptSource
    if (source === null) {
      void this.fetchAndLoad(viewer)
      return
    }
    this.request?.abort()
    this.request = null
    void this.runSource(viewer, source, ++this.loadToken)
  }

  private onViewerState(viewer: ModelViewer | undefined, state: ViewerState): void {
    if (viewer === undefined || this.viewer !== viewer) return
    if (state.kind === 'ready' || state.kind === 'empty') this.keptSource = null
    this.announce(state.kind, state.kind === 'error' ? state.error : undefined, viewer)
  }

  /** Fires `hew-viewer-state` when the pair of state and error changed. */
  private announce(state: ElementState, error: ViewerErrorKind | undefined, viewer: ModelViewer | null): void {
    if (this.announced.state === state && this.announced.error === error) return
    this.announced = { state, ...(error !== undefined ? { error } : {}) }
    const detail: StateDetail = { state }
    if (error !== undefined) detail.error = error
    if (viewer !== null && (state === 'ready' || state === 'empty')) {
      if (viewer.format !== undefined) detail.format = viewer.format
      if (viewer.sketchupVersion !== undefined) detail.sketchupVersion = viewer.sketchupVersion
    }
    this.dispatchEvent(new CustomEvent(STATE_EVENT, { bubbles: true, composed: true, detail }))
  }

  connectedCallback(): void {
    if (this.darkQuery === null && typeof window.matchMedia === 'function') {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- a media query
      this.darkQuery = window.matchMedia('(prefers-color-scheme: dark)')
      this.darkQuery.addEventListener('change', this.onColorScheme)
    }
    // A move within the page keeps what is showing.
    if (this.viewer !== null) return
    if (this.idle === null) this.showIdle()
    // Autoload is honored here too: a reset made while the element was out
    // of the page leaves the placeholder up for this connection to finish.
    if (this.hasAttribute('autoload')) this.activate(false)
  }

  disconnectedCallback(): void {
    // A move disconnects and reconnects at once; only a removal still has the
    // element out of the page afterwards.
    queueMicrotask(() => {
      if (!this.isConnected) this.teardown()
    })
  }

  attributeChangedCallback(name: string, before: string | null, after: string | null): void {
    // Before the first connection there is nothing to change.
    if ((this.viewer === null && this.idle === null) || before === after) return
    switch (name) {
      case 'src':
        this.reset()
        break
      case 'autoload':
        if (after !== null && this.viewer === null) this.activate(false)
        break
      case 'poster':
        this.applyPoster()
        break
      case 'units':
        this.viewer?.setLength(this.viewerLength())
        break
      case 'lang':
        this.applyLanguage()
        break
      case 'theme':
        this.applyTheme()
        break
      // `view` is the opening view: it applies from the next load.
    }
  }

  // ------------------------------------------------------------------ settings

  private language(): EmbedLanguage {
    return resolveEmbedLanguage(this.getAttribute('lang'), this.ownerDocument.documentElement.getAttribute('lang'))
  }

  private resolvedTheme(): 'light' | 'dark' {
    const theme = this.getAttribute('theme')
    if (theme === 'light' || theme === 'dark') return theme
    return this.darkQuery?.matches === true ? 'dark' : 'light'
  }

  private viewerLength(): ViewerLength {
    const units = this.getAttribute('units')
    const format = isLengthFormat(units)
      ? units
      : (lengthFormatForLocale(navigator.languages?.[0] ?? navigator.language) ?? 'm')
    return { format, locale: this.language().tag }
  }

  private readonly onColorScheme = (): void => this.applyTheme()

  private applyTheme(): void {
    const theme = this.resolvedTheme()
    this.idle?.root.setAttribute('data-theme', theme)
    this.viewer?.setTheme(theme)
  }

  private applyLanguage(): void {
    const { locale, tag } = this.language()
    this.frame.lang = tag
    if (this.idle !== null) this.idle.start.textContent = EMBED_STRINGS[locale].view3d
    if (this.viewer !== null) {
      this.viewer.setStrings(viewerStringsFrom(EMBED_STRINGS[locale]))
      this.viewer.setLength(this.viewerLength())
    }
  }

  private applyPoster(): void {
    const poster = this.idle?.poster
    if (poster === undefined) return
    const url = this.getAttribute('poster')
    poster.hidden = url === null || url === ''
    // A relative address resolves against the page.
    if (poster.hidden) poster.removeAttribute('src')
    else poster.src = url as string
  }

  // ------------------------------------------------------------------- states

  private showIdle(): void {
    const root = document.createElement('div')
    root.className = 'hewe-idle'
    const poster = document.createElement('img')
    poster.className = 'hewe-poster'
    poster.alt = ''
    // A poster that does not load leaves the plain panel.
    poster.addEventListener('error', () => {
      poster.hidden = true
    })
    const start = document.createElement('button')
    start.type = 'button'
    start.className = 'hewe-start'
    start.addEventListener('click', () => this.activate(true))
    root.append(poster, start)
    this.idle = { root, poster, start }
    this.frame.appendChild(root)
    this.applyPoster()
    this.applyTheme()
    this.applyLanguage()
  }

  private removeIdle(): void {
    this.idle?.root.remove()
    this.idle = null
  }

  /** Puts the viewer in the placeholder's place and loads the model.
   *  `takeFocus`: the visitor asked, so the wheel and their finger are the
   *  viewer's. */
  private activate(takeFocus: boolean, fetchSrc = true): void {
    if (this.viewer !== null || !this.isConnected) return
    this.removeIdle()
    const { locale, tag } = this.language()
    this.frame.lang = tag
    let created: ModelViewer | undefined
    const viewer = new ModelViewer({
      container: this.frame,
      strings: viewerStringsFrom(EMBED_STRINGS[locale]),
      theme: this.resolvedTheme(),
      length: this.viewerLength(),
      // A software rasterizer draws flat: reflections cost it too much.
      realisticMaterials: !isSoftwareRenderer(probeGpuAcceleration()),
      view: this.getAttribute('view') === 'saved' ? 'saved' : 'fit',
      hewLink: true,
      yieldsToPage: true,
      onRetry: () => this.retry(viewer),
      onStateChange: (state) => this.onViewerState(created, state),
      skpKernel: skpKernelSource,
      wasmUrl: new URL(WASM_FILE, import.meta.url),
    })
    created = viewer
    this.viewer = viewer
    if (takeFocus) viewer.focus()
    if (fetchSrc) void this.fetchAndLoad(viewer)
  }

  private async fetchAndLoad(viewer: ModelViewer): Promise<void> {
    this.request?.abort()
    const request = new AbortController()
    this.request = request
    const stale = (): boolean => request.signal.aborted || this.viewer !== viewer
    viewer.setLoading()
    // Fetched beside the model, not after it. `load` reports a failure, and
    // tries again.
    loadViewerKernel(new URL(WASM_FILE, import.meta.url)).catch(() => {})
    let bytes: Uint8Array
    try {
      const src = this.getAttribute('src')
      // An empty address would fetch the page itself.
      if (src === null || src.trim() === '') throw new Error('no src')
      const response = await fetch(new URL(src, this.ownerDocument.baseURI), { signal: request.signal })
      if (!response.ok) throw new Error(`HTTP ${response.status}`)
      bytes = new Uint8Array(await response.arrayBuffer())
    } catch (error) {
      if (stale()) return
      console.warn('[hew viewer] the model was not fetched', error)
      viewer.showError('fetch')
      return
    }
    if (!stale()) await viewer.load(bytes)
  }

  private teardown(): void {
    this.darkQuery?.removeEventListener('change', this.onColorScheme)
    this.darkQuery = null
    this.dropViewer()
    this.removeIdle()
    // Removal from the page fires nothing (design D26).
    this.announced = { state: 'idle' }
  }

  private dropViewer(): void {
    this.request?.abort()
    this.request = null
    const viewer = this.viewer
    this.viewer = null
    this.keptSource = null
    viewer?.dispose()
  }

  /** Back to the placeholder, and on from there with `autoload`. */
  private reset(): void {
    if (this.viewer === null) return
    const hadFocus = this.shadow.activeElement !== null
    this.dropViewer()
    this.announce('idle', undefined, null)
    this.showIdle()
    if (this.hasAttribute('autoload')) this.activate(hadFocus)
    else if (hadFocus) this.idle?.start.focus({ preventScroll: true })
  }
}

// A page that includes the script twice keeps the first definition.
if (customElements.get(TAG) === undefined) customElements.define(TAG, HewViewerElement)
