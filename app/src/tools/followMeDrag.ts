/**
 * followMeDrag — maps a cursor ray to an arc-length position along a picked
 * Follow Me path, for the drag-to-partial-sweep gesture (design §10 /
 * `Object::from_follow_me_to`'s `stop_len`, arc length from the SEAM).
 *
 * WHY A SEPARATE MODULE. `followMeStart.ts` mirrors the kernel's start-legality
 * rule byte-for-byte, with the exact/decisive/unknown discipline that
 * demands. This module does NOT: it is a best-effort PREVIEW aid — where to
 * draw the live station marker and what length to show in the VCB while the
 * user drags — not a legality claim. The kernel remains the sole authority on
 * whether a given `stop_len` is accepted; a preview that guesses the seam's
 * position slightly wrong in a pathological case costs a slightly-off-looking
 * preview, never a wrong commit (the actual `stop_len` sent is always the
 * literal arc length this module computed, and the kernel measures its own
 * seam from its own anchor choice independently).
 *
 * SEAM APPROXIMATION. The kernel's real anchor choice (design §2/§2b) is the
 * candidate nearest the profile's centroid, filtered to only the candidates
 * that are actually legal starts — reproducing that exactly means
 * reproducing the whole candidate scan `followMeStart.ts` already does. For
 * an OPEN path the anchor is always exactly one of the two ends (never a
 * midpoint), so `openSeamWalk` picks between them by the kernel's priority
 * (design §2a: an end on the profile plane wins, else the square end, else
 * the one nearer the plane; ends equally placed go to the one nearer the
 * profile). For a CLOSED path, `closedSeamWalk` uses the single
 * nearest point on the WHOLE loop to the profile centroid — the kernel's own
 * tie-break rule, just applied without the candidate-eligibility filter —
 * which coincides with the true anchor whenever the profile is actually
 * placed at (or near) its intended start, the situation dragging happens in.
 */

export type Vec3 = readonly [number, number, number]

export interface CurveGeom {
  center: Vec3
  radius: number
}

export interface PathSegment {
  a: Vec3
  b: Vec3
  curve: CurveGeom | null
}

export interface PathPolyline {
  segments: PathSegment[]
  closed: boolean
}

export interface PlaneDef {
  point: Vec3
  normal: Vec3
}

/**
 * The path re-walked starting at the seam, in the direction the sweep
 * actually leaves it — the same shape as the kernel's `pts` array. A closed
 * path's walk completes one full lap back to the seam point (`total` is the
 * whole loop's length); an open path's walk ends at the far end.
 */
export interface SeamWalk {
  /** Vertices from the seam (index 0) onward. `points[0]` and
   *  `points[points.length - 1]` are BOTH the seam point for a closed path
   *  (the lap closes); for an open path they are the two different ends. */
  points: Vec3[]
  /** Cumulative arc length at each `points` index — `cumulative[0] === 0`,
   *  `cumulative[cumulative.length - 1] === total`. */
  cumulative: number[]
  total: number
}

// ------------------------------------------------------------------ vec math

