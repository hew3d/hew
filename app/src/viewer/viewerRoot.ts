/**
 * How a host tells that an event came from inside a viewer, so its own
 * window-level listeners can leave it alone (docs/design/model-viewer.md
 * D34). No imports: the main viewport reads it.
 */

/** Set on every viewer's root element. */
export const VIEWER_ROOT_ATTRIBUTE = 'data-hew-viewer-root'

/** True when `ev` started in a viewer. Reads the composed path, so it also
 *  sees into an open shadow root. */
export function isViewerEvent(ev: Event): boolean {
  return ev.composedPath().some((t) => typeof Element !== 'undefined' && t instanceof Element && t.hasAttribute(VIEWER_ROOT_ATTRIBUTE))
}
