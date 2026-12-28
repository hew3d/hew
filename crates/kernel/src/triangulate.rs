//! Hole-aware polygon triangulation (moved from `tessellate`, behaviour
//! unchanged): bridge inner loops into the outer ring, then ear-clip.
//!
//! The kernel owns this so operations that must triangulate planar faces
//! with holes (and `tessellate`'s renderer buffers and export re-faceting)
//! share one implementation. Pure geometry: no I/O, no UI.

use crate::math::{Point3, Vec3};
use crate::trig;
use std::collections::{BTreeMap, BTreeSet};

/// A point carried through triangulation: xyz plus its 2D projection uv.
pub type Pt5 = [f64; 5];

// ──────────────────────────────────────── orthonormal basis for a plane

/// Constructs an orthonormal basis (u, v) on a plane with unit normal `n`,
/// such that u × v = n (right-handed). Mirrors the implementation in
/// `crates/inference/src/lib.rs::plane_basis`. Public so a caller resolving
/// a face's planar UV projection outside this crate (`crates/mesh-export`'s
/// material-aware export) uses the identical basis [`tessellate`] does,
/// rather than a second, potentially-diverging copy.
pub fn plane_basis(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = helper
        .cross(n)
        .normalized()
        .expect("helper is never parallel to a unit normal");
    let v = n.cross(u);
    (u, v)
}

// ──────────────────────────────────────── hole bridging

/// Project a 3D point onto the 2D (u, v) plane basis.
fn proj2d(p: [f64; 3], u: Vec3, v: Vec3) -> [f64; 2] {
    [
        p[0] * u.x + p[1] * u.y + p[2] * u.z,
        p[0] * v.x + p[1] * v.y + p[2] * v.z,
    ]
}

/// Marker error: a hole has no bridge target that keeps the merged ring
/// weakly simple. Callers report it as a typed error (`tessellate` maps it
/// to its `UnbridgeableHole { face }`) rather than force a bridge and
/// triangulate a self-crossing ring (DEVELOPMENT.md rule 4).
#[derive(Debug, Clone, PartialEq)]
pub struct UnbridgeableHole;

/// Work counts of hole bridging, read by the unit tests that hold it to a
/// near-linear budget. They never change what is built.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BridgeCounters {
    /// Comparisons or lookups made to find a hole vertex that coincides
    /// with a ring vertex.
    coincidence_tests: usize,
    /// Ring entries written or moved to splice holes in.
    ring_copies: usize,
    /// Ring edges and vertices examined by the ray cast and its
    /// refinement.
    ray_tests: usize,
    /// Vertices and edges examined to validate candidate bridges, and ring
    /// positions sorted for the nearest-first fallback.
    validity_tests: usize,
    /// Entries placed while building the bridging indexes, nodes touched
    /// keeping them current, and ring order labels rewritten.
    index_upkeep: usize,
}

/// Build a simple polygon (with holes bridged in) for ear clipping.
///
/// Each returned vertex is `[x, y, z, u2d, v2d]` where (u2d, v2d) are the
/// 2D projected coordinates used for geometric tests.
///
/// The algorithm follows Eberly "Triangulation by Ear Clipping":
/// - Process holes sorted by their maximum projected-x vertex (descending).
/// - For each hole, cast a +x ray from its rightmost vertex M and find the
///   nearest outer-polygon edge crossing P (visible vertex selection handles
///   the reflex-vertex-in-triangle case).
/// - Splice the hole into the outer ring with a zero-width bridge,
///   duplicating M and P.
///
/// Every candidate bridge is validated against the current ring AND the
/// not-yet-bridged hole rings before it is spliced (see
/// [`bridge_is_valid`]), so the returned polygon is weakly simple for any
/// kernel-valid face; a hole with no valid bridge target is a typed error,
/// never a silent self-crossing splice.
pub fn bridge_holes(
    outer_3d: &[[f64; 3]],
    holes_3d: &[Vec<[f64; 3]>],
    u: Vec3,
    v: Vec3,
) -> Result<Vec<Pt5>, UnbridgeableHole> {
    bridge_holes_impl(outer_3d, holes_3d, u, v, &mut BridgeCounters::default())
}

/// [`bridge_holes`], counting its work.
fn bridge_holes_impl(
    outer_3d: &[[f64; 3]],
    holes_3d: &[Vec<[f64; 3]>],
    u: Vec3,
    v: Vec3,
    counters: &mut BridgeCounters,
) -> Result<Vec<Pt5>, UnbridgeableHole> {
    bridge_holes_mode(outer_3d, holes_3d, u, v, BridgeMode::Auto, counters)
}

/// How [`bridge_holes_mode`] finds bridges. Both give the same polygon;
/// the tests compare them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
enum BridgeMode {
    /// Indexed from [`BRIDGE_INDEX_MIN_HOLES`] holes up, scanning below.
    Auto,
    /// Scan the ring and the holes for every hole.
    Scan,
    /// Indexed whenever the coordinates allow it.
    Indexed,
}

fn bridge_holes_mode(
    outer_3d: &[[f64; 3]],
    holes_3d: &[Vec<[f64; 3]>],
    u: Vec3,
    v: Vec3,
    mode: BridgeMode,
    counters: &mut BridgeCounters,
) -> Result<Vec<Pt5>, UnbridgeableHole> {
    // Build initial poly with 2D coords.
    let mut poly: Vec<[f64; 5]> = outer_3d
        .iter()
        .map(|&p| {
            let [pu, pv] = proj2d(p, u, v);
            [p[0], p[1], p[2], pu, pv]
        })
        .collect();

    if holes_3d.is_empty() {
        return Ok(poly);
    }

    // Project every hole once, then process them sorted by descending max-u.
    // The order is load-bearing: each remaining hole then lies entirely in
    // the half-plane u ≤ M's u-coordinate, which is what lets the Eberly
    // ray construction ignore remaining holes in the common case.
    let mut holes: Vec<Vec<[f64; 5]>> = holes_3d
        .iter()
        .map(|hole| {
            hole.iter()
                .map(|&p| {
                    let [pu, pv] = proj2d(p, u, v);
                    [p[0], p[1], p[2], pu, pv]
                })
                .collect()
        })
        .collect();

    holes.sort_by(|a, b| {
        let max_u_a = a.iter().map(|p| p[3]).fold(f64::NEG_INFINITY, f64::max);
        let max_u_b = b.iter().map(|p| p[3]).fold(f64::NEG_INFINITY, f64::max);
        max_u_b.partial_cmp(&max_u_a).unwrap()
    });

    let indexed = match mode {
        BridgeMode::Auto => holes.len() >= BRIDGE_INDEX_MIN_HOLES,
        BridgeMode::Scan => false,
        BridgeMode::Indexed => true,
    };
    if indexed && let Some(band) = bridge_band(&poly, &holes) {
        return IndexedBridging::new(poly, &holes, band, counters).run(counters);
    }

    // Every projected position in the ring, so a hole vertex that coincides
    // with none of them is not compared against the whole ring.
    let mut ring_keys: BTreeSet<(u64, u64)> = poly.iter().map(position_key).collect();
    let outer = poly.clone();

    for i in 0..holes.len() {
        let (hole, remaining) = holes[i..].split_first().unwrap();
        let before = (outer.as_slice(), &holes[..i]);
        poly = bridge_hole_into_polygon(poly, hole, before, remaining, &ring_keys, counters)?;
        ring_keys.extend(hole.iter().map(position_key));
    }

    Ok(poly)
}

/// The set key of a vertex's projected position: two vertices whose 2D
/// coordinates compare equal with `==` have the same key (adding `0.0`
/// turns `-0.0` into `0.0`).
fn position_key(p: &[f64; 5]) -> (u64, u64) {
    ((p[3] + 0.0).to_bits(), (p[4] + 0.0).to_bits())
}

/// True if the directed segment leaving `apex` toward `q` starts into the
/// region's interior, where the region lies locally to the left of the
/// boundary path `prev → apex → next` (O'Rourke, "Computational Geometry
/// in C", `InCone`). At a pinch vertex the ring visits the same
/// coordinates several times with different neighbours; this test is what
/// selects the occurrence whose angular wedge actually contains the
/// bridge, so zero-width corridor duplicates (empty wedges) are rejected.
fn in_cone_2d(prev: [f64; 2], apex: [f64; 2], next: [f64; 2], q: [f64; 2]) -> bool {
    let left = |a, b, c| signed_area_2d(a, b, c) > 0.0;
    let left_on = |a, b, c| signed_area_2d(a, b, c) >= 0.0;
    if left_on(apex, next, prev) {
        // Convex apex: q must be strictly inside the (< π) wedge.
        left(apex, q, prev) && left(q, apex, next)
    } else {
        // Reflex apex: q must not be inside the complementary wedge.
        !(left_on(apex, q, next) && left_on(q, apex, prev))
    }
}

/// True if bridging `ring[k]` to `hole[m]` keeps the merged ring weakly
/// simple: the bridge starts into the region's interior at both endpoints
/// (in-cone tests, which at duplicated pinch vertices also pick the ring
/// occurrence whose wedge contains the bridge), and its open segment
/// neither passes through a vertex of, nor properly crosses an edge of,
/// the current ring, the hole being bridged, or any not-yet-bridged hole
/// ring. Vertices coincident with an endpoint are permitted (that is the
/// zero-width-corridor hub case); `point_on_segment_2d` is strict, so
/// they don't trip the on-segment test. A ring or hole edge collinear
/// with and overlapping the bridge is caught through its endpoints: any
/// overlap places some vertex of one segment strictly inside the other,
/// and every prior bridge was validated against then-remaining hole
/// vertices, so no existing edge can pass through M or P cleanly.
pub(crate) fn bridge_is_valid(
    ring: &[[f64; 5]],
    k: usize,
    hole: &[[f64; 5]],
    m: usize,
    remaining: &[Vec<[f64; 5]>],
    counters: &mut BridgeCounters,
) -> bool {
    let n = ring.len();
    let h = hole.len();
    let p2r = |i: usize| [ring[i][3], ring[i][4]];
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let p = p2r(k);
    let mq = p2h(m);
    if p == mq {
        // Zero-length bridge: the hole touches the ring at exactly this
        // vertex. The glue crosses nothing, but the ring may visit this
        // point several times (several holes already spliced there), and
        // only the occurrence whose wedge holds the hole keeps the merged
        // ring weakly simple.
        return zero_length_splice_fits(ring, k, hole, m);
    }
    // Local interiority at the ring endpoint and at the hole endpoint. The
    // hole is traversed in its stored (clockwise-in-uv) order inside the
    // merged CCW ring, so its stored neighbours are its merged-ring
    // neighbours.
    if !in_cone_2d(p2r((k + n - 1) % n), p, p2r((k + 1) % n), mq) {
        return false;
    }
    if !in_cone_2d(p2h((m + h - 1) % h), mq, p2h((m + 1) % h), p) {
        return false;
    }
    // No ring vertex strictly on the open bridge; no ring edge properly
    // crossing it. Edges incident to the endpoints share a coordinate with
    // the bridge, and a proper crossing requires strict straddling, so
    // they need no special-casing.
    for i in 0..n {
        counters.validity_tests += 1;
        if point_on_segment_2d(p, mq, p2r(i)) {
            return false;
        }
        if segments_intersect_2d(p, mq, p2r(i), p2r((i + 1) % n)) {
            return false;
        }
    }
    // Same for the hole's own ring…
    for i in 0..h {
        counters.validity_tests += 1;
        if i != m && point_on_segment_2d(p, mq, p2h(i)) {
            return false;
        }
        if segments_intersect_2d(p, mq, p2h(i), p2h((i + 1) % h)) {
            return false;
        }
    }
    // …and for every hole not yet bridged in, which the final polygon must
    // still leave room for. (The vertical-edge snap fix caught one way a
    // bridge could cut a later hole off; this closes the class.)
    for other in remaining {
        let oh = other.len();
        for i in 0..oh {
            counters.validity_tests += 1;
            let a = [other[i][3], other[i][4]];
            if point_on_segment_2d(p, mq, a) {
                return false;
            }
            let b = [other[(i + 1) % oh][3], other[(i + 1) % oh][4]];
            if segments_intersect_2d(p, mq, a, b) {
                return false;
            }
        }
    }
    true
}

/// True if splicing `hole` into `ring` with a zero-length bridge from
/// `ring[k]` to the coincident `hole[m]` keeps the merged ring weakly
/// simple: the hole's two neighbours at the shared point start into the
/// ring's wedge there, and the ring's two neighbours start into the
/// region outside the hole. When several holes meet at one point the ring
/// visits it once per wedge between them, and this test picks the
/// occurrence whose wedge contains the hole. Earlier zero-length splices
/// leave runs of coincident copies of the point in the ring, so each
/// wedge is bounded by the nearest neighbours at a different position.
fn zero_length_splice_fits(ring: &[[f64; 5]], k: usize, hole: &[[f64; 5]], m: usize) -> bool {
    let (apex, rp, rn) = ring_wedge(ring, k);
    splice_fits_at(apex, rp, rn, hole, m)
}

/// `ring[k]` and its nearest ring neighbours before and after it at a
/// different position, if any.
#[allow(clippy::type_complexity)]
fn ring_wedge(ring: &[[f64; 5]], k: usize) -> ([f64; 2], Option<[f64; 2]>, Option<[f64; 2]>) {
    let n = ring.len();
    let p2r = |i: usize| [ring[i][3], ring[i][4]];
    let apex = p2r(k);
    let rp = (1..n).map(|d| p2r((k + n - d) % n)).find(|&q| q != apex);
    let rn = (1..n).map(|d| p2r((k + d) % n)).find(|&q| q != apex);
    (apex, rp, rn)
}

/// [`zero_length_splice_fits`] given the ring occurrence's wedge: its
/// position and nearest neighbours at a different position.
fn splice_fits_at(
    apex: [f64; 2],
    rp: Option<[f64; 2]>,
    rn: Option<[f64; 2]>,
    hole: &[[f64; 5]],
    m: usize,
) -> bool {
    let h = hole.len();
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let (Some(rp), Some(rn)) = (rp, rn) else {
        return false;
    };
    let (hp, hn) = (p2h((m + h - 1) % h), p2h((m + 1) % h));
    in_cone_2d(rp, apex, rn, hp)
        && in_cone_2d(rp, apex, rn, hn)
        && in_cone_2d(hp, apex, hn, rp)
        && in_cone_2d(hp, apex, hn, rn)
}

/// True if the hole's wedge at the shared point is exactly the ring
/// occurrence's wedge: the hole's two neighbors there coincide with the
/// occurrence's nearest neighbors, so the hole shares both edges that
/// bound the wedge. Splicing anywhere else leaves this occurrence in the
/// ring as a corner over the hole, its two edges doubled by the hole's
/// into a bent zero-width corridor, and the ear clipper can clip that
/// corner as a triangle covering the hole. Spliced here, each shared edge
/// becomes a straight corridor out of the splice point and back.
fn zero_length_splice_fills(ring: &[[f64; 5]], k: usize, hole: &[[f64; 5]], m: usize) -> bool {
    let (apex, rp, rn) = ring_wedge(ring, k);
    splice_fills_at(apex, rp, rn, hole, m)
}

/// [`zero_length_splice_fills`] given the ring occurrence's wedge.
fn splice_fills_at(
    apex: [f64; 2],
    rp: Option<[f64; 2]>,
    rn: Option<[f64; 2]>,
    hole: &[[f64; 5]],
    m: usize,
) -> bool {
    let h = hole.len();
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let (Some(rp), Some(rn)) = (rp, rn) else {
        return false;
    };
    let (hp, hn) = (p2h((m + h - 1) % h), p2h((m + 1) % h));
    hp != apex && hp == rn && hn == rp
}

/// True if filling the wedge at `hole[m]` leaves the hole no other bend
/// along a shared chain: the shared edges on either side of `m` are not
/// continued by a third shared edge, from `m`'s neighbor on to the next
/// vertex. A hole that shares a chain of three or more edges bends at two
/// shared points, and a single splice fills only one of them; the other
/// stays a corner over the hole whichever one is filled, so
/// [`splice_fills_at`] would only move it. Such a hole is spliced by the
/// wedge tests instead. A vertex that another loop only touches at a point
/// shares no edge and leaves the tier open.
///
/// `along(p, q)` is true if another loop of the face has a vertex at `p`'s
/// position with a loop edge running from it along the direction of `q`.
fn fill_leaves_no_bend(
    hole: &[[f64; 5]],
    m: usize,
    along: impl Fn(&[f64; 5], [f64; 2]) -> bool,
) -> bool {
    let h = hole.len();
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let shared = |a: usize, b: usize| along(&hole[a], p2h(b)) || along(&hole[b], p2h(a));
    !shared((m + 1) % h, (m + 2) % h) && !shared((m + 2 * h - 2) % h, (m + h - 1) % h)
}

/// True if the loop edge from `p` to its neighbor `q` runs along the
/// segment from `p` to `b`: same direction, one ending on the other.
fn edge_runs_along(p: [f64; 2], b: [f64; 2], q: [f64; 2]) -> bool {
    q == b || point_on_segment_2d(p, b, q) || point_on_segment_2d(p, q, b)
}

/// The non-strict form of [`zero_length_splice_fits`]: the hole's wedge at
/// the shared point lies inside the ring occurrence's wedge, boundaries
/// included. Holes that share an edge as well as the point (squares
/// drawn corner to corner around it) put a hole edge exactly along a ring
/// edge, where every strict test fails for every occurrence, yet only one
/// occurrence's wedge holds the hole: the others are the zero-width wedges
/// earlier splices left between neighbouring holes. Directions are ordered
/// counterclockwise from the occurrence's outgoing edge with exact sign
/// tests (no angles), and the hole, clockwise, has its interior
/// counterclockwise from its incoming neighbour to its outgoing one.
fn zero_length_splice_touches(ring: &[[f64; 5]], k: usize, hole: &[[f64; 5]], m: usize) -> bool {
    let (apex, rp, rn) = ring_wedge(ring, k);
    splice_touches_at(apex, rp, rn, hole, m)
}

/// [`zero_length_splice_touches`] given the ring occurrence's wedge.
fn splice_touches_at(
    apex: [f64; 2],
    rp: Option<[f64; 2]>,
    rn: Option<[f64; 2]>,
    hole: &[[f64; 5]],
    m: usize,
) -> bool {
    use std::cmp::Ordering;
    let h = hole.len();
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let dir = |q: [f64; 2]| [q[0] - apex[0], q[1] - apex[1]];
    let (Some(rp), Some(rn)) = (rp, rn) else {
        return false;
    };
    let (hp, hn) = (p2h((m + h - 1) % h), p2h((m + 1) % h));
    if hp == apex || hn == apex {
        return false;
    }
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let from = dir(rn);
    // 0 for counterclockwise angles from `from` in [0, π), 1 for [π, 2π).
    let half = |q: [f64; 2]| {
        let c = cross(from, q);
        let ahead = from[0] * q[0] + from[1] * q[1] > 0.0;
        u8::from(!(c > 0.0 || (c == 0.0 && ahead)))
    };
    let order = |a: [f64; 2], b: [f64; 2]| {
        half(a)
            .cmp(&half(b))
            .then_with(|| 0.0.partial_cmp(&cross(a, b)).unwrap_or(Ordering::Equal))
    };
    let (a, b) = (dir(hp), dir(hn));
    order(a, b) != Ordering::Greater && order(b, dir(rp)) != Ordering::Greater
}

/// Bridge one hole (already projected to `[x, y, z, u2d, v2d]`) into
/// `outer`, returning the merged weakly simple polygon.
///
/// The Eberly ray construction proposes a candidate; if the candidate
/// bridge fails [`bridge_is_valid`] — the ray can land on a zero-width
/// corridor edge, where a float tie between the two coincident edge
/// copies used to pick a splice position whose wedge does not contain
/// the bridge, pinching the ring into a self-crossing — the fallback
/// scans every ring position nearest-first for a valid target (Held's
/// FIST refinement: nearest visible vertex, with the in-cone tests
/// enforcing the cone restriction). When no ring position validates from
/// M, the other hole vertices are tried the same way before the hole is
/// reported unbridgeable.
fn bridge_hole_into_polygon(
    outer: Vec<[f64; 5]>,
    hole_verts: &[[f64; 5]],
    loops_before: (&[[f64; 5]], &[Vec<[f64; 5]>]),
    remaining: &[Vec<[f64; 5]>],
    ring_keys: &BTreeSet<(u64, u64)>,
    counters: &mut BridgeCounters,
) -> Result<Vec<[f64; 5]>, UnbridgeableHole> {
    let n_outer = outer.len();
    let n_hole = hole_verts.len();

    // A hole that shares a vertex with the ring splices there with a
    // zero-length bridge, whichever hole vertex it is: the glue crosses
    // nothing, so it is valid regardless of the u-ordering the ray
    // construction below relies on. Imported geometry pinches holes onto
    // the outer ring like this — a sliver triangle whose hole touches it
    // at an apex has no valid bridge from the hole's rightmost vertex at
    // all (every candidate runs along a ring edge).
    // Where several holes meet at one point the ring visits it more than
    // once; the occurrence whose wedge holds the hole is taken. An
    // occurrence whose wedge the hole fills exactly, both bounding edges
    // shared, comes first when no third shared edge continues the chain
    // into another bend (`fill_leaves_no_bend`); then the wedge tests are
    // strict; when no occurrence passes them (a hole edge
    // lying along a ring edge direction, as where holes share an edge) the
    // same wedge test with boundaries included picks it, and only when
    // that fails too is the first shared occurrence spliced, as for a
    // single touching hole.
    let ring = &outer;
    // Only a hole vertex whose position the ring already holds can share
    // a ring vertex; the rest are not compared against the ring.
    let hits: Vec<(usize, &[f64; 5])> = hole_verts
        .iter()
        .enumerate()
        .filter(|&(_, hv)| ring_keys.contains(&position_key(hv)))
        .collect();
    counters.coincidence_tests += n_hole + hits.len() * n_outer;
    let shared: Vec<(usize, usize)> = hits
        .iter()
        .flat_map(|&(h, hv)| {
            (0..n_outer)
                .filter(move |&k| ring[k][3] == hv[3] && ring[k][4] == hv[4])
                .map(move |k| (k, h))
        })
        .collect();
    // The other loops as given (the outer and every other hole), not the
    // merged ring, whose bridges are not edges of any loop.
    let along = |p: &[f64; 5], toward: [f64; 2]| {
        let key = position_key(p);
        let at = [p[3], p[4]];
        std::iter::once(loops_before.0)
            .chain(loops_before.1.iter().map(Vec::as_slice))
            .chain(remaining.iter().map(Vec::as_slice))
            .any(|lp| {
                let n = lp.len();
                (0..n).any(|j| {
                    position_key(&lp[j]) == key
                        && [lp[(j + n - 1) % n], lp[(j + 1) % n]]
                            .iter()
                            .any(|q| edge_runs_along(at, toward, [q[3], q[4]]))
                })
            })
    };
    if let Some(&(k, h)) = shared.iter().find(|&&(k, h)| {
        zero_length_splice_fills(&outer, k, hole_verts, h)
            && fill_leaves_no_bend(hole_verts, h, along)
    }) {
        return Ok(bridge_at_vertices(&outer, hole_verts, k, h, counters));
    }
    for fits in [zero_length_splice_fits, zero_length_splice_touches] {
        if let Some(&(k, h)) = shared
            .iter()
            .find(|&&(k, h)| fits(&outer, k, hole_verts, h))
        {
            return Ok(bridge_at_vertices(&outer, hole_verts, k, h, counters));
        }
    }
    let first_shared = shared.first().copied();
    if let Some((k, h)) = first_shared {
        return Ok(bridge_at_vertices(&outer, hole_verts, k, h, counters));
    }
    // Find hole vertex M with maximum u-coordinate (rightmost in 2D).
    let m_idx = (0..n_hole)
        .max_by(|&i, &j| hole_verts[i][3].partial_cmp(&hole_verts[j][3]).unwrap())
        .unwrap();
    let candidate = scan_ray_candidate(&outer, hole_verts, m_idx, counters);
    if let Some(p_idx) = candidate
        && bridge_is_valid(&outer, p_idx, hole_verts, m_idx, remaining, counters)
    {
        return Ok(bridge_at_vertices(
            &outer, hole_verts, p_idx, m_idx, counters,
        ));
    }

    match fallback_target(&outer, hole_verts, m_idx, remaining, counters) {
        Some((p_idx, h_idx)) => Ok(bridge_at_vertices(
            &outer, hole_verts, p_idx, h_idx, counters,
        )),
        None => Err(UnbridgeableHole),
    }
}

