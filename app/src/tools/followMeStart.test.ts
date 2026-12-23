/**
 * followMeStart specs — the app-side mirror of Follow Me's start rule.
 *
 * These pin the property that matters most: the cue must never say "legal
 * here" where the kernel refuses. So every affirmative case is a placement the
 * kernel's own scan in `Object::from_follow_me` accepts, every refusal case is
 * one it rejects, and the four-valued contract (no `'ok'` on an f32 face loop,
 * `'unknown'` inside the slop band, `'orient'` where auto-orientation now
 * folds a placement the kernel used to refuse outright) is pinned explicitly.
 *
 * The end-to-end cross-check against the REAL kernel — the same lathe scene,
 * driven with real pointer input, wrong placement warned about and right
 * placement swept — lives in `app/e2e/follow-me-start-cue.spec.ts`.
 */
import { describe, it, expect } from 'vitest'
import {
  evaluateStart,
  chainPath,
  refusalGuidance,
  orientGuidance,
  type PathPolyline,
  type PathSegment,
  type PlaneDef,
  type Vec3,
} from './followMeStart'

const GROUND_NORMAL: Vec3 = [0, 0, 1]

/** A drawn circle path: `n` facets on the ground plane about the origin, every
 *  segment attributed to one analytic curve — exactly what CircleTool stamps. */
function circlePath(radius = 1, n = 24, center: Vec3 = [0, 0, 0]): PathPolyline {
  const at = (k: number): Vec3 => {
    const a = (k * 2 * Math.PI) / n
    return [center[0] + radius * Math.cos(a), center[1] + radius * Math.sin(a), center[2]]
  }
  const segments: PathSegment[] = []
  for (let k = 0; k < n; k++) {
    segments.push({ a: at(k), b: at((k + 1) % n), curve: { center, radius } })
  }
  return { segments, closed: true, exact: true }
}

/** A closed rectangle of plain segments on the ground. */
function rectPath(exact = true): PathPolyline {
  const pts: Vec3[] = [
    [0, 0, 0],
    [2, 0, 0],
    [2, 1, 0],
    [0, 1, 0],
  ]
  const segments: PathSegment[] = pts.map((p, i) => ({
    a: p,
    b: pts[(i + 1) % pts.length],
    curve: null,
  }))
  return { segments, closed: true, exact }
}

/** The open L the Line tool draws: (0,0,0) → (0,2,0) → (2,2,0). */
function lPath(): PathPolyline {
  return {
    segments: [
      { a: [0, 0, 0], b: [0, 2, 0], curve: null },
      { a: [0, 2, 0], b: [2, 2, 0], curve: null },
    ],
    closed: false,
    exact: true,
  }
}

function plane(point: Vec3, normal: Vec3): PlaneDef {
  return { point, normal }
}

describe('followMeStart — circle path', () => {
  it('accepts a RADIAL profile plane: normal in the circle plane, passing through the centre', () => {
    // The lathe placement: the profile stands on the y = 0 plane, which
    // contains the circle's axis. This is the whole legal family.
    expect(evaluateStart(circlePath(), plane([0, 0, 0], [0, 1, 0]))).toEqual({ kind: 'ok' })
    expect(evaluateStart(circlePath(), plane([0, 0, 0], [1, 0, 0]))).toEqual({ kind: 'ok' })
  })

  it('accepts a radial plane at an arbitrary angle, not only the axis-aligned ones', () => {
    const a = 0.37
    const n: Vec3 = [Math.cos(a), Math.sin(a), 0]
    expect(evaluateStart(circlePath(), plane([0, 0, 0], n))).toEqual({ kind: 'ok' })
  })

  it('informs (not warns) about a profile lying FLAT on the circle plane — auto-orientation folds it up', () => {
    // Used to be the decisive "not radial" refusal; the kernel now folds a
    // flat profile up into the lathe instead of refusing (design §2c), so
    // the cue is informational, not a red warning.
    expect(evaluateStart(circlePath(), plane([0, 0, 0], GROUND_NORMAL))).toEqual({ kind: 'orient' })
  })

  it('informs about an upright profile whose plane MISSES the circle centre — the fold recentres it', () => {
    // Correctly oriented, but offset — the placement a user lands on when the
    // quadrant snap was not taken. Auto-orientation's off-center slide (the
    // "already perpendicular" branch of `orient_profile_to_path`) recentres
    // it instead of refusing.
    expect(evaluateStart(circlePath(), plane([0, 0.3, 0], [0, 1, 0]))).toEqual({ kind: 'orient' })
  })

  it('accepts a joint shared by two SEPARATELY drawn arcs of one circle', () => {
    // The kernel's `same_curve` compares CurveGeom, not chain identity, so two
    // arcs of one circle meeting end to end are a smooth joint it can seam on.
    // Comparing chain ids instead would call that joint a corner and refuse a
    // placement the kernel accepts — which is why the mirror compares geometry.
    const path = circlePath()
    const twoArcs: PathPolyline = {
      ...path,
      // Distinct chain records, identical analytic circle: only an
      // identity-based test would see corners here.
      segments: path.segments.map((s) => ({ ...s, curve: { ...s.curve! } })),
    }
    expect(evaluateStart(twoArcs, plane([0, 0, 0], [0, 1, 0]))).toEqual({ kind: 'ok' })
  })
})

