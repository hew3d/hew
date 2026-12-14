/* oxlint-disable lingui/no-unlocalized-strings -- a selector, not text. */
/**
 * The layer the sheets a command opens are drawn on (and, one above them,
 * the busy notice that can cancel that command): below Hew's own dialogs,
 * and above the full-window Settings page (Windows) while that page is up,
 * which covers everything beneath it. The page marks itself with
 * `data-settings-page`; a sheet may open over it or already be open when it
 * appears. A part of a dialog that opens sheets of its own marks itself with
 * `data-sheet-host`, and they are drawn over that dialog.
 */

import { useSyncExternalStore } from 'react'

/** Above toasts; below Hew's dialogs. */
export const Z_SHEET = 500
/** Above the Settings page's own layer (3000). */
const Z_OVER_SETTINGS = 3100

function subscribe(changed: () => void): () => void {
  const observer = new MutationObserver(changed)
  observer.observe(document.body, { childList: true, subtree: true })
  return () => observer.disconnect()
}

const current = (): number => (document.querySelector('[data-settings-page], [data-sheet-host]') === null ? Z_SHEET : Z_OVER_SETTINGS)

export function useSheetZ(): number {
  return useSyncExternalStore(subscribe, current)
}