/// The Eberly candidate ring position for a bridge from `hole_verts[m_idx]`:
/// the ray cast and its visible-vertex refinement, or `None` when the ray
/// meets no ring edge.
fn scan_ray_candidate(
    outer: &[[f64; 5]],
    hole_verts: &[[f64; 5]],
    m_idx: usize,
    counters: &mut BridgeCounters,
) -> Option<usize> {
    let n_outer = outer.len();
    let m = &hole_verts[m_idx];
    let m_u = m[3];
    let m_v = m[4];

    // Cast a ray from M in the +u direction. Find the nearest outer edge
    // crossing (strictly to the right of M).
    // We track: (t_param, intersection_u, outer_edge_start_idx, which_endpoint)
    // where which_endpoint is Some(idx) if M is closest to a vertex.

    let mut best_t = f64::INFINITY;
    let mut best_edge_idx: Option<usize> = None;
    let mut best_cross_u = f64::INFINITY;
    let mut best_cross_v = 0.0f64;

    for i in 0..n_outer {
        counters.ray_tests += 1;
        let j = (i + 1) % n_outer;
        let ai_u = outer[i][3];
        let ai_v = outer[i][4];
        let aj_u = outer[j][3];
        let aj_v = outer[j][4];

        // Does the edge (ai, aj) cross the horizontal ray from M (+u direction)?
        // The ray is: u = m_u + t (t >= 0), v = m_v.
        // The edge parameterised: p = ai + s*(aj - ai) for s in [0,1].
        // v-component: ai_v + s*(aj_v - ai_v) = m_v  =>  s = (m_v - ai_v) / (aj_v - ai_v)
        let dv = aj_v - ai_v;
        if dv.abs() < crate::tol::TRIANGULATE_FLAT_EDGE {
            continue; // horizontal edge, skip
        }
        let s = (m_v - ai_v) / dv;
        if !(0.0..=1.0).contains(&s) {
            continue; // crossing outside segment
        }
        let cross_u = ai_u + s * (aj_u - ai_u);
        if cross_u <= m_u {
            continue; // crossing to the left of M, not ahead
        }
        let t = cross_u - m_u;
        if t < best_t {
            best_t = t;
            best_edge_idx = Some(i);
            best_cross_u = cross_u;
            best_cross_v = m_v;
        }
    }

    // The Eberly candidate from the ray crossing, when one exists.
    best_edge_idx.map(|ei| {
        // The crossing lands on edge (ei, ei+1). Choose the mutually visible
        // outer vertex P. The candidate is the endpoint of the edge with the
        // larger u-coordinate (or the intersection itself if it is a vertex).
        let ej = (ei + 1) % n_outer;
        let pi_u = outer[ei][3];
        let pj_u = outer[ej][3];

        // If the intersection is exactly at a vertex, use that vertex. BOTH
        // coordinates must match: comparing u alone made every crossing along
        // a vertical (constant-u) edge "snap" to that edge's start vertex,
        // which funnelled whole rows of holes into one bridge hub whose
        // bridges then crossed the intervening corridors (a self-crossing,
        // unclippable polygon on real vent-hole faces).
        if (pi_u - best_cross_u).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
            && (outer[ei][4] - best_cross_v).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
        {
            ei
        } else if (pj_u - best_cross_u).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
            && (outer[ej][4] - best_cross_v).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
        {
            ej
        } else {
            // The crossing is interior; pick the vertex with the larger u.
            // But if any reflex outer vertex lies inside the triangle
            // (M, P, I), prefer the one with the smallest angle from M's
            // +u ray (Eberly's visible-vertex refinement).
            let p_candidate = if pi_u >= pj_u { ei } else { ej };

            let m_pt = [m_u, m_v];
            let p_pt = [outer[p_candidate][3], outer[p_candidate][4]];
            let i_pt = [best_cross_u, best_cross_v];

            let mut best_angle = f64::INFINITY;
            let mut refined = p_candidate;
            for (k, ov) in outer.iter().enumerate() {
                counters.ray_tests += 1;
                let k_u = ov[3];
                let k_v = ov[4];
                if !point_in_triangle_2d(m_pt, p_pt, i_pt, [k_u, k_v]) {
                    continue;
                }
                // Vertex inside the triangle; compute angle from M's +u ray.
                let angle = trig::atan2(k_v - m_v, k_u - m_u).abs();
                if angle < best_angle {
                    best_angle = angle;
                    refined = k;
                }
            }
            refined
        }
    })
}

/// The ring position and hole vertex to bridge when the ray candidate is
/// blocked or missing: the nearest ring position whose bridge from
/// `hole_verts[m_idx]` validates, then the same for each other hole vertex.
fn fallback_target(
    outer: &[[f64; 5]],
    hole_verts: &[[f64; 5]],
    m_idx: usize,
    remaining: &[Vec<[f64; 5]>],
    counters: &mut BridgeCounters,
) -> Option<(usize, usize)> {
    let n_outer = outer.len();
    let n_hole = hole_verts.len();
    let m_u = hole_verts[m_idx][3];
    let m_v = hole_verts[m_idx][4];
    // The ray candidate is blocked (or no crossing was found): fall back to
    // the nearest ring position whose bridge validates. Nearest-first keeps
    // corridors short; validity does the rest.
    let mut order: Vec<usize> = (0..n_outer).collect();
    let dist2 = |i: usize| {
        let du = outer[i][3] - m_u;
        let dv = outer[i][4] - m_v;
        du * du + dv * dv
    };
    order.sort_by(|&i, &j| dist2(i).partial_cmp(&dist2(j)).unwrap());
    counters.validity_tests += n_outer;
    for p_idx in order {
        if bridge_is_valid(outer, p_idx, hole_verts, m_idx, remaining, counters) {
            return Some((p_idx, m_idx));
        }
    }
    // Every bridge from M can be blocked while another hole vertex still
    // sees the ring: a hole touching an outer edge at M has its corner
    // bridges either running along that edge or through its own other
    // vertices. Try the remaining hole vertices the same way, each
    // nearest-first; `bridge_is_valid` checks the not-yet-bridged holes
    // explicitly, so the half-plane argument for M is not needed.
    for h_idx in (0..n_hole).filter(|&h| h != m_idx) {
        let hu = hole_verts[h_idx][3];
        let hv = hole_verts[h_idx][4];
        let dist2 = |i: usize| {
            let du = outer[i][3] - hu;
            let dv = outer[i][4] - hv;
            du * du + dv * dv
        };
        let mut order: Vec<usize> = (0..n_outer).collect();
        order.sort_by(|&i, &j| dist2(i).partial_cmp(&dist2(j)).unwrap());
        counters.validity_tests += n_outer;
        for p_idx in order {
            if bridge_is_valid(outer, p_idx, hole_verts, h_idx, remaining, counters) {
                return Some((p_idx, h_idx));
            }
        }
    }
    None
}

/// Splice `hole_verts` (starting at `hole_start`) into `outer` (after
/// `outer_idx`), creating a zero-width bridge that duplicates the two
/// connection vertices.
///
/// The resulting polygon visits:
///   outer[0..=outer_idx], M_dup, hole[hole_start..], hole[..=hole_start],
///   P_dup, outer[outer_idx..]
/// (where M = hole_start vertex, P = outer_idx vertex).
fn bridge_at_vertices(
    outer: &[[f64; 5]],
    hole_verts: &[[f64; 5]],
    outer_idx: usize,
    hole_start: usize,
    counters: &mut BridgeCounters,
) -> Vec<[f64; 5]> {
    let n_outer = outer.len();
    let n_hole = hole_verts.len();

    let mut result: Vec<[f64; 5]> = Vec::with_capacity(n_outer + n_hole + 2);

    // outer[0..=outer_idx]
    result.extend_from_slice(&outer[..=outer_idx]);
    // hole vertices starting at hole_start, wrapping around
    for k in 0..=n_hole {
        result.push(hole_verts[(hole_start + k) % n_hole]);
    }
    // close back to outer: duplicate outer_idx vertex, then rest of outer
    result.push(outer[outer_idx]);
    result.extend_from_slice(&outer[(outer_idx + 1)..]);
    counters.ring_copies += result.len();

    result
}

// ──────────────────────────────────────── indexed bridging
//
// The scan above costs the whole ring per hole three times over (the ray
// cast, the validity test, the splice copy), so a wall of h holes costs
// about h². `IndexedBridging` builds the same polygon, bit for bit, with
// the ring as a linked list and the geometric questions answered from
// indexes. "The same" includes the cases where rounding makes
// `segments_intersect_2d` or `point_in_triangle_2d` report a crossing or a
// containment for a point far from the query that nearly continues one of
// its lines: an index only finds what lies near its query box, so each
// query also visits every vertex within `band` of a line whose computed
// cross products could have the wrong sign (see [`bridge_band`]).

/// Faces with at least this many holes bridge through [`IndexedBridging`];
/// for fewer, scanning is cheaper than building the indexes. A size
/// cutoff, not a geometric tolerance.
const BRIDGE_INDEX_MIN_HOLES: usize = 16;

const NIL: u32 = u32::MAX;

/// The band of the indexed queries, or `None` (the face scans) when a
/// coordinate is not finite or the largest magnitude `s` lies outside
/// `1e-100..1e100`, where products neither overflow nor underflow out of
/// the relative error bound below.
///
/// A cross product `cross(o, e, q)` computed in floating point is within
/// about `3u·|e − o|·|q − o|` of its exact value (u = ε/2; |x₀y₁| + |x₁y₀|
/// ≤ |x||y|), so its sign can be wrong only when `q` lies within
/// `3u·|q − o| ≤ 3u·2√2·s ≈ 4.3ε·s` of the line through `o` and `e`. The ray
/// cast's crossing `ai + s·(aj − ai)` and its `t` are within `6ε·s` of
/// exact. The band, `64ε·s`, clears both with room for the rounding of the
/// queries themselves.
///
/// When `o` and `e` share a coordinate exactly, the product holding the
/// other difference is an exact zero, so the computed sign is the exact
/// one or zero, and every caller reads zero as "no": such a line needs no
/// band.
fn bridge_band(poly: &[[f64; 5]], holes: &[Vec<[f64; 5]>]) -> Option<f64> {
    if poly.is_empty() {
        return None;
    }
    let mut s = 0.0f64;
    for p in poly.iter().chain(holes.iter().flatten()) {
        if !(p[3].is_finite() && p[4].is_finite()) {
            return None;
        }
        s = s.max(p[3].abs()).max(p[4].abs());
    }
    (1e-100..1e100)
        .contains(&s)
        .then_some(64.0 * f64::EPSILON * s)
}

/// The cross product of `segments_intersect_2d` and `point_in_triangle_2d`.
fn cross_2d(o: [f64; 2], e: [f64; 2], q: [f64; 2]) -> f64 {
    (e[0] - o[0]) * (q[1] - o[1]) - (e[1] - o[1]) * (q[0] - o[0])
}

/// The bound on `|cross_2d(o, e, q)|` that every `q` within `band` of the
/// line through `o` and `e` stays under, with the rounding of both sides.
/// A line too short for the bound to hold takes every point.
fn line_band(o: [f64; 2], e: [f64; 2], band: f64) -> f64 {
    let l = trig::hypot(e[0] - o[0], e[1] - o[1]);
    if l > 1e-150 {
        2.0 * band * l
    } else {
        f64::INFINITY
    }
}

/// True if every point of `bb` lies farther than the band from the line
/// through `o` and `e` (`t` from [`line_band`]): the cross product is affine
/// in the point, so the corners bound it.
fn box_clear_of_line(o: [f64; 2], e: [f64; 2], t: f64, bb: &[f64; 4]) -> bool {
    let c = [
        cross_2d(o, e, [bb[0], bb[1]]),
        cross_2d(o, e, [bb[2], bb[1]]),
        cross_2d(o, e, [bb[0], bb[3]]),
        cross_2d(o, e, [bb[2], bb[3]]),
    ];
    c.iter().all(|&x| x > t) || c.iter().all(|&x| x < -t)
}

/// True if `bb` misses the box `[lo, hi]` (corners) grown by `g`.
fn box_misses(bb: &[f64; 4], lo: [f64; 2], hi: [f64; 2], g: f64) -> bool {
    bb[2] < lo[0] - g || bb[0] > hi[0] + g || bb[3] < lo[1] - g || bb[1] > hi[1] + g
}

/// Visits the items of `tree` in every leaf reached through nodes `skip`
/// keeps (and, with `live_only`, that hold a live item), stopping and
/// returning true when `visit` does. `seen` gains one per node examined.
fn walk_tree(
    tree: &BoxTree,
    live_only: bool,
    skip: impl Fn(&[f64; 4]) -> bool,
    mut visit: impl FnMut(u32) -> bool,
    seen: &mut usize,
) -> bool {
    if tree.nodes.is_empty() {
        return false;
    }
    let mut stack = vec![0u32];
    while let Some(id) = stack.pop() {
        let node = &tree.nodes[id as usize];
        *seen += 1;
        if (live_only && node.live == 0) || skip(&node.bb) {
            continue;
        }
        if node.left == NO_CHILD {
            for &item in &tree.order[node.lo as usize..node.hi as usize] {
                if visit(item) {
                    return true;
                }
            }
        } else {
            stack.push(node.right);
            stack.push(node.left);
        }
    }
    false
}

/// Entries placed building a [`BoxTree`] over `n` items: each item once
/// per level.
fn tree_build_work(n: usize) -> usize {
    n * (usize::BITS - (n / TREE_LEAF + 1).leading_zeros()) as usize + n
}

/// How full a window of order labels may be before a relabel spreads it.
const LABEL_DENSITY: f64 = 1.5;

/// The ring being built, as a linked list of nodes with order labels:
/// labels increase along the ring from node 0, which stays first (holes
/// are spliced in after a node), so two nodes compare by ring position
/// without counting. Relabeling is the windowed scheme of Bender et al.,
/// "Two simplified algorithms for maintaining order in a list".
struct LinkedRing {
    vert: Vec<u32>,
    next: Vec<u32>,
    prev: Vec<u32>,
    label: Vec<u64>,
    /// The edge leaving each node, an index into `IndexedBridging::edges`.
    edge_of: Vec<u32>,
    /// The next node that copies the same vertex.
    next_copy: Vec<u32>,
    len: usize,
}

impl LinkedRing {
    fn new(n: usize) -> LinkedRing {
        let m = n as u32;
        let step = u64::MAX / (n as u64 + 1);
        LinkedRing {
            vert: (0..m).collect(),
            next: (0..m).map(|i| (i + 1) % m).collect(),
            prev: (0..m).map(|i| (i + m - 1) % m).collect(),
            label: (0..n as u64).map(|i| step * (i + 1)).collect(),
            edge_of: (0..m).collect(),
            next_copy: vec![NIL; n],
            len: n,
        }
    }

    /// The label after `x`'s, or the top of the range when `x` is last.
    fn label_after(&self, x: u32) -> u64 {
        match self.next[x as usize] {
            0 => u64::MAX,
            y => self.label[y as usize],
        }
    }

    fn insert_after(&mut self, x: u32, vert: u32, work: &mut usize) -> u32 {
        if self.label_after(x) - self.label[x as usize] < 2 {
            self.make_room(x, work);
        }
        let (lo, hi) = (self.label[x as usize], self.label_after(x));
        let id = self.vert.len() as u32;
        let y = self.next[x as usize];
        self.vert.push(vert);
        self.next.push(y);
        self.prev.push(x);
        self.label.push(lo + (hi - lo) / 2);
        self.edge_of.push(NIL);
        self.next_copy.push(NIL);
        self.next[x as usize] = id;
        self.prev[y as usize] = id;
        self.len += 1;
        id
    }

    /// Spreads the labels of the smallest aligned window around `x` that is
    /// sparse enough, leaving at least 3 between neighbours in it.
    fn make_room(&mut self, x: u32, work: &mut usize) {
        let mut density = 1.0;
        for i in 1..=64u32 {
            density *= LABEL_DENSITY;
            let (lo, hi) = if i == 64 {
                (0, u64::MAX)
            } else {
                let lo = self.label[x as usize] & !((1u64 << i) - 1);
                (lo, lo + ((1u64 << i) - 1))
            };
            let mut first = x;
            while first != 0 {
                let p = self.prev[first as usize];
                if self.label[p as usize] < lo {
                    break;
                }
                first = p;
            }
            let mut count = 1u64;
            let mut z = first;
            loop {
                let y = self.next[z as usize];
                if y == 0 || self.label[y as usize] > hi {
                    break;
                }
                count += 1;
                z = y;
            }
            *work += count as usize;
            let span = (hi - lo) as f64 + 1.0;
            if i == 64 || (count + 1) as f64 <= span / density {
                let step = (hi - lo) / (count + 1);
                let mut z = first;
                for j in 0..count {
                    self.label[z as usize] = lo + step * j;
                    z = self.next[z as usize];
                }
                return;
            }
        }
    }
}

/// A directed edge of the ring: a loop edge (outer ring or hole, in its
/// stored direction) or one direction of a bridge.
#[derive(Debug, Clone, Copy)]
struct RingEdge {
    a: u32,
    b: u32,
    /// The ring node it leaves from; `NIL` while its hole waits.
    start: u32,
}

/// An entry of the ray cast's nearest-first queue: a tree node and a lower
/// bound on the ray parameter of every edge below it.
struct RayEntry {
    lb: f64,
    tree: u32,
    node: u32,
}

impl PartialEq for RayEntry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for RayEntry {}

impl PartialOrd for RayEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RayEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.lb
            .total_cmp(&other.lb)
            .then(self.tree.cmp(&other.tree))
            .then(self.node.cmp(&other.node))
    }
}

/// [`bridge_holes`] for many holes: the scan's decisions in the scan's
/// order, each answered from indexes. Vertex ids are the outer ring's
/// `0..n`, then each hole's in processing order.
///
/// What makes the indexes enough: the scan's validity test looks at the
/// current ring, the hole and the holes still waiting, which together are
/// every loop vertex and every loop edge in its stored direction, plus both
/// directions of every bridge made so far (the splice keeps each loop edge
/// whole). So validity reads static indexes over the loops and a growing
/// one over the bridges, and never which holes are in.
struct IndexedBridging<'h> {
    holes: &'h [Vec<[f64; 5]>],
    full: Vec<[f64; 5]>,
    pts: Vec<[f64; 2]>,
    /// Hole `i` holds vertex ids `hole_base[i]..hole_base[i + 1]`.
    hole_base: Vec<u32>,
    /// The first and one-past-last vertex id of each vertex's loop.
    loop_of: Vec<(u32, u32)>,
    ring: LinkedRing,
    /// The first ring node that copies each vertex.
    first_copy: Vec<u32>,
    in_ring: Vec<bool>,
    /// Loop edges by start vertex id, then both directions of each bridge.
    edges: Vec<RingEdge>,
    /// Per vertex, the first slot of its list of bridges (slot `2b` is
    /// bridge `b` at its ring end, `2b + 1` at its hole end).
    bridge_head: Vec<u32>,
    bridge_link: Vec<u32>,
    /// Every vertex; live while in the ring.
    points: BoxTree,
    /// Every loop edge by start vertex; live while in the ring.
    loop_edges: BoxTree,
    /// The bridges of nonzero length, in trees of doubling size.
    bridges: Vec<Option<(BoxTree, Vec<u32>)>>,
    by_u: Vec<u32>,
    by_v: Vec<u32>,
    at_position: BTreeMap<(u64, u64), Vec<u32>>,
    band: f64,
}

