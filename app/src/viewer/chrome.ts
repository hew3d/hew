/**
 * The viewer's own controls and messages, as plain DOM
 * (docs/design/model-viewer.md D25 to D27, D43). It draws what it is told
 * and reports clicks; `ModelViewer` holds the state.
 *
 * The viewer sits in the Library, under the app's style sheet, and in a
 * shadow root on someone else's page. Every rule here is scoped under
 * `.hewv`, the root resets what it would inherit, and no rule reads a custom
 * property from outside.
 */

import type { EntityKind } from '../panels/nodeModel'
import type { ViewerErrorKind } from './inspect'
import { VIEWER_ROOT_ATTRIBUTE } from './viewerRoot'

/** Every word the viewer shows (D29). The host supplies them in its
 *  language; the "Hew" link's word is not one of them. */
export interface ViewerStrings {
  /** The accessible name of the 3D view. */
  viewerLabel: string
  /** Read out while the spinner shows. */
  loading: string
  /** A file with nothing to draw. */
  empty: string
  /** The x-ray toggle. */
  xray: string
  fit: string
  /** The button that leaves one level; the container's name follows it. */
  back: string
  /** The button under an error, where the host offers a retry. */
  retry: string
  errorFetch: string
  errorNotHew: string
  /** Differs between hosts: the app's own text in the Library. */
  errorNewer: string
  /** Optional: the same, naming the release that opens the file. Only the
   *  app's own viewers give it; the embed viewer keeps `errorNewer`. */
  errorNewerAt?: (needsHew: string) => string
  errorDamaged: string
  /** A file past the limits of nested components. */
  errorTooLarge: string
  errorWebgl: string
  /** A SketchUp file the importer cannot read. Optional: a host that gives
   *  none shows `errorDamaged` for it (design D24). */
  errorSkpUnsupported?: string
  /** The name of an unnamed part: "Object 3" for position `index` 2, and
   *  "Object" when `index` is null. */
  unnamed: (kind: EntityKind, index: number | null) => string
}

export type ViewerState =
  | { kind: 'loading'; progress?: number }
  | { kind: 'ready' }
  | { kind: 'empty' }
  | { kind: 'error'; error: ViewerErrorKind; needsHew?: string }

/** What the chrome shows. */
export interface ChromeView {
  state: ViewerState
  strings: ViewerStrings
  theme: 'light' | 'dark'
  /** Writes the loading percentage (a BCP 47 tag). */
  locale?: string
  xray: boolean
  /** The entered container's name, or null at the top level. */
  inside: string | null
  card: { name: string; size: string | null } | null
}

export interface ChromeActions {
  back(): void
  toggleXray(): void
  fit(): void
  /** Present when the host offers "Try again". */
  retry?(): void
}

