/**
 * Shift holds the direction the cursor is showing, as SketchUp's inference
 * lock does: press it while the cursor runs a particular way and the gesture
 * stays on that line from its anchor, on a drawing axis or not, until Shift
 * is released. A reference line, or an axis through the anchor, carries its
 * direction; any other
 * snap (a point, an edge, a guide, a tangent) shows the line from the anchor
 * to it. A free cursor shows none, so a tool then locks its dominant axis.
 *
 * A tool reports every resolved cursor. One that projects its own cursor
 * (the draw tools) takes the point `resolve` returns; one that hands the
 * lock to the snap engine (Line, Tape Measure, `SnapConstraint.lockDirection`)
 * reports with `observe` and reads the direction from `shownFrom` on the
 * press. A direction along a drawing axis is that tool's axis lock
 * (`offAxis`).
 */

import { axisThrough, isFreePick } from './displayedValue'
import { dotV3, segmentLength, type V3 } from './lineInput'
import { referenceFrom } from './referenceEdge'
import type { Snap } from './types'
import type { DrawingAxes } from './drawingAxes'

/** The snaps that are only where the cursor happens to be. */
const FREE_KINDS: ReadonlySet<string> = new Set(['ground', 'plane', 'on-face'])

/** The snaps that carry the direction they show (`Snap.direction`). */
const CARRIED_KINDS: ReadonlySet<string> = new Set(['parallel', 'perpendicular', 'on-axis'])

/** A direction with |cos| to a drawing axis above this runs along it. */
const ALONG_AXIS_COS = 1 - 1e-9

/** Anchors closer than this (metres) are the same gesture's. */
const SAME_ANCHOR_M = 1e-9

/** Whether a snap of `kind` is only where the cursor happens to be. */
export function isFreeSnap(kind: string): boolean {
  return FREE_KINDS.has(kind)
}

/** The unit direction the cursor at `point` shows from `anchor`, or null
 *  when it shows none. */
export function shownDirection(snap: Snap | null, anchor: V3, point: V3): V3 | null {
  if (snap === null || isFreeSnap(snap.kind)) return null
  // A carried direction is a unit vector already, and is passed on as it came.
  // An axis line that misses the anchor is only somewhere to point at.
  if (CARRIED_KINDS.has(snap.kind) && !missesAnchor(snap, anchor)) return snap.direction ?? null
  return referenceFrom(anchor, point)?.dir ?? null
}

function missesAnchor(snap: Snap, anchor: V3): boolean {
  return snap.kind === 'on-axis' && !axisThrough(snap, anchor)
}

/** `dir`, or null when it runs along one of `frame`'s axes (either way). */
export function offAxis(dir: V3 | null, frame: DrawingAxes): V3 | null {
  if (dir === null) return null
  return [frame.x, frame.y, frame.z].some((a) => Math.abs(dotV3(a, dir)) > ALONG_AXIS_COS) ? null : dir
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

  /** The held direction, or null. */
  get direction(): V3 | null {
    return this.held?.dir ?? null
  }

  /** One resolved cursor of a gesture anchored at `anchor`: what a press
   *  would hold. */
  observe(anchor: V3, point: V3, snap: Snap | null, usable?: (dir: V3) => boolean): void {
    const dir = shownDirection(snap, anchor, point)
    this.shown = dir === null || snap === null || usable?.(dir) === false
      ? null
      : { anchor, dir, kind: missesAnchor(snap, anchor) ? 'plane' : snap.kind }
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

  /** Shift released. */
  release(): void {
    this.held = null
  }

  /** A new gesture: nothing an earlier one showed or held applies to it. */
  reset(): void {
    this.shown = null
    this.held = null
  }

  /** The drawing plane changed to the one with `normal`: what was shown is
   *  gone, and so is a hold that does not lie in the new plane. */
  replane(normal: V3, usable?: (dir: V3) => boolean): void {
    this.shown = null
    const dir = this.held?.dir
    if (dir !== undefined && (Math.abs(dotV3(dir, normal)) > 1 - ALONG_AXIS_COS || usable?.(dir) === false)) {
      this.held = null
    }
  }

  /** `point` and `snap` as they stand, or, under a hold, the foot of `point`
   *  on the held line with a snap that says so: one that carries the point it
   *  was dropped from, when that is a real one, so a click takes it exactly. A hold taken from another
   *  anchor is over. */
  resolve(anchor: V3, point: V3, snap: Snap | null, usable?: (dir: V3) => boolean): { point: V3; snap: Snap | null; held: boolean } {
    if (this.held !== null && segmentLength(this.held.anchor, anchor) > SAME_ANCHOR_M) this.held = null
    if (this.held === null) {
      this.observe(anchor, point, snap, usable)
      return { point, snap, held: false }
    }
    const { dir, kind } = this.held
    const t = dotV3([point[0] - anchor[0], point[1] - anchor[1], point[2] - anchor[2]], dir)
    const on: V3 = [anchor[0] + t * dir[0], anchor[1] + t * dir[1], anchor[2] + t * dir[2]]
    // A reference's or an axis's own word holds along the whole line; any
    // other kind names one place only.
    const named = CARRIED_KINDS.has(kind)
      ? kind
      : snap !== null && !FREE_KINDS.has(snap.kind) && segmentLength(on, point) <= SAME_ANCHOR_M ? snap.kind : 'plane'
    const out: Snap = { x: on[0], y: on[1], z: on[2], kind: named, direction: dir, from: anchor }
    if (snap !== null && !isFreeSnap(snap.kind) && !isFreePick(snap, anchor) && segmentLength(on, point) > SAME_ANCHOR_M) {
      out.projectedFrom = [snap.x, snap.y, snap.z]
    }
    return { point: on, snap: out, held: true }
  }
}