impl<'h> IndexedBridging<'h> {
    fn new(
        poly: Vec<[f64; 5]>,
        holes: &'h [Vec<[f64; 5]>],
        band: f64,
        counters: &mut BridgeCounters,
    ) -> IndexedBridging<'h> {
        let n0 = poly.len();
        let mut full = poly;
        let mut hole_base = Vec::with_capacity(holes.len() + 1);
        let mut loop_of = vec![(0, n0 as u32); n0];
        for hole in holes {
            let base = full.len() as u32;
            hole_base.push(base);
            full.extend_from_slice(hole);
            loop_of.extend(std::iter::repeat_n((base, full.len() as u32), hole.len()));
        }
        hole_base.push(full.len() as u32);
        let nv = full.len();
        let pts: Vec<[f64; 2]> = full.iter().map(|p| [p[3], p[4]]).collect();
        let succ = |v: u32| {
            let (lo, hi) = loop_of[v as usize];
            if v + 1 == hi { lo } else { v + 1 }
        };
        let edges: Vec<RingEdge> = (0..nv as u32)
            .map(|v| RingEdge {
                a: v,
                b: succ(v),
                start: if (v as usize) < n0 { v } else { NIL },
            })
            .collect();
        let point_boxes: Vec<[f64; 4]> = pts.iter().map(|p| [p[0], p[1], p[0], p[1]]).collect();
        let edge_boxes: Vec<[f64; 4]> = edges
            .iter()
            .map(|e| segment_box(pts[e.a as usize], pts[e.b as usize]))
            .collect();
        let mut points = BoxTree::build(&point_boxes);
        let mut loop_edges = BoxTree::build(&edge_boxes);
        counters.index_upkeep += 2 * tree_build_work(nv);
        for v in n0..nv {
            counters.index_upkeep += points.retire(v as u32) + loop_edges.retire(v as u32);
        }
        let sorted_by = |axis: usize| {
            let mut ids: Vec<u32> = (0..nv as u32).collect();
            ids.sort_by(|&x, &y| {
                (pts[x as usize][axis] + 0.0).total_cmp(&(pts[y as usize][axis] + 0.0))
            });
            ids
        };
        let (by_u, by_v) = (sorted_by(0), sorted_by(1));
        counters.index_upkeep += 2 * tree_build_work(nv);
        let mut at_position: BTreeMap<(u64, u64), Vec<u32>> = BTreeMap::new();
        for (v, p) in full.iter().enumerate() {
            at_position
                .entry(position_key(p))
                .or_default()
                .push(v as u32);
        }
        counters.index_upkeep += nv;
        IndexedBridging {
            holes,
            full,
            pts,
            hole_base,
            loop_of,
            ring: LinkedRing::new(n0),
            first_copy: (0..nv as u32)
                .map(|v| if (v as usize) < n0 { v } else { NIL })
                .collect(),
            in_ring: (0..nv).map(|v| v < n0).collect(),
            edges,
            bridge_head: vec![NIL; nv],
            bridge_link: Vec::new(),
            points,
            loop_edges,
            bridges: Vec::new(),
            by_u,
            by_v,
            at_position,
            band,
        }
    }

    fn run(mut self, counters: &mut BridgeCounters) -> Result<Vec<Pt5>, UnbridgeableHole> {
        for i in 0..self.holes.len() {
            self.bridge_hole(i, counters)?;
        }
        let out: Vec<Pt5> = self
            .in_order()
            .into_iter()
            .map(|k| self.full[self.ring.vert[k as usize] as usize])
            .collect();
        counters.ring_copies += out.len();
        Ok(out)
    }

    fn in_order(&self) -> Vec<u32> {
        let mut order = Vec::with_capacity(self.ring.len);
        let mut z = 0u32;
        loop {
            order.push(z);
            z = self.ring.next[z as usize];
            if z == 0 {
                return order;
            }
        }
    }

    fn pos(&self, node: u32) -> [f64; 2] {
        self.pts[self.ring.vert[node as usize] as usize]
    }

    fn copies(&self, v: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(
            Some(self.first_copy[v as usize]).filter(|&k| k != NIL),
            |&k| Some(self.ring.next_copy[k as usize]).filter(|&k| k != NIL),
        )
    }

    fn pred(&self, v: u32) -> u32 {
        let (lo, hi) = self.loop_of[v as usize];
        if v == lo { hi - 1 } else { v - 1 }
    }

    /// [`ring_wedge`] on the linked ring.
    #[allow(clippy::type_complexity)]
    fn wedge(&self, k: u32) -> ([f64; 2], Option<[f64; 2]>, Option<[f64; 2]>) {
        let apex = self.pos(k);
        let walk = |step: &[u32]| {
            let mut z = k;
            for _ in 1..self.ring.len {
                z = step[z as usize];
                let q = self.pos(z);
                if q != apex {
                    return Some(q);
                }
            }
            None
        };
        (apex, walk(&self.ring.prev), walk(&self.ring.next))
    }

    /// [`bridge_hole_into_polygon`] for hole `i`.
    fn bridge_hole(
        &mut self,
        i: usize,
        counters: &mut BridgeCounters,
    ) -> Result<(), UnbridgeableHole> {
        let holes = self.holes;
        let hole = &holes[i];
        let n_hole = hole.len();

        // Every ring occurrence of a hole vertex's position, hole vertex by
        // hole vertex, each in ring order.
        counters.coincidence_tests += n_hole;
        let mut shared: Vec<(u32, usize)> = Vec::new();
        for (h, hv) in hole.iter().enumerate() {
            let Some(vs) = self.at_position.get(&position_key(hv)) else {
                continue;
            };
            let mut nodes: Vec<u32> = vs
                .iter()
                .filter(|&&v| self.in_ring[v as usize])
                .flat_map(|&v| self.copies(v))
                .collect();
            counters.coincidence_tests += nodes.len();
            nodes.sort_unstable_by_key(|&k| self.ring.label[k as usize]);
            shared.extend(nodes.into_iter().map(|k| (k, h)));
        }
        let (lo, hi) = (self.hole_base[i], self.hole_base[i + 1]);
        let along = |p: &[f64; 5], toward: [f64; 2]| {
            let at = [p[3], p[4]];
            self.at_position.get(&position_key(p)).is_some_and(|vs| {
                vs.iter().filter(|&&v| v < lo || v >= hi).any(|&v| {
                    let (vlo, vhi) = self.loop_of[v as usize];
                    let succ = if v + 1 == vhi { vlo } else { v + 1 };
                    [self.pred(v), succ]
                        .iter()
                        .any(|&q| edge_runs_along(at, toward, self.pts[q as usize]))
                })
            })
        };
        if let Some(&(k, h)) = shared.iter().find(|&&(k, h)| {
            let (apex, rp, rn) = self.wedge(k);
            splice_fills_at(apex, rp, rn, hole, h) && fill_leaves_no_bend(hole, h, along)
        }) {
            self.splice(k, i, h, counters);
            return Ok(());
        }
        for fits in [splice_fits_at, splice_touches_at] {
            if let Some(&(k, h)) = shared.iter().find(|&&(k, h)| {
                let (apex, rp, rn) = self.wedge(k);
                fits(apex, rp, rn, hole, h)
            }) {
                self.splice(k, i, h, counters);
                return Ok(());
            }
        }
        if let Some(&(k, h)) = shared.first() {
            self.splice(k, i, h, counters);
            return Ok(());
        }

        let m_idx = (0..n_hole)
            .max_by(|&a, &b| hole[a][3].partial_cmp(&hole[b][3]).unwrap())
            .unwrap();
        if let Some(p) = self.ray_candidate(i, m_idx, counters)
            && self.valid(p, i, m_idx, counters)
        {
            self.splice(p, i, m_idx, counters);
            return Ok(());
        }

        let order = self.in_order();
        let ring: Vec<[f64; 5]> = order
            .iter()
            .map(|&k| self.full[self.ring.vert[k as usize] as usize])
            .collect();
        counters.ring_copies += ring.len();
        match fallback_target(&ring, hole, m_idx, &holes[i + 1..], counters) {
            Some((p_idx, h_idx)) => {
                self.splice(order[p_idx], i, h_idx, counters);
                Ok(())
            }
            None => Err(UnbridgeableHole),
        }
    }

    /// The scan's Eberly candidate for hole `i` from its vertex `m_idx`: the
    /// first ring edge, in ring order, at the smallest ray parameter, then
    /// the vertex hit or the visible-vertex refinement.
    fn ray_candidate(&self, i: usize, m_idx: usize, counters: &mut BridgeCounters) -> Option<u32> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let hole = &self.holes[i];
        let (m_u, m_v) = (hole[m_idx][3], hole[m_idx][4]);
        let band = self.band;
        let nv = self.pts.len() as u32;
        let tree_at = |t: u32| -> Option<&BoxTree> {
            if t == 0 {
                Some(&self.loop_edges)
            } else {
                self.bridges[t as usize - 1].as_ref().map(|(tree, _)| tree)
            }
        };
        // A crossing lies within the band of its edge's box, so its `t` is at
        // least the box's left side less `m_u` and the band.
        let lb = |bb: &[f64; 4]| bb[0] - m_u - band;
        let mut queue = BinaryHeap::new();
        for t in 0..=self.bridges.len() as u32 {
            if let Some(tree) = tree_at(t)
                && !tree.nodes.is_empty()
            {
                queue.push(Reverse(RayEntry {
                    lb: lb(&tree.nodes[0].bb),
                    tree: t,
                    node: 0,
                }));
            }
        }
        let mut best_t = f64::INFINITY;
        let mut best_label = u64::MAX;
        let mut best_rec = NIL;
        let mut best_cross_u = f64::INFINITY;
        let mut recs: Vec<u32> = Vec::with_capacity(2 * TREE_LEAF);
        while let Some(Reverse(entry)) = queue.pop() {
            counters.ray_tests += 1;
            if entry.lb > best_t {
                break;
            }
            let tree = tree_at(entry.tree).unwrap();
            let node = &tree.nodes[entry.node as usize];
            let bb = &node.bb;
            if (entry.tree == 0 && node.live == 0)
                || bb[1] - band > m_v
                || bb[3] + band < m_v
                || bb[2] + band < m_u
            {
                continue;
            }
            if node.left != NO_CHILD {
                for child in [node.left, node.right] {
                    queue.push(Reverse(RayEntry {
                        lb: lb(&tree.nodes[child as usize].bb),
                        tree: entry.tree,
                        node: child,
                    }));
                }
                continue;
            }
            recs.clear();
            for &item in &tree.order[node.lo as usize..node.hi as usize] {
                if entry.tree == 0 {
                    if self.edges[item as usize].start != NIL {
                        recs.push(item);
                    }
                } else {
                    let ids = &self.bridges[entry.tree as usize - 1].as_ref().unwrap().1;
                    let pair = ids[item as usize];
                    recs.extend([nv + 2 * pair, nv + 2 * pair + 1]);
                }
            }
            for &rec in &recs {
                counters.ray_tests += 1;
                let e = self.edges[rec as usize];
                let (ai, aj) = (self.pts[e.a as usize], self.pts[e.b as usize]);
                // The scan's crossing, expression for expression.
                let dv = aj[1] - ai[1];
                if dv.abs() < crate::tol::TRIANGULATE_FLAT_EDGE {
                    continue;
                }
                let s = (m_v - ai[1]) / dv;
                if !(0.0..=1.0).contains(&s) {
                    continue;
                }
                let cross_u = ai[0] + s * (aj[0] - ai[0]);
                if cross_u <= m_u {
                    continue;
                }
                let t = cross_u - m_u;
                let label = self.ring.label[e.start as usize];
                if t < best_t || (t == best_t && label < best_label) {
                    best_t = t;
                    best_label = label;
                    best_rec = rec;
                    best_cross_u = cross_u;
                }
            }
        }
        if best_rec == NIL {
            return None;
        }

        let ei = self.edges[best_rec as usize].start;
        let ej = self.ring.next[ei as usize];
        let (pi, pj) = (self.pos(ei), self.pos(ej));
        let best_cross_v = m_v;
        if (pi[0] - best_cross_u).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
            && (pi[1] - best_cross_v).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
        {
            return Some(ei);
        }
        if (pj[0] - best_cross_u).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
            && (pj[1] - best_cross_v).abs() < crate::tol::TRIANGULATE_VERTEX_HIT
        {
            return Some(ej);
        }
        let p_candidate = if pi[0] >= pj[0] { ei } else { ej };
        let m_pt = [m_u, m_v];
        let p_pt = self.pos(p_candidate);
        let i_pt = [best_cross_u, best_cross_v];

        // The ring vertex strictly inside (M, P, I) at the smallest angle
        // from M's ray, the first in ring order on a tie. Inside by the
        // computed test means inside the box, or within the band of a side
        // whose sign could be wrong (sides along an axis have exact signs).
        let mut best_angle = f64::INFINITY;
        let mut refined = p_candidate;
        let mut refined_label = u64::MAX;
        let mut seen = 0usize;
        let mut consider = |v: u32| {
            if !self.in_ring[v as usize] {
                return false;
            }
            seen += 1;
            let q = self.pts[v as usize];
            if !point_in_triangle_2d(m_pt, p_pt, i_pt, q) {
                return false;
            }
            let angle = trig::atan2(q[1] - m_v, q[0] - m_u).abs();
            for k in self.copies(v) {
                let label = self.ring.label[k as usize];
                if angle < best_angle || (angle == best_angle && label < refined_label) {
                    best_angle = angle;
                    refined = k;
                    refined_label = label;
                }
            }
            false
        };
        let lo = [
            m_pt[0].min(p_pt[0]).min(i_pt[0]),
            m_pt[1].min(p_pt[1]).min(i_pt[1]),
        ];
        let hi = [
            m_pt[0].max(p_pt[0]).max(i_pt[0]),
            m_pt[1].max(p_pt[1]).max(i_pt[1]),
        ];
        let mut nodes_seen = 0usize;
        walk_tree(
            &self.points,
            true,
            |bb| box_misses(bb, lo, hi, band),
            &mut consider,
            &mut nodes_seen,
        );
        for (o, e) in [(m_pt, p_pt), (p_pt, i_pt), (i_pt, m_pt)] {
            if o[0] == e[0] || o[1] == e[1] {
                continue;
            }
            let t = line_band(o, e, band);
            walk_tree(
                &self.points,
                true,
                |bb| box_clear_of_line(o, e, t, bb),
                |v| cross_2d(o, e, self.pts[v as usize]).abs() <= t && consider(v),
                &mut nodes_seen,
            );
        }
        counters.ray_tests += nodes_seen + seen;
        Some(refined)
    }

    /// [`bridge_is_valid`] for a bridge from ring node `k` to vertex `m`
    /// of hole `i`.
    ///
    /// A bridge `p → mq` fails on a vertex strictly on it or an edge
    /// properly crossing it. The first needs a vertex in the bridge's box
    /// grown by the collinear tolerance's band. For the second, an edge
    /// `cd` whose box misses the bridge's (grown by the band) cannot
    /// cross it exactly, so a computed crossing needs a wrong sign: either
    /// of `c` or `d` against the bridge's line, which puts that endpoint
    /// within the band of the line; or of `p` or `mq` against the edge's
    /// line while `c` and `d` truly straddle the bridge's line at some X.
    /// Then that bridge end lies within the band of the line `cd` but
    /// beyond the segment (else the boxes meet), so the endpoint of `cd`
    /// between X and it is no farther from the bridge's line than the
    /// bridge end is from `cd`'s: within the band again. So the edges to
    /// test are those near the box and those with an endpoint within the
    /// band of the bridge's line. Along an axis the bridge's own signs are
    /// exact, so `c` and `d` straddle it truly and only endpoints off the
    /// line, within the band, count.
    fn valid(&self, k: u32, i: usize, m: usize, counters: &mut BridgeCounters) -> bool {
        let hole = &self.holes[i];
        let h = hole.len();
        let p2h = |j: usize| [hole[j][3], hole[j][4]];
        let p = self.pos(k);
        let mq = p2h(m);
        if p == mq {
            let (apex, rp, rn) = self.wedge(k);
            return splice_fits_at(apex, rp, rn, hole, m);
        }
        let (prev, next) = (self.ring.prev[k as usize], self.ring.next[k as usize]);
        if !in_cone_2d(self.pos(prev), p, self.pos(next), mq) {
            return false;
        }
        if !in_cone_2d(p2h((m + h - 1) % h), mq, p2h((m + 1) % h), p) {
            return false;
        }
        let band = self.band;
        let nv = self.pts.len() as u32;
        let lo = [p[0].min(mq[0]), p[1].min(mq[1])];
        let hi = [p[0].max(mq[0]), p[1].max(mq[1])];
        let crosses = |rec: u32| {
            let e = self.edges[rec as usize];
            segments_intersect_2d(p, mq, self.pts[e.a as usize], self.pts[e.b as usize])
        };
        let mut nodes_seen = 0usize;
        let mut items = 0usize;

        // Vertices strictly on the open bridge.
        let l = trig::hypot(mq[0] - p[0], mq[1] - p[1]);
        let g = if l > 1e-150 {
            2.0 * segment_collinear_tol(p, mq) / l + band
        } else {
            f64::INFINITY
        };
        let blocked = walk_tree(
            &self.points,
            false,
            |bb| box_misses(bb, lo, hi, g),
            |v| {
                items += 1;
                point_on_segment_2d(p, mq, self.pts[v as usize])
            },
            &mut nodes_seen,
        );
        // Edges near the bridge's box: loop edges, then bridges.
        let blocked = blocked
            || walk_tree(
                &self.loop_edges,
                false,
                |bb| box_misses(bb, lo, hi, band),
                |e| {
                    items += 1;
                    crosses(e)
                },
                &mut nodes_seen,
            )
            || self.bridges.iter().flatten().any(|(tree, ids)| {
                walk_tree(
                    tree,
                    false,
                    |bb| box_misses(bb, lo, hi, band),
                    |b| {
                        items += 2;
                        let pair = ids[b as usize];
                        crosses(nv + 2 * pair) || crosses(nv + 2 * pair + 1)
                    },
                    &mut nodes_seen,
                )
            });
        // Edges with an endpoint within the band of the bridge's line.
        let at_vertex = |v: u32, items: &mut usize| {
            *items += 2;
            if crosses(v) || crosses(self.pred(v)) {
                return true;
            }
            let mut slot = self.bridge_head[v as usize];
            while slot != NIL {
                *items += 2;
                let pair = slot / 2;
                if crosses(nv + 2 * pair) || crosses(nv + 2 * pair + 1) {
                    return true;
                }
                slot = self.bridge_link[slot as usize];
            }
            false
        };
        let blocked = blocked
            || if p[0] == mq[0] || p[1] == mq[1] {
                let (axis, ids) = if p[1] == mq[1] {
                    (1, &self.by_v)
                } else {
                    (0, &self.by_u)
                };
                let c = p[axis];
                let key = |v: &u32| self.pts[*v as usize][axis];
                let from = ids.partition_point(|v| key(v) < c - band);
                let below = ids.partition_point(|v| key(v) < c);
                let above = ids.partition_point(|v| key(v) <= c);
                let to = ids.partition_point(|v| key(v) <= c + band);
                nodes_seen += 4;
                ids[from..below]
                    .iter()
                    .chain(&ids[above..to])
                    .any(|&v| at_vertex(v, &mut items))
            } else {
                let t = line_band(p, mq, band);
                walk_tree(
                    &self.points,
                    false,
                    |bb| box_clear_of_line(p, mq, t, bb),
                    |v| {
                        items += 1;
                        cross_2d(p, mq, self.pts[v as usize]).abs() <= t && at_vertex(v, &mut items)
                    },
                    &mut nodes_seen,
                )
            };
        counters.validity_tests += nodes_seen + items;
        !blocked
    }

    /// [`bridge_at_vertices`] on the linked ring: hole `i` from its vertex
    /// `s`, after node `k`.
    fn splice(&mut self, k: u32, i: usize, s: usize, counters: &mut BridgeCounters) {
        let base = self.hole_base[i];
        let h = self.holes[i].len() as u32;
        let s = s as u32;
        let nv = self.pts.len() as u32;
        let pv = self.ring.vert[k as usize];
        let mv = base + s;
        let rec_p = self.ring.edge_of[k as usize];
        let mut last = k;
        for d in 0..=h {
            let v = base + (s + d) % h;
            let node = self.ring.insert_after(last, v, &mut counters.index_upkeep);
            self.add_copy(v, node);
            if d < h {
                self.ring.edge_of[node as usize] = v;
                self.edges[v as usize].start = node;
            }
            last = node;
        }
        let second_m = last;
        let pd = self
            .ring
            .insert_after(second_m, pv, &mut counters.index_upkeep);
        self.add_copy(pv, pd);
        self.ring.edge_of[pd as usize] = rec_p;
        self.edges[rec_p as usize].start = pd;
        let rec = self.edges.len() as u32;
        self.edges.push(RingEdge {
            a: pv,
            b: mv,
            start: k,
        });
        self.edges.push(RingEdge {
            a: mv,
            b: pv,
            start: second_m,
        });
        self.ring.edge_of[k as usize] = rec;
        self.ring.edge_of[second_m as usize] = rec + 1;
        let pair = (rec - nv) / 2;
        self.bridge_link.push(self.bridge_head[pv as usize]);
        self.bridge_head[pv as usize] = 2 * pair;
        self.bridge_link.push(self.bridge_head[mv as usize]);
        self.bridge_head[mv as usize] = 2 * pair + 1;
        if self.pts[pv as usize] != self.pts[mv as usize] {
            self.add_bridge(pair, counters);
        }
        for v in base..base + h {
            self.in_ring[v as usize] = true;
            counters.index_upkeep += self.points.revive(v) + self.loop_edges.revive(v);
        }
        counters.ring_copies += h as usize + 2;
    }

    fn add_copy(&mut self, v: u32, node: u32) {
        self.ring.next_copy[node as usize] = self.first_copy[v as usize];
        self.first_copy[v as usize] = node;
    }

    /// Adds bridge `pair` to the bridge trees: the smallest empty level
    /// takes it with every level below.
    fn add_bridge(&mut self, pair: u32, counters: &mut BridgeCounters) {
        let nv = self.pts.len();
        let mut carry = vec![pair];
        let mut level = 0;
        loop {
            if level == self.bridges.len() {
                self.bridges.push(None);
            }
            match self.bridges[level].take() {
                Some((_, ids)) => carry.extend(ids),
                None => break,
            }
            level += 1;
        }
        let boxes: Vec<[f64; 4]> = carry
            .iter()
            .map(|&b| {
                let e = self.edges[nv + 2 * b as usize];
                segment_box(self.pts[e.a as usize], self.pts[e.b as usize])
            })
            .collect();
        counters.index_upkeep += tree_build_work(carry.len());
        self.bridges[level] = Some((BoxTree::build(&boxes), carry));
    }
}

/// The bounding box `[min x, min y, max x, max y]` of a segment.
fn segment_box(a: [f64; 2], b: [f64; 2]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ]
}

// ──────────────────────────────────────── ear clipping

/// Returns true if `p` is STRICTLY inside triangle (a, b, c) (excludes
/// boundary). Points are [u2d, v2d].
///
/// Using strict interior avoids false disqualification of ear vertices when
/// the bridged polygon contains duplicate (bridge) vertices that share the
/// same position as another polygon vertex.
fn point_in_triangle_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> bool {
    let cross = |o: [f64; 2], e1: [f64; 2], q: [f64; 2]| {
        (e1[0] - o[0]) * (q[1] - o[1]) - (e1[1] - o[1]) * (q[0] - o[0])
    };
    let d1 = cross(a, b, p);
    let d2 = cross(b, c, p);
    let d3 = cross(c, a, p);
    // Strictly inside: all cross products must have the SAME sign (all positive
    // for CCW triangle) without allowing zero (boundary).
    (d1 > 0.0 && d2 > 0.0 && d3 > 0.0) || (d1 < 0.0 && d2 < 0.0 && d3 < 0.0)
}

/// True if segments AB and CD properly intersect (share an interior point).
/// Returns false if they merely share endpoints or are collinear.
fn segments_intersect_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let cross2 = |o: [f64; 2], e: [f64; 2], q: [f64; 2]| {
        (e[0] - o[0]) * (q[1] - o[1]) - (e[1] - o[1]) * (q[0] - o[0])
    };
    let d1 = cross2(c, d, a);
    let d2 = cross2(c, d, b);
    let d3 = cross2(a, b, c);
    let d4 = cross2(a, b, d);
    // Proper (non-degenerate) crossing: each segment straddles the line of the other.
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Cross-product tolerance `point_on_segment_2d` accepts as "collinear with
/// AB". Shared with the index query, which must expand its query box
/// by the band of points this admits (the tolerance divided by |AB|) so it
/// never skips a vertex the exact test could accept.
fn segment_collinear_tol(a: [f64; 2], b: [f64; 2]) -> f64 {
    crate::tol::TRIANGULATE_COLLINEAR * (trig::hypot(b[0] - a[0], b[1] - a[1]) + 1.0)
}

