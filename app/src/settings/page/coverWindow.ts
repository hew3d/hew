/**
 * Takes the part of the document window the Settings page covers out of the
 * keyboard's reach (D19, D30). It goes `inert`, so neither Tab nor Shift+Tab
 * lands on a control nobody can see.
 *
 * The parts are the elements marked `data-behind-settings`. Some of what is
 * drawn above the page lives inside one of them: whatever is marked
 * `data-over-settings` (toasts, the busy notice), and the app's modal
 * dialogs a panel opens. `inert` cannot be lifted by a descendant, so it goes
 * on everything beside those instead of on the marked part whole.
 */

import { BEHIND_SETTINGS, OVER_SETTINGS } from '../../settingsEscape'

// oxlint-disable-next-line lingui/no-unlocalized-strings -- a CSS selector
const OVER = `[${OVER_SETTINGS}], [aria-modal="true"]`

/** Covers the window; call the result to uncover it. */
export function coverWindow(): () => void {
  const parts = [...document.querySelectorAll(`[${BEHIND_SETTINGS}]`)]
  /** Only what this made inert, so an element inert for its own reasons stays so. */
  let covered = new Set<Element>()

  const cover = (): void => {
    const next = new Set<Element>()
    const visit = (el: Element): void => {
      if (el.matches(OVER)) return
      if (el.querySelector(OVER) !== null) {
        for (const child of el.children) visit(child)
      } else if (covered.has(el) || !el.hasAttribute('inert')) {
        next.add(el)
      }
    }
    for (const part of parts) visit(part)
    for (const el of covered) if (!next.has(el)) el.removeAttribute('inert')
    for (const el of next) if (!covered.has(el)) el.setAttribute('inert', '')
    covered = next
  }

  cover()
  // A dialog or a window that appears or goes while the page is up.
  const observer = new MutationObserver(cover)
  for (const part of parts) {
    observer.observe(part, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-modal'] })
  }
  return () => {
    observer.disconnect()
    for (const el of covered) el.removeAttribute('inert')
    covered = new Set()
  }
}