// oxlint-disable-next-line lingui/no-unlocalized-strings -- a style sheet
const CSS = `
.hewv {
  all: initial;
  display: block;
  position: relative;
  width: 100%;
  height: 100%;
  overflow: hidden;
  box-sizing: border-box;
  direction: ltr;
  font: 13px/1.35 -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif;
  -webkit-text-size-adjust: 100%;
  -webkit-tap-highlight-color: transparent;
  user-select: none;
  -webkit-user-select: none;
  --hewv-bg: #f2f5f9;
  --hewv-panel: rgba(255, 255, 255, 0.94);
  --hewv-text: #23272e;
  --hewv-muted: #4c5666;
  --hewv-border: rgba(20, 30, 45, 0.18);
  --hewv-pressed: #3462dc;
  --hewv-pressed-text: #ffffff;
  --hewv-focus: #3462dc;
  --hewv-hover: #e6ebf2;
  background: var(--hewv-bg);
  color: var(--hewv-text);
  color-scheme: light;
}
.hewv[data-theme="dark"] {
  --hewv-bg: #15181d;
  --hewv-panel: rgba(35, 41, 50, 0.94);
  --hewv-text: #e6e9ee;
  --hewv-muted: #b6bfcc;
  --hewv-border: rgba(255, 255, 255, 0.16);
  --hewv-pressed: #3b6ae8;
  --hewv-pressed-text: #ffffff;
  --hewv-focus: #7aa2ff;
  --hewv-hover: #323a46;
  color-scheme: dark;
}
/* A host's element rules (div, span, button) do not reach the controls. */
.hewv * { all: revert; box-sizing: border-box; }
.hewv [hidden] { display: none !important; }
.hewv:focus { outline: none; }
.hewv:focus-visible { outline: 2px solid var(--hewv-focus); outline-offset: -2px; }
.hewv canvas {
  display: block;
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  border: 0;
  max-width: none;
  touch-action: none;
}
/* In a scrolling page and without focus, a finger scrolls the page or zooms
   it. The browser reads this when a touch starts. The canvas needs it over
   the inline style OrbitControls sets. */
.hewv[data-yields-to-page]:not(:focus-within),
.hewv[data-yields-to-page]:not(:focus-within) canvas { touch-action: pan-y pinch-zoom !important; }
.hewv .hewv-bar { position: absolute; top: 8px; right: 8px; display: flex; gap: 6px; }
.hewv button {
  all: unset;
  box-sizing: border-box;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 30px;
  padding: 4px 12px;
  border: 1px solid var(--hewv-border);
  border-radius: 7px;
  background: var(--hewv-panel);
  color: var(--hewv-text);
  cursor: pointer;
  white-space: nowrap;
}
.hewv button:hover { background: var(--hewv-hover); }
.hewv button[aria-pressed="true"] {
  background: var(--hewv-pressed);
  border-color: var(--hewv-pressed);
  color: var(--hewv-pressed-text);
}
.hewv button:focus-visible, .hewv a:focus-visible { outline: 2px solid var(--hewv-focus); outline-offset: 2px; }
.hewv .hewv-back { position: absolute; top: 8px; left: 8px; max-width: calc(100% - 180px); }
.hewv .hewv-inside { overflow: hidden; text-overflow: ellipsis; font-weight: 600; }
.hewv .hewv-card {
  position: absolute;
  left: 8px;
  bottom: 8px;
  max-width: calc(100% - 72px);
  padding: 7px 12px;
  border: 1px solid var(--hewv-border);
  border-radius: 9px;
  background: var(--hewv-panel);
  user-select: none;
  -webkit-user-select: none;
}
.hewv .hewv-name { display: block; font-weight: 600; overflow-wrap: anywhere; }
.hewv .hewv-size { display: block; color: var(--hewv-muted); font-variant-numeric: tabular-nums; }
.hewv .hewv-center {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding: 16px;
  text-align: center;
  pointer-events: none;
}
.hewv .hewv-center button { pointer-events: auto; }
.hewv .hewv-percent { color: var(--hewv-muted); font-size: 13px; font-variant-numeric: tabular-nums; }
.hewv .hewv-message { color: var(--hewv-muted); font-size: 14px; }
.hewv .hewv-spinner {
  width: 28px;
  height: 28px;
  border-radius: 50%;
  border: 3px solid var(--hewv-border);
  border-top-color: var(--hewv-focus);
  animation: hewv-spin 0.8s linear infinite;
}
.hewv[data-reduced-motion] .hewv-spinner { animation: none; }
.hewv .hewv-offscreen { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
.hewv a.hewv-link {
  position: absolute;
  right: 10px;
  bottom: 8px;
  color: var(--hewv-muted);
  font: inherit;
  font-size: 12px;
  text-decoration: underline;
  cursor: pointer;
}
@keyframes hewv-spin { to { transform: rotate(360deg); } }
`

const sheets = new WeakMap<Document | ShadowRoot, { sheet: CSSStyleSheet; users: number }>()