/// True if point P lies strictly on the open segment AB (between A and B,
/// not at the endpoints).
fn point_on_segment_2d(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    // First check collinearity: cross(AB, AP) == 0.
    let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    if cross.abs() > segment_collinear_tol(a, b) {
        return false;
    }
    // Then check that p is between a and b along the axis with the larger span.
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    if dx.abs() >= dy.abs() {
        (a[0].min(b[0]) < p[0]) && (p[0] < a[0].max(b[0]))
    } else {
        (a[1].min(b[1]) < p[1]) && (p[1] < a[1].max(b[1]))
    }
}

/// Signed area of 2D triangle (a, b, c). Positive = CCW.
fn signed_area_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]))
}

/// Ear-clip a simple polygon given as `[x3d, y3d, z3d, u2d, v2d]` vertices.
///
/// The polygon is assumed CCW in (u2d, v2d). Returns a list of triangles as
/// `[i, j, k]` index triples into the input slice, all CCW.
pub fn ear_clip(poly: &[Pt5]) -> Vec<[usize; 3]> {
    ear_clip_impl(poly, true).0
}

/// Reference implementation of [`ear_clip`] with the two-stage containment
/// pruning bypassed — an honest full scan per ear candidate, kept so the
/// executable specs and property tests can assert the pruned path returns
/// byte-for-byte identical triangulations (DEVELOPMENT.md rule 3), mirroring
/// `resolve_linear` in crates/inference. Not part of the supported API.
#[doc(hidden)]
pub fn ear_clip_reference(poly: &[Pt5]) -> (Vec<[usize; 3]>, ClipCounters) {
    ear_clip_impl(poly, false)
}

/// True if vertex `b` (with its current neighbours `a`, `c` in the remaining
/// polygon) needs the triangle-INTERIOR containment test when it is scanned
/// as a potential ear blocker.
///
/// Ear candidacy classifies `b` as convex when `signed_area_2d(a, b, c) > 0`.
/// In a weakly simple CCW polygon, a strictly convex vertex can never lie
/// strictly inside a candidate ear triangle — only reflex vertices need the
/// interior test (Eberly, "Triangulation by Ear Clipping") — so reflex and
/// degenerate vertices are kept and strictly convex ones are pruned. The
/// pruning covers ONLY the interior half of the blocked predicate: a
/// strictly convex vertex can still lie exactly ON one of a candidate
/// ear's open sides (bridged lattice geometry puts them on the diagonal;
/// imported point-touching holes run whole chains along the other two
/// sides), so the cheap `point_on_segment_2d` half is applied to every
/// remaining vertex, membership or not — see the two-tier scan in
/// [`clip_ring`].
///
/// Conservative band: hole bridging duplicates vertices and creates collinear
/// runs, so a vertex whose classification sits on the convex/reflex boundary
/// must NOT be pruned, or an interior test that could return true would be
/// skipped. `2·area / |c − a|` is `b`'s distance off the chord `a → c`, so
/// `b` is kept unless it clears the chord by more than
/// [`crate::tol::POINT_MERGE`] on the convex side (coordinates here are the
/// planar projection of kernel geometry, in meters, so the constant applies
/// unchanged).
fn must_containment_test(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let chord = trig::hypot(c[0] - a[0], c[1] - a[1]);
    signed_area_2d(a, b, c) <= 0.5 * crate::tol::POINT_MERGE * chord
}

/// Rings shorter than this scan the ring itself instead of keeping an
/// index. A size cutoff, not a geometric tolerance; typical faces (quads,
/// simple profiles) never reach it.
const INDEX_MIN_RING: usize = 16;

/// Relative slack for the enclosed-area budget guard in [`clip_ring`]: the
/// running budget accumulates one rounding error per clipped ear, so a
/// legitimate final ear can overshoot the drifted budget by a few ulps of
/// the ring's initial area (drift ≈ n·ε ≈ 1e-12 of it for the largest real
/// rings). 1e-9 dwarfs that drift while still rejecting any phantom ear of
/// consequence. A crate-local constant rather than `kernel::tol`: it
/// bounds this algorithm's own floating-point drift, not a geometric
/// length (mirrors `segment_collinear_tol`'s crate-local cross tolerance).
const RING_AREA_BUDGET_REL_SLACK: f64 = 1e-9;

// ──────────────────────────────────────── ear-clip spatial indexes

/// Items per leaf of a [`BoxTree`].
const TREE_LEAF: usize = 4;
const NO_CHILD: u32 = u32::MAX;

struct TreeNode {
    /// `[min x, min y, max x, max y]` over every item below.
    bb: [f64; 4],
    lo: u32,
    hi: u32,
    left: u32,
    right: u32,
    parent: u32,
    /// Items below this node not yet retired.
    live: u32,
}

/// A static bounding-box tree over items `0..n` (median split on the wider
/// axis of the item centers, small leaves). It never decides anything: a
/// query hands the caller every item of every leaf whose node boxes the
/// caller's `skip` did not reject, and `skip` may only reject a box that
/// cannot hold an item the caller's own test would pass.
struct BoxTree {
    nodes: Vec<TreeNode>,
    order: Vec<u32>,
    /// The leaf holding each item.
    leaf_of: Vec<u32>,
}

impl BoxTree {
    fn build(boxes: &[[f64; 4]]) -> BoxTree {
        let n = boxes.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        let mut nodes = Vec::with_capacity(2 * n / TREE_LEAF + 2);
        let mut leaf_of = vec![NO_CHILD; n];
        if n > 0 {
            Self::build_node(boxes, &mut order, 0, n, NO_CHILD, &mut nodes, &mut leaf_of);
        }
        BoxTree {
            nodes,
            order,
            leaf_of,
        }
    }

    /// Takes `item` out of the tree's live count, so a query passes over any
    /// node whose items are all retired. Returns the nodes touched.
    fn retire(&mut self, item: u32) -> usize {
        let mut node = self.leaf_of[item as usize];
        let mut touched = 0;
        while node != NO_CHILD {
            let n = &mut self.nodes[node as usize];
            n.live = n.live.saturating_sub(1);
            touched += 1;
            node = n.parent;
        }
        touched
    }

    /// Puts a retired `item` back into the tree's live count. Returns the
    /// nodes touched.
    fn revive(&mut self, item: u32) -> usize {
        let mut node = self.leaf_of[item as usize];
        let mut touched = 0;
        while node != NO_CHILD {
            let n = &mut self.nodes[node as usize];
            n.live += 1;
            touched += 1;
            node = n.parent;
        }
        touched
    }

    fn build_node(
        boxes: &[[f64; 4]],
        order: &mut [u32],
        lo: usize,
        hi: usize,
        parent: u32,
        nodes: &mut Vec<TreeNode>,
        leaf_of: &mut [u32],
    ) -> u32 {
        let mut bb = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut cmin = [f64::INFINITY; 2];
        let mut cmax = [f64::NEG_INFINITY; 2];
        for &i in &order[lo..hi] {
            let b = &boxes[i as usize];
            bb[0] = bb[0].min(b[0]);
            bb[1] = bb[1].min(b[1]);
            bb[2] = bb[2].max(b[2]);
            bb[3] = bb[3].max(b[3]);
            let center = [0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3])];
            for k in 0..2 {
                cmin[k] = cmin[k].min(center[k]);
                cmax[k] = cmax[k].max(center[k]);
            }
        }
        let id = nodes.len() as u32;
        nodes.push(TreeNode {
            bb,
            lo: lo as u32,
            hi: hi as u32,
            left: NO_CHILD,
            right: NO_CHILD,
            parent,
            live: (hi - lo) as u32,
        });
        if hi - lo <= TREE_LEAF {
            for &i in &order[lo..hi] {
                leaf_of[i as usize] = id;
            }
        } else {
            let axis = if cmax[0] - cmin[0] >= cmax[1] - cmin[1] {
                0
            } else {
                1
            };
            let mid = (lo + hi) / 2;
            order[lo..hi].select_nth_unstable_by(mid - lo, |&x, &y| {
                let (bx, by) = (&boxes[x as usize], &boxes[y as usize]);
                (bx[axis] + bx[axis + 2]).total_cmp(&(by[axis] + by[axis + 2]))
            });
            let left = Self::build_node(boxes, order, lo, mid, id, nodes, leaf_of);
            let right = Self::build_node(boxes, order, mid, hi, id, nodes, leaf_of);
            nodes[id as usize].left = left;
            nodes[id as usize].right = right;
        }
        id
    }

    /// Visits every item of every leaf reached through nodes `skip` keeps
    /// and that still hold an item not retired, stopping (returning true) when `visit` returns true. `nodes_seen`
    /// gains one per node examined.
    fn query(
        &self,
        skip: &impl Fn(&[f64; 4]) -> bool,
        visit: &mut impl FnMut(u32) -> bool,
        nodes_seen: &mut usize,
    ) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        // A median split is balanced, so the depth stays far below this.
        let mut stack = [0u32; 128];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            *nodes_seen += 1;
            if node.live == 0 || skip(&node.bb) {
                continue;
            }
            if node.left == NO_CHILD {
                for &item in &self.order[node.lo as usize..node.hi as usize] {
                    if visit(item) {
                        return true;
                    }
                }
            } else {
                stack[top] = node.left;
                stack[top + 1] = node.right;
                top += 2;
            }
        }
        false
    }
}

/// A set of `0..capacity` that answers "the smallest member at or after x"
/// in a few word reads: a 64-ary tree of bit words. The ear search walks the
/// convex vertices of a ring in ring order with it.
struct OrderedSet {
    levels: Vec<Vec<u64>>,
}

impl OrderedSet {
    fn new(capacity: usize) -> OrderedSet {
        let mut levels = Vec::new();
        let mut words = capacity.div_ceil(64).max(1);
        loop {
            levels.push(vec![0u64; words]);
            if words == 1 {
                break;
            }
            words = words.div_ceil(64);
        }
        OrderedSet { levels }
    }

    fn contains(&self, x: usize) -> bool {
        self.levels[0][x >> 6] >> (x & 63) & 1 == 1
    }

    /// Adds `x`; returns the words touched.
    fn insert(&mut self, x: usize) -> usize {
        let mut pos = x;
        let mut touched = 0;
        for level in &mut self.levels {
            let word = &mut level[pos >> 6];
            let was_empty = *word == 0;
            *word |= 1u64 << (pos & 63);
            touched += 1;
            if !was_empty {
                break;
            }
            pos >>= 6;
        }
        touched
    }

    /// Removes `x`; returns the words touched.
    fn remove(&mut self, x: usize) -> usize {
        let mut pos = x;
        let mut touched = 0;
        for level in &mut self.levels {
            let word = &mut level[pos >> 6];
            *word &= !(1u64 << (pos & 63));
            touched += 1;
            if *word != 0 {
                break;
            }
            pos >>= 6;
        }
        touched
    }

    /// The smallest member that is at least `x`.
    fn at_or_after(&self, x: usize) -> Option<usize> {
        let mut level = 0;
        let mut pos = x;
        loop {
            let words = self.levels.get(level)?;
            let w = pos >> 6;
            if w >= words.len() {
                return None;
            }
            let bits = words[w] & (!0u64 << (pos & 63));
            if bits != 0 {
                pos = (w << 6) | bits.trailing_zeros() as usize;
                break;
            }
            pos = w + 1;
            level += 1;
        }
        while level > 0 {
            level -= 1;
            pos = (pos << 6) | self.levels[level][pos].trailing_zeros() as usize;
        }
        Some(pos)
    }

    fn first(&self) -> Option<usize> {
        self.at_or_after(0)
    }
}

/// The ring being clipped, as a doubly linked list over local ids. A local
/// id is a vertex's position in the sequence `clip_ring` received, so
/// ascending id order is ring order and survives every removal.
struct Links {
    next: Vec<u32>,
    prev: Vec<u32>,
    alive: Vec<bool>,
    len: usize,
    /// The first vertex in ring order (the smallest live id).
    head: u32,
}

impl Links {
    fn new(m: usize) -> Links {
        Links {
            next: (0..m as u32).map(|i| (i + 1) % m as u32).collect(),
            prev: (0..m as u32)
                .map(|i| (i + m as u32 - 1) % m as u32)
                .collect(),
            alive: vec![true; m],
            len: m,
            head: 0,
        }
    }

    /// The live ids in ring order.
    fn in_order(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.len);
        let mut v = self.head;
        for _ in 0..self.len {
            out.push(v);
            v = self.next[v as usize];
        }
        out
    }
}

/// Is the vertex `v` of `links` convex by the loop's own test.
fn is_convex(pt: &[[f64; 2]], links: &Links, v: u32) -> bool {
    let v = v as usize;
    signed_area_2d(
        pt[links.prev[v] as usize],
        pt[v],
        pt[links.next[v] as usize],
    ) > 0.0
}

/// The distance prefilter of the blocked-vertex scan: a vertex outside the
/// ear triangle padded by `slack` never blocks it, whatever the predicate's
/// rounding would say. It is part of the definition of the output, so the
/// expressions are exactly the frozen oracle's.
///
/// `slack` is twice the scan's pad (the largest [`grid_query_pad`] of the
/// three sides). The pad argument: a vertex `point_on_segment_2d` accepts
/// lies strictly between the side's ends along the side's major axis and
/// within its collinear band, `segment_collinear_tol / |side|`, of the line,
/// and `grid_query_pad` is at least that band. The band is measured
/// perpendicular to the line, so a point just past the end of a 45 degree
/// side, still inside the major-axis range, sits up to `sqrt(2)` times the
/// band beyond the end of the side's bounding box. One pad would lose that
/// point; two keep it. The triangle test accepts only points inside the
/// triangle, within its box, and the half-plane tests below reject only
/// points more than `slack * |side|` outside a side, which is beyond the
/// band for every side. A looser prefilter would only cost tests; a tighter
/// one would change the result.
struct PaddedTriangle {
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    lo: [f64; 2],
    hi: [f64; 2],
    /// `slack * |side|` for the sides `ab`, `bc` and `ac`.
    margin: [f64; 3],
}

impl PaddedTriangle {
    fn new(a: [f64; 2], b: [f64; 2], c: [f64; 2], slack: f64) -> PaddedTriangle {
        let side = |o: [f64; 2], e: [f64; 2]| slack * trig::hypot(e[0] - o[0], e[1] - o[1]);
        PaddedTriangle {
            a,
            b,
            c,
            lo: [
                a[0].min(b[0]).min(c[0]) - slack,
                a[1].min(b[1]).min(c[1]) - slack,
            ],
            hi: [
                a[0].max(b[0]).max(c[0]) + slack,
                a[1].max(b[1]).max(c[1]) + slack,
            ],
            margin: [side(a, b), side(b, c), side(a, c)],
        }
    }

    /// True if `p` is inside the padded triangle: its padded bounding box
    /// and the three padded side half-planes (each side's cross product
    /// taken from the same origin as `point_on_segment_2d`'s for it).
    fn admits(&self, p: [f64; 2]) -> bool {
        for k in 0..2 {
            if p[k] < self.lo[k] || p[k] > self.hi[k] {
                return false;
            }
        }
        let cross = |o: [f64; 2], e: [f64; 2]| {
            (e[0] - o[0]) * (p[1] - o[1]) - (e[1] - o[1]) * (p[0] - o[0])
        };
        !(cross(self.a, self.b) < -self.margin[0]
            || cross(self.b, self.c) < -self.margin[1]
            || cross(self.a, self.c) > self.margin[2])
    }

    /// True if no point of the box `bb` can pass [`Self::admits`]. A box is
    /// skipped only when every point of it fails one test by more than the
    /// rounding of that test's cross product (see [`box_cross_range`]), so
    /// the answer never rejects a point `admits` accepts.
    fn rejects_box(&self, bb: &[f64; 4]) -> bool {
        if bb[2] < self.lo[0] || bb[0] > self.hi[0] || bb[3] < self.lo[1] || bb[1] > self.hi[1] {
            return true;
        }
        let (_, hi_ab, err_ab) = box_cross_range(self.a, self.b, bb);
        if hi_ab + err_ab < -self.margin[0] {
            return true;
        }
        let (_, hi_bc, err_bc) = box_cross_range(self.b, self.c, bb);
        if hi_bc + err_bc < -self.margin[1] {
            return true;
        }
        let (lo_ac, _, err_ac) = box_cross_range(self.a, self.c, bb);
        lo_ac - err_ac > self.margin[2]
    }
}

