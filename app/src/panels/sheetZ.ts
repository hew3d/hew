/* oxlint-disable lingui/no-unlocalized-strings -- a selector, not text. */
/**
 * The layer the sheets a command opens are drawn on (and, one above them,
 * the busy notice that can cancel that command): below Hew's own dialogs.
 * The full-window Settings page covers everything beneath it, so while it is
 * up (it marks itself with `data-settings-page`) the sheets, and the other
 * things drawn over it, move above its layer; a sheet may open over it or
 * already be open when it appears. A part of a dialog that opens sheets of
 * its own marks itself with `data-sheet-host`, and they are drawn over that
 * dialog.
 */

import { useSyncExternalStore } from 'react'

/** Above toasts; below Hew's dialogs. */
export const Z_SHEET = 500
/** Above the Settings page's own layer (1100); below Hew's dialogs. */
const Z_SHEET_OVER_SETTINGS = 1200
/** Above a dialog that hosts sheets of its own. */
const Z_OVER_HOST = 3100

function subscribe(changed: () => void): () => void {
  const observer = new MutationObserver(changed)
  observer.observe(document.body, { childList: true, subtree: true })
  return () => observer.disconnect()
}

const current = (): number => {
  if (document.querySelector('[data-sheet-host]') !== null) return Z_OVER_HOST
  return document.querySelector('[data-settings-page]') === null ? Z_SHEET : Z_SHEET_OVER_SETTINGS
}

export function useSheetZ(): number {
  return useSyncExternalStore(subscribe, current)
}

const pageUp = (): boolean => document.querySelector('[data-settings-page]') !== null

/** `over` while the Settings page is up, `normal` otherwise: for the other
 *  things drawn above the page (D19). */
export function useOverSettingsZ(normal: number, over: number): number {
  return useSyncExternalStore(subscribe, pageUp) ? over : normal
}
