//! FROZEN COPY of `kernel::triangulate` as it stood before the open-hangs
//! speed work, kept as the oracle for it. DO NOT edit this to follow the
//! live code: the live code must equal [`guarded`] on every input forever.
//! Self-contained except `kernel::tol` and `kernel::trig`.
//!
//! One body, exposed three times. The documented differences:
//!
//! - `pristine`: unchanged.
//! - `prefiltered`: the same with the two exact distance prefilters in the
//!   ear loop's predicates and its grid query widened to the prefilter's
//!   slack (twice the pad), and nothing else. A vertex outside the candidate
//!   triangle padded by twice the scan's pad ([`within_padded_triangle`])
//!   never blocks, and an edge whose bounding box does not touch the
//!   diagonal's ([`segment_boxes_touch`]) never crosses. Both reject only
//!   pairs the predicates can accept through rounding alone.
//! - `guarded`: `prefiltered` with the ear check, and nothing else. Where
//!   holes touch at corners the ring can run out along two edges of a hole
//!   and back, and the corner between them is convex but lies over the hole.
//!   The returning vertices coincide with the ear's own corners, so the
//!   strict blocking tests never see them. An ear that passes every other
//!   test is therefore rejected when the remaining ring does not wind once
//!   around its centroid ([`ring_winding`]). The check runs only when another
//!   remaining vertex coincides with the ear's apex, and a near-degenerate
//!   ear ([`must_containment_test`]'s band) skips it. The winding number
//!   means nothing when the centroid lies on the ring itself, so an ear with
//!   such an apex also has every remaining vertex tested with the full
//!   predicate, as a sliver has: a convex vertex can lie strictly inside it.
//!   Forced removal is not checked. `prefiltered` covers such a face wrongly, so it is no oracle
//!   there; wherever its output is a valid triangulation, `guarded` returns
//!   the same triangles in the same order.
//!
//! The only other differences from the original are mechanical: plain
//! `[f64; 3]` instead of `Vec3`/`Point3`, the `PRE` and `GUARD` const
//! parameters, and the `splits` and `winding_tests` counters.

#![allow(dead_code)]
#![allow(clippy::needless_range_loop)]

use kernel::{tol, trig};
use std::collections::BTreeMap;

pub type Pt5 = [f64; 5];

/// `triangulate::plane_basis` on plain arrays (`Vec3::normalized` inlined;
/// its overflow branch is unreachable for a unit normal).
pub fn plane_basis(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let helper = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let w = cross(helper, n);
    let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    assert!(
        len >= tol::NORMALIZE_MIN_LENGTH,
        "helper parallel to normal"
    );
    let u = [w[0] / len, w[1] / len, w[2] / len];
    (u, cross(n, u))
}

/// D1, vertex prefilter: `p` is inside the CCW triangle `abc` padded by
/// `slack`, both its bounding box and its three side half-planes. Each side's
/// cross product is taken from the same origin as
/// `point_on_segment_2d`'s for that side. `slack` is twice the scan's pad: a
/// vertex the on-side test accepts can be up to `√2·pad` from the triangle
/// (just past an end of a 45° side).
pub fn within_padded_triangle(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    slack: f64,
    p: [f64; 2],
) -> bool {
    for k in 0..2 {
        if p[k] < a[k].min(b[k]).min(c[k]) - slack || p[k] > a[k].max(b[k]).max(c[k]) + slack {
            return false;
        }
    }
    let cross =
        |o: [f64; 2], e: [f64; 2]| (e[0] - o[0]) * (p[1] - o[1]) - (e[1] - o[1]) * (p[0] - o[0]);
    let margin = |o: [f64; 2], e: [f64; 2]| slack * trig::hypot(e[0] - o[0], e[1] - o[1]);
    !(cross(a, b) < -margin(a, b) || cross(b, c) < -margin(b, c) || cross(a, c) > margin(a, c))
}

/// D1, edge prefilter: the closed bounding boxes of `ac` and `de` overlap.
pub fn segment_boxes_touch(a: [f64; 2], c: [f64; 2], d: [f64; 2], e: [f64; 2]) -> bool {
    (0..2).all(|k| d[k].min(e[k]) <= a[k].max(c[k]) && d[k].max(e[k]) >= a[k].min(c[k]))
}