/// The smallest and largest value the cross product
/// `(e.x - o.x) * (q.y - o.y) - (e.y - o.y) * (q.x - o.x)`, as the loop
/// evaluates it, takes over the corners of `bb`, and a bound on how far the
/// evaluation at any point of `bb` can lie from those corner values: the
/// cross product is linear in `q`, so its extremes over the box are at the
/// corners, and each evaluation is off by a few units of rounding times the
/// size of its two products. 16 epsilons covers the two products, the
/// subtraction, the corner's own rounding and the point's, with room.
fn box_cross_range(o: [f64; 2], e: [f64; 2], bb: &[f64; 4]) -> (f64, f64, f64) {
    let dx = e[0] - o[0];
    let dy = e[1] - o[1];
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for qx in [bb[0], bb[2]] {
        for qy in [bb[1], bb[3]] {
            let v = dx * (qy - o[1]) - dy * (qx - o[0]);
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    let reach_x = (bb[0] - o[0]).abs().max((bb[2] - o[0]).abs());
    let reach_y = (bb[1] - o[1]).abs().max((bb[3] - o[1]).abs());
    let err = 16.0 * f64::EPSILON * (dx.abs() * reach_y + dy.abs() * reach_x);
    (lo, hi, err)
}

/// The distance prefilter of the diagonal-crossing test: an edge whose
/// closed bounding box misses the diagonal's never crosses it.
fn segment_boxes_touch(a: [f64; 2], c: [f64; 2], d: [f64; 2], e: [f64; 2]) -> bool {
    (0..2).all(|k| d[k].min(e[k]) <= a[k].max(c[k]) && d[k].max(e[k]) >= a[k].min(c[k]))
}

/// One static tree of ring edges.
struct EdgeLevel {
    tree: BoxTree,
    edges: Vec<(u32, u32)>,
}

/// Edges held in the unsorted buffer before they are merged into a tree.
const EDGE_BUFFER: usize = 8;

/// Where an edge sits in the ladder: no tree (a buffer entry, or none).
const NOT_IN_TREE: (u32, u32) = (u32::MAX, u32::MAX);

/// Bounding-box trees over the ring's live vertices and live edges, kept
/// current as ears leave. A vertex or edge that leaves is retired in its
/// tree, so a query passes over a node whose items are all gone; a tree is
/// rebuilt when dead entries outnumber live ones. Edges enter too: the new
/// edge of each clip goes to a small buffer and merges into a logarithmic
/// ladder of static trees, and an edge is live when its tail is alive and
/// still points at its head. Both trees only narrow the candidates; the
/// predicates decide.
struct ClipIndex {
    points: BoxTree,
    /// Item of `points` to local id.
    point_ids: Vec<u32>,
    /// Local id to its item of `points`.
    point_item: Vec<u32>,
    levels: Vec<Option<EdgeLevel>>,
    buffer: Vec<(u32, u32)>,
    /// Entries held in `levels` and `buffer`, stale ones included.
    edges_held: usize,
    /// The ladder level and item of the edge leaving each local id.
    edge_slot: Vec<(u32, u32)>,
}

impl ClipIndex {
    fn build(pt: &[[f64; 2]], links: &Links, work: &mut usize) -> ClipIndex {
        let m = pt.len();
        let mut ix = ClipIndex {
            points: BoxTree {
                nodes: Vec::new(),
                order: Vec::new(),
                leaf_of: Vec::new(),
            },
            point_ids: Vec::new(),
            point_item: vec![u32::MAX; m],
            levels: Vec::new(),
            buffer: Vec::new(),
            edges_held: 0,
            edge_slot: vec![NOT_IN_TREE; m],
        };
        *work += 2 * m;
        ix.rebuild_points(pt, links, work);
        ix.rebuild_edges(pt, links, work);
        ix
    }

    fn rebuild_points(&mut self, pt: &[[f64; 2]], links: &Links, work: &mut usize) {
        let ids = links.in_order();
        let boxes: Vec<[f64; 4]> = ids
            .iter()
            .map(|&v| {
                let p = pt[v as usize];
                [p[0], p[1], p[0], p[1]]
            })
            .collect();
        self.points = BoxTree::build(&boxes);
        *work += ids.len() + self.points.nodes.len();
        self.point_item.fill(u32::MAX);
        for (item, &id) in ids.iter().enumerate() {
            self.point_item[id as usize] = item as u32;
        }
        self.point_ids = ids;
    }

    fn edge_box(pt: &[[f64; 2]], t: u32, h: u32) -> [f64; 4] {
        let (a, b) = (pt[t as usize], pt[h as usize]);
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ]
    }

    /// Builds the tree for `edges` as ladder level `level` and records where
    /// each one sits.
    fn make_level(
        &mut self,
        pt: &[[f64; 2]],
        level: usize,
        edges: Vec<(u32, u32)>,
        work: &mut usize,
    ) {
        let boxes: Vec<[f64; 4]> = edges
            .iter()
            .map(|&(t, h)| Self::edge_box(pt, t, h))
            .collect();
        let tree = BoxTree::build(&boxes);
        *work += edges.len() + tree.nodes.len();
        for (item, &(t, _)) in edges.iter().enumerate() {
            self.edge_slot[t as usize] = (level as u32, item as u32);
        }
        self.levels[level] = Some(EdgeLevel { tree, edges });
    }

    fn rebuild_edges(&mut self, pt: &[[f64; 2]], links: &Links, work: &mut usize) {
        let edges: Vec<(u32, u32)> = links
            .in_order()
            .into_iter()
            .map(|t| (t, links.next[t as usize]))
            .collect();
        self.levels.clear();
        self.buffer.clear();
        self.edge_slot.fill(NOT_IN_TREE);
        self.edges_held = edges.len();
        let mut level = 0;
        while EDGE_BUFFER << level < edges.len() {
            level += 1;
        }
        self.levels.resize_with(level + 1, || None);
        self.make_level(pt, level, edges, work);
    }

    fn live(links: &Links, t: u32, h: u32) -> bool {
        links.alive[t as usize] && links.next[t as usize] == h
    }

    /// Retires the edge leaving `tail`, if a tree holds it.
    fn retire_edge(&mut self, tail: u32, work: &mut usize) {
        let (level, item) = self.edge_slot[tail as usize];
        if level != u32::MAX {
            if let Some(l) = self.levels[level as usize].as_mut() {
                *work += l.tree.retire(item);
            }
            self.edge_slot[tail as usize] = NOT_IN_TREE;
        }
    }

    /// The ear's vertex `curr` has left the ring (`links` is already
    /// updated) and the edge `prev -> next` replaced the two edges at it.
    fn on_remove(
        &mut self,
        pt: &[[f64; 2]],
        links: &Links,
        (prev, curr, next): (u32, u32, u32),
        work: &mut usize,
    ) {
        let item = self.point_item[curr as usize];
        if item != u32::MAX {
            *work += self.points.retire(item);
        }
        self.retire_edge(prev, work);
        self.retire_edge(curr, work);
        self.buffer.push((prev, next));
        self.edges_held += 1;
        *work += 1;
        if self.buffer.len() >= EDGE_BUFFER {
            let mut gather: Vec<(u32, u32)> = std::mem::take(&mut self.buffer)
                .into_iter()
                .filter(|&(t, h)| Self::live(links, t, h))
                .collect();
            let mut level = 0;
            loop {
                if level == self.levels.len() {
                    self.levels.push(None);
                }
                match self.levels[level].take() {
                    None => break,
                    Some(l) => {
                        gather.extend(
                            l.edges
                                .into_iter()
                                .filter(|&(t, h)| Self::live(links, t, h)),
                        );
                        level += 1;
                    }
                }
            }
            *work += gather.len();
            self.make_level(pt, level, gather, work);
            self.edges_held = self.buffer.len()
                + self
                    .levels
                    .iter()
                    .flatten()
                    .map(|l| l.edges.len())
                    .sum::<usize>();
        }
        if self.point_ids.len() > 2 * links.len + 64 {
            self.rebuild_points(pt, links, work);
        }
        if self.edges_held > 2 * links.len + 64 {
            self.rebuild_edges(pt, links, work);
        }
    }

    /// Offers `visit` every live vertex that can pass `tri.admits`; stops
    /// when it returns true. `work` gains the nodes examined and the dead
    /// entries passed over.
    fn visit_near(
        &self,
        tri: &PaddedTriangle,
        links: &Links,
        visit: &mut impl FnMut(u32) -> bool,
        work: &mut usize,
    ) -> bool {
        let mut passed_over = 0;
        let found = self.points.query(
            &|bb| tri.rejects_box(bb),
            &mut |item| {
                let id = self.point_ids[item as usize];
                if !links.alive[id as usize] {
                    passed_over += 1;
                    return false;
                }
                visit(id)
            },
            work,
        );
        *work += passed_over;
        found
    }

    /// Is there a live vertex other than `v` at `v`'s position. `work` gains
    /// the vertices offered and the nodes examined.
    fn shares_position(&self, pt: &[[f64; 2]], links: &Links, v: u32, work: &mut usize) -> bool {
        let p = pt[v as usize];
        let mut offered = 0;
        let found = self.points.query(
            &|bb| p[0] < bb[0] || p[0] > bb[2] || p[1] < bb[1] || p[1] > bb[3],
            &mut |item| {
                offered += 1;
                let id = self.point_ids[item as usize];
                id != v && links.alive[id as usize] && pt[id as usize] == p
            },
            work,
        );
        *work += offered;
        found
    }

    /// The sum of [`winding_step`] at `p` over the live ring edges. `work`
    /// gains the edges offered and the nodes examined.
    fn winding(&self, pt: &[[f64; 2]], links: &Links, p: [f64; 2], work: &mut usize) -> i32 {
        // An edge adds nothing when the ray's line misses it, or when it lies
        // wholly toward -u of `p`: rounding is monotone, so the side test
        // cannot then report `p` on the ray's side of it.
        let skip = |bb: &[f64; 4]| bb[1] > p[1] || bb[3] <= p[1] || bb[2] < p[0];
        let mut winding = 0;
        let mut offered = 0;
        let mut add = |t: u32, h: u32| {
            offered += 1;
            if Self::live(links, t, h) {
                winding += winding_step(pt[t as usize], pt[h as usize], p);
            }
        };
        for &(t, h) in &self.buffer {
            add(t, h);
        }
        for level in self.levels.iter().flatten() {
            level.tree.query(
                &skip,
                &mut |item| {
                    let (t, h) = level.edges[item as usize];
                    add(t, h);
                    false
                },
                work,
            );
        }
        *work += offered;
        winding
    }

    /// The tail of a live ring edge not touching `prev`, `curr` or `next`
    /// whose box touches the diagonal `a -> c`'s and which properly crosses
    /// it, if there is one.
    /// `work` gains the edges offered and the nodes examined.
    fn diagonal_crossed(
        &self,
        pt: &[[f64; 2]],
        links: &Links,
        diagonal: [[f64; 2]; 2],
        skip_ids: [u32; 3],
        work: &mut usize,
    ) -> Option<u32> {
        let [a, c] = diagonal;
        let lo = [a[0].min(c[0]), a[1].min(c[1])];
        let hi = [a[0].max(c[0]), a[1].max(c[1])];
        // A box whose every point lies strictly on one side of the
        // diagonal's line, by more than the rounding of the side test, holds
        // no edge with endpoints on both sides.
        let skip = |bb: &[f64; 4]| {
            if bb[2] < lo[0] || bb[0] > hi[0] || bb[3] < lo[1] || bb[1] > hi[1] {
                return true;
            }
            let (low, high, err) = box_cross_range(a, c, bb);
            low - err > 0.0 || high + err < 0.0
        };
        let hit = |t: u32, h: u32, work: &mut usize| -> bool {
            *work += 1;
            if !Self::live(links, t, h) || skip_ids.contains(&t) || skip_ids.contains(&h) {
                return false;
            }
            let (d, e) = (pt[t as usize], pt[h as usize]);
            segment_boxes_touch(a, c, d, e) && segments_intersect_2d(a, c, d, e)
        };
        for &(t, h) in &self.buffer {
            if hit(t, h, work) {
                return Some(t);
            }
        }
        for level in self.levels.iter().flatten() {
            let mut offered = 0;
            let mut crossing = None;
            level.tree.query(
                &skip,
                &mut |item| {
                    let (t, h) = level.edges[item as usize];
                    let crossed = hit(t, h, &mut offered);
                    if crossed {
                        crossing = Some(t);
                    }
                    crossed
                },
                work,
            );
            *work += offered;
            if crossing.is_some() {
                return crossing;
            }
        }
        None
    }
}

/// What the ring edge `d -> e` adds to the winding number of the ring around
/// `p`: the signed count of its crossing the ray from `p` toward +u. An edge
/// crosses when it straddles `p`'s v-coordinate, its lower end included and
/// its upper end not, so a vertex level with `p` is counted once; the sign of
/// one cross product says whether `p` is on the ray's side of it. No
/// tolerance.
fn winding_step(d: [f64; 2], e: [f64; 2], p: [f64; 2]) -> i32 {
    let upward = d[1] <= p[1] && e[1] > p[1];
    let downward = e[1] <= p[1] && d[1] > p[1];
    if !upward && !downward {
        return 0;
    }
    let cross = (e[0] - d[0]) * (p[1] - d[1]) - (e[1] - d[1]) * (p[0] - d[0]);
    if upward && cross > 0.0 {
        1
    } else if downward && cross < 0.0 {
        -1
    } else {
        0
    }
}

/// Everything `clip_ring` keeps current for the ring it clips: the linked
/// ring, the local coordinates, the set of convex vertices, the interior-test
/// flags and, for a large ring, the [`ClipIndex`].
struct ClipRing {
    pt: Vec<[f64; 2]>,
    links: Links,
    /// Convex by the loop's own test: `signed_area_2d(prev, v, next) > 0.0`.
    convex: OrderedSet,
    /// The reflex (and near-degenerate) vertices that need the interior test
    /// when pruning; empty when the ring was never pruned.
    in_test: Vec<bool>,
    index: Option<ClipIndex>,
    /// For each vertex, the vertex that last blocked its ear and the tail of
    /// the edge that last crossed its diagonal (`u32::MAX`: none). A
    /// candidate is blocked when ANY vertex or edge blocks it, so testing
    /// the last witness first changes no answer; it only spares the index
    /// query when the same blocker still stands, as it does for a convex
    /// vertex tried again after every clip.
    blocker_vertex: Vec<u32>,
    blocker_edge: Vec<u32>,
}

impl ClipRing {
    fn new(
        poly: &[[f64; 5]],
        indices: &[usize],
        prune: bool,
        counters: &mut ClipCounters,
    ) -> ClipRing {
        let m = indices.len();
        let pt: Vec<[f64; 2]> = indices.iter().map(|&i| [poly[i][3], poly[i][4]]).collect();
        let links = Links::new(m);
        counters.ring_setup += 2 * m;
        let mut convex = OrderedSet::new(m);
        for v in 0..m as u32 {
            if is_convex(&pt, &links, v) {
                convex.insert(v as usize);
            }
        }
        counters.ring_setup += m;
        let mut in_test = Vec::new();
        let mut index = None;
        if prune {
            in_test = (0..m)
                .map(|k| must_containment_test(pt[(k + m - 1) % m], pt[k], pt[(k + 1) % m]))
                .collect();
            counters.ring_setup += m;
            if m >= INDEX_MIN_RING {
                index = Some(ClipIndex::build(&pt, &links, &mut counters.ring_setup));
            }
        }
        let witnesses = if index.is_some() { m } else { 0 };
        counters.ring_setup += 2 * witnesses;
        ClipRing {
            pt,
            links,
            convex,
            in_test,
            index,
            blocker_vertex: vec![u32::MAX; witnesses],
            blocker_edge: vec![u32::MAX; witnesses],
        }
    }

    /// Is there another remaining vertex at `v`'s position, compared with
    /// `==` on both coordinates.
    fn shares_position(&self, v: u32, work: &mut usize) -> bool {
        if let Some(ix) = &self.index {
            return ix.shares_position(&self.pt, &self.links, v, work);
        }
        let p = self.pt[v as usize];
        let mut other = self.links.head;
        for _ in 0..self.links.len {
            *work += 1;
            if other != v && self.pt[other as usize] == p {
                return true;
            }
            other = self.links.next[other as usize];
        }
        false
    }

    /// How many times the remaining ring winds counterclockwise around `p`.
    fn winding(&self, p: [f64; 2], work: &mut usize) -> i32 {
        if let Some(ix) = &self.index {
            return ix.winding(&self.pt, &self.links, p, work);
        }
        let mut winding = 0;
        let mut tail = self.links.head;
        for _ in 0..self.links.len {
            *work += 1;
            let head = self.links.next[tail as usize];
            winding += winding_step(self.pt[tail as usize], self.pt[head as usize], p);
            tail = head;
        }
        winding
    }

    /// Takes the vertex `v` out of the ring and updates everything that
    /// depends on its neighbours. `prune` says whether the interior-test
    /// flags are still in use.
    fn remove(&mut self, v: u32, prune: bool, counters: &mut ClipCounters) {
        let (p, n) = (self.links.prev[v as usize], self.links.next[v as usize]);
        self.links.next[p as usize] = n;
        self.links.prev[n as usize] = p;
        self.links.alive[v as usize] = false;
        self.links.len -= 1;
        if self.links.head == v {
            self.links.head = n;
        }
        counters.ring_moves += 2;
        counters.convex_upkeep += 1 + self.convex.remove(v as usize);
        for u in [p, n] {
            let want = is_convex(&self.pt, &self.links, u);
            let has = self.convex.contains(u as usize);
            counters.convex_upkeep += 1;
            if want && !has {
                counters.convex_upkeep += self.convex.insert(u as usize);
            } else if !want && has {
                counters.convex_upkeep += self.convex.remove(u as usize);
            }
        }
        if prune {
            // The clipped vertex leaves the interior-test set; the removal
            // changes the interior angle of exactly its two neighbours, so
            // only they are reclassified.
            self.in_test[v as usize] = false;
            counters.convex_upkeep += 3;
            for u in [p, n] {
                let (vp, vn) = (self.links.prev[u as usize], self.links.next[u as usize]);
                self.in_test[u as usize] = must_containment_test(
                    self.pt[vp as usize],
                    self.pt[u as usize],
                    self.pt[vn as usize],
                );
            }
        }
        if let Some(ix) = &mut self.index {
            ix.on_remove(&self.pt, &self.links, (p, v, n), &mut counters.index_upkeep);
        }
    }
}

/// Padding for the index query box contributed by one triangle side
/// `a → c` (the caller takes the max over all three sides): the
/// closed-triangle containment is covered by the box itself with
/// [`crate::tol::POINT_MERGE`] of slack for round-off, and the on-side
/// test additionally admits `point_on_segment_2d`'s collinear band, whose
/// half-width is its cross tolerance over the side length — a point that
/// test accepts sits strictly between `a` and `c` on the major axis and
/// within the band off the line, so it lies inside the side's bounding
/// box (a subset of the triangle's) inflated by the band, and the padded
/// query can never skip it. For a near-zero side (bridge-remnant slivers)
/// the band — and so the padding — grows unboundedly and the query
/// degrades to scanning every cell, which is exactly the conservative
/// full scan.
fn grid_query_pad(a: [f64; 2], c: [f64; 2]) -> f64 {
    let diagonal = trig::hypot(c[0] - a[0], c[1] - a[1]);
    crate::tol::POINT_MERGE.max(segment_collinear_tol(a, c) / diagonal)
}

/// Work counters returned by [`ear_clip_impl`], consumed by the executable
/// specs. They count work done, never results, so whoever replaces a
/// structure counts the same kind of work in its replacement: a scan, shift
/// or allocation left uncounted is invisible to the ratio tests.
///
/// `containment_tests` feeds the pruning perf spec
/// (`wall_with_holes_prunes_containment_tests`) and `fallback_passes` makes
/// the no-ear recovery observable, so a reintroduced no-progress spin fails
/// its O(n) bound instead of silently draining the safety counter.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ClipCounters {
    /// Per-vertex blocked-predicate evaluations (either tier).
    containment_tests: usize,
    /// Full ring passes that found no valid ear and entered the fallback.
    fallback_passes: usize,
    /// Work of the diagonal-crossing test: one per ring edge it is offered,
    /// plus one per index node it visits to find them.
    edge_tests: usize,
    /// Work of the blocked-vertex scan and of the lookup for a second vertex
    /// at an ear's apex: one per vertex offered, plus one per index node
    /// visited and dead entry passed over to find them.
    vertex_tests: usize,
    /// Ring positions the ear search examines.
    ear_search_steps: usize,
    /// Ring entries shifted or copied to keep the ring after a removal (the
    /// two links written) or a split.
    ring_moves: usize,
    /// Work to keep the vertex and edge indexes current as ears leave: one
    /// per entry examined, moved or inserted and per node visited on an
    /// insert or a removal, rebuilds included.
    index_upkeep: usize,
    /// Work to keep the per-vertex sets current (the interior-test flags,
    /// and any set of convex candidates): one per flag written and per
    /// element inserted or removed, plus one per element shifted or node
    /// visited to do it.
    convex_upkeep: usize,
    /// Work done once per ring or sub-ring before its first ear: one per
    /// entry of every array, list or index filled or scanned, whether sized
    /// by the ring or by the whole polygon.
    ring_setup: usize,
    /// Work of the ear check: one per ring edge it is offered, plus one per
    /// index node it visits to find them.
    winding_tests: usize,
}

/// Shared body of `ear_clip`/`ear_clip_reference`: with `prune` set, the
/// per-candidate blocked scan is two-tier — vertices in the maintained
/// interior-test set (see [`must_containment_test`]) get the full blocked
/// predicate, every other remaining vertex only the on-side
/// `point_on_segment_2d` half (a strictly convex vertex cannot lie strictly
/// inside the candidate triangle, but can lie exactly on one of its open
/// sides) — and, for large rings, only the vertices a [`ClipIndex`] finds
/// near the candidate are visited. Without `prune`, every remaining vertex
/// gets the full predicate. Both paths apply the two exact distance
/// prefilters ([`PaddedTriangle`], [`segment_boxes_touch`]): a vertex or edge
/// beyond them never blocks, which an index can honor and a scan of every
/// pair cannot tell from a rounding artifact. Pruning only skips interior tests that cannot return true,
/// so both paths emit identical triangulations on any weakly simple input —
/// which bridging kernel-valid loops produces, and which clipping a
/// validated ear preserves (the no-ear fallbacks in [`clip_ring`] are also
/// prune-independent, so the guarantee survives them).
///
/// Rings are processed off a work stack because the no-ear fallback can
/// split a pinched ring (see [`clip_ring`]) into two independent sub-rings.
fn ear_clip_impl(poly: &[[f64; 5]], prune: bool) -> (Vec<[usize; 3]>, ClipCounters) {
    let n = poly.len();
    if n < 3 {
        return (Vec::new(), ClipCounters::default());
    }
    let mut triangles: Vec<[usize; 3]> = Vec::with_capacity(n - 2);
    let mut counters = ClipCounters::default();
    let mut rings: Vec<Vec<usize>> = vec![(0..n).collect()];
    while let Some(ring) = rings.pop() {
        clip_ring(poly, ring, prune, &mut triangles, &mut rings, &mut counters);
    }
    (triangles, counters)
}

/// Signed area of a ring of `poly` indices, in projected (u, v)
/// coordinates. Positive = CCW. Computed as a triangle fan anchored at the
/// ring's first vertex rather than a raw shoelace: the raw form multiplies
/// absolute coordinates, so its cancellation error grows with the ring's
/// distance from the origin squared (imported models sit at site
/// coordinates hundreds of meters out), and the enclosed-area budget guard
/// in [`clip_ring`] compares this value against vertex-relative
/// [`signed_area_2d`] ear areas to within a slack that error would dwarf.
fn ring_area_2d(poly: &[[f64; 5]], ring: &[usize]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let p0 = [poly[ring[0]][3], poly[ring[0]][4]];
    let mut sum = 0.0f64;
    for k in 1..ring.len() - 1 {
        sum += signed_area_2d(
            p0,
            [poly[ring[k]][3], poly[ring[k]][4]],
            [poly[ring[k + 1]][3], poly[ring[k + 1]][4]],
        );
    }
    sum
}

/// True if the segment joining ring positions `i` and `j` is a diagonal the
/// ring's region can be split along: positive length, touching no other
/// ring vertex, properly crossing no ring edge, both sub-rings positively
/// oriented, and interior to the ring (midpoint even-odd test — the other
/// conditions guarantee the diagonal doesn't leave the region between
/// boundary contacts, so one interior point decides for the whole segment).
fn valid_split_diagonal(poly: &[[f64; 5]], ring: &[usize], i: usize, j: usize) -> bool {
    let m = ring.len();
    let p2 = |k: usize| [poly[ring[k]][3], poly[ring[k]][4]];
    let a = p2(i);
    let b = p2(j);
    if a == b {
        return false;
    }
    // No ring vertex strictly interior to the diagonal.
    for k in 0..m {
        if k == i || k == j {
            continue;
        }
        if point_on_segment_2d(a, b, p2(k)) {
            return false;
        }
    }
    // No proper crossing with any ring edge.
    for k in 0..m {
        let k2 = (k + 1) % m;
        if k == i || k == j || k2 == i || k2 == j {
            continue;
        }
        if segments_intersect_2d(a, b, p2(k), p2(k2)) {
            return false;
        }
    }
    // Both sub-rings enclose area counter-clockwise (a negative side would
    // mean the diagonal cuts a hole loop off, or lies outside the region).
    if ring_area_2d(poly, &ring[i..=j]) <= 0.0
        || ring_area_2d(poly, &[&ring[j..], &ring[..=i]].concat()) <= 0.0
    {
        return false;
    }
    // Midpoint strictly inside the ring (even-odd rule).
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let mut inside = false;
    let mut kp = m - 1;
    for k in 0..m {
        let pk = p2(k);
        let pp = p2(kp);
        if (pk[1] > mid[1]) != (pp[1] > mid[1]) {
            let cross_x = pp[0] + (mid[1] - pp[1]) * (pk[0] - pp[0]) / (pk[1] - pp[1]);
            if mid[0] < cross_x {
                inside = !inside;
            }
        }
        kp = k;
    }
    inside
}

