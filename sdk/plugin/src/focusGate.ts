/**
 * A plugin window's page cannot take the keyboard by its own calls while the
 * person is not using the window (CB-RULINGS R50, item 1).
 *
 * The host tells the boot script, over its port, whether the window is open
 * to input (the pointer is over it, or the person put the focus in it). While
 * it is not, the page's `focus()` (HTML, SVG and MathML elements, and the
 * window), `select()` and `setSelectionRange()` of its text fields, and a
 * `<dialog>`'s `show()` and `showModal()` do nothing. So a well-behaved page
 * that focuses a field on a timer, or opens a dialog when a background event
 * comes, never takes the keys from a Hew text field, and never trips the
 * host's count of focus taken past the gate (item 2), which stops a page
 * that takes it by any other route.
 *
 * Runs in the boot script's surface mode before any page code: the originals
 * and every builtin the wrappers call are taken first, and each wrapper is
 * installed as a non-configurable accessor, judged by end state like the
 * frame's other locks. Its getter gives the wrapper and never the engine's
 * own function. Its setter keeps ordinary assignment working (F7): on an
 * element (`el.focus = fn`) it defines the page's own property on that
 * element, and on the owner itself (a library patching
 * `HTMLElement.prototype.focus`) it keeps the page's value, which the getter
 * gives from then on. Either way the page only ever holds its own functions
 * and the wrapper, so nothing it assigns reaches past the gate. A classic
 * script's top-level `function focus() {}` still cannot be declared over the
 * window's locked `focus`: a recorded limitation. The frame's own window losing the focus closes the
 * gate at once, before the host's word arrives; the host's next word, or the
 * frame getting the focus back, decides again. A real press in the page
 * opens it until the frame's window loses the focus or the host says the
 * window is closed, so a page's answer to a click in its own window never
 * waits on the host's word.
 */

/** Each call the gate holds, by where it is defined. */
export const GATED: readonly (readonly [owner: string, name: string])[] = [
  ['HTMLElement.prototype', 'focus'],
  ['SVGElement.prototype', 'focus'],
  ['MathMLElement.prototype', 'focus'],
  ['window', 'focus'],
  ['HTMLInputElement.prototype', 'select'],
  ['HTMLInputElement.prototype', 'setSelectionRange'],
  ['HTMLTextAreaElement.prototype', 'select'],
  ['HTMLTextAreaElement.prototype', 'setSelectionRange'],
  ['HTMLDialogElement.prototype', 'show'],
  ['HTMLDialogElement.prototype', 'showModal'],
]

export interface FocusGate {
  /** The host's word: the window is open to input, or not. */
  set(open: boolean): void
  /** Whether the page's calls go through now. */
  open(): boolean
  /** `owner.name` of each wrapper that could not be locked in place. */
  failed: string[]
}

type Fn = (...args: unknown[]) => unknown

export function gateFocus(w: Window & typeof globalThis): FocusGate {
  'use strict'
  const O = w.Object
  const define = O.defineProperty
  const gopd = O.getOwnPropertyDescriptor
  const apply = w.Reflect.apply
  // The window's own, read before any page code runs.
  const listen = w.addEventListener
  const targetGetter = gopd(w.Event.prototype, 'target')?.get as Fn
  const targetOf = (ev: Event): unknown => apply(targetGetter, ev, [])
  // `isTrusted` is each event's own unforgeable property: a page cannot
  // change what it reads.
  const trusted = (ev: Event): boolean => ev.isTrusted === true
  const failed: string[] = []
  let hostOpen = false
  let blurred = false
  /** The person pressed in the page, and its window has kept the focus
   *  since: open, whatever the host's word on it has yet to say. */
  let pressed = false
  const isOpen = (): boolean => (hostOpen && !blurred) || pressed

  const ownerOf = (path: string): object | undefined => {
    if (path === 'window') return w
    const ctor = (w as unknown as Record<string, { prototype?: object } | undefined>)[path.slice(0, -'.prototype'.length)]
    return ctor?.prototype
  }

  for (const [path, name] of GATED) {
    const owner = ownerOf(path)
    // An engine without the interface has nothing to gate.
    if (owner === undefined) continue
    let d: PropertyDescriptor | undefined
    try {
      d = gopd(owner, name)
    } catch {
      d = undefined
    }
    if (d === undefined || typeof d.value !== 'function') {
      // Absent on this engine (MathML focus); a page cannot bring it in,
      // since a name defined later would be its own, not the engine's.
      if (d === undefined) continue
      failed.push(`${path}.${name}`)
      continue
    }
    const original = d.value as Fn
    // Method syntax: the wrapper has the original's name and is no
    // constructor.
    const wrapper = {
      [name](this: unknown, ...args: unknown[]): unknown {
        if (!isOpen()) return undefined
        return apply(original, this, args)
      },
    }[name]
    /** What the page assigned on the owner itself; until then, nothing. */
    let pageOwn: { value: unknown } | null = null
    const accessors = {
      get [name](): unknown {
        return pageOwn === null ? wrapper : pageOwn.value
      },
      set [name](value: unknown) {
        // `this` is the assignment's receiver.
        const receiver: unknown = this
        if (receiver === owner) {
          pageOwn = { value }
          return
        }
        define(receiver, name, { value, writable: true, enumerable: true, configurable: true })
      },
    }
    const pair = gopd(accessors, name) as PropertyDescriptor
    const get = pair.get as Fn
    const set = pair.set as Fn
    try {
      define(owner, name, { get, set, enumerable: d.enumerable, configurable: false })
    } catch {
      /* the end state decides */
    }
    let after: PropertyDescriptor | undefined
    try {
      after = gopd(owner, name)
    } catch {
      after = undefined
    }
    if (after === undefined || after.configurable !== false || after.get !== get || after.set !== set || 'value' in after) failed.push(`${path}.${name}`)
  }

  // The frame's window losing the focus closes the gate at once; it
  // getting the focus back leaves the host's word to decide.
  apply(listen, w, [
    'blur',
    (ev: Event) => {
      if (targetOf(ev) !== w) return
      blurred = true
      pressed = false
    },
    true,
  ])
  // A real press in the page is the person using the window: its page's
  // own calls in answer to it go through, even before the host's word that
  // the pointer is over the window has come. Hew's shield takes every press
  // on a window while a Hew field or dialog has the keyboard, so none of
  // these reaches a page then.
  for (const type of ['pointerdown', 'mousedown']) {
    apply(listen, w, [
      type,
      (ev: Event) => {
        if (trusted(ev)) pressed = true
      },
      true,
    ])
  }
  apply(listen, w, [
    'focus',
    (ev: Event) => {
      if (targetOf(ev) === w) blurred = false
    },
    true,
  ])

  return {
    set(open: boolean): void {
      hostOpen = open === true
      blurred = false
      // The host's word that the window is closed ends a press's hold too.
      if (!hostOpen) pressed = false
    },
    open: isOpen,
    failed,
  }
}