describe('followMeStart — closed polyline path (the rectangle)', () => {
  it('accepts a profile square to a side and crossing its INTERIOR', () => {
    expect(evaluateStart(rectPath(), plane([1, 0, 0], [1, 0, 0]))).toEqual({ kind: 'ok' })
  })

  it('is unknown at a corner without the profile geometry to run the fold test on', () => {
    // Without a `profileRing`, a corner placement can never be blessed OR
    // warned about — it takes the actual profile extent to judge (design
    // §2b), which is the whole point of the optional third argument.
    expect(evaluateStart(rectPath(), plane([0, 0, 0], [1, 0, 0]))).toEqual({ kind: 'unknown' })
  })

  it('accepts a corner seam whose profile sits entirely BEYOND the corner (design §2b)', () => {
    // Corner (0,0,0): the perpendicular flank is (0,0,0)->(2,0,0) (+x); the
    // OTHER flank arrives from (0,1,0), so "beyond the corner" is y <= 0. This
    // profile (y in [-0.5, -0.1]) sits fully on the legal side — the mitered
    // picture-frame band the kernel's own spec builds.
    const ring: Vec3[] = [
      [0, -0.5, -0.2],
      [0, -0.1, -0.2],
      [0, -0.1, 0.2],
      [0, -0.5, 0.2],
    ]
    expect(evaluateStart(rectPath(), plane([0, 0, 0], [1, 0, 0]), ring)).toEqual({ kind: 'ok' })
  })

  it('refuses a corner seam whose profile hangs back over the incoming flank', () => {
    // Same corner, but the profile straddles it (y in [-0.2, 0.2]) — part of
    // it hangs back over the arriving flank (y > 0 there), the fold the
    // kernel's advance check refuses as PathTooTight.
    const ring: Vec3[] = [
      [0, -0.2, -0.2],
      [0, 0.2, -0.2],
      [0, 0.2, 0.2],
      [0, -0.2, 0.2],
    ]
    expect(evaluateStart(rectPath(), plane([0, 0, 0], [1, 0, 0]), ring)).toEqual({
      kind: 'refused',
      reason: 'corner-overhang',
    })
    expect(refusalGuidance('corner-overhang')).toContain('corner')
  })

  it('orientGuidance is informational — no "refused" vocabulary', () => {
    const copy = orientGuidance()
    expect(copy.toLowerCase()).not.toContain('refus')
    expect(copy.toLowerCase()).toContain('upright')
  })

  it('informs (not warns) about a profile square to nothing — auto-orientation folds it upright', () => {
    // Used to be the decisive "not square" refusal; the kernel now folds a
    // profile square to nothing into a legal placement (design §2c) — see
    // `follow_me_auto_orients_a_flat_profile_around_a_frame` in op_specs.rs.
    const d = Math.SQRT1_2
    expect(evaluateStart(rectPath(), plane([1, 0.5, 0], [d, d, 0]))).toEqual({ kind: 'orient' })
  })

  it('refuses a profile square to the path but not touching it', () => {
    expect(evaluateStart(rectPath(), plane([5, 0, 0], [1, 0, 0]))).toEqual({
      kind: 'refused',
      reason: 'detached',
    })
  })
})

