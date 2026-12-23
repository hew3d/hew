/**
 * followMeDrag specs — the drag-to-partial-sweep arc-length mapping.
 *
 * These pin shape (seam walk direction/order, arc-length totals) and the
 * ray→arc-length query, not kernel-legality — see the module doc comment for
 * why this is a best-effort preview aid, not a mirrored legality claim.
 */
import { describe, it, expect } from 'vitest'
import {
  seamWalk,
  nearestOnWalk,
  subWalkTo,
  pointAtArcLength,
  reverseWalk,
  type PathPolyline,
  type PathSegment,
  type PlaneDef,
  type Vec3,
} from './followMeDrag'

function plane(point: Vec3, normal: Vec3): PlaneDef {
  return { point, normal }
}

/** The open L: (0,0,0) → (2,0,0) → (2,3,0). */
function lPath(): PathPolyline {
  const segments: PathSegment[] = [
    { a: [0, 0, 0], b: [2, 0, 0], curve: null },
    { a: [2, 0, 0], b: [2, 3, 0], curve: null },
  ]
  return { segments, closed: false }
}

/** The closed 2x2 square from the corner-seam kernel specs. */
function squarePath(): PathPolyline {
  const pts: Vec3[] = [
    [0, 0, 0],
    [2, 0, 0],
    [2, 2, 0],
    [0, 2, 0],
  ]
  const segments: PathSegment[] = pts.map((p, i) => ({
    a: p,
    b: pts[(i + 1) % pts.length],
    curve: null,
  }))
  return { segments, closed: true }
}

describe('followMeDrag — open path seam walk', () => {
  it('walks from the end square to the plane, total length = the path length', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])
    expect(walk).not.toBeNull()
    expect(walk!.points[0]).toEqual([0, 0, 0])
    expect(walk!.total).toBeCloseTo(5, 9) // 2 + 3
    expect(walk!.cumulative[walk!.cumulative.length - 1]).toBeCloseTo(5, 9)
  })

  it('walks from the OTHER end when the plane is square there instead', () => {
    const walk = seamWalk(lPath(), plane([2, 3, 0], [1, 0, 0]), [1, 1, 0])
    expect(walk!.points[0]).toEqual([2, 3, 0])
    expect(walk!.points[walk!.points.length - 1]).toEqual([0, 0, 0])
  })
})

/** The open U: (0,0,0) → (4,0,0) → (4,2,0) → (0,2,0) — both ends on x = 0,
 *  both leaving square to it. */
function uPath(): PathPolyline {
  const pts: Vec3[] = [
    [0, 0, 0],
    [4, 0, 0],
    [4, 2, 0],
    [0, 2, 0],
  ]
  const segments: PathSegment[] = []
  for (let i = 0; i < pts.length - 1; i++) segments.push({ a: pts[i], b: pts[i + 1], curve: null })
  return { segments, closed: false }
}

describe('followMeDrag — open path seam walk, both ends equally placed', () => {
  // The kernel (`from_follow_me_impl`, open path) starts at the end nearer the
  // profile when both ends qualify equally — both on the profile plane, or
  // both detached at the same plane distance — so the listing order of the
  // path cannot decide it (`follow_me_open_path_starts_from_the_end_the_profile_sits_at`
  // in op_specs.rs). The drag walk measures the stop from the same seam.
  it('walks from the end the profile sits at when both ends are on its plane', () => {
    const walk = seamWalk(uPath(), plane([0, 0, 0], [1, 0, 0]), [0, 1.9, 0.1])
    expect(walk!.points[0]).toEqual([0, 2, 0])
    expect(walk!.points[walk!.points.length - 1]).toEqual([0, 0, 0])
    expect(walk!.total).toBeCloseTo(10, 9)
  })

  it('walks from the end nearer the profile when both ends are detached equally', () => {
    const walk = seamWalk(uPath(), plane([-0.5, 0, 0], [1, 0, 0]), [-0.5, 1.9, 0.1])
    expect(walk!.points[0]).toEqual([0, 2, 0])
  })

  it('still walks from the first end when the profile sits there', () => {
    const walk = seamWalk(uPath(), plane([0, 0, 0], [1, 0, 0]), [0, 0.1, 0.1])
    expect(walk!.points[0]).toEqual([0, 0, 0])
  })

  it('a stop dragged 1 m from the profile end lands 1 m along the path from it', () => {
    const walk = seamWalk(uPath(), plane([0, 0, 0], [1, 0, 0]), [0, 1.9, 0.1])!
    const { arcLen } = nearestOnWalk(walk, [1, 2, 5], [0, 0, -1])
    expect(arcLen).toBeCloseTo(1, 6)
  })
})