/// Ear-clips one ring (a cyclic list of indices into `poly`), appending
/// triangles to `triangles`. When a pass over the ring finds no valid ear —
/// which cannot happen for a simple polygon (two-ears theorem) but does for
/// the weakly simple output of hole bridging, whose duplicated bridge
/// vertices can pinch the ring — recovery is attempted in order:
///
/// 1. Remove one exactly-degenerate vertex (zero signed area with its
///    neighbours: a coincident bridge remnant, spike tip, or collinear run)
///    without emitting a triangle. The removed triangle has zero area, so
///    the enclosed region is untouched.
/// 2. Split the ring along a valid interior diagonal (see
///    [`valid_split_diagonal`]) into two sub-rings that share the diagonal
///    as an edge. The sub-rings enclose the same region between them, each
///    is strictly smaller than the ring, and pinch-attached hole loops stay
///    attached to whichever side they belong, so this always progresses
///    honestly. Sub-rings go onto `pending` and are clipped independently.
/// 3. Force-remove the first convex vertex (emitting its triangle). The
///    remainder is no longer guaranteed weakly simple, so the reflex-only
///    pruning argument stops holding: pruning is demoted to the full
///    containment scan for the rest of this ring.
/// 4. Give up on this ring: with no convex vertex the remainder winds the
///    wrong way and has no honest triangles left. Stopping keeps the loop
///    from re-scanning an unchanged ring until the safety counter drains —
///    the measured 3-second pathology on real vent-hole faces.
///
/// Independent of the vertex tests, every accepted ear must also fit the
/// ring's remaining enclosed-area budget (the shoelace area at entry,
/// less each clipped ear). A pinched ring can collapse to a zero-area
/// "bowtie" — two coincident boundary passes plus a leftover chord —
/// whose final triangle passes every strict vertex test because its only
/// witness duplicates one of its own corners; its area, though, exceeds
/// the (spent) budget, so the guard rejects it and the degenerate-vertex
/// fallback dissolves the bowtie without emitting. Point-touching hole
/// rings from imported models hit this (see
/// `point_touching_holes_are_area_honest`).
///
/// An ear whose apex position another remaining vertex shares is checked
/// further: every remaining vertex gets the full blocked predicate, and the
/// remaining ring must wind once around the ear's centroid. Holes that touch
/// at corners make such ears. Forced removal is not checked.
///
/// "Shares a position" is `==` on both coordinates, with no tolerance. It
/// relies on two copies of one corner being bit-equal: a pair that differed
/// in its last bits would pass unnoticed as two separate corners. Distinct
/// vertices closer than [`crate::tol::MAKING`] do occur, in imported
/// meshes, and count as separate corners.
fn clip_ring(
    poly: &[[f64; 5]],
    indices: Vec<usize>,
    prune: bool,
    triangles: &mut Vec<[usize; 3]>,
    pending: &mut Vec<Vec<usize>>,
    counters: &mut ClipCounters,
) {
    let p2 = |i: usize| [poly[i][3], poly[i][4]];
    let m0 = indices.len();
    if m0 < 3 {
        return;
    }
    if m0 == 3 {
        // Single triangle — emit only if CCW (non-degenerate).
        if signed_area_2d(p2(indices[0]), p2(indices[1]), p2(indices[2])) > 0.0 {
            triangles.push([indices[0], indices[1], indices[2]]);
        }
        return;
    }

    // Enclosed-area budget for the guard described above. The slack covers
    // the one rounding error each subtraction can add; it is relative to
    // the ring's own area, so a zero-area bowtie ring gets zero slack and
    // every positive ear is rejected outright.
    let mut area_budget = ring_area_2d(poly, &indices);
    counters.ring_setup += m0;
    let area_slack = RING_AREA_BUDGET_REL_SLACK * area_budget.abs();

    // The ring as a linked list over local ids (positions in `indices`),
    // with the set of convex vertices, the interior-test set for the pruned
    // path (the reflex and, conservatively, near-degenerate vertices; the
    // flag only downgrades the test of a vertex, never skips it) and, for a
    // large pruned ring, the spatial index. `prune` stays true only while
    // the ring is weakly simple; the index outlives it.
    let mut prune = prune;
    let mut ring = ClipRing::new(poly, &indices, prune, counters);

    // Ear clipping. The ear is the first convex vertex in ring order that
    // fits the area budget, whose triangle no vertex blocks and whose
    // diagonal crosses no edge, exactly as a walk over every ring position
    // from the start would find it. The walk visits only the convex
    // vertices, and the blocked-vertex and diagonal-crossing questions go to
    // the index: only the vertices and edges whose boxes meet the padded
    // triangle or the diagonal are asked. Removing an ear is constant work
    // plus the upkeep of the sets and the index.
    let mut safety = m0 * m0 + m0; // iteration bound
    while ring.links.len > 3 {
        safety = safety.saturating_sub(1);
        if safety == 0 {
            break; // degenerate / non-simple polygon guard
        }

        let mut ear_found = false;
        let mut cursor = ring.convex.first();
        while let Some(curr_at) = cursor {
            cursor = ring.convex.at_or_after(curr_at + 1);
            counters.ear_search_steps += 1;
            let curr = curr_at as u32;
            let prev = ring.links.prev[curr_at];
            let next = ring.links.next[curr_at];

            let a = ring.pt[prev as usize];
            let b = ring.pt[curr_at];
            let c = ring.pt[next as usize];

            // `curr` is a convex (ear) vertex: cross(b-a, c-a) > 0.
            let ear_area = signed_area_2d(a, b, c);
            debug_assert!(ear_area > 0.0);
            // Enclosed-area budget guard (see the doc comment above): an
            // honest ear never exceeds what the ring still encloses.
            if ear_area > area_budget + area_slack {
                continue;
            }

            // Sliver candidates test every vertex with the full predicate:
            // when the ear's own apex sits within [`must_containment_test`]'s
            // band of its chord, the triangle is numerically degenerate and
            // the strict cross-product signs `point_in_triangle_2d` computes
            // are rounding noise, so a vertex that is not a reflex one can
            // test "strictly inside". Exact-collinear lattice walls are where
            // this fires (the proptest seed in proptest-regressions/triangulate.txt
            // pinned a convex far-off blocker that reflex-only pruning
            // skipped).
            let sliver = prune && must_containment_test(a, b, c);

            // Another remaining vertex at the apex: the ring may run out
            // along two edges of a hole and back, leaving a convex corner
            // that lies over the hole (see the ear check below).
            let doubled = ring.shares_position(curr, &mut counters.vertex_tests);

            // Is any other polygon vertex strictly inside the triangle
            // (a, b, c), or strictly on one of its OPEN sides? The interior
            // half of the predicate is needed only for interior-test-set
            // vertices (reflex pruning); the on-side half applies to EVERY
            // remaining vertex, because a strictly convex vertex can sit
            // exactly on the diagonal (bridged lattice geometry) — and a
            // pinched ring can run a whole chain exactly along the
            // prev→curr or curr→next edge (imported point-touching holes),
            // where clipping the ear would cover non-region area. Strict
            // on-segment tests keep coordinate-duplicates of the ear's own
            // corners (zero-width corridor hubs) from blocking.
            //
            // A vertex outside the triangle padded by twice the scan's pad
            // never blocks (`PaddedTriangle`); that is the exact prefilter
            // the output is defined with, on every path. The index hands
            // over a superset of the vertices that pass it.
            let slack = 2.0
                * grid_query_pad(a, c)
                    .max(grid_query_pad(a, b))
                    .max(grid_query_pad(b, c));
            let tri = PaddedTriangle::new(a, b, c, slack);
            let pt = &ring.pt;
            let in_test = &ring.in_test;
            let mut test_one = |other: u32, full: bool| -> bool {
                counters.vertex_tests += 1;
                if other == prev || other == curr || other == next {
                    return false;
                }
                let p = pt[other as usize];
                counters.containment_tests += 1;
                if !tri.admits(p) {
                    return false;
                }
                (full && point_in_triangle_2d(a, b, c, p))
                    || point_on_segment_2d(a, c, p)
                    || point_on_segment_2d(a, b, p)
                    || point_on_segment_2d(b, c, p)
            };
            let mut blocked = false;
            if let Some(index) = &ring.index {
                let full = |other: u32| sliver || doubled || !prune || in_test[other as usize];
                let witness = ring.blocker_vertex[curr_at];
                if witness != u32::MAX && ring.links.alive[witness as usize] {
                    blocked = test_one(witness, full(witness));
                }
                if !blocked {
                    let mut work = 0;
                    let mut blocker = u32::MAX;
                    blocked = index.visit_near(
                        &tri,
                        &ring.links,
                        &mut |other| {
                            let blocks = test_one(other, full(other));
                            if blocks {
                                blocker = other;
                            }
                            blocks
                        },
                        &mut work,
                    );
                    counters.vertex_tests += work;
                    if blocked {
                        ring.blocker_vertex[curr_at] = blocker;
                    }
                }
            } else {
                let mut other = ring.links.head;
                for _ in 0..ring.links.len {
                    let full = sliver || doubled || !prune || in_test[other as usize];
                    if test_one(other, full) {
                        blocked = true;
                        break;
                    }
                    other = ring.links.next[other as usize];
                }
            }

            // Also check that the ear's diagonal (a → c) doesn't properly
            // cross any non-adjacent polygon edge. This catches the case where
            // an edge passes through the ear triangle even when no vertex is
            // strictly inside (degenerate near-collinear configurations).
            // An edge whose box misses the diagonal's never crosses it.
            if !blocked {
                if let Some(index) = &ring.index {
                    let links = &ring.links;
                    let witness = ring.blocker_edge[curr_at];
                    if witness != u32::MAX && links.alive[witness as usize] {
                        let head = links.next[witness as usize];
                        counters.edge_tests += 1;
                        let (d, e) = (ring.pt[witness as usize], ring.pt[head as usize]);
                        blocked = ![witness, head]
                            .iter()
                            .any(|&v| v == prev || v == curr || v == next)
                            && segment_boxes_touch(a, c, d, e)
                            && segments_intersect_2d(a, c, d, e);
                    }
                    if !blocked {
                        let mut work = 0;
                        let crossing = index.diagonal_crossed(
                            &ring.pt,
                            links,
                            [a, c],
                            [prev, curr, next],
                            &mut work,
                        );
                        counters.edge_tests += work;
                        if let Some(tail) = crossing {
                            blocked = true;
                            ring.blocker_edge[curr_at] = tail;
                        }
                    }
                } else {
                    let mut tail = ring.links.head;
                    for _ in 0..ring.links.len {
                        let head = ring.links.next[tail as usize];
                        let this = tail;
                        tail = head;
                        counters.edge_tests += 1;
                        // Skip the edges at prev, curr and next.
                        if [this, head]
                            .iter()
                            .any(|&v| v == prev || v == curr || v == next)
                        {
                            continue;
                        }
                        let (d, e) = (ring.pt[this as usize], ring.pt[head as usize]);
                        if segment_boxes_touch(a, c, d, e) && segments_intersect_2d(a, c, d, e) {
                            blocked = true;
                            break;
                        }
                    }
                }
            }

            // The ear check. The vertices that close such a corner coincide
            // with the ear's own corners, so no test above sees them: the
            // remaining ring must wind once around the ear's centroid. A
            // near-degenerate ear has no centroid to speak of and skips it.
            if !blocked && doubled && !must_containment_test(a, b, c) {
                let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
                blocked = ring.winding(centroid, &mut counters.winding_tests) != 1;
            }

            if !blocked {
                // This is an ear.
                triangles.push([
                    indices[prev as usize],
                    indices[curr_at],
                    indices[next as usize],
                ]);
                area_budget -= ear_area;
                ring.remove(curr, prune, counters);
                ear_found = true;
                break;
            }
        }

        if !ear_found {
            counters.fallback_passes += 1;
            // No valid ear in a full pass: the ring is pinched or otherwise
            // degenerate. Recover per the doc comment above — degenerate
            // vertex removal, then pinch split, then force removal, then
            // give up — each option strictly shrinking the problem so the
            // loop never re-scans an unchanged ring. These passes flatten
            // the ring to a vector and scan it; they are not indexed.
            let order = ring.links.in_order();
            let m = order.len();
            let at = |idx: usize| ring.pt[order[idx] as usize];

            // 1. Remove one exactly-degenerate vertex (no triangle emitted).
            let degenerate = (0..m).find(|&idx| {
                signed_area_2d(at((idx + m - 1) % m), at(idx), at((idx + 1) % m)) == 0.0
            });
            if let Some(idx) = degenerate {
                let curr = order[idx];
                ring.remove(curr, prune, counters);
                continue;
            }

            // 2. Split along a valid interior diagonal and clip the two
            // sub-rings independently.
            let flat: Vec<usize> = order.iter().map(|&l| indices[l as usize]).collect();
            let mut split: Option<(usize, usize)> = None;
            'pairs: for i in 0..m {
                for j in (i + 2)..m {
                    if i == 0 && j == m - 1 {
                        continue; // adjacent around the wrap
                    }
                    if valid_split_diagonal(poly, &flat, i, j) {
                        split = Some((i, j));
                        break 'pairs;
                    }
                }
            }
            if let Some((i, j)) = split {
                // Both sub-rings keep copies of the diagonal's endpoints;
                // the diagonal becomes the closing edge of each.
                let ring_a = flat[i..=j].to_vec();
                let ring_b = [&flat[j..], &flat[..=i]].concat();
                counters.ring_moves += ring_a.len() + ring_b.len();
                pending.push(ring_a);
                pending.push(ring_b);
                return;
            }

            // 3. Force-remove the first convex vertex. The remainder is no
            // longer guaranteed weakly simple, so the reflex-only argument
            // stops holding: demote to the full containment scan for the
            // rest of this ring.
            prune = false;
            let forced = (0..m).find(|&idx| {
                signed_area_2d(at((idx + m - 1) % m), at(idx), at((idx + 1) % m)) > 0.0
            });
            match forced {
                Some(idx) => {
                    let (prev, curr, next) =
                        (order[(idx + m - 1) % m], order[idx], order[(idx + 1) % m]);
                    triangles.push([
                        indices[prev as usize],
                        indices[curr as usize],
                        indices[next as usize],
                    ]);
                    area_budget -= signed_area_2d(
                        ring.pt[prev as usize],
                        ring.pt[curr as usize],
                        ring.pt[next as usize],
                    );
                    ring.remove(curr, prune, counters);
                }
                // 4. No convex vertex at all: nothing honest remains.
                None => return,
            }
        }
    }

    // Last triangle — CCW and within the remaining budget (the budget
    // guard's bowtie case can leave a positive-area chord triangle here
    // whose region was already emitted).
    if ring.links.len == 3 {
        let order = ring.links.in_order();
        let (prev, curr, next) = (order[0], order[1], order[2]);
        let area = signed_area_2d(
            ring.pt[prev as usize],
            ring.pt[curr as usize],
            ring.pt[next as usize],
        );
        if area > 0.0 && area <= area_budget + area_slack {
            triangles.push([
                indices[prev as usize],
                indices[curr as usize],
                indices[next as usize],
            ]);
        }
    }
}

/// Relative part of the error [`triangulate_loops`] allows between the area
/// its triangles cover and the area its loops leave: rounding only, far below
/// a triangle lost or drawn over a hole.
const COVER_AREA_REL: f64 = 1e-9;

/// [`bridge_holes`] and [`ear_clip`] of one face, checked: the polygon and
/// its triangles, whose areas sum to the outer ring's less the holes'. When
/// they do not, or a hole cannot be bridged, a loop touches or crosses
/// another (or itself) and leaves the face in pieces one polygon cannot
/// bound, such as a slot clean across it. The face is then cut along what
/// touches ([`crate::face_pieces`]) and each piece is bridged and clipped on
/// its own, the polygons one after another. Points up to `graze` apart are
/// taken to touch, the closest reading that covers the area first; pass the
/// object's planarity tolerance ([`crate::Object::planarity_tol`]), within
/// which its loops may cross. Every point returned is a point of a loop, and
/// a face the first way covers comes out exactly as from the two calls.
///
/// # Errors
///
/// [`UnbridgeableHole`] if a hole cannot be bridged and no cut covers the
/// face.
pub fn triangulate_loops(
    outer_3d: &[[f64; 3]],
    holes_3d: &[Vec<[f64; 3]>],
    u: Vec3,
    v: Vec3,
    graze: f64,
) -> Result<(Vec<Pt5>, Vec<[usize; 3]>), UnbridgeableHole> {
    let direct = bridge_holes(outer_3d, holes_3d, u, v).map(|poly| {
        let tris = ear_clip(&poly);
        (poly, tris)
    });

    let project = |ring: &[[f64; 3]]| -> Vec<Pt5> {
        ring.iter()
            .map(|&p| {
                let [pu, pv] = proj2d(p, u, v);
                [p[0], p[1], p[2], pu, pv]
            })
            .collect()
    };
    let rings: Vec<Vec<Pt5>> = std::iter::once(outer_3d)
        .chain(holes_3d.iter().map(Vec::as_slice))
        .map(project)
        .collect();
    let mut length = 0.0;
    let mut sizes = rings.iter().map(|ring| {
        length += (0..ring.len())
            .map(|k| (ring[k], ring[(k + 1) % ring.len()]))
            .map(|(a, b)| trig::hypot(b[3] - a[3], b[4] - a[4]))
            .sum::<f64>();
        ring_area_2d(ring, &(0..ring.len()).collect::<Vec<_>>())
    });
    let whole = sizes.next().unwrap_or(0.0);
    let want = sizes.fold(whole, |left, hole| left - hole.abs());
    let error = |(poly, tris): &(Vec<Pt5>, Vec<[usize; 3]>)| {
        let at = |i: usize| [poly[i][3], poly[i][4]];
        let covered: f64 = tris
            .iter()
            .map(|t| signed_area_2d(at(t[0]), at(t[1]), at(t[2])))
            .sum();
        (covered - want).abs()
    };
    let rounding = COVER_AREA_REL * whole.abs() + length * crate::tol::POINT_MERGE;
    let missed = direct.as_ref().map_or(f64::INFINITY, error);
    // A NaN coordinate is left to the caller as it always was.
    if missed.is_nan() || missed <= rounding {
        return direct;
    }

    let mut near = crate::tol::POINT_MERGE;
    loop {
        if let Some(cut) = crate::face_pieces::cut_near_rings(&rings, near)
            .and_then(|pieces| triangulate_pieces(&pieces, u, v))
        {
            let missed_cut = error(&cut);
            if missed_cut <= rounding + length * near && missed_cut < missed / 2.0 {
                return Ok(cut);
            }
        }
        if near >= graze {
            return direct;
        }
        near = (near * 10.0).min(graze);
    }
}

/// Each piece bridged and clipped, the polygons one after another.
fn triangulate_pieces(
    pieces: &[crate::face_pieces::NearPiece],
    u: Vec3,
    v: Vec3,
) -> Option<(Vec<Pt5>, Vec<[usize; 3]>)> {
    let at =
        |ring: &Vec<Pt5>| -> Vec<[f64; 3]> { ring.iter().map(|p| [p[0], p[1], p[2]]).collect() };
    let (mut polys, mut tris) = (Vec::new(), Vec::new());
    for (outer, holes) in pieces {
        let holes: Vec<Vec<[f64; 3]>> = holes.iter().map(at).collect();
        let poly = bridge_holes(&at(outer), &holes, u, v).ok()?;
        let base = polys.len();
        tris.extend(ear_clip(&poly).into_iter().map(|t| t.map(|i| base + i)));
        polys.extend(poly);
    }
    Some((polys, tris))
}

/// Convenience for kernel callers: triangulates a planar face given as 3D
/// outer ring + holes and its plane normal. Returns triangles as indices
/// into the concatenation `[outer..., hole0..., hole1..., ...]`; every input
/// point keeps its index, and no new points are created. Triangles wind CCW
/// about `normal`.
///
/// `normal` must be a unit vector and the outer ring must be CCW about it
/// (holes opposite), as for the old `build_polygon_with_holes` /
/// `ear_clip` pair this wraps: the loops are projected with
/// [`plane_basis`]`(normal)`, bridged with [`bridge_holes`] and clipped with
/// [`ear_clip`]. Output points are mapped back to input indices by exact
/// coordinate equality (bridging duplicates bridge endpoints but never
/// creates coordinates); where a coordinate occurs more than once in the
/// input the first index wins.
///
/// # Errors
///
/// [`UnbridgeableHole`] if a hole cannot be bridged into the outer ring —
/// and also, defensively, if a bridged output point matches no input
/// coordinate. Bridging never creates coordinates, so that case would be a
/// breach of the bridging invariant; it refuses typed rather than panic, and
/// no tolerance lookup is attempted (DEVELOPMENT.md rule 4).
pub fn triangulate_face(
    outer: &[Point3],
    holes: &[Vec<Point3>],
    normal: Vec3,
) -> Result<Vec<[usize; 3]>, UnbridgeableHole> {
    let (u, v) = plane_basis(normal);
    let to_arr = |l: &[Point3]| -> Vec<[f64; 3]> { l.iter().map(|p| [p.x, p.y, p.z]).collect() };
    let outer_3d = to_arr(outer);
    let holes_3d: Vec<Vec<[f64; 3]>> = holes.iter().map(|h| to_arr(h)).collect();
    let poly = bridge_holes(&outer_3d, &holes_3d, u, v)?;

    let key = |p: [f64; 3]| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
    let mut index_of: BTreeMap<[u64; 3], usize> = BTreeMap::new();
    let mut next = 0usize;
    for ring in std::iter::once(&outer_3d).chain(holes_3d.iter()) {
        for &p in ring {
            index_of.entry(key(p)).or_insert(next);
            next += 1;
        }
    }
    let map: Vec<usize> = poly
        .iter()
        .map(|q| index_of.get(&key([q[0], q[1], q[2]])).copied())
        .collect::<Option<Vec<usize>>>()
        .ok_or(UnbridgeableHole)?;
    Ok(ear_clip(&poly)
        .into_iter()
        .map(|[i, j, k]| [map[i], map[j], map[k]])
        .collect())
}

/// Shared with the integration tests' equality specs.
#[cfg(test)]
#[path = "../tests/common/triangulate_shapes.rs"]
mod shapes;

#[cfg(test)]
mod tests {
    use super::shapes::{self, Face};
    use super::*;

    /// Test epsilon for area comparisons — generous enough for f64 arithmetic
    /// on geometry in the [0, ~50] range the fixtures use.
    const AREA_TOL: f64 = 1e-9;

    /// Outer rectangle and CW rectangular hole loops of an "architectural
    /// wall": each hole entry is `[x0, y0, x1, y1]`; holes wind CW in
    /// (x, y), opposite the CCW outer, matching kernel inner loops.
    fn wall_shape(
        width: f64,
        height: f64,
        holes: &[[f64; 4]],
    ) -> (Vec<[f64; 3]>, Vec<Vec<[f64; 3]>>) {
        let outer = vec![
            [0.0, 0.0, 0.0],
            [width, 0.0, 0.0],
            [width, height, 0.0],
            [0.0, height, 0.0],
        ];
        let holes_3d: Vec<Vec<[f64; 3]>> = holes
            .iter()
            .map(|&[x0, y0, x1, y1]| {
                vec![[x0, y0, 0.0], [x0, y1, 0.0], [x1, y1, 0.0], [x1, y0, 0.0]]
            })
            .collect();
        (outer, holes_3d)
    }