describe('followMeStart — open path', () => {
  it('accepts a profile through an END, square to that end segment (attached, not carried)', () => {
    expect(evaluateStart(lPath(), plane([0, 0, 0], [0, 1, 0]))).toEqual({
      kind: 'ok',
      carried: false,
    })
    expect(evaluateStart(lPath(), plane([2, 2, 0], [1, 0, 0]))).toEqual({
      kind: 'ok',
      carried: false,
    })
  })

  it('accepts (CARRIED) a profile square to an end segment but sitting somewhere else on it', () => {
    // Design §2a: a perpendicular-but-detached open end is no longer a
    // refusal — the path is carried rigidly to the profile. `carried: true`
    // is how the tool knows to say so, rather than implying the path itself
    // passes through here.
    expect(evaluateStart(lPath(), plane([0, 2, 0], [0, 1, 0]))).toEqual({
      kind: 'ok',
      carried: true,
    })
  })

  it('informs (not warns) about a profile square to neither end — auto-orientation folds it onto the nearer one', () => {
    // Used to be the decisive "not square" refusal; the kernel now folds the
    // profile onto whichever end it's nearest and retries (design §2c) — see
    // `follow_me_auto_orient_hinges_at_a_touching_flap` in op_specs.rs.
    expect(evaluateStart(lPath(), plane([0, 0, 0], [0, 0, 1]))).toEqual({ kind: 'orient' })
  })
})

describe('followMeStart — same-curve tolerance matches the kernel exactly', () => {
  it('measures centre agreement as a BALL, not a per-axis box', () => {
    // The kernel's `same_curve` compares centres with `Point3::approx_eq`,
    // which is Euclidean: `(a - b).length_squared() <= POINT_MERGE²`. A
    // per-axis comparison would be a cube of half-width POINT_MERGE, and the
    // cube's corners stick out of the ball — so a joint offset diagonally by
    // 6e-10 per axis (1.04e-9 away) would read as "same curve" here while the
    // kernel refused it, and the cue would say `ok` for a placement the sweep
    // then rejects with PathDetachedFromProfile.
    const e = 6e-10
    const path: PathPolyline = {
      segments: [
        { a: [0, 0, -1], b: [0, 0, 0], curve: { center: [0, 0, 0], radius: 1 } },
        { a: [0, 0, 0], b: [0, 0, 1], curve: { center: [e, e, e], radius: 1 } },
        { a: [0, 0, 1], b: [5, 0, 0], curve: null },
        { a: [5, 0, 0], b: [0, 0, -1], curve: null },
      ],
      closed: true,
      exact: true,
    }
    // Each axis offset is inside POINT_MERGE, so a per-axis test would call
    // this a facet joint and bless it. The kernel does not, so neither do we.
    expect(Math.abs(e)).toBeLessThanOrEqual(1e-9)
    expect(Math.hypot(e, e, e)).toBeGreaterThan(1e-9)
    expect(evaluateStart(path, plane([0, 0, 0], [0, 0, 1]))).not.toEqual({ kind: 'ok' })
  })

  it('still accepts a joint whose centres agree within the ball', () => {
    // The same construction with the offset small enough to be inside the
    // kernel's ball — this one the kernel does seam, so `ok` is correct.
    const e = 4e-10 // hypot = 6.9e-10 < 1e-9
    const path: PathPolyline = {
      segments: [
        { a: [0, 0, -1], b: [0, 0, 0], curve: { center: [0, 0, 0], radius: 1 } },
        { a: [0, 0, 0], b: [0, 0, 1], curve: { center: [e, e, e], radius: 1 } },
        { a: [0, 0, 1], b: [5, 0, 0], curve: null },
        { a: [5, 0, 0], b: [0, 0, -1], curve: null },
      ],
      closed: true,
      exact: true,
    }
    expect(Math.hypot(e, e, e)).toBeLessThan(1e-9)
    expect(evaluateStart(path, plane([0, 0, 0], [0, 0, 1]))).toEqual({ kind: 'ok' })
  })
})

