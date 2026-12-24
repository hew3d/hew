/**
 * carryDimensions — a linear dimension follows the drawing it measures when
 * that drawing is moved (#98).
 *
 * A drawn shape is not a document node, so a dimension picked on one carries
 * FREE anchors (`node: none`) and the kernel's node re-anchoring never sees
 * the move. The follow is geometric, with no stored link: before a transform
 * commits, every free-anchored linear dimension whose two anchors BOTH lie on
 * the transformed drawing's edges is noted; once the drawing has moved, the
 * dimension is re-issued with its anchors, offset and plane carried through
 * the same affine (`update_linear_dimension`, inside the gesture's history
 * bracket, so one undo restores shape and dimension together).
 *
 * Only a rigid map (translation, rotation) is followed. A scale changes the
 * measured length, so the dimension stays where it was. A dimension with just
 * one end on the moved drawing stays too: stretching it is a different
 * feature. Node-anchored dimensions are the kernel's own business.
 */
import type { Scene as WasmScene } from '../wasm/loader'
import { parseKernelErrorCode } from '../kernelErrors'
import { applyAffineToPoint } from './transformMath'

type V3 = [number, number, number]
type Seg = readonly [V3, V3]

/** How far from a drawn edge a free anchor may sit and still count as on it
 *  (metres). Whole-sketch segments come back from the kernel as f32. */
const EPS = 1e-4

export interface CarriedDimension {
  id: bigint
  a: V3
  b: V3
  offset: V3
  plane: [number, number, number, number, number, number]
  textOverride: string | undefined
  /** Where it goes when the map is not what carries it: an end followed a
   *  corner of its own. */
  to?: Placement
}

type Placement = Pick<CarriedDimension, 'a' | 'b' | 'offset' | 'plane'>

/** A corner of the drawing that moves while the lines on it stretch. */
export type MovedCorner = readonly [from: V3, to: V3]

const dot3 = (p: V3, q: V3) => p[0] * q[0] + p[1] * q[1] + p[2] * q[2]
const cross3 = (p: V3, q: V3): V3 => [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]]
const unit3 = (v: V3): V3 | null => {
  const l = Math.hypot(v[0], v[1], v[2])
  return l > EPS ? [v[0] / l, v[1] / l, v[2] / l] : null
}

/** `d` with its ends on moved corners taken along, its offset and plane
 *  turned with the measured line. Null when no end moves, or the ends meet. */
function followCorners(d: Placement, corners: readonly MovedCorner[]): Placement | null {
  const at = (p: V3) => corners.find(([from]) => Math.hypot(p[0] - from[0], p[1] - from[1], p[2] - from[2]) <= EPS)?.[1]
  const [movedA, movedB] = [at(d.a), at(d.b)]
  if (movedA === undefined && movedB === undefined) return null
  const a = movedA ?? d.a
  const b = movedB ?? d.b
  const before = unit3([d.b[0] - d.a[0], d.b[1] - d.a[1], d.b[2] - d.a[2]])
  const after = unit3([b[0] - a[0], b[1] - a[1], b[2] - a[2]])
  if (before === null || after === null) return null
  const n: V3 = [d.plane[3], d.plane[4], d.plane[5]]
  const c = dot3(before, after)
  const x = cross3(before, after)
  const s = Math.hypot(x[0], x[1], x[2])
  // Turned end for end, any axis square to the line would do: take the plane's.
  const k: V3 = s > 1e-12 ? [x[0] / s, x[1] / s, x[2] / s] : n
  const turn = (v: V3): V3 => {
    const kv = cross3(k, v)
    const along = dot3(k, v) * (1 - c)
    return [0, 1, 2].map((i) => v[i] * c + kv[i] * s + k[i] * along) as V3
  }
  const p = turn([d.plane[0] - d.a[0], d.plane[1] - d.a[1], d.plane[2] - d.a[2]])
  return { a, b, offset: turn(d.offset), plane: [a[0] + p[0], a[1] + p[1], a[2] + p[2], ...turn(n)] }
}

function onSegment(p: V3, [a, b]: Seg): boolean {
  const ab: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
  const ap: V3 = [p[0] - a[0], p[1] - a[1], p[2] - a[2]]
  const len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]
  const t = len2 < 1e-18 ? 0 : Math.max(0, Math.min(1, (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2))
  const dx = ap[0] - t * ab[0]
  const dy = ap[1] - t * ab[1]
  const dz = ap[2] - t * ab[2]
  return dx * dx + dy * dy + dz * dz <= EPS * EPS
}

/** True when `segments` together cover the whole line from `a` to `b`. */
function covers(segments: readonly Seg[], a: V3, b: V3): boolean {
  const ab: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
  const len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]
  if (len2 <= EPS * EPS) return false
  const along = (p: V3) => ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1] + (p[2] - a[2]) * ab[2]) / len2
  const onLine = (p: V3) => {
    const t = along(p)
    return Math.hypot(p[0] - a[0] - t * ab[0], p[1] - a[1] - t * ab[1], p[2] - a[2] - t * ab[2]) <= EPS
  }
  const spans = segments
    .filter(([p, q]) => onLine(p) && onLine(q))
    .map(([p, q]) => [Math.min(along(p), along(q)), Math.max(along(p), along(q))])
    .sort((x, y) => x[0] - y[0])
  const slack = EPS / Math.sqrt(len2)
  let reached = 0
  for (const [from, to] of spans) {
    if (from > reached + slack) break
    reached = Math.max(reached, to)
  }
  return reached >= 1 - slack
}

