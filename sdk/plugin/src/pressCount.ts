/**
 * Which trusted presses in a plugin window count as the person's pointer
 * activation (`user_activation {kind: 'pointer'}`): each press once.
 *
 * A press is a pointerdown, then a mousedown. WebKitGTK sometimes sends the
 * mousedown alone (the first press after a native dialog closes), so a
 * mousedown counts too, unless the pointerdown of its own press already
 * did. A pointerdown can come with no mousedown after it (the page
 * prevented it, or a touch became a scroll), so its claim on the next
 * mousedown ends with its press (F12): a mouse's or pen's mousedown comes
 * before its pointerup, and a touch's compatibility one after the
 * pointerup but before the click, within `PRESS_MS`. A cancelled press, or
 * its click, ends the claim at once.
 *
 * Pure: the boot script hands it each event's type facts, read with the
 * builtins it took before any page code ran.
 */

/** The longest a touch's compatibility mousedown comes after its pointerup. */
export const PRESS_MS = 1_000

export interface PressCount {
  /** A trusted pointerdown at `at` (the event's timeStamp): counts. */
  pointerdown(at: number): boolean
  /** A trusted pointerup at `at`; `touch` when its pointer is a finger,
   *  whose compatibility mousedown is then timed from `at`, not from the
   *  pointerdown a long hold began with. */
  pointerup(touch: boolean, at?: number): void
  /** A trusted pointercancel or click: the press is over. */
  end(): void
  /** A trusted mousedown at `at`: whether it counts. */
  mousedown(at: number): boolean
}

export function pressCount(): PressCount {
  /** When the pointerdown whose mousedown may still come was; -1 for none. */
  let claimAt = -1
  return {
    pointerdown(at: number): boolean {
      claimAt = at
      return true
    },
    pointerup(touch: boolean, at?: number): void {
      if (!touch) claimAt = -1
      else if (at !== undefined && claimAt >= 0) claimAt = at
    },
    end(): void {
      claimAt = -1
    },
    mousedown(at: number): boolean {
      const claimed = claimAt >= 0 && at - claimAt <= PRESS_MS
      claimAt = -1
      return !claimed
    },
  }
}