describe('followMeDrag — closed path seam walk', () => {
  it('starts the lap at the point nearest the profile centroid and returns to it', () => {
    // A profile centroid near (0,0,0) (the plane touches that corner too, but
    // the seam approximation only consults the centroid, not the plane fold).
    const walk = seamWalk(squarePath(), plane([0, 0, 0], [1, 0, 0]), [0.01, 0.01, 0])
    expect(walk).not.toBeNull()
    expect(walk!.points[0]).toEqual(walk!.points[walk!.points.length - 1])
    // Nearest point to (0.01, 0.01, 0) on the square's boundary is (0.01, 0, 0)
    // — the projection onto the bottom edge, not the (0,0,0) corner itself.
    expect(walk!.points[0][0]).toBeCloseTo(0.01, 6)
    expect(walk!.points[0][1]).toBeCloseTo(0, 6)
    expect(walk!.total).toBeCloseTo(8, 9) // the whole 2x2 square's perimeter
  })

  it('leaves the seam ALONG +n, walking backward when the natural chord runs against it', () => {
    // Centroid near (2, 0, 0): the natural segment there runs (0,0,0)->(2,0,0),
    // i.e. +x. A plane normal of -x forces the walk backward from that point.
    const walk = seamWalk(squarePath(), plane([2, 0, 0], [-1, 0, 0]), [1.99, 0.01, 0])
    // Walking backward from near (2,0,0) means the very next point is (0,0,0).
    expect(walk!.points[1]).toEqual([0, 0, 0])
  })
})

describe('followMeDrag — nearestOnWalk', () => {
  it('maps a ray straight down onto a point on the path to that arc length', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])!
    // A ray from above, straight down, aimed at (1, 0, 0) — 1m along the first leg.
    const { point, arcLen } = nearestOnWalk(walk, [1, 0, 5], [0, 0, -1])
    expect(point[0]).toBeCloseTo(1, 6)
    expect(point[1]).toBeCloseTo(0, 6)
    expect(arcLen).toBeCloseTo(1, 6)
  })

  it('clamps to the nearer end when the ray aims past it', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])!
    const { arcLen } = nearestOnWalk(walk, [2, 10, 5], [0, 0, -1])
    expect(arcLen).toBeCloseTo(5, 6) // the far end (2,3,0)
  })

  it('finds the mid-run point on the SECOND leg, past the elbow', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])!
    const { point, arcLen } = nearestOnWalk(walk, [2, 1.5, 5], [0, 0, -1])
    expect(point).toEqual([2, 1.5, 0])
    expect(arcLen).toBeCloseTo(2 + 1.5, 6)
  })
})

describe('followMeDrag — subWalkTo / pointAtArcLength', () => {
  it('returns the seam alone at arc length 0', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])!
    expect(subWalkTo(walk, 0)).toEqual([[0, 0, 0]])
  })

  it('interpolates mid-segment and clamps beyond the total', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])!
    expect(pointAtArcLength(walk, 1)).toEqual([1, 0, 0])
    expect(pointAtArcLength(walk, 99)).toEqual([2, 3, 0])
    expect(pointAtArcLength(walk, -5)).toEqual([0, 0, 0])
  })

  it('a sub-walk to the full total reproduces every vertex', () => {
    const walk = seamWalk(lPath(), plane([0, 0, 0], [0, 1, 0]), [1, 1, 0])!
    expect(subWalkTo(walk, walk.total)).toEqual(walk.points)
  })
})