describe('followMeStart — what it refuses to claim', () => {
  it('never returns ok for an f32 face loop, however right the placement is', () => {
    // face_boundary crosses the WASM boundary as f32, ~7 orders coarser than
    // the kernel's 1e-9 tolerances, so an affirmative verdict would be a
    // guess. The same placement on an f64 sketch-edge path IS ok.
    const placement = plane([1, 0, 0], [1, 0, 0])
    expect(evaluateStart(rectPath(true), placement)).toEqual({ kind: 'ok' })
    expect(evaluateStart(rectPath(false), placement)).toEqual({ kind: 'unknown' })
  })

  it('still warns about a decisively wrong placement on an f32 face loop', () => {
    // The corner fold test needs no kernel-exact precision to decisively
    // refuse — it runs on the SLOP band regardless of `path.exact` — so an
    // f32 face loop still earns a `refused` here, even though it could never
    // earn the `ok` a legal corner seam gets.
    const ring: Vec3[] = [
      [0, -0.2, -0.2],
      [0, 0.2, -0.2],
      [0, 0.2, 0.2],
      [0, -0.2, 0.2],
    ]
    expect(evaluateStart(rectPath(false), plane([0, 0, 0], [1, 0, 0]), ring)).toEqual({
      kind: 'refused',
      reason: 'corner-overhang',
    })
    // Square to nothing is 'orient' now (auto-orientation), not a refusal —
    // even on an f32 face loop, which never earns the affirmative 'ok'.
    const d = Math.SQRT1_2
    expect(evaluateStart(rectPath(false), plane([1, 0.5, 0], [d, d, 0]))).toEqual({ kind: 'orient' })
  })

  it('says unknown, not refused, for a placement inside the slop band', () => {
    // Tilted by 1e-6 rad: the kernel refuses this (its tolerance is 1e-9), but
    // it is far too close to call from the app side, so nothing is claimed.
    const e = 1e-6
    const n: Vec3 = [0, Math.cos(e), Math.sin(e)]
    expect(evaluateStart(circlePath(), plane([0, 0, 0], n))).toEqual({ kind: 'unknown' })
  })

  it('says unknown when there is no path at all', () => {
    expect(evaluateStart({ segments: [], closed: true, exact: true }, plane([0, 0, 0], [0, 1, 0])))
      .toEqual({ kind: 'unknown' })
  })
})

describe('followMeStart — chainPath', () => {
  it('recognises a closed loop and an open chain', () => {
    expect(chainPath(rectPath().segments)?.closed).toBe(true)
    expect(chainPath(lPath().segments)?.closed).toBe(false)
    expect(chainPath(circlePath().segments)?.closed).toBe(true)
  })

  it('ORIENTS the walk, so every joint is the start of exactly one segment', () => {
    // A sketch edge stores its endpoints in whatever direction it was drawn,
    // and `sketch_edge_endpoints` reports them verbatim. Two arcs that each
    // END at a shared snapped point therefore have that joint as the `b` of
    // BOTH — and the kernel never sees that, because `chain_sketch_edges`
    // walks and reorients first. Without this walk the facet-joint seam test
    // (which, like the kernel, only looks at a segment's START) would miss
    // that vertex on both sides and call a legal lathe start `detached`.
    const backwards: PathSegment[] = rectPath().segments.map((seg, i) =>
      i % 2 === 0 ? seg : { ...seg, a: seg.b, b: seg.a },
    )
    const chained = chainPath(backwards)
    expect(chained).not.toBeNull()
    const { segments } = chained!
    for (let k = 0; k < segments.length; k++) {
      expect(segments[k].b).toEqual(segments[(k + 1) % segments.length].a)
    }
  })

  it('reads the same verdict whichever way the edges happened to be drawn', () => {
    // The end-to-end statement of the bug above: a mis-oriented circle path
    // must not change what the cue says about a placement the kernel accepts.
    const forward = circlePath()
    const scrambled = chainPath(
      forward.segments.map((seg, i) => (i % 3 === 0 ? { ...seg, a: seg.b, b: seg.a } : seg)),
    )
    expect(scrambled).not.toBeNull()
    const p = plane([0, 0, 0], [0, 1, 0])
    expect(evaluateStart({ ...scrambled!, exact: true }, p)).toEqual(
      evaluateStart(forward, p),
    )
    expect(evaluateStart({ ...scrambled!, exact: true }, p)).toEqual({ kind: 'ok' })
  })

  it('rejects a branching path (the kernel refuses it as PathBranches)', () => {
    const segments: PathSegment[] = [
      { a: [0, 0, 0], b: [1, 0, 0], curve: null },
      { a: [1, 0, 0], b: [2, 0, 0], curve: null },
      { a: [1, 0, 0], b: [1, 1, 0], curve: null },
    ]
    expect(chainPath(segments)).toBeNull()
  })

  it('rejects two disjoint loops (the kernel refuses them as PathDisconnected)', () => {
    const shift = (p: Vec3): Vec3 => [p[0] + 10, p[1], p[2]]
    const a = rectPath().segments
    const b = a.map((s) => ({ ...s, a: shift(s.a), b: shift(s.b) }))
    expect(chainPath(a)?.closed).toBe(true)
    expect(chainPath([...a, ...b])).toBeNull()
  })

  it('rejects an empty path', () => {
    expect(chainPath([])).toBeNull()
  })
})

