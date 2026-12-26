/**
 * The boot script's surface mode: the frame of a plugin's window, whose page
 * runs in the frame itself, beside the boot script.
 *
 * The page's own code shares this realm, so before anything else the boot
 * script takes what it calls later with values a page can reach (the port's
 * `postMessage`, the event methods and getters, the DOM calls of its script
 * chain) and registers its listeners on `window` in the capture phase. A
 * page that replaces any of them afterwards changes only what it sees
 * itself: it never sees the host's messages or the port, and it cannot make
 * the boot script report something it did not do.
 *
 * The start, in order:
 *
 *  1. Handshake: posts `{ hew: 'ready', nonce }` to the parent (after it has
 *     removed the nonce `<meta>`) and takes the one port of the parent's
 *     answer. That port is both control and host port.
 *  2. On `surface_start`, decodes the window's page as UTF-8, parses it, and
 *     asks the host (`files`, at most 16 paths a request and 8 requests
 *     open) for every file it references in the package.
 *  3. With the units and theme the host sent, defines the kit's elements
 *     and `globalThis.hew` (the surface runtime, `surfaceRuntime.ts`).
 *     Builds the document: drops what could reach out (`<meta>`, `<base>`,
 *     links that are not stylesheets, nested frames, objects and embeds),
 *     turns stylesheets into `<style>` text and images and CSS `url()`s into
 *     `data:` URIs, moves the page in, and runs its scripts in document
 *     order as `blob:` scripts, each after the one before has loaded or
 *     failed.
 *  4. Starts the port to the background and posts `ready`; or `start_failed` when the page cannot be built, or
 *     when the boot script's step 0 could not lock the shell's bridge
 *     (`refused`, from boot.ts), in which case no page script runs.
 *
 * It reports to the host only what the person did (`isTrusted` events):
 * pointer and key activation, Escape, the keys pressed outside a text field
 * (by their raw fields; the host decides what they may do), a click on a
 * web link, the page going away. It keeps a command chord from the browser
 * unless a native menu carries those chords (macOS desktop). It prevents the default of the context menu, drag and drop and
 * every link click whoever made the event, and reports where focus is
 * (editable or not) whoever moved it. To see that focus inside every shadow
 * root, closed ones too, it puts a wrapper in `Element.prototype.attachShadow`
 * that records each root and listens in it. No root is made any other way: a
 * parser makes none here (`domGuard.ts` takes `shadowrootmode` off a
 * `<template>`), and a clone brings none along (the wrapper takes `clonable`
 * off).
 *
 * At run time the page cannot bring into the document a link that is not a
 * stylesheet, a frame, or a `<meta http-equiv>` (`domGuard.ts`). Should one
 * get in all the same, the host is told (`forbidden`) and closes the window.
 *
 * Nothing here turns text into code but a `blob:` script element.
 */

import { guardDom } from './domGuard'
import type { FocusGate } from './focusGate'
import { leftCaret } from './leftCaret'
import { copyChordKey, cutChordKey, editCommand, forwardedWrites } from './pageEdits'
import { pressCount } from './pressCount'
import { CONTROL_ATTRIBUTES, focusStates } from './control'
import { pressFocus, textTaker } from './pressFocus'
import { defineKit } from './kit'
import { HewRefusal } from './refusal'
import { createSurfaceRuntime, type SurfaceRuntime } from './surfaceRuntime'
import type { HostToSurface } from './protocol'

type Fn = (...args: never[]) => unknown
type Uncurried = (self: unknown, ...args: unknown[]) => any

/** At most this many distinct package files and bytes per start. */
const MAX_FILES = 256
const MAX_BYTES = 64 << 20
const PATHS_PER_REQUEST = 16
const REQUESTS_OPEN = 8
/** The longest the page waits to be built for the units and theme, which
 *  the host sends in the same step as `surface_start`. */
const UNITS_WAIT_MS = 1_000
/** Error reports a second. */
const ERRORS_PER_SECOND = 10
const ERROR_MESSAGE_CHARS = 4_096
const ERROR_STACK_CHARS = 16_384
const URL_CHARS = 2_048
/** The longest package path the host takes in a `files` request; a longer
 *  reference cannot name a package file, so it is never asked for and is
 *  missing like any other. */
const PATH_CHARS = 1_024
/** The longest `key` and `code` the host takes in a `key_forward`. */
const KEY_CHARS = 32
/** Keys never forwarded: modifiers alone, and the keys a page moves and
 *  confirms with. */
const KEPT_KEYS = ['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock', 'Enter', 'Tab', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight']
/** Kept too while a control that moves with them has the focus. */
const PAGING_KEYS = ['PageUp', 'PageDown', 'Home', 'End']
const RTL = ['ar', 'fa', 'he', 'ur']
/** What a page may ask of a shadow root: `clonable` is left out. */
const SHADOW_OPTIONS = ['mode', 'delegatesFocus', 'slotAssignment', 'serializable', 'customElementRegistry', 'referenceTarget']

const IMAGE_TYPES: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  svg: 'image/svg+xml',
  woff: 'font/woff',
  woff2: 'font/woff2',
  ttf: 'font/ttf',
  otf: 'font/otf',
}

const HTML_NS = 'http://www.w3.org/1999/xhtml'
const SVG_NS = 'http://www.w3.org/2000/svg'
const XLINK_NS = 'http://www.w3.org/1999/xlink'

interface Units {
  t: 'units'
  locale: string
}

