/**
 * Keyboard navigation of the Settings page. The page moves Tab focus itself
 * (WebKit stops only on text fields), lists of like items are one Tab stop
 * with the arrow keys inside, F6 cycles the regions, and the focus is never
 * left on nothing.
 *
 * What is out of reach is told by attribute (`hidden`, `inert`,
 * `data-settings-closed`), not by layout.
 */

import { focusAs, isComposingKey, isTabKey } from '../../input/keyboard'
import { isRtl } from '../../i18n/directionCore'
import { isAwaitingChord, isRecordingChord } from '../../keymap/keymap'
import { BEHIND_SETTINGS, OVER_SETTINGS } from '../../settingsEscape'

/* oxlint-disable lingui/no-unlocalized-strings -- selectors and DOM values, not text. */

const TABBABLE = 'button, a[href], input, select, textarea, [tabindex="0"]'
const CLOSED = '[hidden], [inert], [data-settings-closed]'
/** A popup of the page's own that takes the keys while it is open. */
const OWN_POPUP = '.hws-listbox, .hws-flyout'
const NAV_ITEM = '.hws-navitem'
const RESULT = '[data-settings-result], [data-settings-result-command]'
const CATEGORY = '[data-settings-category]'
const ROW_HEAD = '.hws-cmdhead'
/** The lists that are one Tab stop each. */
const LISTS = [NAV_ITEM, RESULT, CATEGORY, ROW_HEAD]

/** The item of each list, by its selector, that last had the focus. */
export type ListMemory = Map<string, Element>

const find = (root: ParentNode, selector: string): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(selector)]

export function tabbables(root: ParentNode): HTMLElement[] {
  return find(root, TABBABLE).filter(
    (el) => !el.matches(':disabled, [tabindex="-1"], input[type="hidden"]') && el.closest(CLOSED) === null,
  )
}

/** Gives each list its one Tab stop. */
export function syncStops(root: HTMLElement, memory: ListMemory): void {
  for (const list of LISTS) {
    const items = find(root, list)
    if (items.length === 0) continue
    const has = (el: Element | null | undefined): el is HTMLElement => items.includes(el as HTMLElement)
    const at = document.activeElement
    const last = memory.get(list)
    const stop = has(at) ? at : has(last) ? last : (items.find((el) => el.hasAttribute('aria-current')) ?? items[0])
    for (const el of items) el.tabIndex = el === stop ? 0 : -1
  }
}

/** Remembers the list item that took the focus. */
export function noteFocus(root: HTMLElement, memory: ListMemory, target: HTMLElement): void {
  const list = LISTS.find((l) => target.matches(l))
  if (list !== undefined) memory.set(list, target)
  // Back in a search box, the results start over at the first.
  else if (target.matches('#settings-search')) memory.delete(RESULT)
  syncStops(root, memory)
}

export function forgetNavStop(memory: ListMemory): void {
  memory.delete(NAV_ITEM)
}

export function focusByKey(el: HTMLElement | null | undefined, byKey = true): void {
  if (el === null || el === undefined) return
  focusAs(el, byKey)
  el.scrollIntoView?.({ block: 'nearest' })
}

/** A dialog or menu drawn above the page, which owns the keyboard. */
export function dialogAbove(root: HTMLElement): boolean {
  return find(document, '[role="dialog"]:not([aria-modal="false"]), [role="alertdialog"], [role="menu"], dialog[open]').some(
    (el) =>
      !root.contains(el) && !(el.matches('[role="menu"]') && el.closest(`[${BEHIND_SETTINGS}]`) !== null),
  )
}

/** The focus is where the page's keys apply: in the page, on nothing, or on
 *  something drawn above it that is not a dialog (a toast). */
function ours(root: HTMLElement): boolean {
  const at = document.activeElement
  if (dialogAbove(root)) return false
  return at === null || at === document.body || root.contains(at) || at.closest(`[${OVER_SETTINGS}]`) !== null
}

export const contentScroller = (root: HTMLElement): HTMLElement | null => root.querySelector<HTMLElement>('.hws-scroll')

/** The first control of the content, else the scroller itself. */
export function focusContent(root: HTMLElement, byKey = true): void {
  const scroller = contentScroller(root)
  if (scroller !== null) focusByKey(tabbables(scroller)[0] ?? scroller, byKey)
}

/** Tab or Shift+Tab: the next stop inside an open flyout or navigation
 *  overlay, else in the page and what is drawn above it. Wraps. */
export function moveTab(e: KeyboardEvent, root: HTMLElement, memory: ListMemory, overlay: boolean): void {
  if (!ours(root)) return
  e.preventDefault()
  syncStops(root, memory)
  const inner = root.querySelector<HTMLElement>('.hws-flyout') ?? (overlay ? root.querySelector<HTMLElement>('.hws-nav') : null)
  const stops =
    inner !== null
      ? tabbables(inner)
      : [...tabbables(root), ...find(document, `[${OVER_SETTINGS}]`).flatMap((el) => tabbables(el))]
  const at = document.activeElement
  const index = stops.indexOf(at as HTMLElement)
  const step = e.shiftKey ? -1 : 1
  if (index >= 0) return focusByKey(stops[(index + step + stops.length) % stops.length])
  const side = e.shiftKey ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING
  const ordered = e.shiftKey ? [...stops].reverse() : stops
  const next =
    at === null || at === document.body ? undefined : ordered.find((el) => (at.compareDocumentPosition(el) & side) !== 0)
  focusByKey(next ?? ordered[0])
}

