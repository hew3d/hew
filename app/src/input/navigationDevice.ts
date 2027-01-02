/**
 * Navigation devices — where a device that moves the view with six axes (a
 * 3D mouse; a gamepad could be another) hands its input to the app.
 *
 * A reader translates its device into the two reports below and knows
 * nothing of the camera or the commands; whoever uses them subscribes and
 * knows nothing of the device. The viewport takes the motion
 * (`viewport/deviceNavigator.ts`), the keymap takes the buttons
 * (`keymap/useSpaceMouseButtons.ts`). `input/spaceMouseReader.ts` is the
 * reader of the 3D mouse.
 *
 * A motion report is a deflection, not a displacement: it holds until the
 * next one, so a device at rest, or gone, must report `AT_REST`.
 */

export type V3 = [number, number, number]

/** One motion report. The unit is a 3D mouse's: full deflection is about
 * 350, and the speed is linear in it. */
export interface SixAxisMotion {
  /** Translation: x right, y toward the user, z up. */
  t: V3
  /** Rotation about those axes, right-hand rule. */
  r: V3
}

export const AT_REST: SixAxisMotion = { t: [0, 0, 0], r: [0, 0, 0] }

type Unsubscribe = () => void

const motionListeners = new Set<(motion: SixAxisMotion) => void>()
const pressListeners = new Set<(button: number) => void>()

/** A reader's device moved, or came to rest. */
export function reportMotion(motion: SixAxisMotion): void {
  for (const listener of [...motionListeners]) listener(motion)
}

/** Takes the presses for itself while set (`capturePresses`). */
let captor: ((button: number) => void) | null = null

/** A button went down on a reader's device. */
export function reportPress(button: number): void {
  if (captor !== null) {
    captor(button)
    return
  }
  for (const listener of [...pressListeners]) listener(button)
}

/** Every press goes to `listener` alone until the returned function is
 * called: Settings learns a button by its press, which must run nothing. */
export function capturePresses(listener: (button: number) => void): Unsubscribe {
  captor = listener
  return () => {
    if (captor === listener) captor = null
  }
}

export function onDeviceMotion(listener: (motion: SixAxisMotion) => void): Unsubscribe {
  motionListeners.add(listener)
  return () => { motionListeners.delete(listener) }
}

export function onDevicePress(listener: (button: number) => void): Unsubscribe {
  pressListeners.add(listener)
  return () => { pressListeners.delete(listener) }
}