function sub(a: Vec3, b: Vec3): Vec3 {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
function add(a: Vec3, b: Vec3): Vec3 {
  return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
function scale(a: Vec3, k: number): Vec3 {
  return [a[0] * k, a[1] * k, a[2] * k]
}
function dot(a: Vec3, b: Vec3): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
function length(a: Vec3): number {
  return Math.sqrt(dot(a, a))
}
function unit(a: Vec3): Vec3 | null {
  const l = length(a)
  if (!(l > 1e-12)) return null
  return [a[0] / l, a[1] / l, a[2] / l]
}
function signedDistance(plane: PlaneDef, p: Vec3): number {
  return dot(plane.normal, sub(p, plane.point))
}

// -------------------------------------------------------------------- build

/** Build the seam-relative walk for `path` under `plane`, or `null` for an
 *  empty path. `profileCentroid` is the mean of the hovered profile's own
 *  boundary vertices: a closed path's seam is nearest it, and it decides
 *  between two equally placed ends of an open path. */
export function seamWalk(
  path: PathPolyline,
  plane: PlaneDef,
  profileCentroid: Vec3,
): SeamWalk | null {
  if (path.segments.length === 0) return null
  return path.closed
    ? closedSeamWalk(path, plane, profileCentroid)
    : openSeamWalk(path, plane, profileCentroid)
}

function pointsToWalk(points: Vec3[]): SeamWalk {
  const cumulative = [0]
  let acc = 0
  for (let i = 1; i < points.length; i++) {
    acc += length(sub(points[i], points[i - 1]))
    cumulative.push(acc)
  }
  return { points, cumulative, total: acc }
}

function openSeamWalk(path: PathPolyline, plane: PlaneDef, centroid: Vec3): SeamWalk {
  const n = plane.normal
  const m = path.segments.length
  const first = path.segments[0]
  const last = path.segments[m - 1]

  const score = (end: Vec3, far: Vec3, seg: PathSegment): { align: number; sd: number } => {
    const chord = unit(sub(far, end)) ?? [0, 0, 0]
    let dir = chord
    if (seg.curve !== null) {
      const radial = unit(sub(end, seg.curve.center))
      if (radial !== null) {
        const tangent = unit(sub(chord, scale(radial, dot(chord, radial))))
        if (tangent !== null) dir = tangent
      }
    }
    return { align: Math.abs(dot(n, dir)), sd: Math.abs(signedDistance(plane, end)) }
  }
  const fs = score(first.a, first.b, first)
  const ls = score(last.b, last.a, last)
  // Design §2a's priority, without the strict tolerance banding
  // `followMeStart.ts` needs for a legality claim — this only decides WHICH
  // end the preview walks from, a best-effort choice either way.
  const firstOnPlane = fs.sd <= 1e-6
  const lastOnPlane = ls.sd <= 1e-6
  const firstSquare = fs.align >= 1 - 1e-9
  const lastSquare = ls.align >= 1 - 1e-9
  // The kernel's tie-break between equally placed ends: the one nearer the
  // profile, so the path's listing order does not decide it.
  const distSq = (p: Vec3): number => dot(sub(p, centroid), sub(p, centroid))
  const firstNearer = distSq(first.a) <= distSq(last.b)
  let useFirst: boolean
  if (firstOnPlane !== lastOnPlane) useFirst = firstOnPlane
  else if (firstSquare !== lastSquare) useFirst = firstSquare
  else if (firstOnPlane) useFirst = firstNearer
  else if (!firstSquare && fs.align !== ls.align) useFirst = fs.align > ls.align
  else if (Math.abs(fs.sd - ls.sd) <= 1e-6) useFirst = firstNearer
  else useFirst = fs.sd < ls.sd

  const points: Vec3[] = useFirst ? [first.a] : [last.b]
  const ordered = useFirst ? path.segments : [...path.segments].reverse()
  for (const seg of ordered) {
    points.push(useFirst ? seg.b : seg.a)
  }
  return pointsToWalk(points)
}

function closedSeamWalk(path: PathPolyline, plane: PlaneDef, centroid: Vec3): SeamWalk {
  const n = plane.normal
  const m = path.segments.length

  let bestSeg = 0
  let bestT = 0
  let bestDistSq = Infinity
  for (let k = 0; k < m; k++) {
    const { a, b } = path.segments[k]
    const ab = sub(b, a)
    const len2 = dot(ab, ab)
    let t = len2 > 1e-18 ? dot(sub(centroid, a), ab) / len2 : 0
    t = Math.max(0, Math.min(1, t))
    const p = add(a, scale(ab, t))
    const d2 = dot(sub(p, centroid), sub(p, centroid))
    if (d2 < bestDistSq) {
      bestDistSq = d2
      bestSeg = k
      bestT = t
    }
  }
  const seg = path.segments[bestSeg]
  const seamPoint = add(seg.a, scale(sub(seg.b, seg.a), bestT))
  // The kernel always leaves a closed anchor along +n, re-orienting if
  // needed (design §1/§2b) — walk this segment's own chord forward if it
  // already leaves that way, backward otherwise.
  const segDir = unit(sub(seg.b, seg.a)) ?? [0, 0, 0]
  const forward = dot(n, segDir) >= 0

  const points: Vec3[] = [seamPoint, forward ? seg.b : seg.a]
  for (let i = 1; i <= m - 1; i++) {
    const k = forward ? (bestSeg + i) % m : (bestSeg - i + m * 2) % m
    points.push(forward ? path.segments[k].b : path.segments[k].a)
  }
  points.push(seamPoint) // closes the lap
  return pointsToWalk(points)
}

/**
 * `walk` re-oriented to run the OTHER way from the seam — same seam point,
 * opposite direction (K2 — direction-aware partial-sweep drag). Reversing
 * `points` keeps the seam endpoints in place (`points[0] === points[last]`,
 * since a closed walk's array is a full lap starting and ending on the
 * seam) and the recomputed `cumulative`/`total` measure arc length the
 * reverse way — the same total, since it's the same segments, just walked
 * backward. Meaningful only for a CLOSED walk; called once per drag arm
 * (`FollowMeTool._armOrCommit`), not per frame — the "swept so far" preview
 * for a NEGATIVE `stop_len` (the kernel's own `stop_len < 0` meaning, design
 * §10a) is `subWalkTo(reverseWalk(walk), -signedLen)`.
 */
export function reverseWalk(walk: SeamWalk): SeamWalk {
  return pointsToWalk([...walk.points].reverse())
}

// ------------------------------------------------------------------- query

/**
 * The point on `walk` nearest the ray `(origin, direction)`, and its arc
 * length from the seam. For each segment of the walk, the closest point on
 * the (clamped) segment to the ray's LINE is found via the standard skew-
 * line closest-approach solution; the global winner is the one whose point
 * sits nearest the ray among all segments. `direction` need not be unit.
 */
export function nearestOnWalk(
  walk: SeamWalk,
  origin: Vec3,
  direction: Vec3,
): { point: Vec3; arcLen: number } {
  let bestDistSq = Infinity
  let bestPoint: Vec3 = walk.points[0]
  let bestArcLen = 0
  const d1 = direction
  const aa = dot(d1, d1)
  for (let i = 0; i < walk.points.length - 1; i++) {
    const a = walk.points[i]
    const b = walk.points[i + 1]
    const d2 = sub(b, a)
    const segLen = length(d2)
    if (!(segLen > 1e-12) || !(aa > 1e-18)) continue
    const r = sub(origin, a)
    const bb = dot(d1, d2)
    const cc = dot(d2, d2)
    const dd = dot(d1, r)
    const ee = dot(d2, r)
    const denom = aa * cc - bb * bb
    let s = denom > 1e-12 ? (aa * ee - bb * dd) / denom : 0
    s = Math.max(0, Math.min(1, s))
    const point = add(a, scale(d2, s))
    // Distance from `point` to the ray's own closest point, for comparison.
    const t = Math.max(0, dot(sub(point, origin), d1) / aa)
    const onRay = add(origin, scale(d1, t))
    const distSq = dot(sub(point, onRay), sub(point, onRay))
    if (distSq < bestDistSq) {
      bestDistSq = distSq
      bestPoint = point
      bestArcLen = walk.cumulative[i] + s * segLen
    }
  }
  return { point: bestPoint, arcLen: bestArcLen }
}

/**
 * Where a drag on a CLOSED walk starts, signed: a press just behind the seam
 * is a short way back from it, not almost a whole lap ahead. `arcLen` is the
 * press's forward arc length, in `[0, walk.total]`.
 */
export function signedArmLen(walk: SeamWalk, arcLen: number): number {
  return arcLen > walk.total / 2 ? arcLen - walk.total : arcLen
}

/** The walk's own vertices from the seam up to (and including) `arcLen`
 *  (clamped to `[0, walk.total]`), plus the exact interpolated point at
 *  `arcLen` itself — the "swept so far" sub-path for the drag preview. */
export function subWalkTo(walk: SeamWalk, arcLen: number): Vec3[] {
  const clamped = Math.max(0, Math.min(walk.total, arcLen))
  const out: Vec3[] = [walk.points[0]]
  for (let i = 1; i < walk.points.length; i++) {
    if (walk.cumulative[i] <= clamped) {
      out.push(walk.points[i])
      continue
    }
    const segLen = walk.cumulative[i] - walk.cumulative[i - 1]
    const t = segLen > 1e-12 ? (clamped - walk.cumulative[i - 1]) / segLen : 0
    // `t <= 0` lands exactly on the point already at the end of `out` (arc
    // length 0, or a clamp to a joint) — skip the redundant duplicate.
    if (t > 1e-12) {
      out.push(add(walk.points[i - 1], scale(sub(walk.points[i], walk.points[i - 1]), t)))
    }
    break
  }
  return out
}

/** The exact point on `walk` at `arcLen` (clamped to `[0, walk.total]`). */
export function pointAtArcLength(walk: SeamWalk, arcLen: number): Vec3 {
  const sub_ = subWalkTo(walk, arcLen)
  return sub_[sub_.length - 1]
}

// ------------------------------------------------------------ corner snap

/** A generated sweep's twist (total, radians) and end scale, as the
 *  kernel's `SweepOptions` (defaults 0 and 1). */
export interface SpanSweepOpts {
  twist?: number
  endScale?: number
}

function cross(a: Vec3, b: Vec3): Vec3 {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/** Rodrigues rotation of `p` about the line through `c` along unit `axis`
 *  (the kernel's `station::rotate_about`). */
function rotateAbout(p: Vec3, c: Vec3, axis: Vec3, angle: number): Vec3 {
  const v = sub(p, c)
  const co = Math.cos(angle)
  const si = Math.sin(angle)
  const r = add(add(scale(v, co), scale(cross(axis, v), si)), scale(axis, dot(axis, v) * (1 - co)))
  return add(c, r)
}

/** The area centroid of a planar ring (fan about its first vertex), the
 *  kernel's twist pivot (`station::area_centroid`); the first vertex for a
 *  zero-area ring. */
function areaCentroid(ring: readonly Vec3[]): Vec3 {
  let n: Vec3 = [0, 0, 0]
  for (let i = 0; i < ring.length; i++) n = add(n, cross(ring[i], ring[(i + 1) % ring.length]))
  const o = ring[0]
  let area = 0
  let acc: Vec3 = [0, 0, 0]
  for (let i = 1; i + 1 < ring.length; i++) {
    const ar = dot(cross(sub(ring[i], o), sub(ring[i + 1], o)), n) * 0.5
    area += ar
    acc = add(acc, scale(add(add(o, ring[i]), ring[i + 1]), ar / 3))
  }
  if (!(Math.abs(area) > 1e-12)) return [o[0], o[1], o[2]]
  return scale(acc, 1 / area)
}

/**
 * How far past corner `corner` (a `walk.points` index) the carried profile
 * reaches along the outgoing leg — the mirror of `ops.rs` `miter_span_at`.
 * The ring is carried leg by leg onto each joint's bisector plane (the
 * sweep's own transport) and the largest component along the outgoing
 * direction is the span. Zero at a straight joint. `ring` is the profile
 * boundary in world space.
 *
 * With a twist or end scale, the corner ring is turned and scaled the way
 * the kernel builds it: by the twist and scale at the corner's arc-length
 * fraction of `points` (the sweep's path; pass the path cut at the stop
 * for a partial sweep), about the carried area centroid, in the section
 * square to the incoming leg and carried back onto the miter plane. The
 * span is never less than the untransformed carried ring's reach, which
 * the kernel's advance check reads.
 */
export function miterSpanAt(
  points: readonly Vec3[],
  corner: number,
  ring: readonly Vec3[],
  opts?: SpanSweepOpts,
): number {
  const twist = opts?.twist ?? 0
  const endScale = opts?.endScale ?? 1
  const turned = (twist !== 0 || endScale !== 1) && ring.length > 0
  let cur: Vec3[] = ring.map((v) => [v[0], v[1], v[2]] as Vec3)
  // The pivot rides along as one more carrier (the last).
  if (turned) cur.push(areaCentroid(ring))
  let f = 0
  if (turned) {
    let total = 0
    let atCorner = 0
    for (let j = 0; j + 1 < points.length; j++) {
      total += length(sub(points[j + 1], points[j]))
      if (j + 1 === corner) atCorner = total
    }
    f = total > 0 ? atCorner / total : 0
  }
  const dirs: { j: number; d: Vec3 }[] = []
  for (let j = 0; j <= Math.min(corner, points.length - 2); j++) {
    const d = unit(sub(points[j + 1], points[j]))
    if (d !== null) dirs.push({ j, d })
  }
  let span = 0
  for (let w = 0; w + 1 < dirs.length; w++) {
    const dIn = dirs[w].d
    const { j, d: dOut } = dirs[w + 1]
    const bis = unit(add(dIn, dOut))
    if (bis === null) return 0
    const denom = dot(dIn, bis)
    if (Math.abs(denom) <= 1e-12) return 0
    cur = cur.map((v) => add(v, scale(dIn, -dot(bis, sub(v, points[j])) / denom)))
    if (j === corner) {
      let placed = cur
      if (turned) {
        const c = cur[cur.length - 1]
        const angle = twist * f
        const k = 1 + (endScale - 1) * f
        const axis = dot(bis, dIn) < 0 ? scale(bis, -1) : bis
        placed = cur.slice(0, -1).map((p) => {
          const square = sub(p, scale(dIn, dot(sub(p, c), dIn)))
          let r = rotateAbout(square, c, dIn, angle)
          r = add(c, scale(sub(r, c), k))
          return sub(r, scale(dIn, dot(sub(r, c), axis) / dot(dIn, axis)))
        })
      }
      // The kernel's advance check reads the carried ring before any turn
      // or scale, so the span is the farther of the two reaches.
      const carried = turned ? cur.slice(0, -1) : cur
      span = [...placed, ...carried].reduce((m, v) => Math.max(m, dot(sub(v, points[j]), dOut)), 0)
    }
  }
  return span
}

/** Merge distance below which a stop counts as sitting on a joint: the
 *  kernel's `tol::POINT_MERGE` (1e-9) exactly, so the preview and the
 *  "ended at the corner" note agree with the kernel's snap at every stop. */
const JOINT_MERGE = 1e-9

/** The kernel's `tol::MAKING` (0.01 mm): the slack the snap gives the miter
 *  span, so a stop a rounding hair past it still ends at the corner. */
const SPAN_SLACK = 1e-5

/**
 * The effective stop the kernel will build for `stopLen` — a stop that lies
 * just past a corner, within the corner's miter span, ends AT the corner.
 * Same rule as the kernel's snap. `walk` is the forward seam walk and `ring`
 * the profile boundary; the result is the effective stop and the walk vertex
 * index snapped to (`null` = unchanged). A negative stop (closed path, other
 * direction) snaps on the reversed walk and keeps its sign. `opts` is the
 * sweep's twist and end scale (kernel `SweepOptions`), which widen the span.
 */
export function snapStopToCorner(
  walk: SeamWalk,
  ring: readonly Vec3[],
  stopLen: number,
  opts?: SpanSweepOpts,
): { stopLen: number; corner: number | null } {
  const unchanged = { stopLen, corner: null }
  if (!Number.isFinite(stopLen) || ring.length === 0) return unchanged
  const w = stopLen < 0 ? reverseWalk(walk) : walk
  const stop = Math.abs(stopLen)
  if (stop >= w.total - JOINT_MERGE) return unchanged
  for (let i = 0; i < w.points.length - 1; i++) {
    const len = w.cumulative[i + 1] - w.cumulative[i]
    if (len <= JOINT_MERGE) continue
    if (w.cumulative[i] + len >= stop) {
      const into = stop - w.cumulative[i]
      if (i < 1 || into <= JOINT_MERGE || len - into <= JOINT_MERGE) return unchanged
      // The kernel cuts the path at the stop, so a twist or end scale is
      // spread over the cut path: measure the span on that path.
      const q = add(w.points[i], scale(sub(w.points[i + 1], w.points[i]), into / len))
      const cutPath = [...w.points.slice(0, i + 1), q]
      if (into <= miterSpanAt(cutPath, i, ring, opts) + SPAN_SLACK) {
        const snapped = w.cumulative[i]
        return { stopLen: stopLen < 0 ? -snapped : snapped, corner: i }
      }
      return unchanged
    }
  }
  return unchanged
}
