/**
 * The mouse wheel the 3Dconnexion driver makes up on Windows.
 *
 * For an application it has no profile for, the driver turns the cap's
 * motion into mouse-wheel turns. Hew reads the cap itself, so with the
 * driver installed the view would zoom twice. The wheel events that arrive
 * while the cap is deflected, and for `WHEEL_QUIET_MS` after its last report,
 * are therefore dropped: the driver sends none with the cap at rest, so a
 * wheel turn then is the person's own.
 *
 * Only on Windows. Without the driver nothing is dropped that a person
 * meant, short of turning the wheel and pushing the cap at once.
 */

import { onDeviceMotion, type SixAxisMotion } from './navigationDevice'

/** How long after the cap's last report a wheel turn is still taken for the
 * driver's: one can arrive just after the cap comes to rest. */
export const WHEEL_QUIET_MS = 150

export interface WheelGuard {
  /** A report from the device, at `nowMs`. */
  motion: (motion: SixAxisMotion, nowMs: number) => void
  /** Whether a wheel event at `nowMs` is the driver's. */
  drops: (nowMs: number) => boolean
}

export function createWheelGuard(): WheelGuard {
  let deflected = false
  let lastMs: number | null = null
  return {
    motion(motion, nowMs) {
      deflected = motion.t.some((v) => v !== 0) || motion.r.some((v) => v !== 0)
      lastMs = nowMs
    },
    drops(nowMs) {
      if (deflected) return true
      if (lastMs === null) return false
      const since = nowMs - lastMs
      // A clock that went back never swallows the person's wheel.
      return since >= 0 && since <= WHEEL_QUIET_MS
    },
  }
}

/** Drops the driver's wheel events in this window, for its life. */
export function installEmulatedWheelGuard(target: Window): void {
  const guard = createWheelGuard()
  onDeviceMotion((motion) => guard.motion(motion, performance.now()))
  target.addEventListener(
    'wheel',
    (ev) => {
      if (!guard.drops(performance.now())) return
      ev.preventDefault()
      ev.stopImmediatePropagation()
    },
    // Ahead of every other wheel listener, and allowed to cancel.
    { capture: true, passive: false },
  )
}
