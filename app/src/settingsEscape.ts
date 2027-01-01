/**
 * The attribute a part of Settings that is not a popup sets while Escape
 * belongs to it (a page inside a pane that Escape closes, say): mark it
 * with `data-settings-escape-child` and Settings stands down as for a
 * popup.
 */
export const SETTINGS_ESCAPE_CHILD = 'data-settings-escape-child'

/** A part of the document window the Settings page covers: a popup or menu
 *  in it is out of sight, so it does not take Escape. */
export const BEHIND_SETTINGS = 'data-behind-settings'

/** Inside such a part, something drawn above the page (a toast, the busy
 *  notice): it keeps the keyboard's reach while the rest loses it. */
export const OVER_SETTINGS = 'data-over-settings'

/** Whether the Settings page of the new layout is up in this window. The
 *  macOS Settings window never carries the marker. */
export function settingsPageOpen(): boolean {
  // The key dispatcher asks without a document in some of its tests.
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- a type name and a CSS selector
  return typeof document !== 'undefined' && document.querySelector('[data-settings-page]') !== null
}

/**
 * Whether a popup, menu or dialog other than the Settings dialog itself is
 * open, or a part of Settings marked `data-settings-escape-child`. Escape
 * then belongs to that child (it closes first, a second Escape closes
 * Settings), so Settings' capture-phase Escape handler stands down. A window
 * that does not own the keyboard (`aria-modal="false"`) does not count, nor
 * does a menu or list in the part of the window the page covers (D26).
 */
export function childPopupOpen(settingsDialog: Element | null, root: ParentNode = document, except: Element | null = null): boolean {
  const open = root.querySelectorAll(`[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], dialog[open], [${SETTINGS_ESCAPE_CHILD}]`)
  for (const el of open) {
    if (el === settingsDialog || el === except) continue
    if (el.closest('[role="dialog"][aria-modal="false"]') !== null) continue
    if (el.matches('[role="menu"], [role="listbox"]') && el.closest(`[${BEHIND_SETTINGS}]`) !== null) continue
    return true
  }
  return false
}
