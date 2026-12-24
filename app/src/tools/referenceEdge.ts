/**
 * The reference edge: during a gesture, an edge the cursor rests on for
 * `REFERENCE_EDGE_DWELL_MS` becomes THE reference line, and the gesture
 * then snaps parallel to it — SketchUp's "hover an edge, then move parallel
 * to it" inference, for Move and its copies, Rotate's angle, and the draw
 * tools.
 *
 * There is one reference at a time: resting on another edge replaces it.
 * It belongs to the gesture: the Viewport drops it when the gesture ends
 * (commit, Esc, a tool change) and a new one can be caught at any time.
 *
 * A tool takes part by answering `referenceEdgeGesture()` while a gesture is
 * under way (`Tool` in types.ts). With an `anchor`, the Viewport itself
 * offers the cursor the line through the anchor along the edge
 * (`parallelSnap`, Move); a tool that snaps on its own (Rotate's angle, the
 * draw tools' reference lines) reads the edge from `setReferenceEdge`.
 *
 * The snap is weak, like a reference line (`FROM_POINT_WEAK_SNAP_KINDS`): a
 * real point or an edge under the cursor still wins over it.
 */

import { FROM_POINT_WEAK_SNAP_KINDS } from './referenceLines'
import { dotV3, segmentLength, type V3 } from './lineInput'
import type { Snap } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'

/** Whether a line along the unit `dir` leaves a plane with `normal`. */
export function leavesPlane(dir: V3, normal: V3): boolean {
  return Math.abs(dotV3(dir, normal)) > PLANE_LEAVE_SIN
}

/** How long the cursor rests on an edge before it becomes the reference. */
export const REFERENCE_EDGE_DWELL_MS = 1000

/** Screen-pixel radius within which the parallel line takes the cursor. */
export const REFERENCE_EDGE_SNAP_PX = 8

/** Rotate snaps parallel to the reference within this many degrees. */
export const REFERENCE_EDGE_ANGLE_DEG = 3

/** Below this squared sine between the pick ray and the parallel line the
 *  line is seen end-on: a few pixels of pointer would move the snap any
 *  distance along it, so it offers nothing. */
const END_ON_SIN_SQ = 1e-3

/** A line this far out of a plane, as the sine of the angle, leaves it. */
const PLANE_LEAVE_SIN = 1e-9

/** An edge shorter than this (metres) has no direction to offer. */
const MIN_EDGE_LENGTH_M = 1e-9

/** The reference: the edge's two ends (world) and its unit direction. */
export interface ReferenceEdge {
  a: V3
  b: V3
  dir: V3
}

/** What a tool answers while its gesture can use a reference edge. */
export interface ReferenceEdgeGesture {
  /** The point the parallel line runs through (Move's base point). Absent
   *  when the tool snaps to the edge on its own (`setReferenceEdge`). */
  anchor?: V3
  /** The plane the destination is held to, when it is: a parallel line that
   *  would leave it is not offered. */
  planeNormal?: V3
}

/** A tool's gesture as the tracker asks after it (`Tool` in types.ts). */
export interface ReferenceEdgeUser {
  referenceEdgeGesture?(): ReferenceEdgeGesture | null
  canSnapToEdge?(dir: V3): boolean
}

/** Whether `tool`'s gesture, as it stands, can ever snap to an edge running
 *  along `dir`: an edge it cannot is neither caught nor shown. */
export function gestureCanUse(tool: ReferenceEdgeUser, dir: V3): boolean {
  const gesture = tool.referenceEdgeGesture?.() ?? null
  if (gesture === null) return false
  if (gesture.planeNormal !== undefined && leavesPlane(dir, gesture.planeNormal)) return false
  return tool.canSnapToEdge?.(dir) !== false
}

/** The scene reads that turn a snap's edge into its two world ends. */
export type ReferenceEdgeScene = Partial<
  Pick<WasmScene, 'edge_endpoints' | 'edge_endpoints_in_instance' | 'sketch_edge_endpoints' | 'sketch_edge_endpoints_in_instance'>
>

/** The snap kinds that mean "the cursor is on this edge": anywhere along it
 *  or at its middle. A corner belongs to several edges and names none. */