    /// Builds the bridged "architectural wall" polygon from [`wall_shape`]
    /// loops, holes bridged into a single weakly simple polygon — the
    /// profiled pathological ear-clipping input.
    fn wall_polygon(width: f64, height: f64, holes: &[[f64; 4]]) -> Vec<[f64; 5]> {
        let (outer, holes_3d) = wall_shape(width, height, holes);
        // u × v = +Z (right-handed), so u2d = x and v2d = y.
        bridge_holes(
            &outer,
            &holes_3d,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .expect("wall holes must be bridgeable")
    }

    /// `wall_polygon` with `n` uniform windows, one per unit cell.
    fn wall_polygon_with_n_holes(n: usize) -> Vec<[f64; 5]> {
        let holes: Vec<[f64; 4]> = (0..n)
            .map(|i| [i as f64 + 0.25, 0.25, i as f64 + 0.75, 0.75])
            .collect();
        wall_polygon(n as f64, 1.0, &holes)
    }

    /// A circular hole as a 64-gon, wound CW in (x, y) to match kernel
    /// inner loops (opposite the CCW outer boundary).
    fn circle_hole(cx: f64, cy: f64, r: f64) -> Vec<[f64; 3]> {
        (0..64)
            .map(|i| {
                let a = -(i as f64) * std::f64::consts::TAU / 64.0;
                [cx + r * trig::cos(a), cy + r * trig::sin(a), 0.0]
            })
            .collect()
    }

    /// Region area (outer minus holes) of XY-plane loops, by shoelace.
    fn region_area(outer: &[[f64; 3]], holes: &[Vec<[f64; 3]>]) -> f64 {
        let shoelace = |pts: &[[f64; 3]]| {
            let n = pts.len();
            let mut s = 0.0f64;
            for i in 0..n {
                let j = (i + 1) % n;
                s += pts[i][0] * pts[j][1] - pts[j][0] * pts[i][1];
            }
            0.5 * s
        };
        // Holes wind CW: negative area.
        shoelace(outer) + holes.iter().map(|h| shoelace(h)).sum::<f64>()
    }

    /// Bridges `holes` into `outer` on the XY plane and ear-clips (pruned
    /// path), asserting every emitted triangle is CCW (non-degenerate) and
    /// the triangle areas sum exactly to outer-minus-holes — the tessellated
    /// region neither overlaps itself nor misses area. This oracle is
    /// independent of the pruned/reference identity claim: both share the
    /// bridging stage, so only an area check can catch a bridge that pinches
    /// the ring into a self-crossing. Returns the polygon and counters for
    /// callers that pin more.
    fn assert_area_honest(
        outer: &[[f64; 3]],
        holes: &[Vec<[f64; 3]>],
    ) -> (Vec<[f64; 5]>, Vec<[usize; 3]>, ClipCounters) {
        let u = Vec3::new(1.0, 0.0, 0.0);
        let v = Vec3::new(0.0, 1.0, 0.0);
        let poly = bridge_holes(outer, holes, u, v).expect("valid test loops must be bridgeable");
        let (tris, counters) = ear_clip_impl(&poly, true);
        // A no-ear recovery may legitimately fire, but never spin: a pass
        // over the ring either clips, drops a degenerate vertex, splits, or
        // gives up, so passes stay O(n).
        assert!(
            counters.fallback_passes <= poly.len(),
            "no-ear fallback passes {} exceed ring size {} (spin)",
            counters.fallback_passes,
            poly.len()
        );
        let expected = region_area(outer, holes);
        let mut sum = 0.0f64;
        for &[i, j, k] in &tris {
            let area = signed_area_2d(
                [poly[i][3], poly[i][4]],
                [poly[j][3], poly[j][4]],
                [poly[k][3], poly[k][4]],
            );
            assert!(area > 0.0, "triangle [{i},{j},{k}] not CCW: area {area}");
            sum += area;
        }
        assert!(
            (sum - expected).abs() < AREA_TOL,
            "triangle area sum {sum} ≠ region area {expected}"
        );
        (poly, tris, counters)
    }

    /// [`assert_area_honest`], plus completeness: one triangle per clip
    /// (`n − 2`) and zero no-ear fallback passes — the polygon ear-clipped
    /// start to finish without recovery.
    fn assert_clips_completely(outer: &[[f64; 3]], holes: &[Vec<[f64; 3]>]) {
        let (poly, tris, counters) = assert_area_honest(outer, holes);
        assert_eq!(
            tris.len(),
            poly.len() - 2,
            "expected a full ear-clip (no fallback)"
        );
        assert_eq!(counters.fallback_passes, 0, "no-ear fallback fired");
    }

    /// Happy-path scale fixture shaped like the profiled real-model face: a
    /// plain rectangle with two rows of 16 circular 64-gon vent holes
    /// (~2,100 ring vertices). Bridging chains the holes through exact
    /// vertex-to-vertex zero-width corridors; the resulting weakly simple
    /// polygon must ear-clip completely and honestly. (This fixture does
    /// NOT reproduce the historical corridor-piercing pathology — its
    /// corner diagonal misses the nearest hole ring by ~0.002; the
    /// pathological pins are `four_window_wall_triangulates_completely` and
    /// `lattice_wall_pruned_equals_reference`.)
    #[test]
    fn vent_grid_face_triangulates_completely() {
        let outer = [
            [0.0, 0.0, 0.0],
            [0.32, 0.0, 0.0],
            [0.32, 0.16, 0.0],
            [0.0, 0.16, 0.0],
        ];
        let mut holes = Vec::new();
        for row in 0..2 {
            for col in 0..16 {
                holes.push(circle_hole(
                    0.01 + col as f64 * 0.02,
                    0.04 + row as f64 * 0.08,
                    0.007,
                ));
            }
        }
        assert_clips_completely(&outer, &holes);
    }

    /// Regression for the hole-bridging vertex snap: the ray crossing may
    /// only snap to an edge endpoint when BOTH projected coordinates
    /// match. Comparing u alone made every crossing along a vertical
    /// (constant-u) edge snap to that edge's start vertex, bypassing the
    /// visibility refinement — here the upper hole would bridge straight
    /// to the bottom-right corner, piercing the lower hole's arc and
    /// leaving a self-crossing polygon that mangled the triangulation
    /// (missing triangles plus overlapping area, on real vent faces too).
    #[test]
    fn bridge_vertex_snap_matches_both_coordinates() {
        let outer = [
            [0.0, 0.0, 0.0],
            [0.34, 0.0, 0.0],
            [0.34, 0.1, 0.0],
            [0.0, 0.1, 0.0],
        ];
        let holes = vec![
            circle_hole(0.325, 0.03, 0.007),
            circle_hole(0.30, 0.08, 0.007),
        ];
        assert_clips_completely(&outer, &holes);
    }
    /// Regression: a sliver triangle whose tiny hole shares the apex vertex
    /// with the outer ring — but where the hole's rightmost vertex is a
    /// different one. Every bridge from that rightmost vertex runs along a
    /// ring edge, so the ray construction and the nearest-first fallback
    /// both refused; the shared vertex is the splice (a third-party
    /// SketchUp house carried two such faces, and the whole document
    /// failed to tessellate in the viewport).
    #[test]
    fn hole_sharing_a_non_rightmost_vertex_with_the_ring_bridges_there() {
        let outer = [[0.0, 0.0, 0.0], [5.0, -0.5, 0.0], [10.0, 0.0, 0.0]];
        // CW hole: apex shared with the ring, two tiny vertices above it.
        let holes = vec![vec![[4.7, -0.2, 0.0], [5.0, -0.5, 0.0], [5.3, -0.2, 0.0]]];
        assert_area_honest(&outer, &holes);
    }

    /// Distilled from an imported real-model face (a rosette): two holes
    /// that touch each other at two points and share a straight boundary
    /// run. hole 1 is the right half of a diamond annulus; hole 2 is the
    /// left half of the inner diamond, its right boundary running straight
    /// down the shared diameter through an intermediate vertex. Clipping
    /// eventually reduces the pinched ring to a zero-area bowtie whose
    /// leftover triangle spans hole interior; without the enclosed-area
    /// budget guard the tail emitted it, covering hole area once over
    /// (the whole-model symptom: tessellated area exceeding the sum of
    /// the faces' region areas).
    #[test]
    fn point_touching_holes_are_area_honest() {
        let outer = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        ];
        let holes = vec![
            // Right half-annulus (CW): outer arc radius 4, inner radius 3.
            vec![
                [5.0, 1.0, 0.0],
                [5.0, 2.0, 0.0],
                [8.0, 5.0, 0.0],
                [5.0, 8.0, 0.0],
                [5.0, 9.0, 0.0],
                [9.0, 5.0, 0.0],
            ],
            // Left half inner diamond (CW), diameter split by (5,5).
            vec![
                [5.0, 2.0, 0.0],
                [2.0, 5.0, 0.0],
                [5.0, 8.0, 0.0],
                [5.0, 5.0, 0.0],
            ],
        ];
        assert_area_honest(&outer, &holes);
    }

    /// Regression for reflex-only pruning missing an on-diagonal blocker:
    /// outer (0,0)–(3.6,2.1) with CW holes (3.0,0.6)–(3.3,1.2) and
    /// (2.1,0.9)–(2.7,1.8). After bridging, the duplicate of hole corner
    /// (3.0,0.6) is strictly convex — pruned from the interior-test set —
    /// yet lies exactly on the ear diagonal (3.6,0)→(2.7,0.9) of a later
    /// candidate. At ×11.8 scale the collinear triple (3.6,0), (3.0,0.6),
    /// (2.7,0.9) rounds to a strictly positive area, the candidate becomes
    /// convex, and the reflex-only pruned path clipped the ear the
    /// reference blocked ([1,3,4],[1,4,5] instead of [3,4,5],[1,3,5]). The
    /// on-diagonal half of the blocked predicate now consults every
    /// remaining vertex, so pruned ≡ reference by construction.
    #[test]
    fn lattice_wall_pruned_equals_reference() {
        for s in [1.0, 7.3, 11.8] {
            let holes = [
                [3.0 * s, 0.6 * s, 3.3 * s, 1.2 * s],
                [2.1 * s, 0.9 * s, 2.7 * s, 1.8 * s],
            ];
            let poly = wall_polygon(3.6 * s, 2.1 * s, &holes);
            assert_eq!(
                ear_clip_impl(&poly, true).0,
                ear_clip_reference(&poly).0,
                "pruned diverged from reference at scale {s}"
            );
        }
        // An independently found divergence from the 0.3-grid lattice
        // class (coordinates computed exactly as the generator does).
        let g = |k: u32| 0.3 * k as f64;
        let holes = [
            [g(1), g(4), g(8), g(6)],
            [3.0 + g(1), g(1), 3.0 + g(4), g(2)],
        ];
        let poly = wall_polygon(6.0, 3.0, &holes);
        assert_eq!(
            ear_clip_impl(&poly, true).0,
            ear_clip_reference(&poly).0,
            "pruned diverged from reference on the 0.3-grid wall"
        );
    }

    /// Regression for the bridge splice landing on the wrong duplicate of a
    /// zero-width corridor hub: on this 4-window wall, window 0's +u ray
    /// hits the corridor between window 1 and the outer corner (4,0) — an
    /// edge the ring contains twice, once per direction. A float tie
    /// between the coincident copies used to pick the ring occurrence of
    /// (4,0) whose angular wedge does not contain the bridge, pinching the
    /// ring into a self-crossing that the no-ear fallback force-emitted
    /// from silently: 23 of 26 triangles summing to 4.2768 over a 3.2711
    /// region — overlap exceeding even the outer rectangle. The in-cone
    /// validation now rejects that occurrence and the nearest-visible
    /// fallback picks an honest target.
    #[test]
    fn four_window_wall_triangulates_completely() {
        let holes = [
            [0.05, 0.12446618964663819, 0.55, 0.55],
            [1.05, 0.14478665682206163, 1.7634160442433584, 0.55],
            [2.05, 0.3269601368586668, 2.55, 0.55],
            [3.05, 0.31892744386251753, 3.55, 0.55],
        ];
        let (outer, holes_3d) = wall_shape(4.0, 1.0, &holes);
        assert_clips_completely(&outer, &holes_3d);
    }