describe('followMeDrag — reverseWalk (K2 — direction-aware drag)', () => {
  it('keeps the seam in place but re-orients cumulative arc length the other way', () => {
    const walk = seamWalk(squarePath(), plane([0, 0, 0], [1, 0, 0]), [0.01, 0.01, 0])!
    const rev = reverseWalk(walk)
    expect(rev.points[0]).toEqual(walk.points[walk.points.length - 1])
    expect(rev.points[rev.points.length - 1]).toEqual(walk.points[0])
    expect(rev.total).toBeCloseTo(walk.total, 9)
    // A point `s` meters before the seam on the FORWARD walk (arc length
    // `total - s`) is `s` meters from the seam on the REVERSE walk — the
    // same physical point, reached the other way (float-close: the two
    // sides accumulate their arc lengths in opposite order).
    for (const s of [1, 3]) {
      const a = pointAtArcLength(rev, s)
      const b = pointAtArcLength(walk, walk.total - s)
      expect(a[0]).toBeCloseTo(b[0], 9)
      expect(a[1]).toBeCloseTo(b[1], 9)
      expect(a[2]).toBeCloseTo(b[2], 9)
    }
  })
})

// ---------------------------------------------------------------------------
// APP-SPEC (lane followme) — S-F5 / S-F9(b): the app computes the kernel's
// stop snap itself. `snapStopToCorner(walk, ring, stopLen)` returns the
// EFFECTIVE stop and the walk vertex index it snapped to (null = unchanged).
// Rule (ops.rs `miter_span_at`): span(corner) = largest outgoing-direction
// component of the profile ring carried onto the corner's bisector plane;
// a stop that lies PAST a corner (cut segment index >= 1), is not on a joint,
// and is within span of that corner becomes the corner. Stops before a corner
// and stops in the first leg never snap. A negative stop (closed path, the
// other way round) snaps on the reversed walk and keeps its sign.
// ---------------------------------------------------------------------------
import { snapStopToCorner } from './followMeDrag'