/**
 * Applies the style sheet where `element` lives and returns how to take it
 * away again. A constructed sheet needs no `style-src 'unsafe-inline'` on
 * the host page; where there is none to construct, or the element is not yet
 * in a document, a `<style>` goes inside the viewer's own root.
 */
function installStyle(element: HTMLElement): () => void {
  const root = element.getRootNode() as Document | ShadowRoot
  if ('adoptedStyleSheets' in root && typeof CSSStyleSheet === 'function' && 'replaceSync' in CSSStyleSheet.prototype) {
    let entry = sheets.get(root)
    if (entry === undefined) {
      const sheet = new CSSStyleSheet()
      sheet.replaceSync(CSS)
      root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet]
      entry = { sheet, users: 0 }
      sheets.set(root, entry)
    }
    entry.users += 1
    const held = entry
    return () => {
      held.users -= 1
      if (held.users > 0) return
      root.adoptedStyleSheets = root.adoptedStyleSheets.filter((s) => s !== held.sheet)
      sheets.delete(root)
    }
  }
  const style = document.createElement('style')
  style.textContent = CSS
  element.appendChild(style)
  return () => style.remove()
}

function make<K extends keyof HTMLElementTagNameMap>(tag: K, className: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag)
  node.className = className
  return node
}

function button(className: string, onClick: () => void): HTMLButtonElement {
  const node = make('button', className)
  node.type = 'button'
  node.addEventListener('click', onClick)
  return node
}

const ERROR_TEXT: Record<
  ViewerErrorKind,
  'errorFetch' | 'errorNotHew' | 'errorNewer' | 'errorDamaged' | 'errorTooLarge' | 'errorWebgl' | 'errorSkpUnsupported'
> = {
  fetch: 'errorFetch',
  'not-hew': 'errorNotHew',
  newer: 'errorNewer',
  damaged: 'errorDamaged',
  'too-large': 'errorTooLarge',
  webgl: 'errorWebgl',
  'skp-unsupported': 'errorSkpUnsupported',
}

function percentText(progress: number, locale: string | undefined): string {
  const value = Math.round(Math.min(1, Math.max(0, progress)) * 100) / 100
  try {
    return new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }).format(value)
  } catch {
    return new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 0 }).format(value)
  }
}

function errorText(strings: ViewerStrings, state: { error: ViewerErrorKind; needsHew?: string }): string {
  if (state.error === 'newer' && state.needsHew !== undefined && strings.errorNewerAt !== undefined) {
    return strings.errorNewerAt(state.needsHew)
  }
  return strings[ERROR_TEXT[state.error]] ?? strings.errorDamaged
}

export class Chrome {
  /** The viewer's root: focusable, and the parent of the canvas. */
  readonly root: HTMLDivElement
  private readonly removeStyle: () => void
  private readonly back: HTMLButtonElement
  private readonly backWord = make('span', 'hewv-back-word')
  private readonly inside = make('span', 'hewv-inside')
  private readonly bar = make('div', 'hewv-bar')
  private readonly xray: HTMLButtonElement
  private readonly fit: HTMLButtonElement
  private readonly card = make('div', 'hewv-card')
  private readonly cardName = make('span', 'hewv-name')
  private readonly cardSize = make('span', 'hewv-size')
  private readonly center = make('div', 'hewv-center')
  private readonly spinner = make('div', 'hewv-spinner')
  private readonly spinnerText = make('span', 'hewv-offscreen')
  private readonly percent = make('div', 'hewv-percent')
  private readonly message = make('div', 'hewv-message')
  private readonly retry: HTMLButtonElement | null = null