    /// A ring with no convex vertex (a CW polygon) emits nothing after
    /// exactly ONE no-ear fallback pass. Guards the no-progress exit of the
    /// fallback via the pass counter: the previous fallback re-scanned the
    /// unchanged ring until an O(n²) safety counter drained (where the
    /// profiled multi-second faces spent their time), which also emitted
    /// nothing — only the counter distinguishes the honest give-up from
    /// the spin.
    #[test]
    fn cw_ring_gives_up_in_one_fallback_pass() {
        let cw_square: Vec<[f64; 5]> = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]
            .iter()
            .map(|&[x, y]| [x, y, 0.0, x, y])
            .collect();
        let (tris, counters) = ear_clip_impl(&cw_square, true);
        assert!(tris.is_empty());
        assert_eq!(
            counters.fallback_passes, 1,
            "CW ring must be abandoned on the first no-ear pass, not re-scanned"
        );
    }

    /// The reflex-set-pruned ear clipping must emit exactly the reference
    /// triangulation on the existing triangulation fixtures: the L-shape
    /// (non-convex, no holes) and the bridged washer polygon (duplicate
    /// bridge vertices, collinear bridge runs).
    #[test]
    fn pruned_ear_clip_equals_reference_on_known_shapes() {
        let l_shape: Vec<[f64; 5]> = [
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
        ]
        .iter()
        .map(|&[x, y]| [x, y, 0.0, x, y])
        .collect();
        assert_eq!(
            ear_clip_impl(&l_shape, true).0,
            ear_clip_reference(&l_shape).0
        );

        let washer = wall_polygon(4.0, 4.0, &[[1.0, 1.0, 3.0, 3.0]]);
        assert_eq!(
            ear_clip_impl(&washer, true).0,
            ear_clip_reference(&washer).0
        );
    }

    /// Executable perf spec for the pruning (a work count, not a wall-clock
    /// assertion): on the profiled pathological input — a wall whose window
    /// holes are bridged into one big polygon — the pruned path must emit
    /// the identical triangulation while doing a fraction of the reference's
    /// blocked-vertex work. `vertex_tests` counts every vertex a scan offers
    /// the predicate plus every index node it visits, so the index's own
    /// walking is charged. The 3× bound is the one the spec always had; it
    /// still catches either stage silently degrading to a full scan.
    #[test]
    fn wall_with_holes_prunes_containment_tests() {
        let poly = wall_polygon_with_n_holes(32);
        let (tris_pruned, counters_pruned) = ear_clip_impl(&poly, true);
        let (tris_reference, counters_reference) = ear_clip_reference(&poly);
        assert_eq!(
            tris_pruned, tris_reference,
            "pruning changed the triangulation"
        );
        let work_pruned = counters_pruned.vertex_tests;
        let work_reference = counters_reference.vertex_tests;
        println!("vertex work: pruned {work_pruned} vs reference {work_reference}");
        assert!(
            work_pruned * 3 < work_reference,
            "expected pruning to cut blocked-vertex work at least 3×: \
             pruned {work_pruned} vs reference {work_reference}"
        );
        // The predicate itself runs only on what the index hands over.
        assert!(counters_pruned.containment_tests * 3 < counters_reference.containment_tests);
    }

    /// The pad argument of `PaddedTriangle`: a vertex `point_on_segment_2d`
    /// accepts just past the end of a 45 degree side lies up to `sqrt(2)`
    /// pads beyond the triangle's bounding box. One pad would reject it;
    /// the scan's slack of two keeps it.
    #[test]
    fn padded_triangle_keeps_the_point_just_past_the_end_of_a_diagonal_side() {
        let a = [0.0, 0.0];
        let b = [2e-4, 0.0];
        let c = [1e-4, 1e-4];
        let pad = grid_query_pad(a, c)
            .max(grid_query_pad(a, b))
            .max(grid_query_pad(b, c));
        // On the line through `a` and `c` within the collinear band, strictly
        // inside the side's range on the major axis, and past `c` in y by
        // more than one pad but less than `sqrt(2)` of them.
        let p = [c[0] - 1e-9, c[1] + 9e-9];
        assert!(point_on_segment_2d(a, c, p), "the predicate accepts p");
        assert!(p[1] - c[1] > pad && p[1] - c[1] < std::f64::consts::SQRT_2 * pad);
        assert!(
            !PaddedTriangle::new(a, b, c, pad).admits(p),
            "one pad would have lost it"
        );
        assert!(PaddedTriangle::new(a, b, c, 2.0 * pad).admits(p));
    }

    /// `rejects_box` may only reject a box none of whose points `admits`
    /// accepts: sampled over random triangles, slacks and boxes, including
    /// boxes far from the origin and needle triangles.
    #[test]
    fn padded_triangle_box_rejection_never_loses_an_admitted_point() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut rejected = 0;
        for _ in 0..4000 {
            let origin = [next() * 2000.0 - 1000.0, next() * 2000.0 - 1000.0];
            let scale = [1e-3, 1.0, 100.0][(next() * 3.0) as usize % 3];
            let mut at = |s: f64| [origin[0] + next() * s, origin[1] + next() * s];
            let (a, b, c) = (at(scale), at(scale), at(scale * 1e-3));
            if signed_area_2d(a, b, c) <= 0.0 {
                continue;
            }
            let slack = [0.0, 1e-9, 1e-3, 0.05][(next() * 4.0) as usize % 4] * scale;
            let tri = PaddedTriangle::new(a, b, c, slack);
            let lo = [
                origin[0] + next() * scale * 2.0,
                origin[1] + next() * scale * 2.0,
            ];
            let size = next() * scale;
            let bb = [lo[0], lo[1], lo[0] + size, lo[1] + size * next()];
            if !tri.rejects_box(&bb) {
                continue;
            }
            rejected += 1;
            for _ in 0..50 {
                let p = [
                    bb[0] + next() * (bb[2] - bb[0]),
                    bb[1] + next() * (bb[3] - bb[1]),
                ];
                assert!(
                    !tri.admits(p),
                    "{a:?} {b:?} {c:?} slack {slack} box {bb:?} p {p:?}"
                );
            }
            for p in [
                [bb[0], bb[1]],
                [bb[2], bb[1]],
                [bb[0], bb[3]],
                [bb[2], bb[3]],
            ] {
                assert!(!tri.admits(p));
            }
        }
        assert!(rejected > 200, "the sampler must reject boxes: {rejected}");
    }

    /// Property-based oracle tests that need the clipper's private counters
    /// (the no-spin check inside `assert_area_honest`). The pruned ≡
    /// reference identity proptests live in `tests/triangulate_props.rs`.
    mod props {
        use super::*;
        use proptest::prelude::*;

        /// Random wall holes, one per unit cell so they are always disjoint
        /// and strictly inside the outer rectangle.
        fn arb_wall_holes() -> impl Strategy<Value = Vec<[f64; 4]>> {
            prop::collection::vec(
                (0.05f64..0.45, 0.05f64..0.45, 0.55f64..0.95, 0.55f64..0.95),
                1..8,
            )
            .prop_map(|cells| {
                cells
                    .iter()
                    .enumerate()
                    .map(|(i, &(x0, y0, x1, y1))| [i as f64 + x0, y0, i as f64 + x1, y1])
                    .collect()
            })
        }

        /// Lattice wall holes: rectangles snapped to a 0.3 grid, one per
        /// 3×3 cell of a `3n × 3` wall. Quantization makes bridge
        /// corridors, hole corners, and ear diagonals collide EXACTLY —
        /// collinear blockers and coincident crossings that the
        /// continuous-float generators above cannot produce (three random
        /// f64 coordinates are essentially never collinear).
        fn arb_lattice_wall_holes() -> impl Strategy<Value = Vec<[f64; 4]>> {
            prop::collection::vec((1u32..=8, 1u32..=8, 1u32..=8, 1u32..=8), 1..8).prop_map(
                |cells| {
                    cells
                        .iter()
                        .enumerate()
                        .map(|(i, &(a, b, c, d))| {
                            let x0 = 0.3 * a.min(b) as f64;
                            let x1 = 0.3 * (a.max(b) + 1) as f64;
                            let y0 = 0.3 * c.min(d) as f64;
                            let y1 = 0.3 * (c.max(d) + 1) as f64;
                            [3.0 * i as f64 + x0, y0, 3.0 * i as f64 + x1, y1]
                        })
                        .collect()
                },
            )
        }

        proptest! {
            /// Output honesty on random walls, independent of the
            /// pruned/reference identity (both share the bridging stage, so
            /// a bridge that pinches the ring into a self-crossing fools
            /// the identity tests): every emitted triangle is CCW and the
            /// triangle areas sum exactly to outer-minus-holes.
            #[test]
            fn bridged_walls_are_area_honest(holes in arb_wall_holes()) {
                let (outer, holes_3d) = wall_shape(holes.len() as f64, 1.0, &holes);
                assert_area_honest(&outer, &holes_3d);
            }

            /// The same independent oracle over the exact-collinear
            /// lattice walls.
            #[test]
            fn lattice_walls_are_area_honest(holes in arb_lattice_wall_holes()) {
                let (outer, holes_3d) = wall_shape(3.0 * holes.len() as f64, 3.0, &holes);
                assert_area_honest(&outer, &holes_3d);
            }
        }
    }

    // ─────────────────────────────── work budgets
    //
    // Counts, never seconds: each count at 40,000 vertices stays under 2.6
    // times its value at 20,000. n·log n doubles to about 2.15.

    const BUDGET_N: usize = 20_000;
    const BUDGET_RATIO: f64 = 2.6;

    /// Bridges `face` (on z = 0) and returns the polygon with the bridging
    /// work.
    fn bridged(face: &Face) -> (Vec<Pt5>, BridgeCounters) {
        let mut counters = BridgeCounters::default();
        let poly = bridge_holes_impl(
            &face.outer,
            &face.holes,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            &mut counters,
        )
        .expect("bridgeable");
        (poly, counters)
    }

    /// Checks every `(name, at n, at 2n)` count against the ratio, printing
    /// all of them.
    fn assert_near_linear(what: &str, counts: &[(&str, usize, usize)]) {
        let counts: Vec<_> = counts
            .iter()
            .map(|&(n, a, b)| (n, a, b, BUDGET_RATIO))
            .collect();
        assert_ratios(what, &counts);
    }

    /// Like [`assert_near_linear`], with a bound of its own per count.
    fn assert_ratios(what: &str, counts: &[(&str, usize, usize, f64)]) {
        let mut over = Vec::new();
        for &(name, small, large, bound) in counts {
            let line = format!(
                "{what}: {name} {small} -> {large} ({:.2}x)",
                large as f64 / small.max(1) as f64
            );
            println!("{line}");
            if large > 0 && large as f64 >= bound * small as f64 {
                over.push(line);
            }
        }
        assert!(over.is_empty(), "over budget:\n{}", over.join("\n"));
    }

    fn assert_clip_budget(what: &str, shape: fn(usize) -> Face) {
        assert_clip_budget_with(what, shape, BUDGET_RATIO);
    }

    /// `search_bound` is the ratio bound for edge and vertex tests; every
    /// other count keeps [`BUDGET_RATIO`]. Returns the counts at twice
    /// [`BUDGET_N`].
    fn assert_clip_budget_with(
        what: &str,
        shape: fn(usize) -> Face,
        search_bound: f64,
    ) -> ClipCounters {
        let work = |n: usize| {
            let (poly, _) = bridged(&shape(n));
            ear_clip_impl(&poly, true).1
        };
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert!(b.edge_tests > 0 && b.vertex_tests > 0 && b.ear_search_steps > 0);
        assert!(b.index_upkeep > 0 && b.convex_upkeep > 0 && b.ring_setup > 0);
        assert_ratios(
            what,
            &[
                ("edge tests", a.edge_tests, b.edge_tests, search_bound),
                ("vertex tests", a.vertex_tests, b.vertex_tests, search_bound),
                (
                    "ear search steps",
                    a.ear_search_steps,
                    b.ear_search_steps,
                    BUDGET_RATIO,
                ),
                ("ring moves", a.ring_moves, b.ring_moves, BUDGET_RATIO),
                ("index upkeep", a.index_upkeep, b.index_upkeep, BUDGET_RATIO),
                (
                    "convex upkeep",
                    a.convex_upkeep,
                    b.convex_upkeep,
                    BUDGET_RATIO,
                ),
                ("ring setup", a.ring_setup, b.ring_setup, BUDGET_RATIO),
            ],
        );
        b
    }

    #[test]
    fn clip_work_is_near_linear_on_a_circle() {
        assert_clip_budget("circle", shapes::circle);
    }

    #[test]
    fn clip_work_is_near_linear_on_a_star() {
        assert_clip_budget("star", shapes::star);
    }

    #[test]
    fn clip_work_is_near_linear_on_a_comb() {
        assert_clip_budget("comb", shapes::comb);
    }

    #[test]
    fn clip_work_is_near_linear_on_a_rectangle_with_a_hole() {
        assert_clip_budget("rect with hole", shapes::rect_with_hole);
    }

    #[test]
    fn clip_work_is_near_linear_on_a_circle_with_a_hole() {
        assert_clip_budget("circle with hole", |n| shapes::circle_with_hole(n, 10.0));
    }

    #[test]
    fn clip_work_is_near_linear_on_a_grid_of_holes() {
        // Fan ears along a row of holes make strips whose length grows as
        // sqrt(n), so the edge tree does n^1.5 work: observed 2.65x edge and
        // 2.62x vertex (28,277,258 and 24,812,454 at 40,000 vertices).
        let b = assert_clip_budget_with("hole grid", shapes::hole_grid, 3.0);
        assert!(b.edge_tests <= 42_000_000, "edge tests {}", b.edge_tests);
        assert!(
            b.vertex_tests <= 31_000_000,
            "vertex tests {}",
            b.vertex_tests
        );
    }

    #[test]
    fn clip_work_is_near_linear_on_a_crescent() {
        assert_clip_budget("crescent", shapes::crescent);
    }

    /// The ear check, on the family that needs it: every hole corner that
    /// two holes share is a doubled corner of the bridged ring.
    #[test]
    fn clip_work_is_near_linear_on_touching_holes() {
        assert_clip_budget("touching holes", shapes::touching_holes);
        let work = |n: usize| {
            let (poly, _) = bridged(&shapes::touching_holes(n));
            ear_clip_impl(&poly, true).1.winding_tests
        };
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert!(b > 0, "the ear check never ran");
        assert_near_linear("touching holes", &[("winding tests", a, b)]);
    }

    /// A ring without a doubled corner never pays for the ear check.
    #[test]
    fn ear_check_costs_nothing_without_a_doubled_corner() {
        for (what, face) in [
            ("circle", shapes::circle(BUDGET_N)),
            ("star", shapes::star(BUDGET_N)),
            ("comb", shapes::comb(BUDGET_N)),
            ("crescent", shapes::crescent(BUDGET_N)),
        ] {
            let (poly, _) = bridged(&face);
            assert_eq!(ear_clip_impl(&poly, true).1.winding_tests, 0, "{what}");
        }
    }

    /// The upkeep that is already linear, on one ring.
    #[test]
    fn convex_upkeep_and_ring_setup_are_near_linear() {
        let work = |n: usize| {
            let (poly, _) = bridged(&shapes::circle(n));
            ear_clip_impl(&poly, true).1
        };
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert!(b.convex_upkeep > 0 && b.ring_setup > 0);
        assert_near_linear(
            "circle",
            &[
                ("convex upkeep", a.convex_upkeep, b.convex_upkeep),
                ("ring setup", a.ring_setup, b.ring_setup),
            ],
        );
    }

    /// A polygon clipped as many small sub-rings, as repeated splits leave
    /// it: setting each up must cost its own size, not the polygon's.
    #[test]
    fn setup_work_is_near_linear_over_many_sub_rings() {
        const SUB: usize = 64;
        let work = |n: usize| {
            let (poly, _) = bridged(&shapes::circle(n));
            let mut triangles = Vec::new();
            let mut pending = Vec::new();
            let mut counters = ClipCounters::default();
            for k in 0..poly.len() / SUB {
                let ring: Vec<usize> = (k * SUB..(k + 1) * SUB).collect();
                clip_ring(
                    &poly,
                    ring,
                    true,
                    &mut triangles,
                    &mut pending,
                    &mut counters,
                );
            }
            assert_eq!(triangles.len(), poly.len() / SUB * (SUB - 2));
            counters.ring_setup
        };
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert!(b > 0);
        assert_near_linear("sub-rings", &[("ring setup", a, b)]);
    }

    #[test]
    fn bridging_coincidence_work_is_near_linear() {
        let work = |n: usize| bridged(&shapes::circle_with_hole(n, 10.0)).1;
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert!(b.coincidence_tests > 0);
        assert_near_linear(
            "circle with hole",
            &[(
                "coincidence tests",
                a.coincidence_tests,
                b.coincidence_tests,
            )],
        );
    }

    #[test]
    fn bridging_work_is_near_linear_in_the_number_of_holes() {
        let work = |n: usize| bridged(&shapes::hole_grid(n)).1;
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert_near_linear(
            "hole grid",
            &[
                (
                    "coincidence tests",
                    a.coincidence_tests,
                    b.coincidence_tests,
                ),
                ("ring copies", a.ring_copies, b.ring_copies),
                ("ray tests", a.ray_tests, b.ray_tests),
                ("validity tests", a.validity_tests, b.validity_tests),
            ],
        );
    }

    #[test]
    fn bridging_index_upkeep_is_near_linear_in_the_number_of_holes() {
        let work = |n: usize| bridged(&shapes::hole_grid(n)).1;
        let (a, b) = (work(BUDGET_N), work(2 * BUDGET_N));
        assert!(b.index_upkeep > 0);
        assert_near_linear(
            "hole grid",
            &[("index upkeep", a.index_upkeep, b.index_upkeep)],
        );
    }

    /// The bridged polygon of `face` turned by `angle`, by `mode`, as bits.
    fn bridged_bits(face: &Face, mode: BridgeMode) -> Option<Vec<[u64; 5]>> {
        bridge_holes_mode(
            &face.outer,
            &face.holes,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            mode,
            &mut BridgeCounters::default(),
        )
        .ok()
        .map(|p| p.iter().map(|q| q.map(f64::to_bits)).collect())
    }

    fn assert_indexed_equals_scan(what: &str, face: &Face) {
        let scan = bridged_bits(face, BridgeMode::Scan);
        let indexed = bridged_bits(face, BridgeMode::Indexed);
        assert!(
            scan == indexed,
            "{what}: indexed bridging differs from the scan"
        );
    }

    /// The families with holes, upright and turned, including the turns
    /// that separate the frozen copies' clippers (collinear runs at an
    /// angle, where rounded signs decide).
    #[test]
    fn indexed_bridging_equals_the_scan_on_the_hole_families() {
        let angles = [
            0.0,
            0.7,
            1.71,
            2.14,
            4.16,
            4.51,
            std::f64::consts::FRAC_PI_2,
        ];
        for n in [40, 106, 400, 1_500] {
            for seed in [1, 7, 42] {
                let faces = [
                    ("hole grid", shapes::hole_grid(n)),
                    ("touching holes", shapes::touching_holes(n)),
                    ("lattice wall", shapes::lattice_wall_seeded(n, seed)),
                    ("rect with hole", shapes::rect_with_hole(n)),
                    ("circle with hole r=10", shapes::circle_with_hole(n, 10.0)),
                    ("circle with hole r=0.05", shapes::circle_with_hole(n, 0.05)),
                ];
                for (name, face) in &faces {
                    for &angle in &angles {
                        assert_indexed_equals_scan(
                            &format!("{name} n={n} seed={seed} angle={angle}"),
                            &face.rotated(angle),
                        );
                    }
                }
            }
        }
    }

    /// Three holes meeting at a point, two pairs of them sharing an edge
    /// as well, in every order and start vertex (the cases of
    /// `tests/triangulate_shared_edge_specs.rs`), upright and turned: the
    /// filled-wedge splice picks the same occurrence in both.
    #[test]
    fn indexed_bridging_equals_the_scan_on_holes_sharing_an_edge() {
        let outer = vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]];
        let holes = [
            [[5., 5., 0.], [5., 8., 0.], [8., 8., 0.], [8., 5., 0.]],
            [[5., 5., 0.], [2., 5., 0.], [2., 8., 0.], [5., 8., 0.]],
            [[5., 5., 0.], [5., 2., 0.], [2., 2., 0.], [2., 5., 0.]],
        ];
        let orders = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for order in orders {
            for turns in 0..64usize {
                let turn = [turns % 4, turns / 4 % 4, turns / 16];
                let face = Face {
                    outer: outer.clone(),
                    holes: order
                        .iter()
                        .map(|&h| (0..4).map(|i| holes[h][(i + turn[h]) % 4]).collect())
                        .collect(),
                };
                for angle in [0.0, 0.7, std::f64::consts::FRAC_PI_2] {
                    assert_indexed_equals_scan(
                        &format!("order {order:?} turns {turn:?} angle={angle}"),
                        &face.rotated(angle),
                    );
                }
            }
        }
    }

    /// Walls of 1,000 and 2,000 holes, upright and turned.
    #[test]
    fn indexed_bridging_equals_the_scan_on_large_walls() {
        for count in [1_000, 2_000] {
            let face = shapes::wall_with_square_holes(count);
            for angle in [0.0, 0.3, 2.14] {
                assert_indexed_equals_scan(
                    &format!("{count} holes angle={angle}"),
                    &face.rotated(angle),
                );
            }
        }
    }

    /// Walls of 5,000 to 20,000 holes. The scan is quadratic: run with
    /// `--release`.
    #[test]
    #[ignore = "slow: the scan it compares against is quadratic; run with --release"]
    fn indexed_bridging_equals_the_scan_on_very_large_walls() {
        for count in [5_000, 20_000] {
            let face = shapes::wall_with_square_holes(count);
            for angle in [0.0, 2.14] {
                assert_indexed_equals_scan(
                    &format!("{count} holes angle={angle}"),
                    &face.rotated(angle),
                );
            }
        }
        for n in [20_000, 80_000] {
            for (name, face) in [
                ("lattice wall", shapes::lattice_wall_seeded(n, 3)),
                ("touching holes", shapes::touching_holes(n)),
            ] {
                for angle in [0.0, 4.16] {
                    assert_indexed_equals_scan(
                        &format!("{name} n={n} angle={angle}"),
                        &face.rotated(angle),
                    );
                }
            }
        }
    }

    mod indexed_bridging_props {
        use super::*;
        use proptest::prelude::*;

        /// Holes on a small integer lattice: rectangles that may touch at
        /// corners, share edges and run in collinear rows.
        fn arb_lattice_holes() -> impl Strategy<Value = Vec<[u32; 4]>> {
            prop::collection::vec((0u32..12, 0u32..12, 1u32..3, 1u32..3), 1..60).prop_map(|cells| {
                let mut taken = BTreeSet::new();
                let mut holes = Vec::new();
                for (x, y, w, h) in cells {
                    let cells: Vec<(u32, u32)> = (x..x + w)
                        .flat_map(|i| (y..y + h).map(move |j| (i, j)))
                        .collect();
                    if cells.iter().all(|c| !taken.contains(c)) {
                        taken.extend(cells);
                        holes.push([x, y, x + w, y + h]);
                    }
                }
                holes
            })
        }

        fn lattice_face(holes: &[[u32; 4]], step: f64) -> Face {
            let w = 14.0 * step;
            let at = |i: u32| step * (i as f64 + 1.0);
            Face {
                outer: vec![[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, w, 0.0], [0.0, w, 0.0]],
                holes: holes
                    .iter()
                    .map(|&[x0, y0, x1, y1]| {
                        vec![
                            [at(x0), at(y0), 0.0],
                            [at(x0), at(y1), 0.0],
                            [at(x1), at(y1), 0.0],
                            [at(x1), at(y0), 0.0],
                        ]
                    })
                    .collect(),
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(512))]

            #[test]
            fn indexed_bridging_equals_the_scan_on_lattice_holes(
                holes in arb_lattice_holes(),
                step in prop::sample::select(vec![1.0, 0.3, 0.1, 7.0 / 3.0]),
                angle in prop::sample::select(vec![0.0, 0.25, 1.71, 2.14, 4.16, 4.51]),
                spin in 0.0f64..std::f64::consts::TAU,
                turn_by_spin in any::<bool>(),
            ) {
                let face = lattice_face(&holes, step);
                let angle = if turn_by_spin { spin } else { angle };
                assert_indexed_equals_scan(
                    &format!("{holes:?} step={step} angle={angle}"),
                    &face.rotated(angle),
                );
            }

            #[test]
            fn indexed_bridging_equals_the_scan_on_random_holes(
                holes in prop::collection::vec(
                    (0.0f64..20.0, 0.0f64..20.0, 0.05f64..3.0, 0.05f64..3.0, 3usize..9),
                    1..40,
                ),
                angle in 0.0f64..std::f64::consts::TAU,
            ) {
                // Small polygons inside a square; overlapping ones may make
                // the face unbridgeable, which both must agree on.
                let outer = vec![[-1.0, -1.0, 0.0], [24.0, -1.0, 0.0], [24.0, 24.0, 0.0], [-1.0, 24.0, 0.0]];
                let holes: Vec<Vec<[f64; 3]>> = holes
                    .iter()
                    .map(|&(x, y, rx, ry, k)| {
                        (0..k)
                            .map(|j| {
                                let a = -std::f64::consts::TAU * j as f64 / k as f64;
                                [x + rx * trig::cos(a), y + ry * trig::sin(a), 0.0]
                            })
                            .collect()
                    })
                    .collect();
                let face = Face { outer, holes };
                assert_indexed_equals_scan(&format!("angle={angle}"), &face.rotated(angle));
            }
        }
    }

    /// True if an edge whose box misses the bridge `ring[k] → hole[m]`'s
    /// box (grown by `band`) still computes as crossing it: a rounded sign
    /// along a nearly collinear run, which only the band of the bridge's
    /// line lets an index see.
    fn far_crossing(
        ring: &[Pt5],
        k: usize,
        hole: &[Pt5],
        m: usize,
        remaining: &[Vec<Pt5>],
        band: f64,
    ) -> bool {
        let p = [ring[k][3], ring[k][4]];
        let mq = [hole[m][3], hole[m][4]];
        if p == mq {
            return false;
        }
        let lo = [p[0].min(mq[0]), p[1].min(mq[1])];
        let hi = [p[0].max(mq[0]), p[1].max(mq[1])];
        let far = |r: &[Pt5]| {
            (0..r.len()).any(|i| {
                let c = [r[i][3], r[i][4]];
                let d = [r[(i + 1) % r.len()][3], r[(i + 1) % r.len()][4]];
                box_misses(&segment_box(c, d), lo, hi, band) && segments_intersect_2d(p, mq, c, d)
            })
        };
        far(ring) || far(hole) || remaining.iter().any(|r| far(r))
    }

    /// Steps the indexed bridging hole by hole and, before each hole,
    /// holds its ray candidate and its validity test to the scan's for
    /// every vertex of the hole and every ring node, not only the pairs
    /// bridging reaches. Returns the pairs the scan blocks through a far
    /// edge ([`far_crossing`]).
    fn assert_indexed_queries_equal_the_scan(what: &str, face: &Face) -> usize {
        let proj = |p: &[f64; 3]| [p[0], p[1], p[2], p[0], p[1]];
        let poly: Vec<Pt5> = face.outer.iter().map(proj).collect();
        let mut holes: Vec<Vec<Pt5>> = face
            .holes
            .iter()
            .map(|h| h.iter().map(proj).collect())
            .collect();
        holes.sort_by(|a, b| {
            let max_u_a = a.iter().map(|p| p[3]).fold(f64::NEG_INFINITY, f64::max);
            let max_u_b = b.iter().map(|p| p[3]).fold(f64::NEG_INFINITY, f64::max);
            max_u_b.partial_cmp(&max_u_a).unwrap()
        });
        let band = bridge_band(&poly, &holes).expect("finite");
        let c = &mut BridgeCounters::default();
        let mut ib = IndexedBridging::new(poly, &holes, band, c);
        let mut far = 0;
        for (i, hole) in holes.iter().enumerate() {
            let order = ib.in_order();
            let ring: Vec<Pt5> = order
                .iter()
                .map(|&k| ib.full[ib.ring.vert[k as usize] as usize])
                .collect();
            let remaining = &holes[i + 1..];
            for m in 0..hole.len() {
                let want = scan_ray_candidate(&ring, hole, m, c).map(|p| order[p]);
                assert_eq!(
                    ib.ray_candidate(i, m, c),
                    want,
                    "{what}: ray candidate, hole {i} vertex {m}"
                );
                for (pos, &k) in order.iter().enumerate() {
                    let want = bridge_is_valid(&ring, pos, hole, m, remaining, c);
                    assert_eq!(
                        ib.valid(k, i, m, c),
                        want,
                        "{what}: validity, hole {i} vertex {m} ring {pos}"
                    );
                    far += usize::from(far_crossing(&ring, pos, hole, m, remaining, band));
                }
            }
            if ib.bridge_hole(i, c).is_err() {
                break;
            }
        }
        far
    }

    /// The queries themselves, on faces with collinear runs at an angle.
    /// Some bridges there are blocked only by an edge far along the
    /// bridge's line (a rounded crossing); the count shows the test
    /// reaches them.
    #[test]
    fn indexed_bridging_queries_equal_the_scan_for_every_pair() {
        let mut far = 0;
        for angle in [0.0, 0.7, 1.71, 2.14, 4.16, 4.51] {
            for (name, face) in [
                ("hole grid", shapes::hole_grid(80)),
                ("touching holes", shapes::touching_holes(90)),
                ("lattice wall", shapes::lattice_wall_seeded(120, 5)),
                ("lattice wall", shapes::lattice_wall_seeded(120, 11)),
            ] {
                far += assert_indexed_queries_equal_the_scan(
                    &format!("{name} angle={angle}"),
                    &face.rotated(angle),
                );
            }
        }
        println!("pairs blocked by a far rounded crossing: {far}");
        assert!(far > 0, "no far rounded crossing reached");
    }

    /// A small deterministic generator for the constructed cases below.
    struct Lcg(u64);

    impl Lcg {
        fn unit(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn clockwise(mut ring: Vec<[f64; 3]>) -> Vec<[f64; 3]> {
        let area: f64 = (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        if area > 0.0 {
            ring.reverse();
        }
        ring
    }

    /// A square whose corner `p` sees a triangular hole's corner `mq` along
    /// an oblique line, with a second hole's edge `cd` lying on the same
    /// line far past `mq`. Rounding makes `segments_intersect_2d(p, mq, c,
    /// d)` true for about one placement in four, and nothing else blocks
    /// that bridge, so the scan's validity turns on a far edge.
    fn far_crossing_face(rng: &mut Lcg) -> Option<Face> {
        let phi = std::f64::consts::TAU * rng.unit();
        let dir = [trig::cos(phi), trig::sin(phi)];
        let perp = [-dir[1], dir[0]];
        let p = [2.0 * rng.unit() - 1.0, 16.0 * rng.unit() - 8.0];
        let at = |t: f64, side: f64| {
            [
                p[0] + t * dir[0] + side * perp[0],
                p[1] + t * dir[1] + side * perp[1],
                0.0,
            ]
        };
        let (t1, t2, t3) = (
            1.5 + rng.unit(),
            4.0 + 1.5 * rng.unit(),
            5.5 + 1.5 * rng.unit(),
        );
        let (mq, c, d) = (at(t1, 0.0), at(t2, 0.0), at(t3, 0.0));
        let crosses = |a: [f64; 3], b: [f64; 3]| {
            segments_intersect_2d(p, [mq[0], mq[1]], [a[0], a[1]], [b[0], b[1]])
        };
        if !(crosses(c, d) || crosses(d, c)) {
            return None;
        }
        // A square with its corner at `p` and its diagonal along the line.
        let mut outer = clockwise(vec![
            [p[0], p[1], 0.0],
            at(10.0, 10.0),
            at(20.0, 0.0),
            at(10.0, -10.0),
        ]);
        outer.reverse();
        Some(Face {
            outer,
            holes: vec![
                clockwise(vec![mq, at(t1 + 0.1, 0.3), at(t1 - 0.1, 0.3)]),
                clockwise(vec![c, d, at(0.5 * (t2 + t3), 0.3)]),
            ],
        })
    }

    /// A hole corner `M` on an oblique run of the outer ring: the ray from
    /// `M` meets the run's edge just past `M`, so the triangle `(M, P, I)`
    /// is a needle along the run and rounding can put the run's next
    /// vertices, far past `P`, strictly inside it. Returns the face when
    /// the scan's refinement picks such a vertex.
    fn far_refinement_face(rng: &mut Lcg) -> Option<Face> {
        let alpha = 0.2 + 0.6 * rng.unit();
        let on = |u: f64| [u, alpha * u, 0.0];
        let us = [-5.0, 6.0 + rng.unit(), 10.0 + rng.unit(), 14.0 + rng.unit()];
        let mut outer: Vec<[f64; 3]> = us.iter().map(|&u| on(u)).collect();
        outer.extend([[us[3], 40.0, 0.0], [us[0], 40.0, 0.0]]);
        let m = on(2.0 + rng.unit());
        let hole = clockwise(vec![
            m,
            [m[0] - 1.0, m[1] + 2.0, 0.0],
            [m[0] + 1.0, m[1] + 2.0, 0.0],
        ]);
        let m_idx = hole.iter().position(|q| *q == m).unwrap();
        let proj = |p: &[f64; 3]| [p[0], p[1], p[2], p[0], p[1]];
        let ring: Vec<Pt5> = outer.iter().map(proj).collect();
        let hole5: Vec<Pt5> = hole.iter().map(proj).collect();
        let picked = scan_ray_candidate(&ring, &hole5, m_idx, &mut BridgeCounters::default())?;
        (2..=3).contains(&picked).then_some(Face {
            outer,
            holes: vec![hole],
        })
    }

    /// The constructed far cases: found, and reproduced by the indexes.
    #[test]
    fn indexed_bridging_reproduces_rounded_answers_far_along_a_line() {
        let mut rng = Lcg(0x5eed);
        let mut crossings = 0;
        for _ in 0..2_000_000 {
            if let Some(face) = far_crossing_face(&mut rng) {
                let far = assert_indexed_queries_equal_the_scan("far crossing", &face);
                crossings += usize::from(far > 0);
                assert_indexed_equals_scan("far crossing", &face);
            }
        }
        let mut refinements = 0;
        for _ in 0..20_000 {
            if let Some(face) = far_refinement_face(&mut rng) {
                refinements += 1;
                assert_indexed_queries_equal_the_scan("far refinement", &face);
                assert_indexed_equals_scan("far refinement", &face);
            }
        }
        println!("far crossings {crossings}, far refinements {refinements}");
        assert!(crossings > 0 && refinements > 0);
    }

    /// A vertex off a bridge by less than the collinear tolerance blocks
    /// it, far outside the band: the vertex query's box is grown by the
    /// tolerance's band too.
    #[test]
    fn indexed_bridging_sees_a_vertex_within_the_collinear_tolerance() {
        let face = Face {
            outer: vec![
                [-10.0, -10.0, 0.0],
                [10.0, -10.0, 0.0],
                [10.0, 10.0, 0.0],
                [-10.0, 10.0, 0.0],
                [-10.0, 0.0, 0.0],
            ],
            holes: vec![
                clockwise(vec![[0.0, 0.0, 0.0], [1.0, 0.5, 0.0], [1.0, -0.5, 0.0]]),
                clockwise(vec![[-5.0, 5e-13, 0.0], [-5.1, 1.0, 0.0], [-4.9, 1.0, 0.0]]),
            ],
        };
        let ring: Vec<Pt5> = face
            .outer
            .iter()
            .map(|p| [p[0], p[1], p[2], p[0], p[1]])
            .collect();
        let hole = face.holes[0].clone();
        let m = hole.iter().position(|q| q[0] == 0.0).unwrap();
        let hole: Vec<Pt5> = hole
            .iter()
            .map(|p| [p[0], p[1], p[2], p[0], p[1]])
            .collect();
        let q = [-5.0, 5e-13];
        assert!(point_on_segment_2d(
            [-10.0, 0.0],
            [hole[m][3], hole[m][4]],
            q
        ));
        assert!(!bridge_is_valid(
            &ring,
            4,
            &hole,
            m,
            &[face.holes[1]
                .iter()
                .map(|p| [p[0], p[1], p[2], p[0], p[1]])
                .collect()],
            &mut BridgeCounters::default(),
        ));
        assert_indexed_queries_equal_the_scan("tolerance", &face);
        assert_indexed_equals_scan("tolerance", &face);
    }
}
