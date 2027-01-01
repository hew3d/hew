/**
 * The Mac Settings window asks the shell for the height its content needs
 * (M23): the tab strip plus the pane's natural height with its padding.
 * Nothing waits for an animation frame, which a hidden window never gets.
 */

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { isTauri } from '../io/fileHost'
import { prefersReducedMotion } from '../platform'
import { resolveAvailableItems, type SettingsItem } from './settingsList'

/* oxlint-disable lingui/no-unlocalized-strings -- command and page names. */

/** True from the moment the first tab's settings are all on screen. */
function useFirstTabSettled(items: readonly SettingsItem[]): boolean {
  const [first, setFirst] = useState<readonly string[] | null>(null)
  const [settled, setSettled] = useState(false)
  useEffect(() => {
    let cancelled = false
    void resolveAvailableItems('mac').then((all) => {
      if (!cancelled) setFirst(all.filter((i) => i.page === 'general').map((i) => i.id))
    })
    return () => {
      cancelled = true
    }
  }, [])
  // The list on screen hears its answers apart from the promise above.
  useLayoutEffect(() => {
    if (first !== null && first.every((id) => items.some((i) => i.id === id))) setSettled(true)
  }, [first, items])
  return settled
}

const px = (value: string): number => Number.parseFloat(value) || 0

/** The number sent with each fit. It only grows: the shell applies the
 *  newest one it has heard, whatever order the calls arrive in. The clock
 *  keeps it growing across a reopened window, whose count starts again. */
export function nextFitSequence(previous: number, now: number): number {
  return Math.max(now, previous + 1)
}

/** `strip` is the tab strip, `content` the wrapper inside the pane. Returns
 *  true while the pane is known to fit, so it need not scroll (M24). */
export function useWindowFit(
  items: readonly SettingsItem[],
  strip: HTMLElement | null,
  content: HTMLElement | null,
): boolean {
  const settled = useFirstTabSettled(items)
  const [fits, setFits] = useState(false)
  const sent = useRef<number | null>(null)
  const asked = useRef(0)
  useEffect(() => {
    if (!isTauri || !settled || strip === null || content === null || typeof ResizeObserver === 'undefined') return
    const measure = (): void => {
      const pane = content.parentElement
      if (pane === null) return
      // A lazy block is still loading: hold the height until it is in.
      if (content.querySelector('[data-settings-loading]') !== null) return
      const style = getComputedStyle(pane)
      const height =
        strip.getBoundingClientRect().height +
        content.getBoundingClientRect().height +
        px(style.paddingTop) +
        px(style.paddingBottom) +
        px(style.borderTopWidth) +
        px(style.borderBottomWidth)
      if (height === sent.current) return
      sent.current = height
      const mine = (asked.current = nextFitSequence(asked.current, Date.now()))
      // Only the answer to the latest request is applied.
      const apply = (next: boolean): void => {
        if (mine === asked.current) setFits(next)
      }
      void import('@tauri-apps/api/core')
        .then(({ invoke }) =>
          invoke<{ capped: boolean }>('fit_settings_window', {
            contentHeight: height,
            animate: !prefersReducedMotion(),
            sequence: mine,
          }),
        )
        .then(
          (fit) => apply(fit?.capped === false),
          () => apply(false),
        )
    }
    const observer = new ResizeObserver(measure)
    observer.observe(strip)
    observer.observe(content)
    // A lazy block can finish loading at the same height it showed while
    // loading: no size changes, so only a change to the content's markup says so.
    const markup = typeof MutationObserver === 'undefined' ? null : new MutationObserver(measure)
    markup?.observe(content, { subtree: true, childList: true, attributes: true })
    return () => {
      observer.disconnect()
      markup?.disconnect()
    }
  }, [settled, strip, content])
  return fits
}