describe('followMeDrag — snapStopToCorner', () => {
  const sq = (hy: number, hz: number, x = 0): Vec3[] => [
    [x, -hy, -hz], [x, hy, -hz], [x, hy, hz], [x, -hy, hz],
  ]
  const centroid: Vec3 = [0, 0, 0]
  /** (0,0,0) -> (2,0,0) -> (2,2,0), seam at the start, corner at arc 2. */
  const l = () => seamWalk(
    { segments: [
      { a: [0, 0, 0], b: [2, 0, 0], curve: null },
      { a: [2, 0, 0], b: [2, 2, 0], curve: null },
    ], closed: false },
    plane([0, 0, 0], [1, 0, 0]),
    centroid,
  )!

  it('snaps a stop just past a 90 degree corner (span = half the profile) to the corner', () => {
    expect(snapStopToCorner(l(), sq(0.05, 0.05), 2.02)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.05, 0.05), 2.049)).toEqual({ stopLen: 2, corner: 1 })
  })

  it('leaves a stop beyond the span, short of the corner, or in the first leg unchanged', () => {
    for (const s of [2.06, 2.5, 1.98, 1.0, 0.02, 4.0]) {
      expect(snapStopToCorner(l(), sq(0.05, 0.05), s)).toEqual({ stopLen: s, corner: null })
    }
  })

  it('measures the span along the TURN, not the profile\'s widest side', () => {
    // 0.02 deep in the turn plane (y), 0.5 along z: span is 0.02.
    expect(snapStopToCorner(l(), sq(0.02, 0.5), 2.015)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.02, 0.5), 2.03)).toEqual({ stopLen: 2.03, corner: null })
    // ...and a profile wide in the turn plane reaches further.
    expect(snapStopToCorner(l(), sq(0.5, 0.02), 2.4)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.5, 0.02), 2.6)).toEqual({ stopLen: 2.6, corner: null })
  })

  it('scales the span with the turn: tan(turn / 2) of the half-width at a 45 degree bend', () => {
    const r = Math.SQRT1_2 * 2
    const walk = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [2, 0, 0], curve: null },
        { a: [2, 0, 0], b: [2 + r, r, 0], curve: null },
      ], closed: false },
      plane([0, 0, 0], [1, 0, 0]),
      centroid,
    )!
    // span = 0.05 * tan(22.5 degrees) = 0.0207
    expect(snapStopToCorner(walk, sq(0.05, 0.05), 2.015)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(walk, sq(0.05, 0.05), 2.03)).toEqual({ stopLen: 2.03, corner: null })
  })

  it('has no span at a straight joint', () => {
    const walk = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [2, 0, 0], curve: null },
        { a: [2, 0, 0], b: [4, 0, 0], curve: null },
      ], closed: false },
      plane([0, 0, 0], [1, 0, 0]),
      centroid,
    )!
    expect(snapStopToCorner(walk, sq(0.05, 0.05), 2.01)).toEqual({ stopLen: 2.01, corner: null })
  })

  it('snaps at a later corner, and only that one', () => {
    // (0,0,0) -> (2,0,0) -> (2,2,0) -> (0,2,0): corners at arc 2 and 4.
    const walk = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [2, 0, 0], curve: null },
        { a: [2, 0, 0], b: [2, 2, 0], curve: null },
        { a: [2, 2, 0], b: [0, 2, 0], curve: null },
      ], closed: false },
      plane([0, 0, 0], [1, 0, 0]),
      centroid,
    )!
    expect(snapStopToCorner(walk, sq(0.05, 0.05), 4.03)).toEqual({ stopLen: 4, corner: 2 })
    expect(snapStopToCorner(walk, sq(0.05, 0.05), 3.97)).toEqual({ stopLen: 3.97, corner: null })
    expect(snapStopToCorner(walk, sq(0.05, 0.05), 2.03)).toEqual({ stopLen: 2, corner: 1 })
  })

  it('snaps a negative stop on a closed path on the reversed walk and keeps the sign', () => {
    // 4 x 4 square, seam mid-bottom (2,0,0): forward corner at +2 is (4,0,0),
    // reverse corner at -2 is (0,0,0).
    const closed = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [4, 0, 0], curve: null },
        { a: [4, 0, 0], b: [4, 4, 0], curve: null },
        { a: [4, 4, 0], b: [0, 4, 0], curve: null },
        { a: [0, 4, 0], b: [0, 0, 0], curve: null },
      ], closed: true },
      plane([2, 0, 0], [1, 0, 0]),
      [2, 0, 0],
    )!
    const ring = sq(0.05, 0.05, 2)
    expect(snapStopToCorner(closed, ring, 2.03)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(closed, ring, -2.03)).toEqual({ stopLen: -2, corner: 1 })
    expect(snapStopToCorner(closed, ring, -2.2)).toEqual({ stopLen: -2.2, corner: null })
  })
})