describe('followMeStart — a rebate profile inside the loop at a corner (#75)', () => {
  // The board's top face, 0.34 x 0.20, as the path; a 6 mm square profile on
  // the end plane (x = 0) or side plane (y = 0) through a corner, hanging over
  // the board — inside the loop. The kernel carries it onto the corner's miter
  // plane and sweeps it like the mid-edge placement (ops.rs "a corner profile
  // hanging inside the loop"; `follow_me_rebate_profile_at_any_corner_sweeps_
  // like_mid_edge` in op_specs.rs), so the cue must not call it a fold.
  const L = 0.34
  const W = 0.2
  const A = 0.006

  /** The board's rim as a closed path, optionally with STRAIGHT vertices (an
   *  imprint ending on the rim leaves one), and optionally as the f32 face
   *  loop `face_boundary` hands over. */
  function boardPath(opts: { straight?: Vec3[]; exact?: boolean } = {}): PathPolyline {
    const exact = opts.exact ?? true
    const f = (p: Vec3): Vec3 => (exact ? p : [Math.fround(p[0]), Math.fround(p[1]), Math.fround(p[2])])
    const corners: Vec3[] = [
      [0, 0, 0],
      [L, 0, 0],
      [L, W, 0],
      [0, W, 0],
    ]
    const pts: Vec3[] = []
    for (let i = 0; i < 4; i++) {
      const a = corners[i]
      const b = corners[(i + 1) % 4]
      pts.push(a)
      const onSide = (opts.straight ?? []).filter((p) => {
        const ab = [b[0] - a[0], b[1] - a[1]]
        const ap = [p[0] - a[0], p[1] - a[1]]
        const cr = ab[0] * ap[1] - ab[1] * ap[0]
        const t = (ab[0] * ap[0] + ab[1] * ap[1]) / (ab[0] * ab[0] + ab[1] * ab[1])
        return Math.abs(cr) < 1e-12 && t > 0 && t < 1
      })
      onSide.sort(
        (p, q) => Math.hypot(p[0] - a[0], p[1] - a[1]) - Math.hypot(q[0] - a[0], q[1] - a[1]),
      )
      pts.push(...onSide)
    }
    const segments: PathSegment[] = pts.map((p, i) => ({
      a: f(p),
      b: f(pts[(i + 1) % pts.length]),
      curve: null,
    }))
    return { segments, closed: true, exact }
  }

  /** A `w`-wide, 6 mm deep square profile at corner `c`, on the plane square
   *  to `normal`, reaching `w` from `c` along `inward` and down -z. */
  function rebate(c: Vec3, inward: Vec3, w = A): Vec3[] {
    const at = (s: number, z: number): Vec3 => [c[0] + inward[0] * s, c[1] + inward[1] * s, c[2] + z]
    return [at(0, 0), at(w, 0), at(w, -A), at(0, -A)]
  }

  /** Every top corner, both square planes: (corner, plane normal, inward). */
  const placements: [Vec3, Vec3, Vec3][] = [
    [[0, 0, 0], [1, 0, 0], [0, 1, 0]],
    [[0, 0, 0], [0, 1, 0], [1, 0, 0]],
    [[L, 0, 0], [1, 0, 0], [0, 1, 0]],
    [[L, 0, 0], [0, 1, 0], [-1, 0, 0]],
    [[L, W, 0], [1, 0, 0], [0, -1, 0]],
    [[L, W, 0], [0, 1, 0], [-1, 0, 0]],
    [[0, W, 0], [1, 0, 0], [0, -1, 0]],
    [[0, W, 0], [0, 1, 0], [1, 0, 0]],
  ]

  it('accepts the inside-the-loop profile at every corner, on either plane', () => {
    for (const [c, n, inward] of placements) {
      expect(evaluateStart(boardPath(), plane(c, n), rebate(c, inward))).toEqual({ kind: 'ok' })
    }
  })

  it('never warns about it on the f32 face loop a face path arrives as', () => {
    // The playtest's false warning: the hover said "hangs back over the
    // corner" for a profile the click then swept. On a face loop no `ok` can
    // be claimed, but no refusal either.
    for (const [c, n, inward] of placements) {
      const ring = rebate(c, inward).map((p): Vec3 => [Math.fround(p[0]), Math.fround(p[1]), Math.fround(p[2])])
      expect(evaluateStart(boardPath({ exact: false }), plane(c, n), ring)).toEqual({ kind: 'unknown' })
    }
  })

  it('reads a straight rim vertex as no corner (an imprint on the end face leaves one)', () => {
    // After a 6 mm square is imprinted on the x = 0 end face at y 0..0.006
    // or 0.194..0.2, the top face's rim gains a vertex 6 mm from the corner
    // where it runs straight on. The kernel sweeps through it; so does the cue.
    for (const straight of [[[0, A, 0]], [[0, W - A, 0]], [[0, A, 0], [0, W - A, 0], [L, A, 0]]] as Vec3[][]) {
      for (const [c, n, inward] of placements) {
        expect(evaluateStart(boardPath({ straight }), plane(c, n), rebate(c, inward))).toEqual({ kind: 'ok' })
        expect(
          evaluateStart(boardPath({ straight, exact: false }), plane(c, n), rebate(c, inward)).kind,
        ).not.toBe('refused')
      }
    }
  })

  it('does not bless a profile too wide for the loop, nor misname its refusal', () => {
    // Half the short side or wider: the kernel refuses ProfileTooWideForCorner.
    // That is not the straddle the hover copy describes, so the cue stays
    // silent rather than say "ok" or the wrong thing — with or without a
    // straight rim vertex.
    for (const straight of [[], [[0, A, 0]]] as Vec3[][]) {
      for (const w of [W / 2, W / 2 + 0.01, 0.15]) {
        const c: Vec3 = [0, 0, 0]
        const v = evaluateStart(boardPath({ straight }), plane(c, [1, 0, 0]), rebate(c, [0, 1, 0], w))
        expect(v).toEqual({ kind: 'unknown' })
      }
      // A hair narrower sweeps.
      const c: Vec3 = [0, 0, 0]
      expect(
        evaluateStart(boardPath({ straight }), plane(c, [1, 0, 0]), rebate(c, [0, 1, 0], W / 2 - 0.001)),
      ).toEqual({ kind: 'ok' })
    }
  })

  it('still refuses a profile straddling the corner, straight rim vertices or not', () => {
    const c: Vec3 = [0, 0, 0]
    const ring: Vec3[] = [
      [0, -0.003, 0],
      [0, 0.003, 0],
      [0, 0.003, -A],
      [0, -0.003, -A],
    ]
    for (const straight of [[], [[0, A, 0]], [[0.003, 0, 0]]] as Vec3[][]) {
      expect(evaluateStart(boardPath({ straight }), plane(c, [1, 0, 0]), ring)).toEqual({
        kind: 'refused',
        reason: 'corner-overhang',
      })
    }
  })
})

