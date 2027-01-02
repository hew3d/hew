/**
 * deviceNavigator — moves the view while a navigation device is deflected
 * (`input/navigationDevice.ts`): six axes in, a camera step out. It owns the
 * frame loop, the pivot, and when a gesture starts and ends; the arithmetic
 * is `sixAxisNavigation.ts`, and the camera is reached only through
 * `NavigatedView`, so it tests without a viewport.
 *
 * The latest report is the current deflection, shaped by the settings each
 * frame, and a frame loop runs only while the shaped deflection is not at
 * rest and the view is free to move.
 *
 * The view turns about a pivot fixed in the world, as the 3Dconnexion
 * driver's. It is held while the view moves and for a moment after
 * (`PIVOT_HOLD_MS`). A gesture that starts with the pivot not held moves it
 * to the face at the middle of the view; with no face there it stays where
 * it is. The pan never carries it along.
 */

import { AT_REST, type SixAxisMotion, type V3 } from '../input/navigationDevice'
import { isAtRest, sixAxisStep, type SixAxisCamera, type SixAxisPose, type SixAxisStep } from './sixAxisNavigation'

/** How long the pivot is held after the view stops. */
export const PIVOT_HOLD_MS = 750

/** The camera as the navigator sees it. */
export interface NavigatedView {
  /** Whether a device may move the view now: this window has the focus and
   * nothing covers the model or owns the camera. */
  free: () => boolean
  /** Whether the active tool keeps the horizon level whatever the setting. */
  staysLevel: () => boolean
  /** A gesture starts: whatever else was still moving the camera stops. */
  begin: () => void
  /** The face at the middle of the view, if any, with the look-at point
   * brought to its depth (nothing on screen moves). */
  aimAtCenter: () => V3 | null
  /** The camera now; `level` takes out a roll first. */
  read: (level: boolean) => Omit<SixAxisPose, 'pivot'> & SixAxisCamera
  apply: (step: SixAxisStep) => void
  /** The pivot, each time the view moves, and null once it is let go. */
  showPivot: (pivot: V3 | null) => void
}

export interface NavigatorSettings {
  lockHorizon: boolean
  /** A report as the settings turn axes off, reverse and scale them. */
  shape: (motion: SixAxisMotion) => SixAxisMotion
}

export interface DeviceNavigator {
  /** The view is moving now. */
  readonly moving: boolean
  motion: (motion: SixAxisMotion) => void
  /** Forgets the pivot: the model it was on is gone. */
  reset: () => void
  dispose: () => void
}

export function createDeviceNavigator(view: NavigatedView, settings: () => NavigatorSettings): DeviceNavigator {
  let deflection = AT_REST
  let raf: number | null = null
  let lastMs = 0
  let pivot: V3 | null = null
  /** Set while the pivot is held. */
  let hold: ReturnType<typeof setTimeout> | null = null

  function letGo(): void {
    if (hold === null) return
    clearTimeout(hold)
    hold = null
    view.showPivot(null)
  }

  function frame(nowMs: number): void {
    raf = null
    const { lockHorizon, shape } = settings()
    const motion = shape(deflection)
    if (isAtRest(motion) || !view.free()) return
    const dt = nowMs - lastMs
    lastMs = nowMs
    const level = lockHorizon || view.staysLevel()
    const { up, right, ...pose } = view.read(level)
    pivot ??= pose.target
    view.apply(sixAxisStep({ ...pose, pivot }, motion, dt, { up, right }, level))
    if (hold !== null) clearTimeout(hold)
    hold = setTimeout(letGo, PIVOT_HOLD_MS)
    view.showPivot(pivot)
    raf = requestAnimationFrame(frame)
  }

  return {
    get moving() {
      return raf !== null
    },
    motion(motion) {
      deflection = motion
      if (raf !== null || isAtRest(settings().shape(motion)) || !view.free()) return
      view.begin()
      if (hold === null) pivot = view.aimAtCenter() ?? pivot
      lastMs = performance.now()
      raf = requestAnimationFrame(frame)
    },
    reset() {
      letGo()
      pivot = null
    },
    dispose() {
      if (raf !== null) cancelAnimationFrame(raf)
      raf = null
      if (hold !== null) clearTimeout(hold)
      hold = null
    },
  }
}
