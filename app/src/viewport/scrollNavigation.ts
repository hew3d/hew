/**
 * Trackpad navigation: which wheel events orbit or pan, and where one scroll
 * ends. A wheel has no press or release, so a gesture is a run of taken
 * events that ends once none has arrived for a short while.
 */

import { wheelDeltas } from './wheelDelta'

/** Quiet after the last event that ends a scroll gesture. */
export const SCROLL_GESTURE_IDLE_MS = 150

/** Scroll speed: the drag each scrolled CSS pixel stands for. At 1, one
 *  viewport height of scroll orbits a full turn, and a pan follows the
 *  scroll pixel for pixel. */
export const SCROLL_ORBIT_GAIN = 1
export const SCROLL_PAN_GAIN = 1

/** CSS pixels per wheel unit in line and page mode. */
const LINE_PX = 16
const PAGE_PX = 800

export interface ScrollWheel {
  deltaX: number
  deltaY: number
  deltaMode: number
  shiftKey: boolean
  ctrlKey: boolean
  altKey: boolean
  metaKey: boolean
}

export interface ScrollAction {
  mode: 'orbit' | 'pan'
  /** The pointer drag, in CSS pixels, the scroll stands for. */
  dx: number
  dy: number
}

/**
 * What a wheel event does with Trackpad navigation on, or null when it is
 * left to the wheel: Ctrl (which is also how a pinch arrives), Alt and Meta.
 * The drag is the reverse of the deltas: content follows the fingers.
 */
export function scrollAction(ev: ScrollWheel): ScrollAction | null {
  if (ev.ctrlKey || ev.altKey || ev.metaKey) return null
  const mode = ev.shiftKey ? 'pan' : 'orbit'
  const unit = ev.deltaMode === 1 ? LINE_PX : ev.deltaMode === 2 ? PAGE_PX : 1
  const scale = unit * (mode === 'pan' ? SCROLL_PAN_GAIN : SCROLL_ORBIT_GAIN)
  const { deltaX, deltaY } = wheelDeltas(ev)
  return { mode, dx: -deltaX * scale, dy: -deltaY * scale }
}

export interface ScrollGestureHooks {
  /** Move the orbit pivot to what is under the cursor. */
  retarget: (clientX: number, clientY: number) => void
  /** Start the camera drag the scroll stands for. */
  begin: () => void
  end: () => void
}

export interface ScrollGesture {
  readonly active: boolean
  /** A taken event at this client point: starts a gesture or extends one. */
  feed: (clientX: number, clientY: number) => void
  /** End a live gesture now (another input or a view change takes over, or teardown). */
  finish: () => void
}

export function createScrollGesture(hooks: ScrollGestureHooks): ScrollGesture {
  let timer: ReturnType<typeof setTimeout> | null = null
  const finish = (): void => {
    if (timer === null) return
    clearTimeout(timer)
    timer = null
    hooks.end()
  }
  return {
    get active() {
      return timer !== null
    },
    feed(clientX, clientY) {
      if (timer === null) {
        hooks.retarget(clientX, clientY)
        hooks.begin()
      } else {
        clearTimeout(timer)
      }
      timer = setTimeout(finish, SCROLL_GESTURE_IDLE_MS)
    },
    finish,
  }
}