  constructor(
    container: HTMLElement | ShadowRoot,
    actions: ChromeActions,
    options: { hewLink: boolean; reducedMotion: boolean; yieldsToPage: boolean },
  ) {
    this.root = make('div', 'hewv')
    this.root.tabIndex = 0
    this.root.setAttribute(VIEWER_ROOT_ATTRIBUTE, '')
    this.root.setAttribute('role', 'group')
    if (options.reducedMotion) this.root.setAttribute('data-reduced-motion', '')
    if (options.yieldsToPage) this.root.setAttribute('data-yields-to-page', '')
    container.appendChild(this.root)
    this.removeStyle = installStyle(this.root)

    this.back = button('hewv-back', () => actions.back())
    const arrow = make('span', 'hewv-arrow')
    arrow.setAttribute('aria-hidden', 'true')
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- a chevron
    arrow.textContent = '‹'
    this.back.append(arrow, this.backWord, this.inside)

    this.xray = button('hewv-xray', () => actions.toggleXray())
    this.fit = button('hewv-fit', () => actions.fit())
    this.bar.append(this.xray, this.fit)

    this.card.setAttribute('role', 'status')
    this.card.append(this.cardName, this.cardSize)

    this.spinner.setAttribute('aria-hidden', 'true')
    this.spinnerText.setAttribute('role', 'status')
    this.message.setAttribute('role', 'alert')
    // Sighted only: the status text is not rewritten per tick (design D23).
    this.percent.setAttribute('aria-hidden', 'true')
    this.center.append(this.spinner, this.spinnerText, this.percent, this.message)
    if (actions.retry !== undefined) {
      this.retry = button('hewv-retry', () => actions.retry?.())
      this.center.append(this.retry)
    }

    this.root.append(this.back, this.bar, this.card, this.center)
    if (options.hewLink) {
      const link = make('a', 'hewv-link')
      link.href = 'https://hew3d.com/'
      link.target = '_blank'
      link.rel = 'noopener'
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- the product's name, never translated (D43)
      link.textContent = 'Hew'
      this.root.append(link)
    }
  }

  /** Puts the canvas under the controls. */
  mountCanvas(canvas: HTMLCanvasElement): void {
    this.root.insertBefore(canvas, this.back)
  }

  update(view: ChromeView): void {
    const { state, strings } = view
    this.root.setAttribute('data-theme', view.theme)
    this.root.setAttribute('aria-label', strings.viewerLabel)

    // A control that is about to hide would drop focus to the page.
    const focused = (this.root.getRootNode() as Document | ShadowRoot).activeElement

    const ready = state.kind === 'ready'
    this.bar.hidden = !ready
    this.xray.textContent = strings.xray
    this.xray.setAttribute('aria-pressed', String(view.xray))
    this.fit.textContent = strings.fit

    this.back.hidden = !ready || view.inside === null
    this.backWord.textContent = strings.back
    this.inside.textContent = view.inside ?? ''

    this.card.hidden = !ready || view.card === null
    this.cardName.textContent = view.card?.name ?? ''
    this.cardSize.textContent = view.card?.size ?? ''
    this.cardSize.hidden = view.card?.size == null

    this.center.hidden = ready
    this.spinner.hidden = state.kind !== 'loading'
    this.spinnerText.hidden = state.kind !== 'loading'
    this.spinnerText.textContent = state.kind === 'loading' ? strings.loading : ''
    const progress = state.kind === 'loading' ? state.progress : undefined
    this.percent.hidden = progress === undefined
    this.percent.textContent = progress === undefined ? '' : percentText(progress, view.locale)
    this.message.hidden = state.kind !== 'empty' && state.kind !== 'error'
    this.message.textContent =
      state.kind === 'empty' ? strings.empty : state.kind === 'error' ? errorText(strings, state) : ''
    if (this.retry !== null) {
      this.retry.hidden = state.kind !== 'error'
      this.retry.textContent = strings.retry
    }

    if (focused instanceof HTMLElement && focused !== this.root && this.root.contains(focused) && focused.closest('[hidden]') !== null) {
      this.root.focus({ preventScroll: true })
    }
  }

  dispose(): void {
    this.removeStyle()
    this.root.remove()
  }
}