/** True when `affine` (3x4 row-major) is a rotation plus translation. */
export function isRigid(affine: ArrayLike<number>): boolean {
  const c = (i: number): V3 => [affine[i], affine[i + 4], affine[i + 8]]
  const dot = (p: V3, q: V3) => p[0] * q[0] + p[1] * q[1] + p[2] * q[2]
  const [c0, c1, c2] = [c(0), c(1), c(2)]
  const tol = 1e-9
  return (
    Math.abs(dot(c0, c0) - 1) < tol && Math.abs(dot(c1, c1) - 1) < tol && Math.abs(dot(c2, c2) - 1) < tol &&
    Math.abs(dot(c0, c1)) < tol && Math.abs(dot(c0, c2)) < tol && Math.abs(dot(c1, c2)) < tol &&
    // A mirror would flip the dimension's handedness.
    dot(c0, [c1[1] * c2[2] - c1[2] * c2[1], c1[2] * c2[0] - c1[0] * c2[2], c1[0] * c2[1] - c1[1] * c2[0]]) > 0
  )
}

/** The free-anchored linear dimensions with both ends on `segments` (the
 *  drawing about to move, in its pre-move positions), except those measuring
 *  along a line in `staying` and along none that moves. Any other with an end
 *  on one of `corners()` (asked only when there is such a dimension) takes
 *  that end along. Empty for a non-rigid `affine`. */
export function planDimensionCarry(
  wasmScene: WasmScene,
  segments: readonly Seg[],
  affine: ArrayLike<number>,
  staying: readonly Seg[] = [],
  corners?: () => readonly MovedCorner[],
): CarriedDimension[] {
  if ((segments.length === 0 && corners === undefined) || !isRigid(affine)) return []
  let moved: readonly MovedCorner[] | null = null
  const out: CarriedDimension[] = []
  for (const id of wasmScene.annotation_ids()) {
    if (wasmScene.annotation_kind(id) !== 'linear') continue
    if (wasmScene.annotation_anchor_node_kind(id, 0) !== -1 || wasmScene.annotation_anchor_node_kind(id, 1) !== -1) continue
    if (wasmScene.annotation_detached(id) === true) continue
    const pa = wasmScene.annotation_anchor_point(id, 0)
    const pb = wasmScene.annotation_anchor_point(id, 1)
    const offset = wasmScene.annotation_offset(id)
    const plane = wasmScene.annotation_plane(id)
    if (pa === undefined || pb === undefined || offset === undefined || plane === undefined) continue
    const a: V3 = [pa[0], pa[1], pa[2]]
    const b: V3 = [pb[0], pb[1], pb[2]]
    const rides = segments.some((s) => onSegment(a, s)) && segments.some((s) => onSegment(b, s))
      && !(covers(staying, a, b) && !covers(segments, a, b))
    if (!rides && corners === undefined) continue
    const d: Placement = {
      a,
      b,
      offset: [offset[0], offset[1], offset[2]],
      plane: [plane[0], plane[1], plane[2], plane[3], plane[4], plane[5]],
    }
    let to: Placement | undefined
    if (!rides) {
      moved ??= corners!()
      to = followCorners(d, moved) ?? undefined
      if (to === undefined) continue
    }
    out.push({ id, ...d, textOverride: wasmScene.annotation_text_override(id), ...(to && { to }) })
  }
  return out
}

function rotate(affine: ArrayLike<number>, v: V3): V3 {
  return [
    affine[0] * v[0] + affine[1] * v[1] + affine[2] * v[2],
    affine[4] * v[0] + affine[5] * v[1] + affine[6] * v[2],
    affine[8] * v[0] + affine[9] * v[1] + affine[10] * v[2],
  ]
}

/** Re-issue each planned dimension carried through `affine`. Call inside the
 *  gesture's history bracket, after the drawing has moved.
 *
 *  A carried update the kernel refuses (for example a dimension whose ends
 *  would coincide, `DegenerateAnnotation`) leaves that dimension where it
 *  was: the kernel changes nothing on Err, so the others still carry and the
 *  gesture completes. No toast; the shape still moves. */
export function applyDimensionCarry(
  wasmScene: WasmScene,
  carry: readonly CarriedDimension[],
  affine: ArrayLike<number>,
): void {
  for (const d of carry) {
    try {
      const to = d.to ?? {
        a: applyAffineToPoint(affine, d.a),
        b: applyAffineToPoint(affine, d.b),
        offset: rotate(affine, d.offset),
        plane: [
          ...applyAffineToPoint(affine, [d.plane[0], d.plane[1], d.plane[2]]),
          ...rotate(affine, [d.plane[3], d.plane[4], d.plane[5]]),
        ],
      }
      wasmScene.update_linear_dimension(
        d.id,
        -1, 0n, new Float64Array(to.a),
        -1, 0n, new Float64Array(to.b),
        new Float64Array(to.offset),
        new Float64Array(to.plane),
        d.textOverride,
      )
    } catch (err) {
      // A degenerate carried dimension stays where it was; anything else is
      // a real failure and surfaces.
      if (parseKernelErrorCode(err) !== 'DegenerateAnnotation') throw err
    }
  }
}