/** F6 and Shift+F6: search, navigation, content. */
function moveRegion(root: HTMLElement, memory: ListMemory, back: boolean, overlay: boolean): void {
  syncStops(root, memory)
  const nav = root.querySelector<HTMLElement>('.hws-nav')
  const box = root.querySelector<HTMLElement>('#settings-search')
  const start = root.querySelector<HTMLElement>('[data-settings-search-start]')
  const search = box !== null && box.closest(CLOSED) === null ? box : start
  const stop = nav !== null && nav.closest(CLOSED) === null ? nav.querySelector<HTMLElement>(`${NAV_ITEM}[tabindex="0"]`) : null
  const scroller = contentScroller(root)
  const content = overlay || scroller === null ? null : (tabbables(scroller)[0] ?? scroller)
  const at = document.activeElement
  const current =
    at === box || at === start ? 0 : at?.matches(NAV_ITEM) ? 1 : scroller?.contains(at) ? 2 : back ? 0 : 2
  const regions = [search, stop, content]
  for (let i = 1; i <= regions.length; i++) {
    const next = regions[(current + (back ? -i : i) + regions.length) % regions.length]
    if (next !== null) return focusByKey(next)
  }
}

export interface PageKeyState {
  root: HTMLElement
  memory: ListMemory
  /** The navigation overlay is open. */
  overlay: boolean
  /** Closes the overlay and focuses the content. */
  leaveOverlay(): void
}

/** The list arrows only: Up, Down, Home, End within a list, Down and Up
 *  between the shortcut filter and the first row, Left and Right on a
 *  command row. Returns true when it handled the key. */
export function onListKey(e: KeyboardEvent, root: HTMLElement, memory: ListMemory): boolean {
  if (e.defaultPrevented || isComposingKey(e) || isAwaitingChord()) return false
  if (e.ctrlKey || e.metaKey) return false
  const target = e.target as HTMLElement
  const { key } = e
  const first = (selector: string): HTMLElement | null => root.querySelector<HTMLElement>(selector)
  const go = (el: HTMLElement | null | undefined): boolean => {
    if (el === null || el === undefined || isRecordingChord()) return false
    e.preventDefault()
    syncStops(root, memory)
    focusByKey(el)
    return true
  }
  const plain = !e.altKey && !e.shiftKey
  if (plain && key === 'ArrowDown' && target.matches('#settings-shortcut-filter') && go(first(ROW_HEAD))) return true
  if (plain && key === 'ArrowUp' && target === first(ROW_HEAD) && go(first('#settings-shortcut-filter'))) return true

  if (isRecordingChord() || !plain || !ours(root) || root.querySelector(OWN_POPUP) !== null) return false
  const list = LISTS.find((l) => target.matches(l))
  if (list === undefined) return false
  const items = find(root, list)
  const index = items.indexOf(target)
  const to =
    key === 'ArrowUp' ? Math.max(0, index - 1)
      : key === 'ArrowDown' ? Math.min(items.length - 1, index + 1)
        : key === 'Home' ? 0
          : key === 'End' ? items.length - 1
            : -1
  if (to >= 0) return go(items[to])
  const forward = key === (isRtl() ? 'ArrowLeft' : 'ArrowRight')
  const backward = key === (isRtl() ? 'ArrowRight' : 'ArrowLeft')
  if (list !== ROW_HEAD || (!forward && !backward)) return false
  e.preventDefault()
  if (target.getAttribute('aria-expanded') !== String(forward)) target.click()
  return true
}

/** The keys of the page that a control may take first: listen in the bubble
 *  phase, and leave a prevented event alone. */
export function onPageKey(e: KeyboardEvent, { root, memory, overlay, leaveOverlay }: PageKeyState): void {
  if (e.defaultPrevented || isComposingKey(e) || isAwaitingChord()) return
  if (e.ctrlKey || e.metaKey) return
  const target = e.target as HTMLElement
  const { key } = e
  const tab = isTabKey(e)
  const plain = !e.altKey && !e.shiftKey

  // Between the search box and its first result.
  const first = (selector: string): HTMLElement | null => root.querySelector<HTMLElement>(selector)
  const go = (el: HTMLElement | null): boolean => {
    if (el === null || isRecordingChord()) return false
    e.preventDefault()
    syncStops(root, memory)
    focusByKey(el)
    return true
  }
  if (target.matches('#settings-search')) {
    if (plain && (key === 'ArrowDown' || tab) && go(first(RESULT))) return
    const result = first(RESULT)
    if (plain && key === 'Enter' && result !== null) {
      e.preventDefault()
      result.click()
      return
    }
  }
  if (target === first(RESULT) && ((plain && key === 'ArrowUp') || (!e.altKey && e.shiftKey && tab))) {
    if (go(first('#settings-search'))) return
  }
  if (onListKey(e, root, memory)) return

  if (tab) {
    // A recording's question keeps the key to itself (`moveTab` is then
    // called by the page before the recording hears it).
    moveTab(e, root, memory, overlay)
    return
  }
  if (isRecordingChord() || e.altKey || !ours(root) || root.querySelector(OWN_POPUP) !== null) return
  if (key === 'F6') {
    e.preventDefault()
    moveRegion(root, memory, e.shiftKey, overlay)
    return
  }
  if (e.shiftKey) return

  if (key === 'PageUp' || key === 'PageDown') {
    const scroller = contentScroller(root)
    // A slider or a text field uses the key itself.
    if (scroller === null || overlay || target.matches('input, textarea, select')) return
    e.preventDefault()
    scroller.scrollBy?.({ top: (key === 'PageDown' ? 0.9 : -0.9) * scroller.clientHeight })
    return
  }

  const forward = key === (isRtl() ? 'ArrowLeft' : 'ArrowRight')
  if (target.matches(NAV_ITEM) && forward) {
    e.preventDefault()
    if (overlay) leaveOverlay()
    else focusContent(root)
  }
}
