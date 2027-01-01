/**
 * Where a chosen search result for a setting or a block puts the person: its
 * card scrolled into view and its control focused.
 */

// oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS selector, not text
const FOCUSABLE = 'button, input, select, textarea, [tabindex], [role="switch"], [role="combobox"], [role="radio"]'

/** Focuses `control` in `card`, or the block part `part`. A block's code may
 *  still be loading, or the part's control not yet enabled: it is then waited
 *  for, until the person presses a key or a button. Returns the way to stop
 *  waiting. */
export function landOn(card: HTMLElement, control: HTMLElement | null, part: string | undefined): () => void {
  const observer = new MutationObserver(() => {
    if (land()) stop()
  })
  const stop = (): void => {
    observer.disconnect()
    document.removeEventListener('keydown', stop, true)
    document.removeEventListener('pointerdown', stop, true)
  }
  /** True once there is nothing left to wait for. */
  const land = (): boolean => {
    const wanted = part === undefined ? null : card.querySelector<HTMLElement>(`[data-settings-part="${part}"]`)
    const usable = wanted !== null && !wanted.matches(':disabled') ? wanted : null
    const first = control?.matches(FOCUSABLE)
      ? control
      : [...card.querySelectorAll<HTMLElement>(FOCUSABLE)].find((el) => !el.matches(':disabled'))
    const target = usable ?? first
    ;(usable ?? card).scrollIntoView?.({ block: 'center' })
    // Nothing to focus: the card itself, so the focus is on something.
    if (target === undefined) card.tabIndex = -1
    ;(target ?? card).focus({ preventScroll: true })
    return target !== undefined && (wanted === null || usable !== null)
  }
  if (!land()) {
    observer.observe(card, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled'] })
    document.addEventListener('keydown', stop, true)
    document.addEventListener('pointerdown', stop, true)
  }
  return stop
}