export function bootSurface(nonce: string, refused: string | null = null, focusGate: FocusGate | null = null): void {
  // ------------------------------------------------- taken before anything
  const W = window
  const D = document
  const O = Object
  const FP = Function.prototype
  const uncurry = FP.bind.bind(FP.call) as unknown as (fn: Fn) => Uncurried
  const getter = (proto: object, name: string): Uncurried => {
    const d = O.getOwnPropertyDescriptor(proto, name)
    if (d === undefined || d.get === undefined) throw new Error(`no ${name}`)
    return uncurry(d.get as Fn)
  }
  const method = (proto: object, name: string): Uncurried => uncurry((proto as Record<string, Fn>)[name])
  /** A getter an engine may lack: reads as null there. */
  const maybeGetter = (proto: object, name: string): Uncurried => {
    try {
      return getter(proto, name)
    } catch {
      return () => null
    }
  }

  const post = method(MessagePort.prototype, 'postMessage')
  const startPort = method(MessagePort.prototype, 'start')
  const listen = method(EventTarget.prototype, 'addEventListener')
  const unlisten = method(EventTarget.prototype, 'removeEventListener')
  const defaultPrevented = getter(Event.prototype, 'defaultPrevented')
  const cancelBubble = getter(Event.prototype, 'cancelBubble')
  const define = O.defineProperty
  const preventDefault = method(Event.prototype, 'preventDefault')
  const stopImmediate = method(Event.prototype, 'stopImmediatePropagation')
  const composedPath = method(Event.prototype, 'composedPath')
  const messageData = getter(MessageEvent.prototype, 'data')
  const messagePorts = getter(MessageEvent.prototype, 'ports')
  const messageSource = getter(MessageEvent.prototype, 'source')
  const errorMessage = getter(ErrorEvent.prototype, 'message')
  const errorError = getter(ErrorEvent.prototype, 'error')
  const rejectionReason = maybeGetter(globalThis.PromiseRejectionEvent?.prototype ?? {}, 'reason')
  const relatedTarget = getter(FocusEvent.prototype, 'relatedTarget')
  const kb = (name: string): Uncurried => getter(KeyboardEvent.prototype, name)
  const keyOf = kb('key')
  const codeOf = kb('code')
  const keyCodeOf = kb('keyCode')
  const altOf = kb('altKey')
  const ctrlOf = kb('ctrlKey')
  const metaOf = kb('metaKey')
  const shiftOf = kb('shiftKey')
  const repeatOf = kb('repeat')
  const composingOf = kb('isComposing')
  const pointerTypeOf = maybeGetter(PointerEvent.prototype, 'pointerType')
  const timeStampOf = getter(Event.prototype, 'timeStamp')
  const nodeType = getter(Node.prototype, 'nodeType')
  const parentNode = getter(Node.prototype, 'parentNode')
  const replaceChild = method(Node.prototype, 'replaceChild')
  const localName = getter(Element.prototype, 'localName')
  const namespaceURI = getter(Element.prototype, 'namespaceURI')
  const getAttribute = method(Element.prototype, 'getAttribute')
  const getAttributeNS = method(Element.prototype, 'getAttributeNS')
  const hasAttribute = method(Element.prototype, 'hasAttribute')
  const setAttribute = method(Element.prototype, 'setAttribute')
  const scrollIntoView = method(Element.prototype, 'scrollIntoView')
  const shadowRoot = getter(Element.prototype, 'shadowRoot')
  const inputType = getter(HTMLInputElement.prototype, 'type')
  const isContentEditable = getter(HTMLElement.prototype, 'isContentEditable')
  const createElement = method(Document.prototype, 'createElement')
  const getElementById = method(Document.prototype, 'getElementById')
  const getElementsByName = method(Document.prototype, 'getElementsByName')
  const execCommand = method(Document.prototype, 'execCommand')
  const activeElement = getter(Document.prototype, 'activeElement')
  const shadowActive = maybeGetter(ShadowRoot.prototype, 'activeElement')
  const readyState = getter(Document.prototype, 'readyState')
  const documentElement = getter(Document.prototype, 'documentElement')
  const styleOf = getter(HTMLElement.prototype, 'style')
  const setProperty = method(CSSStyleDeclaration.prototype, 'setProperty')
  const strSlice = method(String.prototype, 'slice')
  const strIndexOf = method(String.prototype, 'indexOf')
  const strLower = method(String.prototype, 'toLowerCase')
  const charCode = method(String.prototype, 'charCodeAt')
  const keysOf = O.keys
  const hasOwn = method(O.prototype, 'hasOwnProperty')
  const toText = String
  const hasFocus = method(Document.prototype, 'hasFocus')
  const attachShadow = method(Element.prototype, 'attachShadow')
  const rootsGet = method(WeakMap.prototype, 'get')
  const rootsSet = method(WeakMap.prototype, 'set')
  const Observer = MutationObserver
  const observe = method(MutationObserver.prototype, 'observe')
  const scrollTo = uncurry(W.scrollTo as Fn)
  const BlobOf = Blob
  const createObjectURL = FP.bind.call(URL.createObjectURL, URL) as (b: Blob) => string
  const now = Date.now
  const later = FP.bind.call(W.setTimeout, W) as (fn: () => void, ms: number) => number
  const decode = decodeURIComponent
  const parent = W.parent
  // No link but a stylesheet, no frame and no `http-equiv` reaches the
  // document at run time (domGuard.ts). After what is taken above, so none
  // of it goes through the guard.
  const guard = guardDom(W, (name) => send({ t: 'forbidden', name }))

  // ---------------------------------------------------------------- state
  let port: MessagePort | null = null
  let started = false
  let ready = false
  /** The page's `hew`, made at `surface_start`; its port to the
   *  background is not started until the page's scripts have run. */
  let runtime: SurfaceRuntime | null = null
  /** Builds the page, held until the units and theme have come. */
  let waiting: (() => void) | null = null
  let haveUnits = false
  let haveTheme = false
  let lastFocus = false
  let lastControl = false
  /** From `surface_start` (R12): command chords go through a native menu,
   *  and which modifier is the command key. */
  let nativeMenuChords = false
  let commandKey: 'meta' | 'ctrl' = 'ctrl'
  /** When the last `ERRORS_PER_SECOND` error reports went, oldest at
   *  `errorHead`: a ring written in place, so no array method runs. */
  const errors: number[] = Array.from({ length: ERRORS_PER_SECOND }, () => -Infinity)
  let errorHead = 0
  let nextFileId = 0
  const fileWaiters = new Map<number, (entries: { path: string; bytes: ArrayBuffer }[], missing: string[]) => void>()

  const send = (message: object): void => {
    if (port === null) return
    try {
      post(port, message)
    } catch {
      /* the host has gone */
    }
  }

  // ------------------------------------------------------------ reporting
  const element = (node: unknown): Element | null => {
    try {
      return node !== null && node !== undefined && nodeType(node) === 1 ? (node as Element) : null
    } catch {
      return null
    }
  }

  /** An `input`, `textarea` or `select`, or an element whose content is
   *  editable. A text field is less than that: `takesText`. */
  const editable = (node: unknown): boolean => {
    const el = element(node)
    if (el === null) return false
    try {
      const name = localName(el) as string
      if (namespaceURI(el) === HTML_NS && (name === 'input' || name === 'textarea' || name === 'select')) return true
      return isContentEditable(el) === true
    } catch {
      return false
    }
  }

  /** A `button`, a link, a `summary`, a `hew-button`, or an element with
   *  `role="button"`: Space presses it. */
  const buttonLike = (node: unknown): boolean => {
    const el = element(node)
    if (el === null) return false
    try {
      const name = localName(el) as string
      if (name === 'hew-button') return true
      if (namespaceURI(el) === HTML_NS && (name === 'button' || name === 'summary' || (name === 'a' && hasAttribute(el, 'href') === true))) return true
      return getAttribute(el, 'role') === 'button'
    } catch {
      return false
    }
  }

  /** Where every key but Escape is the page's: a text field (R56). */
  const takesText = textTaker(W, editable)

  const isSelect = (el: Element | null): boolean => el !== null && namespaceURI(el) === HTML_NS && localName(el) === 'select'

  /** Whose Space stays in the page: a button, a `select`, or an `input` that
   *  is no text field. */
  const keepsSpace = (node: unknown): boolean => {
    if (buttonLike(node)) return true
    const el = element(node)
    return el !== null && namespaceURI(el) === HTML_NS && (localName(el) === 'input' || localName(el) === 'select') && !takesText(el)
  }

  /** The same, but for a slider: it does nothing with Space, and WebKit types
   *  that at a range kept in rich text. */
  const answersSpace = (node: unknown): boolean => {
    if (!keepsSpace(node)) return false
    const el = node as Element
    return !(namespaceURI(el) === HTML_NS && localName(el) === 'input' && inputType(el) === 'range')
  }

  /** What Page Up, Page Down, Home and End move: a `select`, a slider or a
   *  radio button. */
  const answersPaging = (el: Element | null): boolean => {
    if (isSelect(el)) return true
    if (el === null || namespaceURI(el) !== HTML_NS || localName(el) !== 'input') return false
    const type = inputType(el)
    return type === 'range' || type === 'radio'
  }

  const focusPressed = pressFocus(W, focusGate, editable, buttonLike)

  /** Every shadow root made through `attachShadow`, by its host: a closed
   *  one's `shadowRoot` reads as null, and the focus inside it is still the
   *  person's field. */
  const roots = new WeakMap<Element, ShadowRoot>()
  const rootOf = (el: Element): ShadowRoot | null => {
    try {
      const open = shadowRoot(el) as ShadowRoot | null
      if (open !== null) return open
      return (rootsGet(roots, el) as ShadowRoot | undefined) ?? null
    } catch {
      return null
    }
  }

  /** The element that has focus, inside shadow roots too: open ones, and
   *  closed ones made through `attachShadow` (the only way a page here can
   *  make one). */
  const focused = (): Element | null => {
    let el = element(activeElement(D))
    for (let i = 0; el !== null && i < 32; i++) {
      const root = rootOf(el)
      const inner = root === null ? null : element(shadowActive(root))
      if (inner === null) break
      el = inner
    }
    return el
  }

  const leftover = leftCaret(W, takesText, focused, answersSpace)

  /** Whether the focused element is a text field, or a control, which keeps
   *  Delete, Backspace and Cut from Hew (R55). */
  const stateOf = focusStates(W, editable)

  const reportFocus = (value: boolean, control: boolean): void => {
    if (value === lastFocus && control === lastControl) return
    lastFocus = value
    lastControl = control
    send(control ? { t: 'focus', editable: value, control: true } : { t: 'focus', editable: value })
  }

  /**
   * Reports where the focus is now, read from the document rather than from
   * an event: a move inside one shadow root reaches no listener on
   * `window`, a closed root hides its field from the event's path, and a
   * field removed while it had the focus fires nothing in WebKit. So this
   * runs on every focus event, in each shadow root as well, on every key,
   * and after any change to the document's elements.
   */
  const refreshFocus = (): void => {
    let value = false
    let control = false
    try {
      if (hasFocus(D) === true) {
        const state = stateOf(focused())
        value = state.editable
        control = state.control
      }
    } catch {
      value = false
      control = false
    }
    reportFocus(value, control)
  }

  const watching: MutationObserverInit = { childList: true, subtree: true, attributes: true, attributeFilter: ['contenteditable', ...CONTROL_ATTRIBUTES] }
  const watch = (node: Node): void => {
    try {
      observe(new Observer(refreshFocus), node, watching)
    } catch {
      /* the focus events still report */
    }
  }

  const firstOnPath = (ev: Event): unknown => {
    try {
      const path = composedPath(ev) as unknown[]
      return path.length > 0 ? path[0] : null
    } catch {
      return null
    }
  }

  /**
   * Runs after the page's code too, which may have replaced any method or
   * put a setter for any name on `Object.prototype`. So the report is built
   * whole as a literal (its fields its own, never assigned afterwards), its
   * text is cut with the `slice` taken above, and the rate is counted
   * without an array method: nothing here hands the page `this` or lets it
   * change what is sent.
   */
  const reportError = (message: unknown, stack: unknown): void => {
    const t = now()
    if (t - errors[errorHead] < 1000) return
    errors[errorHead] = t
    errorHead = (errorHead + 1) % ERRORS_PER_SECOND
    const text = strSlice(typeof message === 'string' ? message : 'the page failed', 0, ERROR_MESSAGE_CHARS) as string
    send(typeof stack === 'string' ? { t: 'error', message: text, stack: strSlice(stack, 0, ERROR_STACK_CHARS) as string } : { t: 'error', message: text })
  }

  const textOf = (value: unknown): string => {
    try {
      if (typeof value === 'string') return value
      const text = toText(value)
      return typeof text === 'string' ? text : 'a value that could not be read'
    } catch {
      return 'a value that could not be read'
    }
  }

  const stackOf = (value: unknown): string | undefined => {
    try {
      const stack = (value as { stack?: unknown } | null)?.stack
      return typeof stack === 'string' ? stack : undefined
    } catch {
      return undefined
    }
  }

  /** The nearest link on the event's path: an HTML `a` or `area` with an
   *  `href`, or an SVG `a` with `href` or `xlink:href`; with its text. */
  const linkOf = (ev: Event): string | null => {
    let path: unknown[]
    try {
      path = composedPath(ev) as unknown[]
    } catch {
      return null
    }
    for (let i = 0; i < path.length; i++) {
      const el = element(path[i])
      if (el === null) continue
      try {
        const name = localName(el) as string
        const ns = namespaceURI(el) as string | null
        if (ns === HTML_NS && (name === 'a' || name === 'area') && hasAttribute(el, 'href') === true) return getAttribute(el, 'href') as string
        if (ns === SVG_NS && name === 'a') {
          if (hasAttribute(el, 'href') === true) return getAttribute(el, 'href') as string
          const x = getAttributeNS(el, XLINK_NS, 'href') as string | null
          if (x !== null) return x
        }
      } catch {
        /* not an element after all */
      }
    }
    return null
  }

  /** `http://` or `https://`, in any case. */
  const webLink = (href: string): boolean => {
    const head = strLower(strSlice(href, 0, 8)) as string
    return strSlice(head, 0, 7) === 'http://' || head === 'https://'
  }

  /** What a `#` link does in a page that cannot navigate: scrolls. */
  const scrollToFragment = (fragment: string): void => {
    let id = fragment
    try {
      id = decode(fragment)
    } catch {
      /* kept as written */
    }
    const byId = id === '' ? null : (getElementById(D, id) as Element | null)
    if (byId !== null) {
      scrollIntoView(byId)
      return
    }
    if (id === '' || strLower(id) === 'top') {
      scrollTo(W, 0, 0)
      return
    }
    const named = getElementsByName(D, id) as NodeListOf<Element>
    for (let i = 0; i < named.length; i++) {
      const el = named[i]
      if (localName(el) === 'a') {
        scrollIntoView(el)
        return
      }
    }
  }

  const capture = { capture: true }

  // Delete, Backspace and Cut with no control focused are the model's, unless
  // the page handles them: decided after the page's handlers have run, at the
  // last listener of the event's way up (R55).
  let pending: { ev: Event; run: () => void } | null = null
  /** While such a key is down, or one that a control kept from Hew: nothing
   *  in the page is edited by it, however far the page let it travel. */
  let swallow = false
  const decide = (ev: Event): void => {
    const held = pending
    if (held === null || held.ev !== ev) return
    pending = null
    if (cancelBubble(ev) !== true) held.run()
  }
  /** Hears the page prevent a key whose default is prevented already. */
  const watchPrevent = (ev: Event): (() => boolean) => {
    let called = false
    try {
      define(ev, 'preventDefault', { __proto__: null, value: () => { called = true } } as PropertyDescriptor)
      define(ev, 'returnValue', { __proto__: null, get: () => false, set: (v: unknown) => { if (!v) called = true } } as PropertyDescriptor)
    } catch {
      /* not heard: the key goes to Hew */
    }
    return () => called
  }
  listen(W, 'beforeinput', (ev: Event) => {
    if (swallow && ev.isTrusted) preventDefault(ev)
  }, capture)
  // A press and the focus leaving end it too: with Cmd held, macOS sends no
  // `keyup` for the key itself.
  for (const type of ['keyup', 'mousedown', 'blur']) listen(W, type, (ev: Event) => {
    if (ev.isTrusted && (type !== 'blur' || firstOnPath(ev) === W)) swallow = false
  }, capture)
  const watchRoot = (root: ShadowRoot): void => {
    guard.watch(root)
    listen(root, 'focusin', refreshFocus, capture)
    listen(root, 'focusout', refreshFocus, capture)
    watch(root)
  }
  // Every shadow root the kit or the page makes is known here, its focus
  // events heard inside it. The page can call only this, never the
  // original, through `Element.prototype`.
  /** Fails where the stack is too short for what follows an `attachShadow`:
   *  a root is never made and then left unwatched. */
  const headroom = (n: number): number => (n === 0 ? 0 : 1 + headroom(n - 1))
  const shadowWrapper = {
    attachShadow(this: Element, init: ShadowRootInit): ShadowRoot {
      headroom(200)
      // A clone of a `clonable` root would be made past this wrapper.
      const wanted: Record<string, unknown> = { __proto__: null, clonable: false }
      if (init !== null && init !== undefined) {
        for (let i = 0; i < SHADOW_OPTIONS.length; i++) {
          const value = (init as unknown as Record<string, unknown>)[SHADOW_OPTIONS[i]]
          if (value !== undefined) wanted[SHADOW_OPTIONS[i]] = value
        }
      }
      const root = attachShadow(this, wanted) as ShadowRoot
      rootsSet(roots, this, root)
      watchRoot(root)
      return root
    },
  }.attachShadow
  try {
    O.defineProperty(Element.prototype, 'attachShadow', { value: shadowWrapper, writable: true, enumerable: true, configurable: true })
  } catch {
    guard.failed.push('attachShadow')
  }
  watch(D)
  // Each press counts once, whether it comes as a pointerdown, a mousedown
  // alone (WebKitGTK), or both (`pressCount.ts`).
  const presses = pressCount()
  listen(W, 'pointerdown', (ev: Event) => {
    if (ev.isTrusted && presses.pointerdown(timeStampOf(ev) as number)) send({ t: 'user_activation', kind: 'pointer' })
  }, capture)
  listen(W, 'pointerup', (ev: Event) => {
    if (ev.isTrusted) presses.pointerup(pointerTypeOf(ev) === 'touch', timeStampOf(ev) as number)
  }, capture)
  listen(W, 'pointercancel', (ev: Event) => {
    if (ev.isTrusted) presses.end()
  }, capture)
  listen(W, 'click', (ev: Event) => {
    if (ev.isTrusted) presses.end()
  }, capture)
  listen(W, 'mousedown', (ev: Event) => {
    if (ev.isTrusted && presses.mousedown(timeStampOf(ev) as number)) send({ t: 'user_activation', kind: 'pointer' })
  }, capture)
  listen(W, 'keydown', (ev: Event) => {
    if (!ev.isTrusted) return
    pending = null
    swallow = false
    const key = keyOf(ev) as string
    const code = codeOf(ev) as string
    const repeat = repeatOf(ev) === true
    const composing = composingOf(ev) === true
    // 1. Any key the person presses counts, in a text field too.
    if (!repeat) send({ t: 'user_activation', kind: 'key' })
    // 2. Escape hands the keys back to Hew; the page still hears it.
    if (key === 'Escape') {
      if (!composing) send({ t: 'escape' })
      return
    }
    refreshFocus()
    const target = firstOnPath(ev)
    // The field itself where the path stops at a closed shadow root's host.
    const inner = focused()
    const ctrl = ctrlOf(ev) === true
    const meta = metaOf(ev) === true
    const chord = commandKey === 'meta' ? meta : ctrl
    // Delete, Backspace and Cut: the model's only with no control focused.
    const removes = key === 'Delete' || key === 'Backspace' || (chord && cutChordKey(key, altOf(ev) === true, shiftOf(ev) === true))
    // 3. A text field's keys are its own, prevented by nobody here. A
    //    checkbox, a slider or a `select` is not one: it goes on below, as
    //    a button does (R56).
    if (takesText(target) || takesText(inner)) return
    // A caret left in a field the person is not in must not take this key.
    leftover.atKey(ev, commandKey)
    // 4. Keys the page keeps: modifiers alone, Enter, Tab, the arrows and
    //    the digits, and the paging keys at a control that moves with them.
    for (let i = 0; i < KEPT_KEYS.length; i++) if (KEPT_KEYS[i] === key) return
    for (let i = 0; i < PAGING_KEYS.length; i++) if (PAGING_KEYS[i] === key && answersPaging(inner)) return
    if (key.length === 1 && key >= '0' && key <= '9') return
    if (!removes && (strSlice(code, 0, 5) === 'Digit' || strSlice(code, 0, 6) === 'Numpad')) return
    // 5. Space is the focused button's, checkbox's or `select`'s, and any
    //    character without Ctrl or Meta picks an option of a `select`.
    if (key === ' ' && (keepsSpace(target) || keepsSpace(inner))) return
    if (key.length === 1 && !ctrl && !meta && isSelect(inner)) return
    // 6. A command chord: the native menu's where there is one; else kept
    //    from the browser and forwarded.
    if (chord) {
      if (nativeMenuChords) {
        // Not prevented: the menu's Cut fires only if the page lets the key
        // go. What the engine itself would edit with it is stopped (R53).
        swallow = removes
        return
      }
      // Copy of a range is the engine's: neither prevented nor forwarded (R54).
      if (copyChordKey(key, altOf(ev) === true) && leftover.inRange()) return
      if (!removes) preventDefault(ev)
    }
    // 7. To Hew, as the fields the person's key had; the host judges it.
    if (key.length < 1 || key.length > KEY_CHARS || code.length > KEY_CHARS) return
    // A key Hew takes writes and deletes nothing in the page: WebKit can
    // keep a caret in rich text while a button has the focus, inside a
    // closed shadow root too, where nothing can see it. Space scrolls, so it
    // loses its default only with such a caret in sight.
    const writes = chord || forwardedWrites(key, { ctrl, meta, alt: altOf(ev) === true }, leftover.inUnfocusedField, commandKey)
    const keyCode = keyCodeOf(ev) as number
    const message = {
      t: 'key_forward',
      key,
      code,
      keyCode: keyCode >= 0 && keyCode <= 65_535 && keyCode % 1 === 0 ? keyCode : 0,
      alt: altOf(ev) === true,
      ctrl,
      meta,
      shift: shiftOf(ev) === true,
      repeat,
      isComposing: composing,
    }
    if (!removes) {
      // A chord's default went at step 6.
      if (!chord && writes) preventDefault(ev)
      send(message)
      return
    }
    swallow = true
    if (stateOf(inner).control) {
      // A control has the focus: the key is the page's, and Hew does not act.
      if (writes) preventDefault(ev)
      return
    }
    // Prevented already only by the backstop above, for a range it keeps.
    const held = defaultPrevented(ev) === true
    const handled = held ? watchPrevent(ev) : () => defaultPrevented(ev) === true
    pending = {
      ev,
      run: () => {
        if (handled()) return
        if (!held && writes) preventDefault(ev)
        send(message)
      },
    }
    // Added at each key, so it is after every listener the page has by now.
    unlisten(W, 'keydown', decide)
    listen(W, 'keydown', decide)
  }, capture)
  listen(W, 'focusin', refreshFocus, capture)
  listen(W, 'focusout', (ev: Event) => {
    let next: unknown = null
    try {
      next = relatedTarget(ev)
    } catch {
      /* none */
    }
    // Focus going to another element is reported by that element's focusin.
    if (next === null) refreshFocus()
  }, capture)
  listen(W, 'blur', (ev: Event) => {
    if (firstOnPath(ev) === W) reportFocus(false, false)
  }, capture)
  listen(W, 'focus', (ev: Event) => {
    if (firstOnPath(ev) === W) refreshFocus()
  }, capture)
  for (const type of ['contextmenu', 'dragover', 'drop']) listen(W, type, (ev: Event) => preventDefault(ev), capture)
  listen(W, 'click', (ev: Event) => {
    const href = linkOf(ev)
    if (href === null) return
    // A link never navigates a window's frame: even `#below` would load
    // the parent's address into it.
    preventDefault(ev)
    // With what was taken above: the page may have replaced the string and
    // regular expression methods by now.
    if (strSlice(href, 0, 1) === '#') scrollToFragment(strSlice(href, 1) as string)
    else if (ev.isTrusted && webLink(href) && href.length <= URL_CHARS) send({ t: 'open_url', url: href })
  }, capture)
  listen(W, 'pagehide', (ev: Event) => {
    if (ev.isTrusted) send({ t: 'pagehide' })
  }, capture)
  listen(W, 'error', (ev: Event) => {
    if (!ev.isTrusted) return
    let message = 'the page failed'
    let stack: string | undefined
    try {
      message = textOf(errorMessage(ev)) || message
      stack = stackOf(errorError(ev))
    } catch {
      /* not an error event: a resource that failed to load */
      return
    }
    reportError(message, stack)
  }, capture)
  listen(W, 'unhandledrejection', (ev: Event) => {
    if (!ev.isTrusted) return
    let reason: unknown
    try {
      reason = rejectionReason(ev)
    } catch {
      return
    }
    reportError(`an unhandled promise rejection: ${textOf(reason)}`, stackOf(reason))
  }, capture)

  // ------------------------------------------------------- host messages
  // These run after the page's scripts too, so they read the host's
  // message only through what was taken above.
  const applyUnits = (m: Units): void => {
    const root = documentElement(D) as Element
    const locale = m.locale
    setAttribute(root, 'lang', locale)
    let end = strIndexOf(locale, '-') as number
    const underscore = strIndexOf(locale, '_') as number
    if (end < 0 || (underscore >= 0 && underscore < end)) end = underscore
    const primary = strLower(end < 0 ? locale : strSlice(locale, 0, end)) as string
    let rtl = false
    for (let i = 0; i < RTL.length; i++) if (RTL[i] === primary) rtl = true
    setAttribute(root, 'dir', rtl ? 'rtl' : 'ltr')
  }

  /** `--hew-` and then 1 to 64 of `a-z`, `0-9` and `-`. */
  const tokenName = (key: string): boolean => {
    if (key.length < 7 || key.length > 70 || strSlice(key, 0, 6) !== '--hew-') return false
    for (let i = 6; i < key.length; i++) {
      const c = charCode(key, i) as number
      if (!((c >= 97 && c <= 122) || (c >= 48 && c <= 57) || c === 45)) return false
    }
    return true
  }

  const applyTheme = (m: { theme: string; tokens: Record<string, string> }): void => {
    const style = styleOf(documentElement(D))
    const keys = keysOf(m.tokens)
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i]
      const value = m.tokens[key]
      if (tokenName(key) && typeof value === 'string') setProperty(style, key, value)
    }
    const theme = m.theme === 'light' ? 'light' : 'dark'
    setProperty(style, 'color-scheme', theme)
    setAttribute(documentElement(D), 'data-hew-theme', theme)
  }

  /** A field of a host message that is its own: one it lacks is not read
   *  from `Object.prototype`, where the page may have put anything. */
  const field = (m: object, key: string): unknown => (hasOwn(m, key) === true ? (m as Record<string, unknown>)[key] : undefined)

  const runEdit = editCommand(
    (command, value) => execCommand(D, command, false, value),
    () => takesText(focused()),
    leftover.inUnfocusedField,
    leftover.inRange,
  )
  const applyEdit = (m: { command?: unknown; text?: unknown }): void => runEdit(field(m, 'command'), () => field(m, 'text'))

  // The host's copy and cut come to the frame's window, not over the port:
  // WebKit allows them only under a user gesture, which `window.postMessage`
  // carries and a `MessagePort` message loses. Only the parent's own message
  // counts: one the page posts or dispatches has another source or is not
  // trusted. Registered in the capture phase before any page code, so the
  // page never hears it.
  listen(W, 'message', (ev: Event) => {
    if (!ev.isTrusted || messageSource(ev) !== parent) return
    const data = messageData(ev) as object | null
    if (data === null || typeof data !== 'object' || field(data, 't') !== 'edit') return
    const command = field(data, 'command')
    if (command !== 'copy' && command !== 'cut') return
    stopImmediate(ev)
    applyEdit(data)
  }, { capture: true })

  const onHost = (ev: MessageEvent): void => {
    const data = messageData(ev) as object | null
    if (data === null || typeof data !== 'object') return
    // Read through `field` only: this runs after the page's code.
    const m = {
      t: field(data, 't'),
      n: field(data, 'n'),
      html: field(data, 'html'),
      path: field(data, 'path'),
      native_menu_chords: field(data, 'native_menu_chords'),
      command_key: field(data, 'command_key'),
      plugin: field(data, 'plugin'),
      version: field(data, 'version'),
      window: field(data, 'window'),
      params: field(data, 'params'),
      locale: field(data, 'locale'),
      theme: field(data, 'theme'),
      tokens: field(data, 'tokens'),
      chain: field(data, 'chain'),
      messages: field(data, 'messages'),
      id: field(data, 'id'),
      entries: field(data, 'entries'),
      missing: field(data, 'missing'),
      open: field(data, 'open'),
      x: field(data, 'x'),
      y: field(data, 'y'),
    }
    switch (m.t) {
      case 'ping':
        if (typeof m.n === 'number') send({ t: 'pong', n: m.n })
        return
      case 'input':
        // R50: whether the person is using the window now.
        focusGate?.set(m.open === true)
        // Hew has the keyboard: the caret leaves the window's field.
        if (m.open !== true) leftover.atClose()
        return
      case 'press_at':
        // Where the person's press on Hew's shield was.
        focusPressed(m.x, m.y)
        return
      case 'surface_start': {
        if (started || !(m.html instanceof ArrayBuffer) || typeof m.path !== 'string') return
        const ports = messagePorts(ev) as readonly MessagePort[]
        if (ports.length !== 1) return
        started = true
        nativeMenuChords = m.native_menu_chords === true
        commandKey = m.command_key === 'meta' ? 'meta' : 'ctrl'
        // The frame's lock did not take (boot.ts step 0): no page script runs.
        if (refused !== null) {
          fail(refused)
          return
        }
        if (guard.failed.length > 0) {
          fail(`the plugin frame could not be guarded (${guard.failed.join(', ')}), so the plugin did not start`)
          return
        }
        const text = (value: unknown): string => (typeof value === 'string' ? value : '')
        runtime = createSurfaceRuntime({
          plugin: { id: text(m.plugin), version: text(m.version) },
          window: { id: text(m.window), params: text(m.params) },
          port: ports[0],
          reportError,
        })
        const html = m.html
        const path = m.path
        waiting = () => {
          waiting = null
          start(html, path)
        }
        later(() => waiting?.(), UNITS_WAIT_MS)
        return
      }
      case 'units':
        if (typeof m.locale !== 'string') return
        applyUnits(m as unknown as Units)
        runtime?.receive(data as unknown as HostToSurface)
        haveUnits = true
        if (haveTheme) waiting?.()
        return
      case 'theme':
        if ((m.theme !== 'light' && m.theme !== 'dark') || typeof m.tokens !== 'object' || m.tokens === null) return
        applyTheme(m as unknown as { theme: string; tokens: Record<string, string> })
        runtime?.receive(data as unknown as HostToSurface)
        haveTheme = true
        if (haveUnits) waiting?.()
        return
      case 'locale':
        if (Array.isArray(m.chain) && typeof m.messages === 'object' && m.messages !== null) runtime?.receive(data as unknown as HostToSurface)
        return
      case 'params':
      case 'stopped':
        runtime?.receive(data as unknown as HostToSurface)
        return
      case 'files': {
        const waiter = typeof m.id === 'number' ? fileWaiters.get(m.id) : undefined
        if (waiter === undefined || !Array.isArray(m.entries) || !Array.isArray(m.missing)) return
        fileWaiters.delete(m.id as number)
        waiter(m.entries as { path: string; bytes: ArrayBuffer }[], m.missing as string[])
        return
      }
      case 'edit':
        applyEdit(data)
        return
    }
  }

  /** The kit and `hew`, before the page's first script; then the page. */
  const start = (html: ArrayBuffer, path: string): void => {
    const page = runtime as SurfaceRuntime
    try {
      defineKit(page.hew.units)
      const globals = W as unknown as { hew: unknown; HewRefusal: unknown }
      globals.hew = page.hew
      globals.HewRefusal = HewRefusal
    } catch (e) {
      fail(e instanceof Error ? e.message : String(e))
      return
    }
    build(html, path)
  }

  // ---------------------------------------------------------------- files
  /** Asks the host for `paths`, at most `PATHS_PER_REQUEST` a request and
   *  `REQUESTS_OPEN` requests open; calls `done` with what came. */
  const fetchFiles = (paths: string[], done: (got: Map<string, ArrayBuffer>) => void): void => {
    const got = new Map<string, ArrayBuffer>()
    const chunks: string[][] = []
    const asked = paths.filter((p) => p.length <= PATH_CHARS)
    for (let i = 0; i < asked.length; i += PATHS_PER_REQUEST) chunks.push(asked.slice(i, i + PATHS_PER_REQUEST))
    let next = 0
    let open = 0
    const pump = (): void => {
      if (next >= chunks.length && open === 0) {
        done(got)
        return
      }
      while (open < REQUESTS_OPEN && next < chunks.length) {
        const chunk = chunks[next++]
        const id = nextFileId++
        open++
        fileWaiters.set(id, (entries) => {
          for (const e of entries) {
            if (typeof e === 'object' && e !== null && typeof e.path === 'string' && e.bytes instanceof ArrayBuffer) got.set(e.path, e.bytes)
          }
          open--
          pump()
        })
        send({ t: 'files', id, paths: chunk })
      }
    }
    pump()
  }

  // ---------------------------------------------------------------- build
  const dirOf = (path: string): string => {
    const i = path.lastIndexOf('/')
    return i < 0 ? '' : path.slice(0, i + 1)
  }

  /** A reference as written, resolved against `dir` to a package path; null
   *  when it is not one (absolute, another scheme, a fragment) or leaves
   *  the package. */
  const resolve = (ref: string, dir: string): string | null => {
    let r = ref.trim()
    if (r === '' || r.charAt(0) === '#' || r.charAt(0) === '/' || /^[a-z][a-z0-9+.-]*:/i.test(r)) return null
    const cut = r.search(/[?#]/)
    if (cut >= 0) r = r.slice(0, cut)
    try {
      r = decode(r)
    } catch {
      return null
    }
    const out: string[] = []
    for (const segment of (dir + r).split('/')) {
      if (segment === '' || segment === '.') continue
      if (segment === '..') {
        if (out.length === 0) return null
        out.pop()
      } else out.push(segment)
    }
    if (out.length === 0 || /[\\:\u0000-\u001f]/.test(out.join('/'))) return null
    return out.join('/')
  }

  const typeOf = (path: string): string | null => {
    const dot = path.lastIndexOf('.')
    return dot < 0 ? null : (IMAGE_TYPES[path.slice(dot + 1).toLowerCase()] ?? null)
  }

  const dataUri = (type: string, bytes: ArrayBuffer): string => {
    const view = new Uint8Array(bytes)
    let binary = ''
    for (let i = 0; i < view.length; i += 0x8000) binary += String.fromCharCode.apply(null, view.subarray(i, i + 0x8000) as unknown as number[])
    return `data:${type};base64,${btoa(binary)}`
  }

  const CSS_URL = /url\(\s*(['"]?)([^'")]*)\1\s*\)/g

  /** The package paths of the `url()`s in `css` that become `data:` URIs. */
  const cssRefs = (css: string, dir: string, into: Set<string>): void => {
    for (const match of css.matchAll(CSS_URL)) {
      const path = resolve(match[2], dir)
      if (path !== null && typeOf(path) !== null) into.add(path)
    }
  }

  const rewriteCss = (css: string, dir: string, got: Map<string, ArrayBuffer>): string =>
    css.replace(CSS_URL, (whole: string, _q: string, ref: string) => {
      const path = resolve(ref, dir)
      const type = path === null ? null : typeOf(path)
      const bytes = path === null ? undefined : got.get(path)
      return type === null || bytes === undefined ? whole : `url("${dataUri(type, bytes)}")`
    })

  const utf8 = (bytes: ArrayBuffer): string => new TextDecoder('utf-8').decode(bytes)

  class StartFailed extends Error {}

  const fail = (message: string): void => {
    if (ready) return
    send({ t: 'start_failed', message: strSlice(message, 0, 2_000) as string })
  }

  interface PageScript {
    placeholder: Node
    module: boolean
    /** A package path, or the inline text. */
    path: string | null
    text: string
  }

  function build(html: ArrayBuffer, pagePath: string): void {
    let text: string
    try {
      text = new TextDecoder('utf-8', { fatal: true }).decode(html)
    } catch {
      fail(`${pagePath} is not UTF-8 text`)
      return
    }
    // The parser as it was: the lines below choose what stays, a stylesheet
    // link named among other rels too.
    const page = guard.parsePage(text)
    const dir = dirOf(pagePath)
    const all = (selector: string): Element[] => Array.from(page.querySelectorAll(selector))

    for (const el of all('meta, base, iframe, object, embed, frame, frameset, fencedframe, portal')) el.remove()

    const required = new Set<string>()
    const optional = new Set<string>()
    const sheets: { style: HTMLStyleElement; path: string }[] = []
    for (const link of all('link')) {
      const rel = (link.getAttribute('rel') ?? '').toLowerCase().split(/\s+/)
      const path = rel.includes('stylesheet') ? resolve(link.getAttribute('href') ?? '', dir) : null
      if (path === null) {
        link.remove()
        continue
      }
      const style = page.createElement('style')
      const media = link.getAttribute('media')
      if (media !== null) style.setAttribute('media', media)
      link.replaceWith(style)
      sheets.push({ style, path })
      required.add(path)
    }
    // And whatever is left, in the content of templates too: a script may
    // clone that in.
    guard.scrub(page)

    const scripts: PageScript[] = []
    for (const el of all('script')) {
      const type = (el.getAttribute('type') ?? '').trim().toLowerCase()
      const module = type === 'module'
      if (!module && type !== '' && type !== 'text/javascript' && type !== 'application/javascript') continue
      const placeholder = page.createComment('')
      if (el.hasAttribute('src')) {
        const path = resolve(el.getAttribute('src') ?? '', dir)
        if (path === null) {
          el.remove()
          continue
        }
        required.add(path)
        scripts.push({ placeholder, module, path, text: '' })
      } else {
        scripts.push({ placeholder, module, path: null, text: el.textContent ?? '' })
      }
      el.replaceWith(placeholder)
    }

    const images: { img: Element; path: string | null }[] = []
    for (const img of all('img[src]')) {
      const src = img.getAttribute('src') ?? ''
      if (/^(data|blob):/i.test(src.trim())) continue
      const path = resolve(src, dir)
      const keep = path !== null && typeOf(path) !== null
      // One that leaves the package is dropped; another scheme is left alone.
      if (path === null && /^[a-z][a-z0-9+.-]*:/i.test(src.trim())) continue
      images.push({ img, path: keep ? path : null })
      if (keep) optional.add(path)
    }
    const styles = all('style').filter((s) => !sheets.some((x) => x.style === s)) as HTMLStyleElement[]
    for (const style of styles) cssRefs(style.textContent ?? '', dir, optional)

    let count = 0
    let bytes = 0
    const counted = new Set<string>()
    const tally = (paths: Iterable<string>): void => {
      for (const p of paths) {
        if (counted.has(p)) continue
        counted.add(p)
        count++
      }
      if (count > MAX_FILES) throw new StartFailed(`the page refers to more than ${MAX_FILES} files`)
    }
    const weigh = (got: Map<string, ArrayBuffer>): void => {
      for (const b of got.values()) bytes += b.byteLength
      if (bytes > MAX_BYTES) throw new StartFailed(`the page's files are larger than ${MAX_BYTES >> 20} MiB together`)
    }

    try {
      tally(required)
      tally(optional)
    } catch (e) {
      fail(e instanceof Error ? e.message : String(e))
      return
    }
    const first = [...new Set([...required, ...optional])]
    fetchFiles(first, (got) => {
      try {
        weigh(got)
        for (const path of required) {
          if (!got.has(path)) throw new StartFailed(`${path} is missing from the package`)
        }
        // The stylesheets' own `url()`s, relative to each stylesheet.
        const sheetText = new Map<string, string>()
        const more = new Set<string>()
        for (const { path } of sheets) {
          const css = utf8(got.get(path) as ArrayBuffer)
          sheetText.set(path, css)
          cssRefs(css, dirOf(path), more)
        }
        for (const p of first) more.delete(p)
        tally(more)
        fetchFiles([...more], (extra) => {
          try {
            weigh(extra)
            for (const [p, b] of extra) got.set(p, b)
            for (const { style, path } of sheets) style.textContent = rewriteCss(sheetText.get(path) ?? '', dirOf(path), got)
            for (const style of styles) style.textContent = rewriteCss(style.textContent ?? '', dir, got)
            for (const { img, path } of images) {
              const type = path === null ? null : typeOf(path)
              const b = path === null ? undefined : got.get(path)
              if (type === null || b === undefined) img.removeAttribute('src')
              else img.setAttribute('src', dataUri(type, b))
            }
            for (const s of scripts) if (s.path !== null) s.text = utf8(got.get(s.path) as ArrayBuffer)
            insert(page, scripts)
          } catch (e) {
            fail(e instanceof Error ? e.message : String(e))
          }
        })
      } catch (e) {
        fail(e instanceof Error ? e.message : String(e))
      }
    })
  }

  /** Moves the built page into the document, then runs its scripts. */
  function insert(page: Document, scripts: PageScript[]): void {
    const root = documentElement(D) as Element
    for (const attr of Array.from(page.documentElement.attributes)) {
      if (attr.name !== 'lang' && attr.name !== 'dir' && !/^on/i.test(attr.name)) root.setAttribute(attr.name, attr.value)
    }
    for (const node of Array.from(page.head.childNodes)) D.head.appendChild(D.adoptNode(node))
    root.replaceChild(D.adoptNode(page.body), D.body)
    const run = (): void => runScripts(scripts, 0)
    if (readyState(D) === 'complete') run()
    else {
      const onLoad = (): void => {
        unlisten(W, 'load', onLoad)
        run()
      }
      listen(W, 'load', onLoad)
    }
  }

  /** Runs `scripts[i]` and, once it has loaded or failed, the next. */
  function runScripts(scripts: PageScript[], i: number): void {
    if (i >= scripts.length) {
      finish()
      return
    }
    const s = scripts[i]
    const el = createElement(D, 'script') as HTMLScriptElement
    if (s.module) setAttribute(el, 'type', 'module')
    // The URL lives as long as the page does, and goes with it: WebKit
    // reports an error thrown later by code from a revoked blob: script as
    // a bare "Script error.", with no message and no stack.
    const url = createObjectURL(new BlobOf([s.text], { type: 'text/javascript' }))
    let done = false
    const next = (): void => {
      if (done) return
      done = true
      runScripts(scripts, i + 1)
    }
    listen(el, 'load', next)
    listen(el, 'error', next)
    setAttribute(el, 'src', url)
    const at = parentNode(s.placeholder) as Node | null
    if (at === null) next()
    else replaceChild(at, el, s.placeholder)
  }

  function finish(): void {
    ready = true
    // What the background sent while the page started is delivered now.
    runtime?.start()
    send({ t: 'ready' })
  }

  // ------------------------------------------------------------ handshake
  const nonceMeta = D.querySelector('meta[name="hew-nonce"]')
  nonceMeta?.remove()
  const onHandshake = (ev: Event): void => {
    if (messageSource(ev) !== parent) return
    const d = messageData(ev) as { hew?: unknown; nonce?: unknown } | null
    const ports = messagePorts(ev) as readonly MessagePort[]
    if (d === null || typeof d !== 'object' || d.hew !== 'port' || d.nonce !== nonce || ports.length !== 1) return
    unlisten(W, 'message', onHandshake)
    port = ports[0]
    port.onmessage = onHost
    startPort(port)
  }
  listen(W, 'message', onHandshake)
  parent.postMessage({ hew: 'ready', nonce }, '*')
}