const ON_EDGE_KINDS: ReadonlySet<string> = new Set(['on-edge', 'midpoint'])

/** Identity of the edge `snap` rests on, or null when it rests on none. */
export function edgeKey(snap: Snap | null): string | null {
  if (snap === null || !ON_EDGE_KINDS.has(snap.kind) || snap.element === undefined) return null
  const inst = snap.instance === undefined ? '' : snap.instance.toString()
  if (snap.elementKind === 'edge' && snap.object !== undefined) return `e:${inst}:${snap.object}:${snap.element}`
  if (snap.elementKind === 'sketch-edge' && snap.sketch !== undefined) return `s:${inst}:${snap.sketch}:${snap.element}`
  return null
}

/** The world ends of the edge `snap` rests on, or null when the scene cannot
 *  say (a stale handle, a scene without the read). */
export function edgeSegment(scene: ReferenceEdgeScene, snap: Snap): [V3, V3] | null {
  if (snap.element === undefined) return null
  let raw: Float64Array | undefined
  try {
    if (snap.elementKind === 'edge' && snap.object !== undefined) {
      raw = snap.instance !== undefined
        ? scene.edge_endpoints_in_instance?.(snap.instance, snap.object, snap.element)
        : scene.edge_endpoints?.(snap.object, snap.element)
    } else if (snap.elementKind === 'sketch-edge' && snap.sketch !== undefined) {
      raw = snap.instance !== undefined
        ? scene.sketch_edge_endpoints_in_instance?.(snap.instance, snap.sketch, snap.element)
        : scene.sketch_edge_endpoints?.(snap.sketch, snap.element)
    }
  } catch {
    return null
  }
  if (raw === undefined || raw.length < 6) return null
  return [[raw[0], raw[1], raw[2]], [raw[3], raw[4], raw[5]]]
}

/** The reference for an edge from `a` to `b`, or null when it is too short
 *  to have a direction. */
export function referenceFrom(a: V3, b: V3): ReferenceEdge | null {
  const len = segmentLength(a, b)
  if (!(len > MIN_EDGE_LENGTH_M)) return null
  return { a, b, dir: [(b[0] - a[0]) / len, (b[1] - a[1]) / len, (b[2] - a[2]) / len] }
}

/** Timer seam, so tests can drive the dwell without waiting. */
export interface DwellClock {
  setTimeout(fn: () => void, ms: number): unknown
  clearTimeout(handle: unknown): void
}

const realClock: DwellClock = {
  setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimeout: (h) => globalThis.clearTimeout(h as ReturnType<typeof setTimeout>),
}

/**
 * Catches the reference edge: `observe` on every resolved snap of a gesture;
 * an edge the cursor stays on for `REFERENCE_EDGE_DWELL_MS` becomes the
 * reference, even when the cursor rests without moving (a timer, not the
 * next pointer event, decides). `onChange` hears every new reference and its
 * clearing.
 */
export class ReferenceEdgeTracker {
  private pending: { key: string; seg: [V3, V3]; timer: unknown } | null = null
  private refKey: string | null = null
  private ref: ReferenceEdge | null = null

  constructor(
    private readonly onChange: (ref: ReferenceEdge | null) => void,
    private readonly clock: DwellClock = realClock,
  ) {}

  /** The reference, or null while none is caught. */
  get current(): ReferenceEdge | null {
    return this.ref
  }

  /** The reference `tool`'s gesture has any use for: the one to draw and to
   *  name in the status hint. */
  shown(tool: ReferenceEdgeUser): ReferenceEdge | null {
    return this.ref !== null && gestureCanUse(tool, this.ref.dir) ? this.ref : null
  }

  /** One resolved snap of the gesture. */
  observe(snap: Snap | null, scene: ReferenceEdgeScene, usable?: (dir: V3) => boolean): void {
    const key = edgeKey(snap)
    if (key !== null && key === this.pending?.key) return
    this.cancelDwell()
    if (key === null || snap === null || key === this.refKey) return
    const seg = edgeSegment(scene, snap)
    if (seg === null) return
    const run = referenceFrom(seg[0], seg[1])
    if (run === null || usable?.(run.dir) === false) return
    const timer = this.clock.setTimeout(() => {
      if (this.pending?.key !== key) return
      this.pending = null
      const ref = referenceFrom(seg[0], seg[1])
      if (ref === null) return
      this.ref = ref
      this.refKey = key
      this.onChange(ref)
    }, REFERENCE_EDGE_DWELL_MS)
    this.pending = { key, seg, timer }
  }