describe('followMeStart — a corner seam where a drawn arc meets a straight', () => {
  // The closed D from `follow_me_closed_path_seams_at_a_corner_square_to_an_arc_end`
  // (op_specs.rs): a 120° arc of radius 2 in 12 attributed facets, closed by
  // its plain chord. A profile on the radial plane at either arc end is square
  // to the arc's tangent there and touches the corner the arc makes with the
  // chord — a corner seam the kernel sweeps.
  const END = (2 * Math.PI) / 3
  function dPath(): PathPolyline {
    const at = (i: number): Vec3 => {
      const t = (END * i) / 12
      return [2 * Math.cos(t), 2 * Math.sin(t), 0]
    }
    const segments: PathSegment[] = []
    for (let i = 0; i < 12; i++) {
      segments.push({ a: at(i), b: at(i + 1), curve: { center: [0, 0, 0], radius: 2 } })
    }
    segments.push({ a: at(12), b: at(0), curve: null })
    const c = chainPath(segments)!
    return { ...c, exact: true }
  }
  /** `corner_radial_profile`: radial extent [r0, r1], z in [0, 0.1]. */
  function radial(a: number, r0: number, r1: number): { plane: PlaneDef; ring: Vec3[] } {
    const [c, s] = [Math.cos(a), Math.sin(a)]
    const at = (r: number, z: number): Vec3 => [r * c, r * s, z]
    return {
      plane: plane(at(r0, 0), [-s, c, 0]),
      ring: [at(r0, 0), at(r0, 0.1), at(r1, 0.1), at(r1, 0)],
    }
  }

  it('never calls a placement the kernel sweeps "refused"', () => {
    for (const a of [0, END]) {
      for (const [r0, r1] of [
        [2.05, 2.2],
        [1.85, 1.95],
      ]) {
        const { plane: p, ring } = radial(a, r0, r1)
        const v = evaluateStart(dPath(), p, ring)
        expect(v.kind, `angle ${a}, r ${r0}..${r1}: ${JSON.stringify(v)}`).not.toBe('refused')
        expect(v.kind).not.toBe('orient')
      }
    }
  })

  it('never names detachment for a profile that touches the arc-end corner', () => {
    // The kernel refuses these for the corner itself — ProfileTooWideForCorner
    // (too deep inside) and PathTooTight (straddling) — not for detachment.
    for (const a of [0, END]) {
      for (const [r0, r1] of [
        [1.8, 1.95],
        [1.9, 2.1],
      ]) {
        const { plane: p, ring } = radial(a, r0, r1)
        expect(evaluateStart(dPath(), p, ring)).not.toEqual({ kind: 'refused', reason: 'detached' })
      }
    }
  })
})