describe('followMeDrag — snapStopToCorner, AUDFIX-SPEC (AUD-1, AUD-2)', () => {
  const sq = (hy: number, hz: number, x = 0): Vec3[] => [
    [x, -hy, -hz], [x, hy, -hz], [x, hy, hz], [x, -hy, hz],
  ]
  const l = () => seamWalk(
    { segments: [
      { a: [0, 0, 0], b: [2, 0, 0], curve: null },
      { a: [2, 0, 0], b: [2, 2, 0], curve: null },
    ], closed: false },
    plane([0, 0, 0], [1, 0, 0]),
    [0, 0, 0],
  )!

  it('snaps a stop at exactly the span, and within 0.01 mm past it (the kernel slack)', () => {
    const span = 0.05
    for (const s of [2 + span, 2 + span + 5e-6, 2 + span - 5e-6]) {
      expect(snapStopToCorner(l(), sq(0.05, 0.05), s)).toEqual({ stopLen: 2, corner: 1 })
    }
    // Well past the slack it stays put.
    expect(snapStopToCorner(l(), sq(0.05, 0.05), 2 + span + 1e-4).corner).toBeNull()
  })

  it('snaps a stop just past the wrap corner of a closed path, both ways', () => {
    // 4 x 4 square, seam (2,0,0): corners at 2, 6, 10 and the wrap corner (0,0,0) at 14.
    const closed = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [4, 0, 0], curve: null },
        { a: [4, 0, 0], b: [4, 4, 0], curve: null },
        { a: [4, 4, 0], b: [0, 4, 0], curve: null },
        { a: [0, 4, 0], b: [0, 0, 0], curve: null },
      ], closed: true },
      plane([2, 0, 0], [1, 0, 0]),
      [2, 0, 0],
    )!
    const ring = sq(0.05, 0.05, 2)
    expect(snapStopToCorner(closed, ring, 14.03).stopLen).toBeCloseTo(14, 9)
    expect(snapStopToCorner(closed, ring, 14.03).corner).not.toBeNull()
    expect(snapStopToCorner(closed, ring, -14.03).stopLen).toBeCloseTo(-14, 9)
    expect(snapStopToCorner(closed, ring, -14.03).corner).not.toBeNull()
  })
})

// ---------------------------------------------------------------------------
// REVFIX-SPEC (lane followme) — review survivors snap-sonnet-1, snap-haiku-1
// and snap-haiku-3.
//
// ASSUMED SIGNATURE (new, optional trailing parameter object on both):
//   snapStopToCorner(walk, ring, stopLen, opts?: { twist?: number; endScale?: number })
//   miterSpanAt(points, corner, ring, opts?: { twist?: number; endScale?: number })
// `twist` is the sweep's total twist in radians and `endScale` the end
// profile's scale relative to the start, exactly the kernel's SweepOptions
// (defaults 0 and 1, so every existing call is unchanged). The span must
// count the ring at the corner the way the kernel will: scaled by the
// station factor there and turned by the twist there. Numbers below follow
// the kernel's twist/scale interpolation by arc length (corner at half the
// 4-long path gets half the twist and a scale of 1 + (endScale - 1) / 2).
// ---------------------------------------------------------------------------
import { miterSpanAt } from './followMeDrag'

