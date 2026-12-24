/**
 * What the boot script's surface mode takes for a control of the page: with
 * one focused, Delete, Backspace and Cut stay the page's and never reach the
 * model. Anything else with the focus, a `tabindex="-1"` panel say, counts as
 * nothing focused (CB-RULINGS R55 has the list).
 *
 * Takes everything it calls before any page code runs: the page shares this
 * realm.
 */

import { textTaker } from './pressFocus'

type Fn = (...args: never[]) => unknown
type Uncurried = (self: unknown, ...args: unknown[]) => any

const HTML_NS = 'http://www.w3.org/1999/xhtml'
const SVG_NS = 'http://www.w3.org/2000/svg'
const XLINK_NS = 'http://www.w3.org/1999/xlink'
const ROLES: readonly string[] = [
  'button', 'link', 'checkbox', 'radio', 'switch', 'slider', 'spinbutton', 'combobox', 'listbox', 'option', 'menu', 'menubar',
  'menuitem', 'menuitemcheckbox', 'menuitemradio', 'tab', 'tablist', 'tree', 'treeitem', 'grid', 'gridcell', 'row',
]
/** The attributes the answer is read from. An observer's filter matches only
 *  attributes of no namespace, so a changed `xlink:href` is seen at the next
 *  key or focus move. */
export const CONTROL_ATTRIBUTES: readonly string[] = ['role', 'tabindex', 'href', 'type']

/** `editable` is the boot script's test for a form field or editable content.
 *  A text field (`textTaker`) is not a control, whatever its attributes say. */
export function controls(w: Window & typeof globalThis, editable: (node: unknown) => boolean): (el: Element | null) => boolean {
  const FP = w.Function.prototype
  const uncurry = FP.bind.bind(FP.call) as unknown as (fn: Fn) => Uncurried
  const gopd = w.Object.getOwnPropertyDescriptor
  const getter = (proto: object, name: string): Uncurried => uncurry(gopd(proto, name)?.get as Fn)
  const D = w.document
  const bodyOf = getter(w.Document.prototype, 'body')
  const documentElement = getter(w.Document.prototype, 'documentElement')
  const localName = getter(w.Element.prototype, 'localName')
  const namespaceURI = getter(w.Element.prototype, 'namespaceURI')
  const getAttribute = uncurry(w.Element.prototype.getAttribute as Fn)
  const getAttributeNS = uncurry(w.Element.prototype.getAttributeNS as Fn)
  const strLower = uncurry(w.String.prototype.toLowerCase as Fn)
  const strSlice = uncurry(w.String.prototype.slice as Fn)
  const charCode = uncurry(w.String.prototype.charCodeAt as Fn)
  const toInt = w.parseInt
  const takesText = textTaker(w, editable)

  const space = (c: number): boolean => c === 32 || (c >= 9 && c <= 13 && c !== 11)
  /** The first word of a `role`, in lower case. */
  const firstRole = (role: string): string => {
    let from = 0
    while (from < role.length && space(charCode(role, from) as number)) from++
    let to = from
    while (to < role.length && !space(charCode(role, to) as number)) to++
    return strLower(strSlice(role, from, to)) as string
  }

  return (el) => {
    if (el === null || el === bodyOf(D) || el === documentElement(D) || takesText(el)) return false
    const name = localName(el) as string
    const ns = namespaceURI(el) as string | null
    if (name === 'hew-button') return true
    if (ns === HTML_NS && (name === 'button' || name === 'summary' || name === 'select' || name === 'input')) return true
    if (((ns === HTML_NS && (name === 'a' || name === 'area')) || (ns === SVG_NS && name === 'a')) && getAttribute(el, 'href') !== null) return true
    if (ns === SVG_NS && name === 'a' && getAttributeNS(el, XLINK_NS, 'href') !== null) return true
    const role = getAttribute(el, 'role') as string | null
    if (role !== null) {
      const first = firstRole(role)
      for (let i = 0; i < ROLES.length; i++) if (ROLES[i] === first) return true
    }
    const order = getAttribute(el, 'tabindex') as string | null
    return order !== null && toInt(order, 10) >= 0
  }
}

/** What the host is told of the focused element: a text field, a control, or
 *  neither. Never both (CB-RULINGS R56). */
export function focusStates(w: Window & typeof globalThis, editable: (node: unknown) => boolean): (el: Element | null) => { editable: boolean; control: boolean } {
  const takesText = textTaker(w, editable)
  const isControl = controls(w, editable)
  return (el) => ({ editable: takesText(el), control: isControl(el) })
}
