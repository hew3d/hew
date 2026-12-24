/**
 * Shift holds the direction the cursor is showing, as SketchUp's inference
 * lock does: press it while the cursor runs along or square to a reference
 * edge (`referenceEdge.ts`) and the gesture stays on that line, through its
 * anchor, until Shift is released.
 *
 * A tool reports every resolved cursor. One that projects its own cursor
 * (the draw tools) takes the point `resolve` returns; one that hands the
 * lock to the snap engine (Line, `SnapConstraint.lockDirection`) reports
 * with `observe` and reads the direction from `shownFrom` on the press.
 */

import { dotV3, segmentLength, type V3 } from './lineInput'
import type { Snap } from './types'

/** The snap kinds that show a direction of their own. */
const DIRECTION_KINDS: ReadonlySet<string> = new Set(['parallel', 'perpendicular'])

/** Anchors closer than this (metres) are the same gesture's. */
const SAME_ANCHOR_M = 1e-9

/** The unit direction `snap` shows, or null when it shows none. */
export function shownDirection(snap: Snap | null): V3 | null {
  if (snap === null || snap.direction === undefined || !DIRECTION_KINDS.has(snap.kind)) return null
  const d = snap.direction
  const len = Math.hypot(d[0], d[1], d[2])
  return len > 0 ? [d[0] / len, d[1] / len, d[2] / len] : null
}

interface Held {
  anchor: V3
  dir: V3
  kind: string
}

export class ShiftHold {
  private shown: Held | null = null
  private held: Held | null = null

  /** Whether a direction is held. */
  get engaged(): boolean {
    return this.held !== null
  }

  /** One resolved cursor of a gesture anchored at `anchor`: what a press
   *  would hold. */
  observe(anchor: V3, snap: Snap | null, usable?: (dir: V3) => boolean): void {
    const dir = shownDirection(snap)
    this.shown = dir === null || snap === null || usable?.(dir) === false
      ? null
      : { anchor, dir, kind: snap.kind }
  }

  /** The direction shown from `anchor` right now, and the snap kind that
   *  shows it, or null. */
  shownFrom(anchor: V3): { dir: V3; kind: string } | null {
    return this.shown !== null && segmentLength(this.shown.anchor, anchor) <= SAME_ANCHOR_M ? this.shown : null
  }

  /** Shift pressed (or repeating): hold what is shown, if anything is and
   *  nothing is held yet. */
  press(): void {
    this.held ??= this.shown
  }

  /** Shift released, or the gesture ended. */
  release(): void {
    this.held = null
  }

  /** `point` and `snap` as they stand, or, under a hold, the foot of `point`
   *  on the held line with a snap that says so. A hold taken from another
   *  anchor is over. */
  resolve(anchor: V3, point: V3, snap: Snap | null, usable?: (dir: V3) => boolean): { point: V3; snap: Snap | null; held: boolean } {
    if (this.held !== null && segmentLength(this.held.anchor, anchor) > SAME_ANCHOR_M) this.held = null
    if (this.held === null) {
      this.observe(anchor, snap, usable)
      return { point, snap, held: false }
    }
    const { dir, kind } = this.held
    const t = dotV3([point[0] - anchor[0], point[1] - anchor[1], point[2] - anchor[2]], dir)
    const on: V3 = [anchor[0] + t * dir[0], anchor[1] + t * dir[1], anchor[2] + t * dir[2]]
    return { point: on, snap: { x: on[0], y: on[1], z: on[2], kind, direction: dir, from: anchor }, held: true }
  }
}
