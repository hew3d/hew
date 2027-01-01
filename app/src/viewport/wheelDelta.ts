/**
 * A wheel event's deltas along the axes the device turned.
 *
 * WebKitGTK exchanges the two while Shift is down, for wheel notches and
 * two-finger scrolls alike, unless the pointer is over a scrollbar (WebKit's
 * `shouldInvertDirectionForScrollEvent`, UIProcess/API/gtk). The view is not
 * a scrollbar, so the exchange is undone here. Other engines are left as
 * they deliver: a horizontal Shift scroll there really is horizontal.
 */
import { isWebKitGtk } from '../platform'

export function wheelDeltas(ev: { deltaX: number; deltaY: number; shiftKey: boolean }): { deltaX: number; deltaY: number } {
  return ev.shiftKey && isWebKitGtk ? { deltaX: ev.deltaY, deltaY: ev.deltaX } : { deltaX: ev.deltaX, deltaY: ev.deltaY }
}
