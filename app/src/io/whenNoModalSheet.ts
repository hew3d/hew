/**
 * Waits for the page to have no modal sheet open: a modal sheet is never
 * covered or closed by something a notice offers to open (D26). The Library
 * dialog does not count, since what waits for this opens inside it, nor does
 * the Settings page, which what waits for this closes first.
 */

// oxlint-disable-next-line lingui/no-unlocalized-strings -- a CSS selector
const SHEETS = '[aria-modal="true"]:not([data-library-dialog]):not([data-settings-page])'

/** Runs `run` now when no modal sheet is open, else once the last one has
 *  closed. A second ask while one is waiting is dropped. */
export function createAfterModalSheets(): { run(run: () => void): void; cancel(): void } {
  let observer: MutationObserver | null = null
  const sheetOpen = (): boolean => document.querySelector(SHEETS) !== null
  const cancel = (): void => {
    observer?.disconnect()
    observer = null
  }
  return {
    run(run) {
      if (observer !== null) return
      if (!sheetOpen()) return run()
      observer = new MutationObserver(() => {
        if (sheetOpen()) return
        cancel()
        run()
      })
      observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-modal'] })
    },
    cancel,
  }
}