// ---------------------------------------------------------------------------
// APP-SPEC (lane followme) — S-F9(a): `evaluateStart(path, plane, ring)` on an
// OPEN path refuses with reason 'last-leg-short' when the leg at the far end
// (the end the sweep does not start from) is shorter than the profile's inner
// extent times tan(turn/2) at the last corner — the kernel's `path_too_tight`
// rule, same span helper as the stop snap. Without a ring it stays as before.
// ---------------------------------------------------------------------------
describe('followMeStart — a last leg too short for the profile (S-F9a)', () => {
  /** (0,0,0) -> (10,0,0) -> (10,L,0), profile plane x = 0. */
  const longL = (last: number): PathPolyline => ({
    segments: [
      { a: [0, 0, 0], b: [10, 0, 0], curve: null },
      { a: [10, 0, 0], b: [10, last, 0], curve: null },
    ],
    closed: false,
    exact: true,
  })
  /** 2 x 2 profile centered on the start: inner extent 1. */
  const ring2: Vec3[] = [[0, -1, -1], [0, 1, -1], [0, 1, 1], [0, -1, 1]]
  const planeX = plane([0, 0, 0], [1, 0, 0])
  const REFUSED = { kind: 'refused', reason: 'last-leg-short' }

  it('refuses a 90 degree last leg shorter than the inner extent', () => {
    expect(evaluateStart(longL(0.5), planeX, ring2)).toEqual(REFUSED)
    expect(evaluateStart(longL(0.99), planeX, ring2)).toEqual(REFUSED)
  })

  it('accepts one that is long enough', () => {
    expect(evaluateStart(longL(1.01), planeX, ring2).kind).toBe('ok')
    expect(evaluateStart(longL(5), planeX, ring2).kind).toBe('ok')
  })

  it('uses tan(turn / 2): a 45 degree bend needs 0.414 of the inner extent', () => {
    const bend = (len: number): PathPolyline => ({
      segments: [
        { a: [0, 0, 0], b: [10, 0, 0], curve: null },
        { a: [10, 0, 0], b: [10 + len * Math.SQRT1_2, len * Math.SQRT1_2, 0], curve: null },
      ],
      closed: false,
      exact: true,
    })
    expect(evaluateStart(bend(0.40), planeX, ring2)).toEqual(REFUSED)
    expect(evaluateStart(bend(0.43), planeX, ring2).kind).toBe('ok')
  })

  it('measures the inner extent along the turn, not the profile\'s other side', () => {
    const wideInZ: Vec3[] = [[0, -0.1, -5], [0, 0.1, -5], [0, 0.1, 5], [0, -0.1, 5]]
    expect(evaluateStart(longL(0.5), planeX, wideInZ).kind).toBe('ok')
  })

  it('reads the same whichever end the path was listed from', () => {
    const rev = (p: PathPolyline): PathPolyline => ({
      ...p,
      segments: [...p.segments].reverse().map((s) => ({ a: s.b, b: s.a, curve: s.curve })),
    })
    expect(evaluateStart(rev(longL(0.5)), planeX, ring2)).toEqual(REFUSED)
    expect(evaluateStart(rev(longL(1.01)), planeX, ring2).kind).toBe('ok')
  })

  it('has nothing to say at a straight joint, a one-leg path, or with no ring', () => {
    const straight: PathPolyline = {
      segments: [
        { a: [0, 0, 0], b: [10, 0, 0], curve: null },
        { a: [10, 0, 0], b: [10.1, 0, 0], curve: null },
      ],
      closed: false,
      exact: true,
    }
    expect(evaluateStart(straight, planeX, ring2).kind).toBe('ok')
    const one: PathPolyline = { segments: [{ a: [0, 0, 0], b: [0.2, 0, 0], curve: null }], closed: false, exact: true }
    expect(evaluateStart(one, planeX, ring2).kind).toBe('ok')
    expect(evaluateStart(longL(0.5), planeX).kind).toBe('ok')
  })

  it('says what to do in plain words', () => {
    expect(refusalGuidance('last-leg-short' as never)).toMatch(/last (leg|segment)/i)
    expect(refusalGuidance('last-leg-short' as never)).toMatch(/longer|lengthen|shorter|smaller/i)
  })
})

