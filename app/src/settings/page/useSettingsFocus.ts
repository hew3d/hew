/**
 * Where the focus goes in Settings, shared by the page and the Mac window:
 * the targets set now and focused once the next render is on screen, the
 * moves into and out of a sub-page, and the rule for a click.
 */

import { useEffect, useLayoutEffect, useRef, type FocusEvent, type RefObject } from 'react'
import { focusAs } from '../../input/keyboard'
import { contentScroller, focusByKey, focusContent, noteFocus, syncStops, type ListMemory } from './pageKeys'

/** Where the focus goes after a change of what is shown. `byKey`: a key
 *  caused it. */
export type FocusTarget = ({ to: 'scroller' | 'content' | 'menu' | 'firstRow' } | { to: 'category'; id: string }) & {
  byKey?: boolean
}

export interface SettingsFocusOptions {
  /** The element the targets are looked for in. It must stay mounted when the
   *  sub-page changes. */
  root: HTMLElement | null
  /** The list stops (`syncStops`), owned by the caller. */
  lists: RefObject<ListMemory>
  /** The open sub-page, or null. */
  sub: string | null
  setSub(sub: string | null): void
  /** The button the `menu` target focuses. */
  menu?: RefObject<HTMLElement | null>
}

export function useSettingsFocus({ root, lists, sub, setSub, menu }: SettingsFocusOptions) {
  const pending = useRef<FocusTarget | null>(null)
  /** A mouse button is down in Settings: a focus it gives is a click's. */
  const pressing = useRef(false)

  /** Focuses `target` once the next render is on screen. */
  const focusAfterRender = (target: FocusTarget): void => {
    pending.current = target
  }
  /** Leaves the sub-page; the focus goes to the card of the one left. */
  const leaveSub = (byKey = false): void => {
    if (sub !== null) focusAfterRender({ to: 'category', id: sub, byKey })
    setSub(null)
  }
  /** Opens a sub-page, its first row focused; null leaves it. */
  const openSub = (next: string | null): void => {
    if (next === null) return leaveSub()
    focusAfterRender({ to: 'firstRow' })
    setSub(next)
  }

  useLayoutEffect(() => {
    if (root === null) return
    const want = pending.current
    pending.current = null
    const by = want?.byKey === true
    if (want?.to === 'menu') focusAs(menu?.current, by)
    else if (want?.to === 'content') focusContent(root, by)
    else if (want?.to === 'scroller') focusAs(contentScroller(root), by, true)
    else if (want?.to === 'firstRow') focusByKey(root.querySelector<HTMLElement>('.hws-cmdhead'), by)
    else if (want?.to === 'category') focusByKey(root.querySelector<HTMLElement>(`[data-settings-category="${want.id}"]`), by)
    syncStops(root, lists.current)
  })

  /** Spread on the outermost element of Settings. */
  const rootHandlers = {
    // A click on blank space lands on Settings: the content takes it, so the
    // arrow keys scroll.
    onMouseDownCapture: () => {
      pressing.current = true
    },
    onMouseUpCapture: () => {
      pressing.current = false
    },
    onKeyDownCapture: () => {
      pressing.current = false
    },
    onFocus: (e: FocusEvent<HTMLElement>) => {
      if (root === null) return
      if (e.target !== e.currentTarget) noteFocus(root, lists.current, e.target)
      else if (pressing.current) contentScroller(root)?.focus({ preventScroll: true })
    },
  }

  return { focusAfterRender, openSub, leaveSub, rootHandlers }
}

/** Keeps each list in `root` one Tab stop while its content changes without
 *  the caller rendering. The page does this from its own observer. */
export function useListStops(root: HTMLElement | null, lists: RefObject<ListMemory>): void {
  useEffect(() => {
    if (root === null) return
    syncStops(root, lists.current)
    const observer = new MutationObserver(() => syncStops(root, lists.current))
    observer.observe(root, { subtree: true, childList: true })
    return () => observer.disconnect()
  }, [root, lists])
}