describe('followMeDrag — snap span with twist and end scale (REVFIX-SPEC)', () => {
  const sq = (h: number, x = 0): Vec3[] => [
    [x, -h, -h], [x, h, -h], [x, h, h], [x, -h, h],
  ]
  /** (0,0,0) -> (2,0,0) -> (2,2,0): corner at arc 2 of 4. */
  const l = () => seamWalk(
    { segments: [
      { a: [0, 0, 0], b: [2, 0, 0], curve: null },
      { a: [2, 0, 0], b: [2, 2, 0], curve: null },
    ], closed: false },
    plane([0, 0, 0], [1, 0, 0]),
    [0, 0, 0],
  )!

  it('an end scale above 1 widens the span (snap-sonnet-1)', () => {
    // Unscaled span 0.05; at the corner the ring is 2x, so the span is 0.1.
    const o = { endScale: 3 }
    expect(snapStopToCorner(l(), sq(0.05), 2.06, o)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.05), 2.09, o)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.05), 2.2, o)).toEqual({ stopLen: 2.2, corner: null })
  })

  it('leaves the span alone at end scale 1 and no twist', () => {
    expect(snapStopToCorner(l(), sq(0.05), 2.06, { twist: 0, endScale: 1 }))
      .toEqual({ stopLen: 2.06, corner: null })
    expect(miterSpanAt(l().points, 1, sq(0.05), { twist: 0, endScale: 1 }))
      .toBeCloseTo(miterSpanAt(l().points, 1, sq(0.05)), 12)
  })

  it('a twist turns the corner ring, so a square reaches farther than half its side (snap-haiku-1)', () => {
    // The kernel spreads the twist over the path CUT at the stop, so the
    // corner ring is turned by twist * 2 / stop. Kernel probe (twist 1.5,
    // L of legs 2 and 2, 0.1 square): stops up to ~2.054 end at the corner
    // (reach ~0.0554), 2.056 and beyond build past it unsnapped. An untwisted
    // span (0.05) would not snap 2.053; a twist taken from the full path
    // (reach 0.0707) would wrongly snap 2.06 and 2.065.
    const o = { twist: 1.5 }
    expect(snapStopToCorner(l(), sq(0.05), 2.04, o)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.05), 2.053, o)).toEqual({ stopLen: 2, corner: 1 })
    expect(snapStopToCorner(l(), sq(0.05), 2.058, o)).toEqual({ stopLen: 2.058, corner: null })
    expect(snapStopToCorner(l(), sq(0.05), 2.06, o)).toEqual({ stopLen: 2.06, corner: null })
    expect(snapStopToCorner(l(), sq(0.05), 2.065, o)).toEqual({ stopLen: 2.065, corner: null })
    expect(snapStopToCorner(l(), sq(0.05), 2.08, o)).toEqual({ stopLen: 2.08, corner: null })
    // The full-path span (the path the sweep is generated over) is wider.
    expect(miterSpanAt(l().points, 1, sq(0.05), o)).toBeGreaterThan(0.05 * 1.3)
  })
})

describe('followMeDrag — snap merge tolerance matches the kernel POINT_MERGE (snap-haiku-3)', () => {
  const sq = (h: number, x = 0): Vec3[] => [
    [x, -h, -h], [x, h, -h], [x, h, h], [x, -h, h],
  ]

  it('snaps back to the corner for a stop 0.5 um before a joint of a short leg', () => {
    // Leg 1 is 0.03 long, shorter than the 0.05 span: the kernel's merge is
    // 1e-9, so a stop 5e-7 short of the joint is not "on" it and snaps to
    // the corner at arc 2.
    const walk = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [2, 0, 0], curve: null },
        { a: [2, 0, 0], b: [2, 0.03, 0], curve: null },
        { a: [2, 0.03, 0], b: [0, 0.03, 0], curve: null },
      ], closed: false },
      plane([0, 0, 0], [1, 0, 0]),
      [0, 0, 0],
    )!
    expect(snapStopToCorner(walk, sq(0.05), 2.03 - 5e-7)).toEqual({ stopLen: 2, corner: 1 })
  })

  it('leaves a stop just short of the full perimeter of a closed path alone when the closing leg is long', () => {
    // A closing leg shorter than the span cannot be built at all (the kernel
    // refuses it as path_too_tight at every stop), so the window is only
    // reachable with a long closing leg. Kernel probe on this 4 x 4 square
    // (seam (2,0,0)): stops at total - 5e-7 and total - 1e-10 build as
    // stated, with no snap to the last corner; the stop at 14.03 snaps.
    const closed = seamWalk(
      { segments: [
        { a: [0, 0, 0], b: [4, 0, 0], curve: null },
        { a: [4, 0, 0], b: [4, 4, 0], curve: null },
        { a: [4, 4, 0], b: [0, 4, 0], curve: null },
        { a: [0, 4, 0], b: [0, 0, 0], curve: null },
      ], closed: true },
      plane([2, 0, 0], [1, 0, 0]),
      [2, 0, 0],
    )!
    const ring = sq(0.05, 2)
    for (const s of [closed.total - 5e-7, closed.total - 1e-10]) {
      expect(snapStopToCorner(closed, ring, s)).toEqual({ stopLen: s, corner: null })
    }
    expect(snapStopToCorner(closed, ring, 14.03).corner).not.toBeNull()
  })
})