  /** The gesture ended: forget the reference and any dwell in progress. */
  clear(): void {
    this.cancelDwell()
    if (this.ref === null) return
    this.ref = null
    this.refKey = null
    this.onChange(null)
  }

  /** Forget a dwell in progress, keeping the reference already caught. */
  cancelDwell(): void {
    if (this.pending === null) return
    this.clock.clearTimeout(this.pending.timer)
    this.pending = null
  }
}

/**
 * The parallel snap for a 3-D gesture (Move): the point on the line through
 * `anchor` along the reference nearest the cursor ray, when the ray passes
 * within `tolerance` of it. Null when the engine's snap outranks it, the ray
 * runs along the line, the point lies behind the eye, or the cursor is too
 * far off. The snap carries the line for the cue (`from`, `direction`).
 */
export function parallelSnap(
  ref: ReferenceEdge,
  anchor: V3,
  ray: Ray,
  snap: Snap | null,
  tolerance: (at: V3) => number,
  planeNormal?: V3,
): Snap | null {
  if (snap !== null && !FROM_POINT_WEAK_SNAP_KINDS.has(snap.kind)) return null
  const d = ref.dir
  if (planeNormal !== undefined && leavesPlane(d, planeNormal)) return null
  const r = ray.direction
  const w: V3 = [anchor[0] - ray.origin[0], anchor[1] - ray.origin[1], anchor[2] - ray.origin[2]]
  const a = dotV3(d, d)
  const b = dotV3(d, r)
  const c = dotV3(r, r)
  const dd = dotV3(d, w)
  const e = dotV3(r, w)
  const denom = a * c - b * b
  if (!(denom > END_ON_SIN_SQ * a * c)) return null
  const t = (b * e - c * dd) / denom
  const s = (a * e - b * dd) / denom
  if (s <= 0) return null
  const p: V3 = [anchor[0] + t * d[0], anchor[1] + t * d[1], anchor[2] + t * d[2]]
  const q: V3 = [ray.origin[0] + s * r[0], ray.origin[1] + s * r[1], ray.origin[2] + s * r[2]]
  if (segmentLength(p, q) > tolerance(p)) return null
  return { x: p[0], y: p[1], z: p[2], kind: 'parallel', direction: d, from: anchor }
}

/**
 * Rotate's angle snap to the reference: the sweep `raw` (radians, from the
 * first arm `refVec` about the unit `axis`) moved to where the turned arm
 * runs parallel to the reference (either way along it), when it is within
 * `REFERENCE_EDGE_ANGLE_DEG`; null otherwise, or when the reference runs
 * along the axis and has no direction in the rotation plane.
 */
export function parallelAngle(raw: number, refVec: V3, axis: V3, ref: ReferenceEdge): number | null {
  const n = axis
  const inPlane = (v: V3): V3 => {
    const k = dotV3(v, n)
    return [v[0] - k * n[0], v[1] - k * n[1], v[2] - k * n[2]]
  }
  const f = inPlane(refVec)
  const g = inPlane(ref.dir)
  if (Math.hypot(...f) < 1e-9 || Math.hypot(...g) < 1e-9) return null
  const cr: V3 = [f[1] * g[2] - f[2] * g[1], f[2] * g[0] - f[0] * g[2], f[0] * g[1] - f[1] * g[0]]
  const target = Math.atan2(dotV3(cr, n), dotV3(f, g))
  const tol = (REFERENCE_EDGE_ANGLE_DEG * Math.PI) / 180
  // Parallel either way along the edge: every half turn from `target`.
  const k = Math.round((raw - target) / Math.PI)
  const candidate = target + k * Math.PI
  return Math.abs(raw - candidate) <= tol ? candidate : null
}