// ---------------------------------------------------------------------------
// REVFIX-SPEC (lane followme) — guiding-haiku-1: the kernel measures the last
// leg from the last REAL corner, after dropping straight vertices. A short
// last leg after a collinear vertex is refused (path_too_tight) and so must
// be shown blocked before the click. Rule: the leg from the last real corner
// to the end must be at least inner extent x tan(turn / 2) there (a 2 x 2
// profile at a 90 degree turn: 1.0).
// ---------------------------------------------------------------------------
describe('followMeStart — a short last leg after a straight joint (REVFIX-SPEC)', () => {
  const ring2: Vec3[] = [[0, -1, -1], [0, 1, -1], [0, 1, 1], [0, -1, 1]]
  const planeX = plane([0, 0, 0], [1, 0, 0])
  const REFUSED = { kind: 'refused', reason: 'last-leg-short' }
  /** (0,0,0) -> (10,0,0) -> (10,m,0) -> (10,e,0): a straight vertex at (10,m,0). */
  const viaStraight = (m: number, e: number): PathPolyline => ({
    segments: [
      { a: [0, 0, 0], b: [10, 0, 0], curve: null },
      { a: [10, 0, 0], b: [10, m, 0], curve: null },
      { a: [10, m, 0], b: [10, e, 0], curve: null },
    ],
    closed: false,
    exact: true,
  })

  it('is refused when the whole leg after the real corner is shorter than the span', () => {
    // Kernel: Err(PathTooTight) for (10,0.5) -> (10,0.6): the leg is 0.6 < 1.
    expect(evaluateStart(viaStraight(0.5, 0.6), planeX, ring2)).toEqual(REFUSED)
    expect(evaluateStart(viaStraight(0.3, 0.99), planeX, ring2)).toEqual(REFUSED)
  })

  it('is fine when the leg after the real corner is long enough', () => {
    // Kernel: OK for (10,0.5) -> (10,1.1).
    expect(evaluateStart(viaStraight(0.5, 1.1), planeX, ring2).kind).toBe('ok')
  })

  it('reads the same whichever end the path was listed from', () => {
    const rev = (p: PathPolyline): PathPolyline => ({
      ...p,
      segments: [...p.segments].reverse().map((s) => ({ a: s.b, b: s.a, curve: s.curve })),
    })
    expect(evaluateStart(rev(viaStraight(0.5, 0.6)), planeX, ring2)).toEqual(REFUSED)
    expect(evaluateStart(rev(viaStraight(0.5, 1.1)), planeX, ring2).kind).toBe('ok')
  })
})
