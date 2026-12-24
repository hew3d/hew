/**
 * The first press on a plugin window while Hew holds the keyboard lands on
 * Hew's shield and never reaches the page (CB-RULINGS R48). Hew says where
 * it was, and this gives the text field under it the keyboard, so what the
 * person types next is the field's and never one of Hew's shortcuts.
 *
 * Only `focus()` on one element: no event is made for the page. It acts only
 * while the frame's focus gate already says the window is open to input, and
 * opens nothing itself. A closed shadow root is not entered. With nothing
 * that takes text under the press, nothing changes.
 *
 * Runs in the boot script's surface mode, and takes everything it calls
 * before any page code runs: the page shares this realm.
 */

import type { FocusGate } from './focusGate'

type Fn = (...args: never[]) => unknown
type Uncurried = (self: unknown, ...args: unknown[]) => any

const HTML_NS = 'http://www.w3.org/1999/xhtml'
/** The `input` types that take no typing: the host's own list, kept the same
 *  by a test. */
export const KEYLESS_INPUTS: readonly string[] = ['button', 'checkbox', 'radio', 'range', 'color', 'file', 'submit', 'reset', 'image', 'hidden']
/** Shadow roots inside one another, at most. */
const DEPTH = 32

/** The boot script's one definition of a text field: a `textarea`, an `input`
 *  that takes typing, or editable content (a UI kit field is an `input`
 *  inside). A `select` is not one, nor is a checkbox or a slider (CB-RULINGS
 *  R56). `editable` says yes to those too, and no to what is no element. */
export function textTaker(w: Window & typeof globalThis, editable: (node: unknown) => boolean): (node: unknown) => boolean {
  const FP = w.Function.prototype
  const uncurry = FP.bind.bind(FP.call) as unknown as (fn: Fn) => Uncurried
  const gopd = w.Object.getOwnPropertyDescriptor
  const getter = (proto: object, name: string): Uncurried => uncurry(gopd(proto, name)?.get as Fn)
  const localName = getter(w.Element.prototype, 'localName')
  const namespaceURI = getter(w.Element.prototype, 'namespaceURI')
  const inputType = getter(w.HTMLInputElement.prototype, 'type')
  return (el) => {
    if (!editable(el)) return false
    if (namespaceURI(el) !== HTML_NS) return true
    const name = localName(el) as string
    if (name === 'select') return false
    if (name !== 'input') return true
    const type = inputType(el) as string
    for (let i = 0; i < KEYLESS_INPUTS.length; i++) if (KEYLESS_INPUTS[i] === type) return false
    return true
  }
}

/** `editable` is the boot script's test for a form field or editable content,
 *  which is wider than what a press gives the keyboard (`textTaker`).
 *  `buttonLike` is what it takes for a button. */
export function pressFocus(
  w: Window & typeof globalThis,
  gate: Pick<FocusGate, 'open'> | null,
  editable: (node: unknown) => boolean,
  buttonLike: (node: unknown) => boolean,
): (x: unknown, y: unknown) => void {
  const FP = w.Function.prototype
  const uncurry = FP.bind.bind(FP.call) as unknown as (fn: Fn) => Uncurried
  const gopd = w.Object.getOwnPropertyDescriptor
  const getter = (proto: object, name: string): Uncurried => uncurry(gopd(proto, name)?.get as Fn)
  const D = w.document
  const hitDocument = uncurry(w.Document.prototype.elementFromPoint as Fn)
  const hitRoot = uncurry(w.ShadowRoot.prototype.elementFromPoint as Fn)
  const shadowRoot = getter(w.Element.prototype, 'shadowRoot')
  const hostOf = getter(w.ShadowRoot.prototype, 'host')
  const localName = getter(w.Element.prototype, 'localName')
  const namespaceURI = getter(w.Element.prototype, 'namespaceURI')
  const nodeType = getter(w.Node.prototype, 'nodeType')
  const parentNode = getter(w.Node.prototype, 'parentNode')
  const control = getter(w.HTMLLabelElement.prototype, 'control')
  const takesText = textTaker(w, editable)
  const hasAttribute = uncurry(w.Element.prototype.hasAttribute as Fn)
  // The focus gate's wrapper where the gate is in place.
  const focus = uncurry(w.HTMLElement.prototype.focus as Fn)

  /** The element drawn at the point, inside open shadow roots too. */
  const under = (x: number, y: number): Element | null => {
    let el = hitDocument(D, x, y) as Element | null
    for (let i = 0; el !== null && i < DEPTH; i++) {
      const root = shadowRoot(el) as ShadowRoot | null
      if (root === null) break
      const inner = hitRoot(root, x, y) as Element | null
      if (inner === null || inner === el) break
      el = inner
    }
    return el
  }

  /** The parent element, or a shadow tree's host from its top. */
  const up = (node: Node): Node | null => {
    const parent = parentNode(node) as Node | null
    return parent !== null && nodeType(parent) === 11 ? (hostOf(parent) as Node) : parent
  }

  const formField = (el: Element): boolean => {
    const name = localName(el) as string
    return namespaceURI(el) === HTML_NS && (name === 'input' || name === 'textarea' || name === 'select')
  }

  /** Whether a press on it is its own act, which a label does not pass on. */
  const acts = (el: Element): boolean =>
    buttonLike(el) || formField(el) || (namespaceURI(el) === HTML_NS && localName(el) === 'a' && hasAttribute(el, 'href') === true)

  /** What a press on `hit` would give the keyboard: the field itself, the
   *  whole of an editable region, or a label's field. */
  const fieldAt = (hit: Element): Element | null => {
    if (takesText(hit)) {
      // Only the top of an editable region takes the focus.
      let el = hit
      while (!formField(el)) {
        const parent = parentNode(el) as Element | null
        if (parent === null || !editable(parent) || formField(parent)) break
        el = parent
      }
      return el
    }
    for (let node: Node | null = hit; node !== null; node = up(node)) {
      if (nodeType(node) !== 1) continue
      if (localName(node) !== 'label' || namespaceURI(node) !== HTML_NS) {
        if (acts(node as Element)) return null
        continue
      }
      const target = control(node) as Element | null
      if (target !== null && takesText(target)) return target
    }
    return null
  }

  return (x, y) => {
    if (gate === null || !gate.open()) return
    if (typeof x !== 'number' || typeof y !== 'number') return
    try {
      const hit = under(x, y)
      const target = hit === null ? null : fieldAt(hit)
      if (target !== null) focus(target, { __proto__: null, preventScroll: true })
    } catch {
      /* the person presses again */
    }
  }
}