// ──────────────────────────────────────── hole bridging

/// Project a 3D point onto the 2D (u, v) plane basis.
fn proj2d(p: [f64; 3], u: [f64; 3], v: [f64; 3]) -> [f64; 2] {
    [
        p[0] * u[0] + p[1] * u[1] + p[2] * u[2],
        p[0] * v[0] + p[1] * v[1] + p[2] * v[2],
    ]
}

/// Marker error: a hole has no bridge target that keeps the merged ring
/// weakly simple. Callers report it as a typed error (`tessellate` maps it
/// to its `UnbridgeableHole { face }`) rather than force a bridge and
/// triangulate a self-crossing ring (DEVELOPMENT.md rule 4).
#[derive(Debug, Clone, PartialEq)]
pub struct UnbridgeableHole;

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
    u: [f64; 3],
    v: [f64; 3],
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

    for i in 0..holes.len() {
        let (hole, remaining) = holes[i..].split_first().unwrap();
        poly = bridge_hole_into_polygon(poly, hole, remaining)?;
    }

    Ok(poly)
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
fn bridge_is_valid(
    ring: &[[f64; 5]],
    k: usize,
    hole: &[[f64; 5]],
    m: usize,
    remaining: &[Vec<[f64; 5]>],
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
        if point_on_segment_2d(p, mq, p2r(i)) {
            return false;
        }
        if segments_intersect_2d(p, mq, p2r(i), p2r((i + 1) % n)) {
            return false;
        }
    }
    // Same for the hole's own ring…
    for i in 0..h {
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
    let n = ring.len();
    let h = hole.len();
    let p2r = |i: usize| [ring[i][3], ring[i][4]];
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let apex = p2r(k);
    let Some(rp) = (1..n).map(|d| p2r((k + n - d) % n)).find(|&q| q != apex) else {
        return false;
    };
    let Some(rn) = (1..n).map(|d| p2r((k + d) % n)).find(|&q| q != apex) else {
        return false;
    };
    let (hp, hn) = (p2h((m + h - 1) % h), p2h((m + 1) % h));
    in_cone_2d(rp, apex, rn, hp)
        && in_cone_2d(rp, apex, rn, hn)
        && in_cone_2d(hp, apex, hn, rp)
        && in_cone_2d(hp, apex, hn, rn)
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
    use std::cmp::Ordering;
    let n = ring.len();
    let h = hole.len();
    let p2r = |i: usize| [ring[i][3], ring[i][4]];
    let p2h = |i: usize| [hole[i][3], hole[i][4]];
    let apex = p2r(k);
    let dir = |q: [f64; 2]| [q[0] - apex[0], q[1] - apex[1]];
    let Some(rp) = (1..n).map(|d| p2r((k + n - d) % n)).find(|&q| q != apex) else {
        return false;
    };
    let Some(rn) = (1..n).map(|d| p2r((k + d) % n)).find(|&q| q != apex) else {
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
    remaining: &[Vec<[f64; 5]>],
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
    // once; the occurrence whose wedge holds the hole is taken. The wedge
    // tests are strict first; when no occurrence passes them (a hole edge
    // lying along a ring edge direction, as where holes share an edge) the
    // same wedge test with boundaries included picks it, and only when
    // that fails too is the first shared occurrence spliced, as for a
    // single touching hole.
    let ring = &outer;
    let shared: Vec<(usize, usize)> = hole_verts
        .iter()
        .enumerate()
        .flat_map(|(h, hv)| {
            (0..n_outer)
                .filter(move |&k| ring[k][3] == hv[3] && ring[k][4] == hv[4])
                .map(move |k| (k, h))
        })
        .collect();
    for fits in [zero_length_splice_fits, zero_length_splice_touches] {
        if let Some(&(k, h)) = shared
            .iter()
            .find(|&&(k, h)| fits(&outer, k, hole_verts, h))
        {
            return Ok(bridge_at_vertices(&outer, hole_verts, k, h));
        }
    }
    let first_shared = shared.first().copied();
    if let Some((k, h)) = first_shared {
        return Ok(bridge_at_vertices(&outer, hole_verts, k, h));
    }
    // Find hole vertex M with maximum u-coordinate (rightmost in 2D).
    let m_idx = (0..n_hole)
        .max_by(|&i, &j| hole_verts[i][3].partial_cmp(&hole_verts[j][3]).unwrap())
        .unwrap();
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
        if dv.abs() < tol::TRIANGULATE_FLAT_EDGE {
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
    let candidate = best_edge_idx.map(|ei| {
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
        if (pi_u - best_cross_u).abs() < tol::TRIANGULATE_VERTEX_HIT
            && (outer[ei][4] - best_cross_v).abs() < tol::TRIANGULATE_VERTEX_HIT
        {
            ei
        } else if (pj_u - best_cross_u).abs() < tol::TRIANGULATE_VERTEX_HIT
            && (outer[ej][4] - best_cross_v).abs() < tol::TRIANGULATE_VERTEX_HIT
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
    });

    if let Some(p_idx) = candidate
        && bridge_is_valid(&outer, p_idx, hole_verts, m_idx, remaining)
    {
        return Ok(bridge_at_vertices(&outer, hole_verts, p_idx, m_idx));
    }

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
    for p_idx in order {
        if bridge_is_valid(&outer, p_idx, hole_verts, m_idx, remaining) {
            return Ok(bridge_at_vertices(&outer, hole_verts, p_idx, m_idx));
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
        for p_idx in order {
            if bridge_is_valid(&outer, p_idx, hole_verts, h_idx, remaining) {
                return Ok(bridge_at_vertices(&outer, hole_verts, p_idx, h_idx));
            }
        }
    }
    Err(UnbridgeableHole)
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

    result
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
/// AB". Shared with the grid pruning stage, which must expand its query box
/// by the band of points this admits (the tolerance divided by |AB|) so it
/// never skips a vertex the exact test could accept.
fn segment_collinear_tol(a: [f64; 2], b: [f64; 2]) -> f64 {
    tol::TRIANGULATE_COLLINEAR * (trig::hypot(b[0] - a[0], b[1] - a[1]) + 1.0)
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
pub fn ear_clip<const PRE: bool, const GUARD: bool>(poly: &[Pt5]) -> Vec<[usize; 3]> {
    ear_clip_impl::<PRE, GUARD>(poly, true).0
}

/// Reference implementation of [`ear_clip`] with the two-stage containment
/// pruning bypassed — an honest full scan per ear candidate, kept so the
/// executable specs and property tests can assert the pruned path returns
/// byte-for-byte identical triangulations (DEVELOPMENT.md rule 3), mirroring
/// `resolve_linear` in crates/inference. Not part of the supported API.
#[doc(hidden)]
pub fn ear_clip_reference<const PRE: bool, const GUARD: bool>(
    poly: &[Pt5],
) -> (Vec<[usize; 3]>, ClipCounters) {
    ear_clip_impl::<PRE, GUARD>(poly, false)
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
/// [`tol::POINT_MERGE`] on the convex side (coordinates here are the
/// planar projection of kernel geometry, in meters, so the constant applies
/// unchanged).
fn must_containment_test(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let chord = trig::hypot(c[0] - a[0], c[1] - a[1]);
    signed_area_2d(a, b, c) <= 0.5 * tol::POINT_MERGE * chord
}

/// Below this many ring vertices the flat list scan wins over grid upkeep,
/// so the grid stage is skipped. A size cutoff, not a geometric tolerance;
/// typical faces (quads, simple profiles) never reach it.
const GRID_MIN_RING: usize = 16;

/// Relative slack for the enclosed-area budget guard in [`clip_ring`]: the
/// running budget accumulates one rounding error per clipped ear, so a
/// legitimate final ear can overshoot the drifted budget by a few ulps of
/// the ring's initial area (drift ≈ n·ε ≈ 1e-12 of it for the largest real
/// rings). 1e-9 dwarfs that drift while still rejecting any phantom ear of
/// consequence. A crate-local constant rather than `kernel::tol`: it
/// bounds this algorithm's own floating-point drift, not a geometric
/// length (mirrors `segment_collinear_tol`'s crate-local cross tolerance).
const RING_AREA_BUDGET_REL_SLACK: f64 = 1e-9;

/// Uniform grid over the remaining ring vertices' (u2d, v2d) positions —
/// the second pruning stage. A vertex can block an ear candidate only if it
/// lies in the closed candidate triangle (a subset of the triangle's
/// bounding box) or inside `point_on_segment_2d`'s collinearity band around
/// the diagonal, so scanning just the cells overlapping the padded box
/// (see `grid_query_pad`) skips only vertices that cannot block. The grid
/// indexes EVERY remaining ring vertex — not just the interior-test set —
/// because the on-diagonal half of the blocked predicate applies to all of
/// them; positions never change, so a vertex's cell is recomputable at
/// removal time.
struct RingGrid {
    min: [f64; 2],
    /// Cells per unit length on each axis (0-width axes collapse to 1 cell;
    /// the query clamp handles the resulting non-finite cell coordinates).
    inv_cell: [f64; 2],
    cols: usize,
    rows: usize,
    cells: Vec<Vec<usize>>,
}

impl RingGrid {
    /// Builds a grid sized for `members` (~1 occupant per cell, apportioned
    /// by the polygon's aspect ratio). `members` is the ring being clipped —
    /// possibly a sub-ring of the whole polygon — and the bounds cover every
    /// polygon vertex, so each member lands inside. Vertices only ever leave
    /// the grid (when clipped off the ring); membership in the interior-test
    /// set is a per-vertex flag consulted at query time, not mirrored here.
    fn build(poly: &[[f64; 5]], members: &[usize]) -> RingGrid {
        let count = members.len();
        let mut min = [f64::INFINITY, f64::INFINITY];
        let mut max = [f64::NEG_INFINITY, f64::NEG_INFINITY];
        for v in poly {
            min[0] = min[0].min(v[3]);
            min[1] = min[1].min(v[4]);
            max[0] = max[0].max(v[3]);
            max[1] = max[1].max(v[4]);
        }
        let width = (max[0] - min[0]).max(0.0);
        let height = (max[1] - min[1]).max(0.0);
        // cols·rows ≈ count with cols/rows ≈ width/height.
        let cols = if height > 0.0 {
            ((count as f64 * width / height).sqrt().ceil() as usize).max(1)
        } else {
            count.max(1)
        };
        let rows = (count / cols).max(1);
        let mut grid = RingGrid {
            min,
            inv_cell: [cols as f64 / width, rows as f64 / height],
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
        };
        for &v in members {
            let cell = grid.cell_of([poly[v][3], poly[v][4]]);
            grid.cells[cell].push(v);
        }
        grid
    }

    /// Clamped cell coordinates of a point (Rust's saturating f64→usize cast
    /// maps NaN/negative to 0 and +∞ past the clamp, so degenerate axes and
    /// padded query corners outside the bounds stay in range).
    fn cell_coords(&self, p: [f64; 2]) -> [usize; 2] {
        let col = (((p[0] - self.min[0]) * self.inv_cell[0]) as usize).min(self.cols - 1);
        let row = (((p[1] - self.min[1]) * self.inv_cell[1]) as usize).min(self.rows - 1);
        [col, row]
    }

    fn cell_of(&self, p: [f64; 2]) -> usize {
        let [col, row] = self.cell_coords(p);
        row * self.cols + col
    }

    fn remove(&mut self, vertex: usize, p: [f64; 2]) {
        let cell = self.cell_of(p);
        if let Some(pos) = self.cells[cell].iter().position(|&v| v == vertex) {
            self.cells[cell].swap_remove(pos);
        }
    }
}

/// Padding for the grid query box contributed by one triangle side
/// `a → c` (the caller takes the max over all three sides): the
/// closed-triangle containment is covered by the box itself with
/// [`tol::POINT_MERGE`] of slack for round-off, and the on-side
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
    tol::POINT_MERGE.max(segment_collinear_tol(a, c) / diagonal)
}

/// Work counters returned by [`ear_clip_impl`], consumed by the executable
/// specs: `containment_tests` feeds the pruning perf spec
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
    /// Rings the fallback split in two.
    pub splits: usize,
    /// Ears whose centroid's winding number was taken (guarded copy only).
    pub winding_tests: usize,
}

/// Shared body of `ear_clip`/`ear_clip_reference`: with `prune` set, the
/// per-candidate blocked scan is two-tier — vertices in the maintained
/// interior-test set (see [`must_containment_test`]) get the full blocked
/// predicate, every other remaining vertex only the on-side
/// `point_on_segment_2d` half (a strictly convex vertex cannot lie strictly
/// inside the candidate triangle, but can lie exactly on one of its open
/// sides) — and, for large rings, only the [`RingGrid`] cells near the
/// candidate are visited. Without `prune`, every remaining vertex gets the full
/// predicate. Pruning only skips interior tests that cannot return true,
/// so both paths emit identical triangulations on any weakly simple input —
/// which bridging kernel-valid loops produces, and which clipping a
/// validated ear preserves (the no-ear fallbacks in [`clip_ring`] are also
/// prune-independent, so the guarantee survives them).
///
/// Rings are processed off a work stack because the no-ear fallback can
/// split a pinched ring (see [`clip_ring`]) into two independent sub-rings.
fn ear_clip_impl<const PRE: bool, const GUARD: bool>(
    poly: &[[f64; 5]],
    prune: bool,
) -> (Vec<[usize; 3]>, ClipCounters) {
    let n = poly.len();
    if n < 3 {
        return (Vec::new(), ClipCounters::default());
    }
    let mut triangles: Vec<[usize; 3]> = Vec::with_capacity(n - 2);
    let mut counters = ClipCounters::default();
    let mut rings: Vec<Vec<usize>> = vec![(0..n).collect()];
    while let Some(ring) = rings.pop() {
        clip_ring::<PRE, GUARD>(poly, ring, prune, &mut triangles, &mut rings, &mut counters);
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

/// How many times the ring winds counterclockwise around `p`: the signed
/// count of its edges crossing the ray from `p` toward +u. An edge crosses
/// when it straddles `p`'s v-coordinate, its lower end included and its upper
/// end not, so a vertex level with `p` is counted once; the sign of one cross
/// product says whether `p` is on the ray's side of it. No tolerance.
fn ring_winding(poly: &[[f64; 5]], ring: &[usize], p: [f64; 2]) -> i32 {
    let mut winding = 0;
    for k in 0..ring.len() {
        let d = [poly[ring[k]][3], poly[ring[k]][4]];
        let next = ring[(k + 1) % ring.len()];
        let e = [poly[next][3], poly[next][4]];
        let upward = d[1] <= p[1] && e[1] > p[1];
        let downward = e[1] <= p[1] && d[1] > p[1];
        if !upward && !downward {
            continue;
        }
        let cross = (e[0] - d[0]) * (p[1] - d[1]) - (e[1] - d[1]) * (p[0] - d[0]);
        if upward && cross > 0.0 {
            winding += 1;
        } else if downward && cross < 0.0 {
            winding -= 1;
        }
    }
    winding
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
fn clip_ring<const PRE: bool, const GUARD: bool>(
    poly: &[[f64; 5]],
    mut indices: Vec<usize>,
    prune: bool,
    triangles: &mut Vec<[usize; 3]>,
    pending: &mut Vec<Vec<usize>>,
    counters: &mut ClipCounters,
) {
    let n = poly.len();
    let p2 = |i: usize| [poly[i][3], poly[i][4]];
    if indices.len() < 3 {
        return;
    }
    if indices.len() == 3 {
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
    let area_slack = RING_AREA_BUDGET_REL_SLACK * area_budget.abs();

    // Interior-test set for the pruned path: the reflex (and conservatively,
    // near-degenerate) vertices of the remaining ring. Vertices outside the
    // set still get the on-diagonal half of the blocked predicate — the
    // flag only downgrades the test, never skips the vertex.
    let mut prune = prune;
    let mut in_test_set: Vec<bool> = vec![false; n];
    let mut grid: Option<RingGrid> = None;
    if prune {
        let m = indices.len();
        for k in 0..m {
            let i = indices[k];
            in_test_set[i] = must_containment_test(
                p2(indices[(k + m - 1) % m]),
                p2(i),
                p2(indices[(k + 1) % m]),
            );
        }
        if m >= GRID_MIN_RING {
            grid = Some(RingGrid::build(poly, &indices));
        }
    }

    // Ear clipping with two-stage pruning. Stage 1 (interior-test set):
    // each candidate's scan runs the O(1)-per-vertex full blocked predicate
    // only on the O(r) reflex vertices, and the cheaper on-diagonal half on
    // the rest; the set updates in O(1) per clip (an ear removal changes
    // only its two neighbours' angles). Stage 2 (`RingGrid`, for large
    // rings such as bridged walls full of window holes, where r stays
    // proportional to n): only the grid cells overlapping the candidate
    // triangle's padded bounding box are scanned, so local ears test O(1)
    // vertices of either tier. Together they replace the previous O(n²)
    // containment tests with near-linear work on convex- and hole-dominated
    // polygons alike; the diagonal-crossing sweep below stays O(n) per
    // clipped ear, so the loop is O(n²) in cheap segment tests but no
    // longer in containment tests.
    let mut safety = indices.len() * indices.len() + indices.len(); // iteration bound
    while indices.len() > 3 {
        safety = safety.saturating_sub(1);
        if safety == 0 {
            break; // degenerate / non-simple polygon guard
        }

        let m = indices.len();
        let mut ear_found = false;

        for idx in 0..m {
            let prev = indices[(idx + m - 1) % m];
            let curr = indices[idx];
            let next = indices[(idx + 1) % m];

            let a = p2(prev);
            let b = p2(curr);
            let c = p2(next);

            // Is the vertex at `curr` a convex (ear) vertex?
            // In a CCW polygon, a vertex is convex if cross(b-a, c-a) > 0.
            let ear_area = signed_area_2d(a, b, c);
            if ear_area <= 0.0 {
                continue; // reflex or degenerate
            }
            // Enclosed-area budget guard (see the doc comment above): an
            // honest ear never exceeds what the ring still encloses.
            if ear_area > area_budget + area_slack {
                continue;
            }

            // Sliver candidates disable pruning for THIS candidate: when the
            // ear's own apex sits within [`must_containment_test`]'s band of
            // its chord, the triangle is numerically degenerate and the
            // strict cross-product signs `point_in_triangle_2d` computes are
            // rounding noise — a vertex nowhere near the true triangle (even
            // beyond its hull, so outside the grid's padded query box) can
            // test "strictly inside". The reference path consults that noisy
            // test for every vertex; equality of outputs therefore requires
            // scanning exactly the same set with the same predicate, so the
            // scan below falls back to the reference behavior: every
            // remaining vertex, full predicate, no grid. Exact-collinear
            // lattice walls are where this fires (the proptest seed in
            // proptest-regressions/triangulate.txt pinned a convex far-off blocker
            // that reflex-only pruning skipped).
            // So does an ear whose apex another remaining vertex shares
            // (guarded copy only).
            let doubled = GUARD && indices.iter().any(|&other| other != curr && p2(other) == b);
            let sliver = prune && (must_containment_test(a, b, c) || doubled);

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
            // corners (zero-width corridor hubs) from blocking. The grid
            // narrows both tiers to the vertices near the triangle; the
            // reference path runs the full predicate on everything.
            // D1: the exact distance prefilter (not in the pristine copy).
            let slack = 2.0
                * grid_query_pad(a, c)
                    .max(grid_query_pad(a, b))
                    .max(grid_query_pad(b, c));
            let mut test_one = |other: usize, full: bool| -> bool {
                if other == prev || other == curr || other == next {
                    return false;
                }
                let p = p2(other);
                counters.containment_tests += 1;
                if PRE && !within_padded_triangle(a, b, c, slack, p) {
                    return false;
                }
                (full && point_in_triangle_2d(a, b, c, p))
                    || point_on_segment_2d(a, c, p)
                    || point_on_segment_2d(a, b, p)
                    || point_on_segment_2d(b, c, p)
            };
            let mut blocked = false;
            if sliver {
                for &other in &indices {
                    if test_one(other, true) {
                        blocked = true;
                        break;
                    }
                }
            } else if let (true, Some(grid)) = (prune, &grid) {
                let pad = grid_query_pad(a, c)
                    .max(grid_query_pad(a, b))
                    .max(grid_query_pad(b, c));
                // A copy with the prefilter reaches as far as its prefilter
                // admits, so the grid never withholds a vertex the
                // predicate accepts past a side's end.
                let pad = if PRE { slack } else { pad };
                let lo = grid.cell_coords([
                    a[0].min(b[0]).min(c[0]) - pad,
                    a[1].min(b[1]).min(c[1]) - pad,
                ]);
                let hi = grid.cell_coords([
                    a[0].max(b[0]).max(c[0]) + pad,
                    a[1].max(b[1]).max(c[1]) + pad,
                ]);
                'cells: for row in lo[1]..=hi[1] {
                    for col in lo[0]..=hi[0] {
                        for &other in &grid.cells[row * grid.cols + col] {
                            if test_one(other, in_test_set[other]) {
                                blocked = true;
                                break 'cells;
                            }
                        }
                    }
                }
            } else {
                for &other in &indices {
                    if test_one(other, !prune || in_test_set[other]) {
                        blocked = true;
                        break;
                    }
                }
            }

            // Also check that the ear's diagonal (a → c) doesn't properly
            // cross any non-adjacent polygon edge. This catches the case where
            // an edge passes through the ear triangle even when no vertex is
            // strictly inside (degenerate near-collinear configurations).
            if !blocked {
                'diag: for edge_idx in 0..m {
                    let ei = indices[edge_idx];
                    let ej = indices[(edge_idx + 1) % m];
                    // Skip the two edges adjacent to curr: (prev→curr) and
                    // (curr→next), and their reverses.
                    if ei == prev
                        || ej == prev
                        || ei == next
                        || ej == next
                        || ei == curr
                        || ej == curr
                    {
                        continue;
                    }
                    // D1: the exact box prefilter (not in the pristine copy).
                    if PRE && !segment_boxes_touch(a, c, p2(ei), p2(ej)) {
                        continue;
                    }
                    if segments_intersect_2d(a, c, p2(ei), p2(ej)) {
                        blocked = true;
                        break 'diag;
                    }
                }
            }

            // The ear check (guarded copy only): the remaining ring must
            // wind once around the ear's centroid.
            if doubled && !blocked && !must_containment_test(a, b, c) {
                counters.winding_tests += 1;
                let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
                blocked = ring_winding(poly, &indices, centroid) != 1;
            }

            if !blocked {
                // This is an ear.
                triangles.push([prev, curr, next]);
                area_budget -= ear_area;
                indices.remove(idx);
                if prune {
                    // The clipped vertex leaves the ring (and so the grid);
                    // the removal changes the interior angle of exactly its
                    // two neighbours, so only they are reclassified.
                    in_test_set[curr] = false;
                    if let Some(grid) = &mut grid {
                        grid.remove(curr, p2(curr));
                    }
                    let m = indices.len();
                    for pos in [(idx + m - 1) % m, idx % m] {
                        let vp = indices[(pos + m - 1) % m];
                        let vc = indices[pos];
                        let vn = indices[(pos + 1) % m];
                        in_test_set[vc] = must_containment_test(p2(vp), p2(vc), p2(vn));
                    }
                }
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
            // loop never re-scans an unchanged ring.
            let m = indices.len();

            // 1. Remove one exactly-degenerate vertex (no triangle emitted).
            let degenerate = (0..m).find(|&idx| {
                let a = p2(indices[(idx + m - 1) % m]);
                let b = p2(indices[idx]);
                let c = p2(indices[(idx + 1) % m]);
                signed_area_2d(a, b, c) == 0.0
            });
            if let Some(idx) = degenerate {
                let curr = indices[idx];
                indices.remove(idx);
                if prune {
                    in_test_set[curr] = false;
                    if let Some(grid) = &mut grid {
                        grid.remove(curr, p2(curr));
                    }
                    let m = indices.len();
                    for pos in [(idx + m - 1) % m, idx % m] {
                        let vp = indices[(pos + m - 1) % m];
                        let vc = indices[pos];
                        let vn = indices[(pos + 1) % m];
                        in_test_set[vc] = must_containment_test(p2(vp), p2(vc), p2(vn));
                    }
                }
                continue;
            }

            // 2. Split along a valid interior diagonal and clip the two
            // sub-rings independently.
            let mut split: Option<(usize, usize)> = None;
            'pairs: for i in 0..m {
                for j in (i + 2)..m {
                    if i == 0 && j == m - 1 {
                        continue; // adjacent around the wrap
                    }
                    if valid_split_diagonal(poly, &indices, i, j) {
                        split = Some((i, j));
                        break 'pairs;
                    }
                }
            }
            if let Some((i, j)) = split {
                // Both sub-rings keep copies of the diagonal's endpoints;
                // the diagonal becomes the closing edge of each.
                let ring_a = indices[i..=j].to_vec();
                let ring_b = [&indices[j..], &indices[..=i]].concat();
                counters.splits += 1;
                pending.push(ring_a);
                pending.push(ring_b);
                return;
            }

            // 3. Force-remove the first convex vertex. The remainder is no
            // longer guaranteed weakly simple, so the reflex-only argument
            // stops holding: demote to the full (reference) containment
            // scan for the rest of this ring.
            prune = false;
            grid = None;
            let forced = (0..m).find(|&idx| {
                let a = p2(indices[(idx + m - 1) % m]);
                let b = p2(indices[idx]);
                let c = p2(indices[(idx + 1) % m]);
                signed_area_2d(a, b, c) > 0.0
            });
            match forced {
                Some(idx) => {
                    let prev = indices[(idx + m - 1) % m];
                    let curr = indices[idx];
                    let next = indices[(idx + 1) % m];
                    triangles.push([prev, curr, next]);
                    area_budget -= signed_area_2d(p2(prev), p2(curr), p2(next));
                    indices.remove(idx);
                }
                // 4. No convex vertex at all: nothing honest remains.
                None => return,
            }
        }
    }

    // Last triangle — CCW and within the remaining budget (the budget
    // guard's bowtie case can leave a positive-area chord triangle here
    // whose region was already emitted).
    if indices.len() == 3 {
        let prev = indices[0];
        let curr = indices[1];
        let next = indices[2];
        let area = signed_area_2d(p2(prev), p2(curr), p2(next));
        if area > 0.0 && area <= area_budget + area_slack {
            triangles.push([prev, curr, next]);
        }
    }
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
pub fn triangulate_face<const PRE: bool, const GUARD: bool>(
    outer_3d: &[[f64; 3]],
    holes_3d: &[Vec<[f64; 3]>],
    normal: [f64; 3],
) -> Result<Vec<[usize; 3]>, UnbridgeableHole> {
    let (u, v) = plane_basis(normal);
    let poly = bridge_holes(outer_3d, holes_3d, u, v)?;

    let key = |p: [f64; 3]| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
    let mut index_of: BTreeMap<[u64; 3], usize> = BTreeMap::new();
    let mut next = 0usize;
    for ring in std::iter::once(outer_3d).chain(holes_3d.iter().map(Vec::as_slice)) {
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
    Ok(ear_clip::<PRE, GUARD>(&poly)
        .into_iter()
        .map(|[i, j, k]| [map[i], map[j], map[k]])
        .collect())
}

macro_rules! entry_points {
    ($name:ident, $pre:literal, $guard:literal) => {
        pub mod $name {
            use super::{ClipCounters, Pt5, UnbridgeableHole};
            #[allow(unused_imports)]
            pub use super::{bridge_holes, plane_basis};

            pub fn ear_clip(poly: &[Pt5]) -> Vec<[usize; 3]> {
                super::ear_clip::<$pre, $guard>(poly)
            }
            pub fn ear_clip_reference(poly: &[Pt5]) -> (Vec<[usize; 3]>, ClipCounters) {
                super::ear_clip_reference::<$pre, $guard>(poly)
            }
            pub fn triangulate_face(
                outer: &[[f64; 3]],
                holes: &[Vec<[f64; 3]>],
                normal: [f64; 3],
            ) -> Result<Vec<[usize; 3]>, UnbridgeableHole> {
                super::triangulate_face::<$pre, $guard>(outer, holes, normal)
            }
        }
    };
}

entry_points!(pristine, false, false);
entry_points!(prefiltered, true, false);
entry_points!(guarded, true, true);
