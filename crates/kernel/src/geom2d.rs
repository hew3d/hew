//! Crate-internal 2-D geometry helpers (point-in-polygon, plane axes).
//!
//! These are used by both `sketch` (profile validation) and `ops` (hole
//! reassignment during `split_face`).  Nothing here is public API.
//!
//! Segment contact is decided by exact orientation signs for crossings and a
//! metric `tol::POINT_MERGE` distance for touches (DEVELOPMENT.md rule 6);
//! no test compares a squared quantity against the metre tolerance.

use crate::math::{Point3, Vec3};
use crate::tol;

/// Returns two orthonormal vectors (u, v) that span the plane with the given
/// normal.  The result is stable for any non-zero normal.
pub(crate) fn plane_axes(normal: Vec3) -> (Vec3, Vec3) {
    // Choose a reference vector not parallel to normal.
    let reference = if normal.x.abs() <= normal.y.abs() && normal.x.abs() <= normal.z.abs() {
        Vec3::new(1.0, 0.0, 0.0)
    } else if normal.y.abs() <= normal.z.abs() {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let u = normal
        .cross(reference)
        .normalized()
        .expect("plane_axes: normal is non-zero");
    let v = normal
        .cross(u)
        .normalized()
        .expect("plane_axes: u is non-zero");
    (u, v)
}

/// Signed area of a polygon against the given normal, using the 2-D cross
/// product projected onto the plane.  Positive = CCW seen from the normal
/// side.
pub(crate) fn signed_area_on_plane(pts: &[Point3], normal: Vec3) -> f64 {
    let (u, v) = plane_axes(normal);
    let n = pts.len();
    let mut area = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let ax = a.to_vec().dot(u);
        let ay = a.to_vec().dot(v);
        let bx = b.to_vec().dot(u);
        let by = b.to_vec().dot(v);
        area += ax * by - bx * ay;
    }
    area * 0.5
}

/// Point-in-polygon test using the ray-casting method projected onto the
/// plane spanned by `normal`. Returns `true` for strictly interior points
/// and `false` for strictly exterior ones. A point ON the boundary gets
/// either answer: the ray's half-open edge convention reads some boundary
/// edges and corners as inside and others as outside, and which ones depends
/// on the axes [`plane_axes`] picks for `normal`. A caller that can meet a
/// boundary point must exclude it first.
pub(crate) fn point_inside_polygon(pt: Point3, poly: &[Point3], normal: Vec3) -> bool {
    let (u, v) = plane_axes(normal);
    let px = pt.to_vec().dot(u);
    let py = pt.to_vec().dot(v);

    let n = poly.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let ai_x = poly[i].to_vec().dot(u);
        let ai_y = poly[i].to_vec().dot(v);
        let aj_x = poly[j].to_vec().dot(u);
        let aj_y = poly[j].to_vec().dot(v);

        if ((ai_y > py) != (aj_y > py)) && (px < (aj_x - ai_x) * (py - ai_y) / (aj_y - ai_y) + ai_x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Whether two segments cross at a single interior point of both — a
/// PROPER crossing: touching at an endpoint, sharing a point of one with the
/// interior of the other, or lying along each other all answer false.
///
/// Decided in two parts, neither scaling with segment length: the crossing
/// itself is exact (the orientation signs of [`segments_cross_exactly`]),
/// and any contact within [`tol::POINT_MERGE`] metres of an end
/// ([`segments_touch`]) disqualifies it. (An earlier form compared
/// orientation cross products — square metres — against the metre
/// tolerance, so its dead band grew and shrank with the segments.) The
/// tolerance is the kernel's one length tolerance (DEVELOPMENT.md rule 6).
pub(crate) fn segments_cross_properly(p: Point3, q: Point3, r: Point3, s: Point3) -> bool {
    segments_cross_exactly(p, q, r, s) && !segments_touch(p, q, r, s)
}

/// Whether an end of either segment lies within [`tol::POINT_MERGE`] of the
/// other segment (an end touching, or the two running along each other).
fn segments_touch(p: Point3, q: Point3, r: Point3, s: Point3) -> bool {
    let eps = tol::POINT_MERGE;
    point_near_segment(p, r, s, eps)
        || point_near_segment(q, r, s, eps)
        || point_near_segment(r, p, q, eps)
        || point_near_segment(s, p, q, eps)
}

/// Whether segments `p–q` and `r–s` (coplanar) share a point: they cross,
/// or an end of one lies within [`tol::POINT_MERGE`] of the other (an end
/// touching, or the two running along each other).
///
/// A crossing is decided EXACTLY, with no tolerance: the four orientation
/// signs (each end against the other segment's line) are computed by an
/// adaptive exact predicate, so a proper crossing is never missed however
/// close to an end it falls — at kilometre coordinates, an acute crossing
/// a nanometre from an end of each segment once read as no contact, every
/// end being just over the tolerance from the other segment's body. Every
/// other contact is METRIC — a distance in metres against `POINT_MERGE`,
/// the tolerance every other contact gate in the kernel uses — so nothing
/// is reported that is neither a crossing nor a touch.
pub(crate) fn segments_intersect(p: Point3, q: Point3, r: Point3, s: Point3) -> bool {
    segments_touch(p, q, r, s) || segments_cross_exactly(p, q, r, s)
}

/// Whether coplanar segments `p–q` and `r–s` cross at a point interior to
/// both, decided by exact orientation signs in the plane's projection onto
/// the two world axes its normal is least aligned with. Four points lying
/// along one line to rounding have no plane to project into: no crossing
/// (any contact between such segments is an end within rounding of the
/// other's line, which the distance tests see).
fn segments_cross_exactly(p: Point3, q: Point3, r: Point3, s: Point3) -> bool {
    let (pq, rs) = (q - p, s - r);
    let normal = [pq.cross(rs), pq.cross(r - p), rs.cross(p - r)]
        .into_iter()
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .expect("three candidates");
    let reach = pq.length() + rs.length() + (r - p).length();
    if normal.length() <= COLLINEAR_FLOOR * reach * reach {
        return false;
    }
    let (ax, ay) = match (normal.x.abs(), normal.y.abs(), normal.z.abs()) {
        (x, y, z) if z >= x && z >= y => (0, 1),
        (x, y, _) if y >= x => (2, 0),
        _ => (1, 2),
    };
    let at = |pt: Point3, k: usize| match k {
        0 => pt.x,
        1 => pt.y,
        _ => pt.z,
    };
    let o = |a: Point3, b: Point3, c: Point3| {
        orient2d(
            (at(a, ax), at(a, ay)),
            (at(b, ax), at(b, ay)),
            (at(c, ax), at(c, ay)),
        )
    };
    o(r, s, p) * o(r, s, q) < 0 && o(p, q, r) * o(p, q, s) < 0
}

/// Below this many units of rounding (relative to the squared extent of
/// the points), a normal estimate is rounding noise: the points lie along
/// one line. An arithmetic bound, not a geometric tolerance.
const COLLINEAR_FLOOR: f64 = 64.0 * f64::EPSILON;

/// Shewchuk's first error bound for the 2-D orientation determinant:
/// `(3 + 16ε)ε` with `ε = 2⁻⁵³`. A float determinant larger than this
/// times its two products' magnitudes has the exact sign.
const ORIENT_ERR_BOUND: f64 = (3.0 + 8.0 * f64::EPSILON) * (f64::EPSILON / 2.0);

/// The exact sign (+1 counter-clockwise, −1 clockwise, 0 collinear) of
/// `(b − a) × (c − a)`: a floating-point evaluation when its error bound
/// proves the sign, else an exact expansion (every difference and product
/// kept as an unevaluated sum of doubles).
pub(crate) fn orient2d(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> i32 {
    let left = (b.0 - a.0) * (c.1 - a.1);
    let right = (b.1 - a.1) * (c.0 - a.0);
    let det = left - right;
    if det.abs() > ORIENT_ERR_BOUND * (left.abs() + right.abs()) {
        return if det > 0.0 { 1 } else { -1 };
    }
    let (abx, abx_e) = two_sum(b.0, -a.0);
    let (aby, aby_e) = two_sum(b.1, -a.1);
    let (acx, acx_e) = two_sum(c.0, -a.0);
    let (acy, acy_e) = two_sum(c.1, -a.1);
    let mut e: Vec<f64> = Vec::with_capacity(16);
    for (u, v, sign) in [
        (abx, acy, 1.0),
        (abx, acy_e, 1.0),
        (abx_e, acy, 1.0),
        (abx_e, acy_e, 1.0),
        (aby, acx, -1.0),
        (aby, acx_e, -1.0),
        (aby_e, acx, -1.0),
        (aby_e, acx_e, -1.0),
    ] {
        let (prod, err) = two_product(u, v);
        grow_expansion(&mut e, sign * err);
        grow_expansion(&mut e, sign * prod);
    }
    match e.iter().rev().find(|&&x| x != 0.0) {
        Some(&x) if x > 0.0 => 1,
        Some(_) => -1,
        None => 0,
    }
}

/// `a + b` as an exact two-term sum `(rounded, error)`.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bv = s - a;
    let av = s - bv;
    (s, (a - av) + (b - bv))
}

/// `a · b` as an exact two-term product `(rounded, error)`.
fn two_product(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    (p, a.mul_add(b, -p))
}

/// Adds `b` to the nonoverlapping expansion `e` exactly (components in
/// increasing magnitude; the last nonzero one carries the sign).
fn grow_expansion(e: &mut Vec<f64>, b: f64) {
    let mut q = b;
    for x in e.iter_mut() {
        let (sum, err) = two_sum(q, *x);
        *x = err;
        q = sum;
    }
    e.push(q);
}

/// True if `p` lies within [`tol::POINT_MERGE`] of some edge of the closed
/// ring `ring`: a boundary point, which [`point_inside_polygon`] answers
/// either way.
pub(crate) fn point_on_ring(p: Point3, ring: &[Point3]) -> bool {
    point_on_ring_within(p, ring, tol::POINT_MERGE)
}

/// [`point_on_ring`] at distance `dist`, for a caller whose plane test has
/// a wider tolerance (an imported mesh's planarity) and must ask the ring
/// question at the same width.
pub(crate) fn point_on_ring_within(p: Point3, ring: &[Point3], dist: f64) -> bool {
    let n = ring.len();
    (0..n).any(|i| point_near_segment(p, ring[i], ring[(i + 1) % n], dist))
}

/// True if `p` lies on the face region bounded by `outer` and `holes`
/// (all on one plane with normal `normal`, and `p` on that plane): inside
/// `outer` and outside every hole, or on one of the loops. A point on a loop lies on the face;
/// the inside test alone would answer it by which edge it sits on.
pub(crate) fn point_on_region(
    p: Point3,
    outer: &[Point3],
    holes: &[Vec<Point3>],
    normal: Vec3,
) -> bool {
    point_on_ring(p, outer)
        || holes.iter().any(|h| point_on_ring(p, h))
        || (point_inside_polygon(p, outer, normal)
            && !holes.iter().any(|h| point_inside_polygon(p, h, normal)))
}

/// True if `p` lies within `tol` of the closed segment `[a, b]`.
pub(crate) fn point_near_segment(p: Point3, a: Point3, b: Point3, tol: f64) -> bool {
    // A point farther than `tol` from the segment's bounding box is farther
    // than `tol` from the segment. The box is grown by twice `tol`, so a
    // nearest point that rounding puts a hair outside the box never turns
    // an answer: this only skips the arithmetic below for far points, which
    // the scans over every edge of a large plane are made of.
    let m = 2.0 * tol;
    if p.x < a.x.min(b.x) - m
        || p.x > a.x.max(b.x) + m
        || p.y < a.y.min(b.y) - m
        || p.y > a.y.max(b.y) + m
        || p.z < a.z.min(b.z) - m
        || p.z > a.z.max(b.z) + m
    {
        return false;
    }
    let ab = b - a;
    let len_sq = ab.length_squared();
    let t = if len_sq <= tol * tol {
        0.0
    } else {
        ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0)
    };
    (p - (a + ab * t)).length_squared() <= tol * tol
}

/// A point strictly inside the material of a polygon-with-holes (inside
/// `outer`, outside every hole), or `None` for degenerate loops.
///
/// Scanline method: pick the plane-axis-horizontal line whose ordinate is the
/// midpoint of the widest gap between distinct vertex ordinates (maximally
/// far from every vertex, so no edge is grazed), intersect it with every loop
/// edge, and take the midpoint of the widest inside interval under the
/// even-odd rule. Deterministic, and works for concave outers and any hole
/// arrangement — unlike a centroid, which can land outside or in a hole.
pub(crate) fn interior_point_of_loops(
    outer: &[Point3],
    holes: &[Vec<Point3>],
    normal: Vec3,
) -> Option<Point3> {
    if outer.len() < 3 {
        return None;
    }
    let (u, v) = plane_axes(normal);
    let px = |p: Point3| p.to_vec().dot(u);
    let py = |p: Point3| p.to_vec().dot(v);
    // {u, v, normal} is orthonormal, so a point on the plane reconstructs
    // exactly from its three projections; the normal component is shared by
    // every loop point.
    let w = outer[0].to_vec().dot(normal);

    let mut ys: Vec<f64> = outer.iter().map(|&p| py(p)).collect();
    let outer_min = ys.iter().copied().fold(f64::INFINITY, f64::min);
    let outer_max = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    for h in holes {
        ys.extend(h.iter().map(|&p| py(p)));
    }
    ys.sort_by(f64::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() <= tol::POINT_MERGE);

    // Vertex-free ordinate bands, clamped to the outer loop's range so the
    // scanline is guaranteed to cross it, widest first: the widest band can
    // lie wholly inside a hole that spans the loop (an enclosed imprint
    // flush with two of its sides), so the next is tried until a scanline
    // finds material.
    let mut bands: Vec<(f64, f64)> = Vec::new(); // (gap, midpoint)
    for pair in ys.windows(2) {
        let (lo, hi) = (pair[0].max(outer_min), pair[1].min(outer_max));
        let gap = hi - lo;
        if gap > tol::POINT_MERGE {
            bands.push((gap, (lo + hi) * 0.5));
        }
    }
    // Widest first; equal gaps keep their ordinate order (stable sort).
    bands.sort_by(|a, b| b.0.total_cmp(&a.0));
    bands.into_iter().find_map(|(_, y_star)| {
        // Every crossing of the scanline with every loop edge, in plane-x.
        let mut xs: Vec<f64> = Vec::new();
        let mut collect = |lp: &[Point3]| {
            let n = lp.len();
            for i in 0..n {
                let (a, b) = (lp[i], lp[(i + 1) % n]);
                let (ax, ay) = (px(a), py(a));
                let (bx, by) = (px(b), py(b));
                if (ay > y_star) != (by > y_star) {
                    xs.push(ax + (bx - ax) * (y_star - ay) / (by - ay));
                }
            }
        };
        collect(outer);
        for h in holes {
            collect(h);
        }
        if xs.len() < 2 {
            return None;
        }
        xs.sort_by(f64::total_cmp);

        // Even-odd: intervals (xs[0], xs[1]), (xs[2], xs[3]), … are material.
        let mut best: Option<(f64, f64)> = None; // (width, midpoint)
        for pair in xs.as_chunks::<2>().0 {
            let width = pair[1] - pair[0];
            if width > tol::POINT_MERGE && best.is_none_or(|(g, _)| width > g) {
                best = Some((width, (pair[0] + pair[1]) * 0.5));
            }
        }
        let (_, x_star) = best?;
        Some(Point3::ORIGIN + u * x_star + v * y_star + normal * w)
    })
}

/// Check whether two separate polygons share any point, cross, or touch.
pub(crate) fn boundaries_contact(a: &[Point3], b: &[Point3]) -> bool {
    let na = a.len();
    let nb = b.len();
    for i in 0..na {
        let p = a[i];
        let q = a[(i + 1) % na];
        for j in 0..nb {
            let r = b[j];
            let s = b[(j + 1) % nb];
            if segments_intersect(p, q, r, s) {
                return true;
            }
        }
    }
    false
}

/// Whether two coplanar polygons (plane normal `normal`) share area, or
/// run along each other: their boundaries cross, two edges overlap for a
/// length, or `b`'s boundary passes strictly inside `a` (or, with `a_in_b`,
/// `a`'s strictly inside `b`). Touching at isolated points (a vertex on the
/// other's edge, or at its vertex) is contact, not overlap. `width` is the
/// distance within which a point is on a ring. Without `a_in_b`, `a` lying
/// inside `b` is not overlap unless the two run along each other.
pub(crate) fn coplanar_polygons_overlap(
    a: &[Point3],
    b: &[Point3],
    normal: Vec3,
    width: f64,
    a_in_b: bool,
) -> bool {
    coplanar_polygons_meet(a, b, normal, width, a_in_b, true)
}

/// Like [`coplanar_polygons_overlap`], but edges running along each other
/// count only where area is shared too: two polygons side by side on a
/// common stretch of edge do not share area, while two tracing one outline
/// do.
pub(crate) fn coplanar_polygons_share_area(
    a: &[Point3],
    b: &[Point3],
    normal: Vec3,
    width: f64,
    a_in_b: bool,
) -> bool {
    coplanar_polygons_meet(a, b, normal, width, a_in_b, false)
}

fn coplanar_polygons_meet(
    a: &[Point3],
    b: &[Point3],
    normal: Vec3,
    width: f64,
    a_in_b: bool,
    runs_overlap: bool,
) -> bool {
    let (na, nb) = (a.len(), b.len());
    for i in 0..na {
        let (p, q) = (a[i], a[(i + 1) % na]);
        for j in 0..nb {
            let (r, s) = (b[j], b[(j + 1) % nb]);
            if !segments_intersect(p, q, r, s) {
                continue;
            }
            let on: Vec<Point3> = [p, q]
                .into_iter()
                .filter(|&x| point_near_segment(x, r, s, width))
                .chain(
                    [r, s]
                        .into_iter()
                        .filter(|&x| point_near_segment(x, p, q, width)),
                )
                .collect();
            if on.is_empty() {
                return true; // a proper crossing
            }
            if runs_overlap
                && on
                    .iter()
                    .any(|&x| on.iter().any(|&y| (x - y).length() > width))
            {
                return true; // along each other for a length
            }
        }
    }
    // No proper crossing: the rings meet only where a vertex of one lies on
    // the other (an edge's end, or a vertex of the other on it), and along
    // stretches those vertices bound. Cut each edge at every vertex of the
    // other ring on it: each piece's inside then misses the other ring, so
    // it lies wholly inside the other polygon, wholly outside, or on its
    // ring, and its midpoint says which. Shared area always has some piece
    // of a boundary strictly inside the other polygon, except when one
    // polygon holds the other (then the inner one's pieces are inside) or
    // the two trace one outline.
    let strictly_inside = |pt: Point3, poly: &[Point3]| {
        !point_on_ring_within(pt, poly, width) && point_inside_polygon(pt, poly, normal)
    };
    let probes = |ring: &[Point3], other: &[Point3]| -> Vec<Point3> {
        let n = ring.len();
        let mut out = Vec::new();
        for i in 0..n {
            let (p, q) = (ring[i], ring[(i + 1) % n]);
            let d = q - p;
            let len2 = d.dot(d);
            let mut ts = vec![0.0, 1.0];
            if len2 > 0.0 {
                ts.extend(
                    other
                        .iter()
                        .filter(|&&v| point_near_segment(v, p, q, width))
                        .map(|&v| ((v - p).dot(d) / len2).clamp(0.0, 1.0)),
                );
            }
            ts.sort_by(f64::total_cmp);
            out.push(p);
            out.extend(
                ts.windows(2)
                    .filter(|w| w[1] > w[0])
                    .map(|w| p + d * ((w[0] + w[1]) * 0.5)),
            );
        }
        out
    };
    let (pb, pa) = (probes(b, a), probes(a, b));
    if pb.iter().any(|&x| strictly_inside(x, a))
        || (a_in_b && pa.iter().any(|&x| strictly_inside(x, b)))
    {
        return true;
    }
    // One outline traced twice: every piece of each on the other's ring.
    !runs_overlap
        && pa.iter().all(|&x| point_on_ring_within(x, b, width))
        && pb.iter().all(|&x| point_on_ring_within(x, a, width))
}

/// Whether two separate polygons share any point other than vertices both
/// of them hold (the same exact position in each): a hole touching its
/// face's outer loop, or another hole, at one shared vertex is a point
/// contact the face is allowed (every loop simple, loops sharing isolated
/// vertices, never an edge), while any other touch, a crossing, or two
/// edges running along each other is contact.
pub(crate) fn boundaries_contact_away_from_shared(a: &[Point3], b: &[Point3]) -> bool {
    let bits = |p: Point3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    let shared: Vec<[u64; 3]> = a
        .iter()
        .map(|&p| bits(p))
        .filter(|k| b.iter().any(|&q| bits(q) == *k))
        .collect();
    let na = a.len();
    let nb = b.len();
    for i in 0..na {
        let (p, q) = (a[i], a[(i + 1) % na]);
        for j in 0..nb {
            let (r, s) = (b[j], b[(j + 1) % nb]);
            if !segments_intersect(p, q, r, s) {
                continue;
            }
            // Two segments meeting at a vertex both rings share touch only
            // there unless one runs along the other.
            let common = [p, q]
                .into_iter()
                .find(|&x| shared.contains(&bits(x)) && (bits(x) == bits(r) || bits(x) == bits(s)));
            match common {
                Some(x) => {
                    let far_a = if bits(p) == bits(x) { q } else { p };
                    let far_b = if bits(r) == bits(x) { s } else { r };
                    if point_near_segment(far_a, r, s, tol::POINT_MERGE)
                        || point_near_segment(far_b, p, q, tol::POINT_MERGE)
                    {
                        return true;
                    }
                }
                None => return true,
            }
        }
    }
    false
}

/// Whether two hole rings of one face (on one plane with unit normal
/// `normal`) overlap: their interiors share area. That is so when an edge of
/// one properly crosses an edge of the other away from every touch (no end
/// of either within [`tol::POINT_MERGE`] of the other segment), when a
/// vertex of one, or the midpoint of a piece of its edge cut at the other's
/// vertices lying on it, is strictly inside the other (inside, and not
/// within `POINT_MERGE` of its ring), or when the two trace one outline
/// (every such sample of each lies on the other's ring). Rings meeting at isolated points, or running along each other on
/// opposite sides of a shared stretch, do not overlap.
pub(crate) fn hole_rings_overlap(a: &[Point3], b: &[Point3], normal: Vec3) -> bool {
    let eps = tol::POINT_MERGE;
    let (na, nb) = (a.len(), b.len());
    if na < 3 || nb < 3 || !boxes_meet(&ring_box(a), &ring_box(b), eps) {
        return false;
    }
    for i in 0..na {
        let (p, q) = (a[i], a[(i + 1) % na]);
        let pq = ring_box(&[p, q]);
        for j in 0..nb {
            let (r, s) = (b[j], b[(j + 1) % nb]);
            if !boxes_meet(&pq, &ring_box(&[r, s]), eps) {
                continue;
            }
            let touching = point_near_segment(p, r, s, eps)
                || point_near_segment(q, r, s, eps)
                || point_near_segment(r, p, q, eps)
                || point_near_segment(s, p, q, eps);
            if !touching && segments_cross_exactly(p, q, r, s) {
                return true;
            }
        }
    }
    // No proper crossing: the rings meet only where a vertex of one lies on
    // the other. Cut each edge at every vertex of the other ring on it:
    // each piece's inside then misses the other ring, so it lies wholly
    // inside the other polygon, wholly outside, or on its ring, and its
    // midpoint says which. Shared area always has some piece of a boundary
    // strictly inside the other polygon (two quads in a pinwheel, whose
    // every contact is a vertex on an edge, included), unless the two
    // trace one outline. Samples are each ring's vertices and those piece
    // midpoints.
    let samples = |ring: &[Point3], other: &[Point3]| -> Vec<Point3> {
        let n = ring.len();
        let mut out = Vec::new();
        for i in 0..n {
            let (p, q) = (ring[i], ring[(i + 1) % n]);
            let d = q - p;
            let len2 = d.dot(d);
            let mut ts = vec![0.0, 1.0];
            if len2 > 0.0 {
                ts.extend(
                    other
                        .iter()
                        .filter(|&&v| point_near_segment(v, p, q, eps))
                        .map(|&v| ((v - p).dot(d) / len2).clamp(0.0, 1.0)),
                );
            }
            ts.sort_by(f64::total_cmp);
            out.push(p);
            out.extend(
                ts.windows(2)
                    .filter(|w| w[1] > w[0])
                    .map(|w| p + d * ((w[0] + w[1]) * 0.5)),
            );
        }
        out
    };
    let (sa, sb) = (samples(a, b), samples(b, a));
    let strictly_inside = |p: Point3, ring: &[Point3]| {
        !point_on_ring(p, ring) && point_inside_polygon(p, ring, normal)
    };
    if sa.iter().any(|&p| strictly_inside(p, b)) || sb.iter().any(|&p| strictly_inside(p, a)) {
        return true;
    }
    sa.iter().all(|&p| point_on_ring(p, b)) && sb.iter().all(|&p| point_on_ring(p, a))
}

/// The first pair `(i, j)`, `i < j`, of rings in `holes` (one face's
/// holes, on one plane with unit normal `normal`) that overlap by
/// [`hole_rings_overlap`], or `None`. Pairs are found by a sweep over the
/// rings' boxes, so a face with many small holes costs little more than
/// their count. A ring of fewer than three points (an empty one included)
/// bounds no area and overlaps nothing, as in `hole_rings_overlap`: it is
/// passed over here, and refusing it is the caller's (the builder's
/// `DegenerateFace`).
pub(crate) fn first_overlapping_holes(
    holes: &[Vec<Point3>],
    normal: Vec3,
) -> Option<(usize, usize)> {
    let mut order: Vec<usize> = (0..holes.len()).filter(|&i| holes[i].len() >= 3).collect();
    if order.len() < 2 {
        return None;
    }
    let boxes: Vec<[Point3; 2]> = holes
        .iter()
        .map(|h| {
            if h.len() >= 3 {
                ring_box(h)
            } else {
                [Point3::ORIGIN; 2] // never read: not in `order`
            }
        })
        .collect();
    order.sort_by(|&i, &j| boxes[i][0].x.total_cmp(&boxes[j][0].x).then(i.cmp(&j)));
    let mut found: Option<(usize, usize)> = None;
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if boxes[j][0].x > boxes[i][1].x + tol::POINT_MERGE {
                break;
            }
            if boxes_meet(&boxes[i], &boxes[j], tol::POINT_MERGE)
                && hole_rings_overlap(&holes[i], &holes[j], normal)
            {
                let pair = (i.min(j), i.max(j));
                found = Some(found.map_or(pair, |f| f.min(pair)));
            }
        }
    }
    found
}

/// The axis-aligned box `[min, max]` of `pts`, which must be non-empty
/// (every caller checks the length first).
fn ring_box(pts: &[Point3]) -> [Point3; 2] {
    let mut lo = pts[0];
    let mut hi = pts[0];
    for p in &pts[1..] {
        lo = Point3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Point3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    [lo, hi]
}

/// Whether two boxes come within `gap` of each other.
fn boxes_meet(a: &[Point3; 2], b: &[Point3; 2], gap: f64) -> bool {
    a[0].x <= b[1].x + gap
        && b[0].x <= a[1].x + gap
        && a[0].y <= b[1].y + gap
        && b[0].y <= a[1].y + gap
        && a[0].z <= b[1].z + gap
        && b[0].z <= a[1].z + gap
}

/// Whether hole ring `hole` leaves the region of outer ring `outer` (both
/// on one plane with unit normal `normal`): some stretch of a hole edge
/// lies outside the outer ring by more than `graze`.
///
/// Each hole edge is cut at every outer vertex lying on it (within
/// [`tol::POINT_MERGE`]) and, when `graze` exceeds `POINT_MERGE`, at every
/// point where it properly crosses an outer edge. Every piece's midpoint must
/// be inside the outer ring, or on it: running along an outer edge (allowed
/// only when `allow_overlap`: an imported hole lying on its face's
/// boundary), or within `graze` of it. A piece outside is a GRAZE, not an
/// escape, when no point of it lies farther than `graze` from the ring: an
/// imported ring, flat only to its planarity tolerance, may clip a corner
/// or an edge of its outer loop by that much. That is decided by geometry,
/// not sampling: for each outer edge, the stretch of the piece within
/// `graze` of it is one interval (a line meets the edge's capsule in a
/// convex set), and the intervals together must cover the piece (exact up
/// to the root-finding's conditioning; see [`capsule_interval`]). With `graze` at `POINT_MERGE`
/// (native geometry) the rule is exact: any proper crossing leaves, and a
/// piece is on the ring by [`point_near_segment`].
///
/// Points of the two rings may touch: a hole vertex shared with the outer
/// ring, or on an outer edge, and an outer vertex on a hole edge, are point
/// contacts, not escapes. Cutting at outer vertices is what catches a hole
/// edge running out between two of them through a notch in the outer ring,
/// with both its ends and its midpoint in material.
pub(crate) fn hole_leaves_outer(
    outer: &[Point3],
    hole: &[Point3],
    normal: Vec3,
    graze: f64,
    allow_overlap: bool,
) -> bool {
    let (no, nh) = (outer.len(), hole.len());
    let on_ring = |p: Point3| {
        (0..no).any(|k| point_near_segment(p, outer[k], outer[(k + 1) % no], tol::POINT_MERGE))
    };
    let grazing = graze > tol::POINT_MERGE;
    for i in 0..nh {
        let (a, b) = (hole[i], hole[(i + 1) % nh]);
        let d = b - a;
        let len2 = d.length_squared();
        let mut cuts: Vec<f64> = vec![0.0, 1.0];
        for k in 0..no {
            let (c, e) = (outer[k], outer[(k + 1) % no]);
            if !segments_cross_properly(a, b, c, e) {
                continue;
            }
            if !grazing {
                return true;
            }
            // The crossing's parameter along the hole edge.
            let f = e - c;
            let den = d.cross(f).dot(normal);
            if den.abs() > 0.0 {
                cuts.push(((c - a).cross(f).dot(normal) / den).clamp(0.0, 1.0));
            }
        }
        if len2 <= tol::POINT_MERGE * tol::POINT_MERGE {
            continue;
        }
        for &v in outer {
            if point_near_segment(v, a, b, tol::POINT_MERGE) {
                cuts.push(((v - a).dot(d) / len2).clamp(0.0, 1.0));
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|x, y| (*x - *y).abs() * len2.sqrt() <= tol::POINT_MERGE);
        for w in cuts.windows(2) {
            let m = a + d * (0.5 * (w[0] + w[1]));
            if on_ring(m) {
                // Running along an outer edge.
                if !allow_overlap {
                    return true;
                }
                continue;
            }
            if point_inside_polygon(m, outer, normal) {
                continue;
            }
            // Outside: a graze only if every point of the piece is within
            // `graze` of the ring.
            if !grazing || !within_of_ring(a, d, w[0], w[1], outer, graze) {
                return true;
            }
        }
    }
    false
}

/// The edges of one closed ring (a face's outer loop) indexed for the
/// questions [`hole_leaves_outer`] and the hole containment check ask of
/// it. A contact query never reads more edge entries than the direct scan,
/// which reads every edge; when a ring's vertices spread over its extent, a
/// face with long loops is checked in time near-linear in their length
/// rather than in the product of the two. A ring crowded into a few grid
/// cells falls back to the direct scan's edge reads. That bounds the edge
/// entries read, not the total work: the cell walk, sort and dedup run
/// before the fallback check.
///
/// Every answer is the one the direct scan over all edges gives; the index
/// only skips edges that provably cannot change it:
///
/// - Point in ring ([`RingIndex::inside`]): the ray cast of
///   [`point_inside_polygon`], same arithmetic, over the edges whose span
///   across the ray's direction contains the point (found in a segment
///   tree over that span); no other edge can flip the parity.
/// - Contact and crossing: a grid over the ring's two coordinates least
///   aligned with the normal. An edge is a candidate when it comes within
///   a margin of the query in that projection (projection never increases
///   distance). The margin covers the touch tolerance, the graze distance,
///   and the reach of an exact crossing between segments that lie in a
///   slab of half-width `h` about a plane: a crossing in an axis
///   projection joins two points whose separation along the dropped axis
///   is at most `6√3·h` (the triple product of the four points over the
///   largest of the cross products the projection is chosen by). The
///   margin takes `24·h`, double that, to cover rounding in the choice.
pub(crate) struct RingIndex<'a> {
    ring: &'a [Point3],
    normal: Vec3,
    /// The two world axes the grid spans.
    axes: [usize; 2],
    lo: [f64; 2],
    hi: [f64; 2],
    cell: f64,
    dims: [usize; 2],
    /// Edge indices per grid cell, row by row.
    cells: Vec<Vec<u32>>,
    /// Whether every query scans every edge, as the direct routines do:
    /// the ring is shorter than [`SMALL_RING`], or has coordinates, edge
    /// lengths or projections too large to index as finite numbers.
    direct: bool,
    /// The range of `p · normal` over the ring.
    depth: (f64, f64),
    /// The ring's largest coordinate magnitude.
    scale: f64,
    /// The ray cast's in-plane axes ([`plane_axes`]) and each ring point
    /// projected onto them.
    ray_axes: (Vec3, Vec3),
    proj: Vec<(f64, f64)>,
    v_lo: f64,
    v_span: f64,
    leaves: usize,
    /// Segment tree over buckets of the ray-normal coordinate: node `k`
    /// lists the edges (by their later point's index, as the ray cast
    /// pairs them) whose bucket range covers node `k`'s, at
    /// `stab[stab_start[k]..stab_start[k + 1]]` (one flat list, so empty
    /// nodes cost one offset each).
    stab_start: Vec<usize>,
    stab: Vec<u32>,
    /// Edge entries the contact queries have read, a fallback to every
    /// edge counting each edge, and how many queries read them.
    #[cfg(test)]
    probes: std::cell::Cell<usize>,
    #[cfg(test)]
    queries: std::cell::Cell<usize>,
}

fn axis(p: Point3, a: usize) -> f64 {
    match a {
        0 => p.x,
        1 => p.y,
        _ => p.z,
    }
}

/// Rings with fewer points than this are answered by the direct scan:
/// below about this size building the index costs more than it saves.
/// 32 is a conservative round threshold, not a measured crossover: no
/// benchmark of index construction against the direct scan exists in the
/// tree, and none was run for this value. Any answer is the same on either
/// side of it.
const SMALL_RING: usize = 32;

/// Absolute room for rounding in coordinates of magnitude up to `scale`:
/// far above the arithmetic's error, far below any tolerance it widens.
fn index_slack(scale: f64) -> f64 {
    1e-9 * (1.0 + scale)
}

/// How far (in metres) an edge may be from a query segment and still
/// decide something about it, for points in a slab of half-width `h` and
/// a graze distance `graze` (see [`RingIndex`]).
fn index_margin(h: f64, graze: f64) -> f64 {
    24.0 * h + graze + 4.0 * tol::POINT_MERGE
}

impl<'a> RingIndex<'a> {
    /// Indexes `ring` (on a plane with unit normal `normal`) for queries
    /// with graze distance up to about `graze`; larger ones still answer
    /// exactly, only slower.
    pub(crate) fn new(ring: &'a [Point3], normal: Vec3, graze: f64) -> RingIndex<'a> {
        Self::build(ring, normal, graze, SMALL_RING)
    }

    /// [`RingIndex::new`] with no small-ring shortcut, so tests can hold
    /// the indexed answers of short rings to the direct scan's.
    #[cfg(test)]
    fn indexed(ring: &'a [Point3], normal: Vec3, graze: f64) -> RingIndex<'a> {
        Self::build(ring, normal, graze, 0)
    }

    /// Indexes `ring`, or answers by the direct scan when it has fewer
    /// than `small` points.
    fn build(ring: &'a [Point3], normal: Vec3, graze: f64, small: usize) -> RingIndex<'a> {
        let n = ring.len();
        if n < small {
            return RingIndex {
                ring,
                normal,
                axes: [0, 1],
                lo: [0.0; 2],
                hi: [0.0; 2],
                cell: 0.0,
                dims: [1, 1],
                cells: Vec::new(),
                direct: true,
                depth: (0.0, 0.0),
                scale: 0.0,
                ray_axes: (normal, normal),
                proj: Vec::new(),
                v_lo: 0.0,
                v_span: 0.0,
                leaves: 1,
                stab_start: Vec::new(),
                stab: Vec::new(),
                #[cfg(test)]
                probes: std::cell::Cell::new(0),
                #[cfg(test)]
                queries: std::cell::Cell::new(0),
            };
        }
        let axes = match (normal.x.abs(), normal.y.abs(), normal.z.abs()) {
            (x, y, z) if z >= x && z >= y => [0, 1],
            (x, y, _) if y >= x => [2, 0],
            _ => [1, 2],
        };
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut depth = (f64::INFINITY, f64::NEG_INFINITY);
        let mut scale = 0.0f64;
        for &p in ring {
            for k in 0..2 {
                let c = axis(p, axes[k]);
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
            let dn = p.to_vec().dot(normal);
            depth = (depth.0.min(dn), depth.1.max(dn));
            scale = scale.max(p.x.abs()).max(p.y.abs()).max(p.z.abs());
        }
        if n == 0 {
            lo = [0.0; 2];
            hi = [0.0; 2];
            depth = (0.0, 0.0);
        }
        let extent = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        // The edges' total length in the grid's projection. Each edge is
        // sampled every half cell, so cells no smaller than
        // `2 · total / (2n + 64)` keep the samples within `4n + 64`, and
        // the grid's entries (a sample's box, under a cell wide, meets at
        // most four cells) within a fixed multiple of
        // the edge count however long the edges are.
        let total: f64 = (0..n)
            .map(|k| {
                let (a, b) = (ring[k], ring[(k + 1) % n]);
                let d = [0, 1].map(|j| axis(b, axes[j]) - axis(a, axes[j]));
                (d[0] * d[0] + d[1] * d[1]).sqrt()
            })
            .sum();
        let cell = (extent / (n.max(1) as f64).sqrt())
            .max(index_margin((depth.1 - depth.0) * 0.5, graze))
            .max(8.0 * index_slack(scale))
            .max(2.0 * total / (2 * n + 64) as f64);
        let (u, v) = plane_axes(normal);
        let proj: Vec<(f64, f64)> = ring
            .iter()
            .map(|p| (p.to_vec().dot(u), p.to_vec().dot(v)))
            .collect();
        let v_lo = proj.iter().map(|q| q.1).fold(f64::INFINITY, f64::min);
        let v_hi = proj.iter().map(|q| q.1).fold(f64::NEG_INFINITY, f64::max);
        let direct = !(cell.is_finite()
            && cell > 0.0
            && (hi[0] - lo[0]).is_finite()
            && (hi[1] - lo[1]).is_finite()
            && (depth.1 - depth.0).is_finite()
            && (v_hi - v_lo).is_finite()
            && proj.iter().all(|q| q.0.is_finite()));
        let dims = if direct {
            [1, 1]
        } else {
            [0, 1].map(|k| (((hi[k] - lo[k]) / cell) as usize).min(n) + 1)
        };
        let leaves = if direct {
            1
        } else {
            n.max(1).next_power_of_two()
        };
        let mut index = RingIndex {
            ring,
            normal,
            axes,
            lo,
            hi,
            cell,
            dims,
            cells: vec![Vec::new(); dims[0] * dims[1]],
            direct,
            depth,
            scale,
            ray_axes: (u, v),
            proj,
            v_lo,
            v_span: v_hi - v_lo,
            leaves,
            stab_start: Vec::new(),
            stab: Vec::new(),
            #[cfg(test)]
            probes: std::cell::Cell::new(0),
            #[cfg(test)]
            queries: std::cell::Cell::new(0),
        };
        if index.direct {
            return index;
        }
        let slack = index_slack(scale);
        // The sample budget the cell size was chosen for; rounding can
        // only nudge it, and running past it falls back to the direct scan.
        let mut budget = 4 * n + 64;
        for k in 0..n {
            let mut hits = Vec::new();
            let taken = index.along(ring[k], ring[(k + 1) % n], slack, budget as f64, &mut |c| {
                hits.push(c)
            });
            let Some(taken) = taken.filter(|&t| t <= budget) else {
                index.direct = true;
                index.cells = vec![Vec::new()];
                index.dims = [1, 1];
                return index;
            };
            budget -= taken;
            hits.sort_unstable();
            hits.dedup();
            for c in hits {
                index.cells[c].push(k as u32);
            }
        }
        // Each edge's segment-tree nodes, visited twice: once to count
        // each node's entries, once to place them, in the same order.
        let nodes_of = |index: &RingIndex, i: usize, f: &mut dyn FnMut(usize)| {
            let j = (i + n - 1) % n;
            let (y0, y1) = (index.proj[i].1, index.proj[j].1);
            let mut l = index.bucket(y0.min(y1)) + leaves;
            let mut r = index.bucket(y0.max(y1)) + leaves + 1;
            while l < r {
                if l & 1 == 1 {
                    f(l);
                    l += 1;
                }
                if r & 1 == 1 {
                    r -= 1;
                    f(r);
                }
                l >>= 1;
                r >>= 1;
            }
        };
        let mut start = vec![0usize; 2 * leaves + 1];
        for i in 0..n {
            nodes_of(&index, i, &mut |k| start[k + 1] += 1);
        }
        for k in 0..2 * leaves {
            start[k + 1] += start[k];
        }
        let mut stab = vec![0u32; start[2 * leaves]];
        let mut fill = start.clone();
        for i in 0..n {
            nodes_of(&index, i, &mut |k| {
                stab[fill[k]] = i as u32;
                fill[k] += 1;
            });
        }
        index.stab_start = start;
        index.stab = stab;
        index
    }

    /// How many (cell, edge) entries the grid holds.
    #[cfg(test)]
    fn registrations(&self) -> usize {
        self.cells.iter().map(Vec::len).sum()
    }

    /// Records a contact query that read `entries` edge entries.
    #[cfg(test)]
    fn probe(&self, entries: usize) {
        self.probes.set(self.probes.get() + entries);
        self.queries.set(self.queries.get() + 1);
    }
    #[cfg(not(test))]
    fn probe(&self, _entries: usize) {}

    /// The ray-cast bucket of ray-normal coordinate `y`: monotone in `y`,
    /// so an edge spanning `y` has a bucket range containing `y`'s.
    fn bucket(&self, y: f64) -> usize {
        if self.v_span > 0.0 {
            let b = ((y - self.v_lo) / self.v_span * self.leaves as f64).floor();
            (b.max(0.0) as usize).min(self.leaves - 1)
        } else {
            0
        }
    }

    /// The grid column (`k` = 0) or row (`k` = 1) of coordinate `c`:
    /// monotone in `c`, clamped to the grid.
    fn cell_of(&self, c: f64, k: usize) -> usize {
        ((((c - self.lo[k]) / self.cell).floor()).max(0.0) as usize).min(self.dims[k] - 1)
    }

    /// Calls `f` with every grid cell within `r` (per coordinate) of some
    /// point of segment `a`–`b` in the grid's projection, sampling the
    /// segment at most half a cell apart. The part of the segment farther
    /// than `r` plus a cell outside the ring's box is skipped (nothing is
    /// near it). Returns the number of samples taken, or `None`, having
    /// called nothing, when that would be more than `cap` (or is not a
    /// finite number).
    fn along(
        &self,
        a: Point3,
        b: Point3,
        r: f64,
        cap: f64,
        f: &mut impl FnMut(usize),
    ) -> Option<usize> {
        let a2 = [axis(a, self.axes[0]), axis(a, self.axes[1])];
        let d2 = [axis(b, self.axes[0]) - a2[0], axis(b, self.axes[1]) - a2[1]];
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for k in 0..2 {
            let lo = self.lo[k] - r - self.cell;
            let hi = self.hi[k] + r + self.cell;
            if d2[k] == 0.0 {
                if a2[k] < lo || a2[k] > hi {
                    return Some(0);
                }
            } else {
                let (s0, s1) = ((lo - a2[k]) / d2[k], (hi - a2[k]) / d2[k]);
                t0 = t0.max(s0.min(s1));
                t1 = t1.min(s0.max(s1));
            }
        }
        if t0 > t1 {
            return Some(0);
        }
        let len = (d2[0] * d2[0] + d2[1] * d2[1]).sqrt() * (t1 - t0);
        let steps = (len / (0.5 * self.cell)).ceil();
        if steps.is_nan() || steps + 1.0 > cap {
            return None;
        }
        let steps = (steps as usize).max(1);
        let reach = 0.25 * self.cell + r;
        for s in 0..=steps {
            let t = t0 + (t1 - t0) * (s as f64 / steps as f64);
            let c = [a2[0] + d2[0] * t, a2[1] + d2[1] * t];
            let (x0, x1) = (self.cell_of(c[0] - reach, 0), self.cell_of(c[0] + reach, 0));
            let (y0, y1) = (self.cell_of(c[1] - reach, 1), self.cell_of(c[1] + reach, 1));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    f(y * self.dims[0] + x);
                }
            }
        }
        Some(steps + 1)
    }

    /// The ring edges (in increasing order) that may come within
    /// [`index_margin`] of segment `a`–`b`, or `None` when the index
    /// cannot narrow them cheaply (every edge is then a candidate).
    fn near_segment(&self, a: Point3, b: Point3, graze: f64) -> Option<Vec<usize>> {
        if self.direct {
            return None;
        }
        let (da, db) = (a.to_vec().dot(self.normal), b.to_vec().dot(self.normal));
        let depth = (self.depth.0.min(da).min(db), self.depth.1.max(da).max(db));
        let scale = [a.x, a.y, a.z, b.x, b.y, b.z]
            .iter()
            .fold(self.scale, |m, c| m.max(c.abs()));
        let r = index_margin((depth.1 - depth.0) * 0.5, graze) + index_slack(scale);
        if r.is_nan() || r > 4.0 * self.cell {
            return None;
        }
        let cap = 4.0 * (self.dims[0] + self.dims[1]) as f64 + 16.0;
        let mut near_cells: Vec<usize> = Vec::new();
        self.along(a, b, r, cap, &mut |c| near_cells.push(c))?;
        near_cells.sort_unstable();
        near_cells.dedup();
        // Candidates no fewer than every edge are no cheaper than the
        // direct scan, so the query falls back to it without reading them:
        // a ring crowded into a few cells costs what the direct scan does.
        let entries: usize = near_cells.iter().map(|&c| self.cells[c].len()).sum();
        if entries >= self.ring.len() {
            return None;
        }
        self.probe(entries);
        let mut out: Vec<usize> = Vec::with_capacity(entries);
        for c in near_cells {
            out.extend(self.cells[c].iter().map(|&k| k as usize));
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// Whether `p` lies within [`tol::POINT_MERGE`] of some ring edge
    /// ([`point_near_segment`]).
    pub(crate) fn on_ring(&self, p: Point3) -> bool {
        let n = self.ring.len();
        let direct = || {
            self.probe(n);
            (0..n).any(|k| {
                point_near_segment(p, self.ring[k], self.ring[(k + 1) % n], tol::POINT_MERGE)
            })
        };
        if self.direct {
            return direct();
        }
        let scale = self.scale.max(p.x.abs()).max(p.y.abs()).max(p.z.abs());
        let r = tol::POINT_MERGE + index_slack(scale);
        let c = [axis(p, self.axes[0]), axis(p, self.axes[1])];
        let (x0, x1) = (self.cell_of(c[0] - r, 0), self.cell_of(c[0] + r, 0));
        let (y0, y1) = (self.cell_of(c[1] - r, 1), self.cell_of(c[1] + r, 1));
        // As in `near_segment`: never read more entries than every edge.
        let entries: usize = (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| y * self.dims[0] + x))
            .map(|c| self.cells[c].len())
            .sum();
        if entries >= n {
            return direct();
        }
        self.probe(entries);
        (y0..=y1).any(|y| {
            (x0..=x1).any(|x| {
                self.cells[y * self.dims[0] + x].iter().any(|&k| {
                    let k = k as usize;
                    point_near_segment(p, self.ring[k], self.ring[(k + 1) % n], tol::POINT_MERGE)
                })
            })
        })
    }

    /// [`point_inside_polygon`] of `p` against the ring, with the same
    /// arithmetic and so the same answer, boundary points included.
    pub(crate) fn inside(&self, p: Point3) -> bool {
        let n = self.ring.len();
        if n == 0 {
            return false;
        }
        if self.direct {
            return point_inside_polygon(p, self.ring, self.normal);
        }
        let (u, v) = self.ray_axes;
        let px = p.to_vec().dot(u);
        let py = p.to_vec().dot(v);
        let mut inside = false;
        let mut node = self.bucket(py) + self.leaves;
        while node >= 1 {
            for &i in &self.stab[self.stab_start[node]..self.stab_start[node + 1]] {
                let i = i as usize;
                let (ai_x, ai_y) = self.proj[i];
                let (aj_x, aj_y) = self.proj[(i + n - 1) % n];
                if ((ai_y > py) != (aj_y > py))
                    && (px < (aj_x - ai_x) * (py - ai_y) / (aj_y - ai_y) + ai_x)
                {
                    inside = !inside;
                }
            }
            node >>= 1;
        }
        inside
    }

    /// [`hole_leaves_outer`] with this ring as the outer ring: the same
    /// verdict, each question put only to the edges that can answer it.
    pub(crate) fn hole_leaves(&self, hole: &[Point3], graze: f64, allow_overlap: bool) -> bool {
        let outer = self.ring;
        let normal = self.normal;
        let (no, nh) = (outer.len(), hole.len());
        let grazing = graze > tol::POINT_MERGE;
        for i in 0..nh {
            let (a, b) = (hole[i], hole[(i + 1) % nh]);
            let d = b - a;
            let len2 = d.length_squared();
            let near = self.near_segment(a, b, graze).unwrap_or_else(|| {
                self.probe(no);
                (0..no).collect()
            });
            let mut cuts: Vec<f64> = vec![0.0, 1.0];
            for &k in &near {
                let (c, e) = (outer[k], outer[(k + 1) % no]);
                if !segments_cross_properly(a, b, c, e) {
                    continue;
                }
                if !grazing {
                    return true;
                }
                let f = e - c;
                let den = d.cross(f).dot(normal);
                if den.abs() > 0.0 {
                    cuts.push(((c - a).cross(f).dot(normal) / den).clamp(0.0, 1.0));
                }
            }
            if len2 <= tol::POINT_MERGE * tol::POINT_MERGE {
                continue;
            }
            // An outer vertex near this edge starts an outer edge near it.
            for &k in &near {
                let v = outer[k];
                if point_near_segment(v, a, b, tol::POINT_MERGE) {
                    cuts.push(((v - a).dot(d) / len2).clamp(0.0, 1.0));
                }
            }
            cuts.sort_by(f64::total_cmp);
            cuts.dedup_by(|x, y| (*x - *y).abs() * len2.sqrt() <= tol::POINT_MERGE);
            for w in cuts.windows(2) {
                let m = a + d * (0.5 * (w[0] + w[1]));
                if self.on_ring(m) {
                    if !allow_overlap {
                        return true;
                    }
                    continue;
                }
                if self.inside(m) {
                    continue;
                }
                if !grazing
                    || !within_of_ring_edges(a, d, w[0], w[1], outer, near.iter().copied(), graze)
                {
                    return true;
                }
            }
        }
        false
    }
}

/// Whether every point `a + d·t`, `t` in `[t0, t1]`, lies within `g` of
/// some edge of the closed ring `ring`. Exact: the points within `g` of one
/// edge form a capsule (convex), so the line meets it in one interval of
/// `t`; the union of those intervals must cover `[t0, t1]`, joins allowed a
/// [`tol::POINT_MERGE`] gap along the line.
fn within_of_ring(a: Point3, d: Vec3, t0: f64, t1: f64, ring: &[Point3], g: f64) -> bool {
    within_of_ring_edges(a, d, t0, t1, ring, 0..ring.len(), g)
}

/// [`within_of_ring`] over the ring edges `edges` (edge `k` runs from
/// `ring[k]` to the next point), in increasing order. Edges whose capsule
/// meets no point `a + d·t` with `t` in `(t0, t1)` cannot change the
/// verdict: their spans either end before `t0` or start at or past `t1`,
/// where the cover is already decided. So a caller may leave them out.
fn within_of_ring_edges(
    a: Point3,
    d: Vec3,
    t0: f64,
    t1: f64,
    ring: &[Point3],
    edges: impl Iterator<Item = usize>,
    g: f64,
) -> bool {
    let len = d.length();
    if len == 0.0 {
        return true;
    }
    let n = ring.len();
    let mut spans: Vec<(f64, f64)> = edges
        .filter_map(|k| capsule_interval(a, d, ring[k], ring[(k + 1) % n], g))
        .collect();
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let slop = tol::POINT_MERGE / len;
    let mut reach = t0;
    for (lo, hi) in spans {
        if lo > reach + slop {
            break;
        }
        reach = reach.max(hi);
        if reach >= t1 - slop {
            return true;
        }
    }
    reach >= t1 - slop
}

/// The interval of `t` for which `a + d·t` lies within `g` of the segment
/// `c`–`e` (its capsule), or `None`. The capsule is the union of the disks
/// (balls) about the two ends and the slab between them; each meets the
/// line in an interval, and the capsule being convex, their hull is the
/// answer.
///
/// Conditioning: each interval is found about the line's closest approach
/// to a ball centre or to the edge's line, from the closest-approach vector
/// itself rather than a quadratic's discriminant, so its ends are good to
/// rounding in the coordinates (about `f64::EPSILON` times the distances
/// involved), not the `sqrt(f64::EPSILON)` times the line's length a
/// discriminant would cost. Near tangency (the band's half-width under that
/// rounding) the ends are only as good as the rounding allows. The only
/// caller with `g` above `POINT_MERGE` is the import graze (`g` = 1 mm);
/// native containment never reaches this.
fn capsule_interval(a: Point3, d: Vec3, c: Point3, e: Point3, g: f64) -> Option<(f64, f64)> {
    // The `t` for which `w0 + w1·t` has length at most `g`: about the
    // closest approach, half-width sqrt((g² − closest²) / |w1|²). Taken
    // from the closest-approach vector itself (not a quadratic's
    // discriminant), so the ends carry no cancellation.
    let band = |w0: Vec3, w1: Vec3| -> Option<(f64, f64)> {
        let aa = w1.dot(w1);
        if aa == 0.0 {
            return (w0.dot(w0) <= g * g).then_some((f64::NEG_INFINITY, f64::INFINITY));
        }
        let t_star = -w0.dot(w1) / aa;
        let closest = w0 + w1 * t_star;
        let room = g * g - closest.dot(closest);
        if room < 0.0 {
            return None;
        }
        let half = (room / aa).sqrt();
        Some((t_star - half, t_star + half))
    };
    let mut pieces: Vec<(f64, f64)> = Vec::new();
    pieces.extend(band(a - c, d));
    pieces.extend(band(a - e, d));
    let f = e - c;
    let ff = f.dot(f);
    if ff > 0.0 {
        // Projection parameter s(t) = ((a - c) + d t)·f / ff in [0, 1].
        let (s0, s1) = ((a - c).dot(f) / ff, d.dot(f) / ff);
        let range = if s1 == 0.0 {
            (0.0..=1.0)
                .contains(&s0)
                .then_some((f64::NEG_INFINITY, f64::INFINITY))
        } else {
            let (r1, r2) = (-s0 / s1, (1.0 - s0) / s1);
            Some((r1.min(r2), r1.max(r2)))
        };
        // Perpendicular part: (a - c) + d t minus its projection on f.
        let near = band((a - c) - f * s0, d - f * s1);
        if let (Some(r), Some(q)) = (range, near) {
            let (lo, hi) = (r.0.max(q.0), r.1.min(q.1));
            if lo <= hi {
                pieces.push((lo, hi));
            }
        }
    }
    let lo = pieces.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let hi = pieces.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    (lo <= hi).then_some((lo, hi))
}

/// Check that a polygon does not cross or touch itself.  Tests every pair of
/// non-adjacent edges for intersection.
pub(crate) fn polygon_is_simple(pts: &[Point3]) -> bool {
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        // Skip edges that share a vertex with edge i.
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue; // edges 0 and n-1 share vertex 0
            }
            let c = pts[j];
            let d = pts[(j + 1) % n];
            if segments_intersect(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trig;
    use proptest::prelude::*;
    use std::f64::consts::PI;

    /// A point on an edge or at a corner of either loop is on the region,
    /// whichever edge it is: the inside test alone answers those by edge.
    #[test]
    fn point_on_region_counts_every_loop_edge_and_corner() {
        let outer = xy(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        let hole = xy(&[(1.0, 1.0), (1.0, 3.0), (3.0, 3.0), (3.0, 1.0)]);
        let holes = vec![hole];
        let on = |x: f64, y: f64| point_on_region(Point3::new(x, y, 0.0), &outer, &holes, UP);
        for (x, y) in [
            (2.0, 0.0),
            (4.0, 2.0),
            (2.0, 4.0),
            (0.0, 2.0),
            (0.0, 0.0),
            (4.0, 4.0),
            (2.0, 1.0),
            (3.0, 2.0),
            (2.0, 3.0),
            (1.0, 2.0),
            (1.0, 1.0),
            (3.0, 3.0),
        ] {
            assert!(on(x, y), "({x}, {y}) is on a loop");
            assert!(
                point_on_ring(Point3::new(x, y, 0.0), &outer)
                    || point_on_ring(Point3::new(x, y, 0.0), &holes[0])
            );
        }
        assert!(on(0.5, 0.5), "inside the outer, outside the hole");
        assert!(!on(2.0, 2.0), "inside the hole");
        assert!(!on(5.0, 2.0), "outside the outer");
        assert!(!point_on_ring(Point3::new(0.5, 0.5, 0.0), &outer));
    }

    fn xy(pts: &[(f64, f64)]) -> Vec<Point3> {
        pts.iter().map(|&(x, y)| Point3::new(x, y, 0.0)).collect()
    }

    /// A ring of fewer than three points bounds nothing, so it overlaps no
    /// hole: the sweep passes over it (an empty one included) and still
    /// finds the overlapping pair beside it, by its own indices.
    #[test]
    fn rings_too_short_to_bound_anything_overlap_no_hole() {
        let a = xy(&[(1.0, 1.0), (1.0, 3.0), (3.0, 3.0), (3.0, 1.0)]);
        let b = xy(&[(2.0, 2.0), (2.0, 4.0), (4.0, 4.0), (4.0, 2.0)]);
        let far = xy(&[(8.0, 8.0), (8.0, 9.0), (9.0, 9.0), (9.0, 8.0)]);
        let two = xy(&[(1.5, 1.5), (2.5, 2.5)]);
        assert_eq!(
            first_overlapping_holes(&[Vec::new(), far.clone()], UP),
            None
        );
        assert_eq!(first_overlapping_holes(&[Vec::new(), Vec::new()], UP), None);
        assert_eq!(first_overlapping_holes(&[two.clone(), a.clone()], UP), None);
        assert_eq!(
            first_overlapping_holes(&[Vec::new(), a, two, far, b], UP),
            Some((1, 4))
        );
    }

    const UP: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    /// `hole_rings_overlap`: touch against overlap.
    mod hole_rings {
        use super::*;

        fn rev(mut v: Vec<Point3>) -> Vec<Point3> {
            v.reverse();
            v
        }

        fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point3> {
            xy(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
        }

        /// Both argument orders, either ring reversed.
        fn holes_overlap_every_way(a: &[Point3], b: &[Point3]) -> [bool; 8] {
            let (ra, rb) = (rev(a.to_vec()), rev(b.to_vec()));
            [
                hole_rings_overlap(a, b, UP),
                hole_rings_overlap(b, a, UP),
                hole_rings_overlap(&ra, b, UP),
                hole_rings_overlap(b, &ra, UP),
                hole_rings_overlap(a, &rb, UP),
                hole_rings_overlap(&rb, a, UP),
                hole_rings_overlap(&ra, &rb, UP),
                hole_rings_overlap(&rb, &ra, UP),
            ]
        }

        /// Two quads in a pinwheel share the unit square, and every contact is
        /// a vertex of one on an edge of the other: no edge crosses and no
        /// vertex or whole-edge midpoint is strictly inside the other.
        #[test]
        fn hole_rings_in_a_pinwheel_overlap() {
            let a = xy(&[(1.0, 0.0), (1.0, 3.0), (0.0, 1.0), (0.0, -2.0)]);
            let b = xy(&[(0.0, 0.0), (3.0, 0.0), (1.0, 1.0), (-2.0, 1.0)]);
            assert_eq!(holes_overlap_every_way(&a, &b), [true; 8]);
            assert_eq!(first_overlapping_holes(&[a, b], UP), Some((0, 1)));
        }

        /// A triangle whose edges pass exactly through two corners of a square
        /// shares area 2 with it.
        #[test]
        fn hole_rings_with_edges_through_corners_overlap() {
            let s = sq(0.0, 0.0, 2.0, 2.0);
            let t = xy(&[(1.0, 2.0), (-1.0, -2.0), (3.0, -2.0)]);
            assert_eq!(holes_overlap_every_way(&s, &t), [true; 8]);
        }

        #[test]
        fn hole_rings_sharing_area_overlap() {
            let a = sq(0.0, 0.0, 2.0, 2.0);
            // The same outline, and the same outline with an extra vertex.
            assert_eq!(holes_overlap_every_way(&a, &a.clone()), [true; 8]);
            let with_mid = xy(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
            assert_eq!(holes_overlap_every_way(&a, &with_mid), [true; 8]);
            // Nested apart from the ring, and flush against a corner.
            assert_eq!(
                holes_overlap_every_way(&a, &sq(0.5, 0.5, 1.5, 1.5)),
                [true; 8]
            );
            assert_eq!(
                holes_overlap_every_way(&a, &sq(0.0, 0.0, 1.0, 1.0)),
                [true; 8]
            );
            // Crossing rectangles, and a square turned 45 degrees about the
            // same center.
            assert_eq!(
                holes_overlap_every_way(&sq(0.0, 1.0, 4.0, 2.0), &sq(1.0, 0.0, 2.0, 4.0)),
                [true; 8]
            );
            let d = xy(&[
                (1.0, -0.414213562373095),
                (2.414213562373095, 1.0),
                (1.0, 2.414213562373095),
                (-0.414213562373095, 1.0),
            ]);
            assert_eq!(holes_overlap_every_way(&a, &d), [true; 8]);
        }

        /// Holes that only touch, at points or along a stretch from opposite
        /// sides, do not overlap: no valid face is refused.
        #[test]
        fn hole_rings_that_only_touch_do_not_overlap() {
            let a = sq(0.0, 0.0, 2.0, 2.0);
            for (name, b) in [
                ("corner on corner", sq(2.0, 2.0, 4.0, 4.0)),
                (
                    "diamond apex on an edge",
                    xy(&[(2.0, 1.0), (3.0, 0.0), (4.0, 1.0), (3.0, 2.0)]),
                ),
                ("T contact", xy(&[(2.0, 1.0), (4.0, 0.0), (4.0, 2.0)])),
                ("apart", sq(5.0, 5.0, 6.0, 6.0)),
                ("whole shared edge", sq(2.0, 0.0, 4.0, 2.0)),
                ("partial shared edge", sq(2.0, 1.0, 4.0, 3.0)),
                ("short stretch inside an edge", sq(2.0, 0.5, 3.0, 1.5)),
            ] {
                assert_eq!(holes_overlap_every_way(&a, &b), [false; 8], "{name}");
            }
            // A triangle filling the notch of an L, along two of its edges.
            let l = xy(&[
                (0.0, 0.0),
                (2.0, 0.0),
                (2.0, 1.0),
                (1.0, 1.0),
                (1.0, 2.0),
                (0.0, 2.0),
            ]);
            let notch = xy(&[(1.0, 1.0), (2.0, 1.0), (1.0, 2.0)]);
            assert_eq!(holes_overlap_every_way(&l, &notch), [false; 8], "notch");
            // Four rectangles around a square gap, each meeting the next at a
            // vertex on an edge or along a stretch: a gap, not an overlap.
            let ring = [
                sq(0.0, 0.0, 2.0, 1.0),
                sq(2.0, 0.0, 3.0, 2.0),
                sq(1.0, 2.0, 3.0, 3.0),
                sq(0.0, 1.0, 1.0, 3.0),
            ];
            assert_eq!(first_overlapping_holes(&ring, UP), None);
        }

        type P2 = (f64, f64);

        fn cross2(o: P2, a: P2, b: P2) -> f64 {
            (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
        }

        fn area2(p: &[P2]) -> f64 {
            let n = p.len();
            (0..n)
                .map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1)
                .sum::<f64>()
                / 2.0
        }

        /// The CCW convex hull of integer points, collinear points dropped.
        fn hull(pts: &[(i32, i32)]) -> Vec<P2> {
            let mut p = pts.to_vec();
            p.sort();
            p.dedup();
            let cr = |o: (i32, i32), a: (i32, i32), b: (i32, i32)| {
                (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
            };
            let mut h: Vec<(i32, i32)> = Vec::new();
            for pass in [p.clone(), p.iter().rev().copied().collect()] {
                let start = h.len();
                for q in pass {
                    while h.len() >= start + 2 && cr(h[h.len() - 2], h[h.len() - 1], q) <= 0 {
                        h.pop();
                    }
                    h.push(q);
                }
                h.pop();
            }
            h.iter().map(|&(x, y)| (x as f64, y as f64)).collect()
        }

        /// Sutherland-Hodgman: `subject` clipped by the CCW convex `clipper`.
        fn clip(subject: &[P2], clipper: &[P2]) -> Vec<P2> {
            let mut out = subject.to_vec();
            let n = clipper.len();
            for i in 0..n {
                let (c0, c1) = (clipper[i], clipper[(i + 1) % n]);
                let input = std::mem::take(&mut out);
                let m = input.len();
                for k in 0..m {
                    let (s, e) = (input[k], input[(k + 1) % m]);
                    let (ds, de) = (cross2(c0, c1, s), cross2(c0, c1, e));
                    let cut = || {
                        let t = ds / (ds - de);
                        (s.0 + t * (e.0 - s.0), s.1 + t * (e.1 - s.1))
                    };
                    if de >= 0.0 {
                        if ds < 0.0 {
                            out.push(cut());
                        }
                        out.push(e);
                    } else if ds >= 0.0 {
                        out.push(cut());
                    }
                }
            }
            out
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(3000))]

            /// Convex integer rings on a small grid, so vertex-on-edge contacts
            /// are common: the rings overlap exactly when their intersection
            /// has area, in either winding.
            #[test]
            fn hole_rings_overlap_matches_the_convex_area_oracle(
                pa in prop::collection::vec((-4i32..=4, -4i32..=4), 3..=6),
                pb in prop::collection::vec((-4i32..=4, -4i32..=4), 3..=6),
                flip_a in any::<bool>(),
                flip_b in any::<bool>(),
            ) {
                let (ha, hb) = (hull(&pa), hull(&pb));
                prop_assume!(ha.len() >= 3 && hb.len() >= 3);
                let area = area2(&clip(&ha, &hb));
                let to3 = |h: &[P2], f: bool| {
                    let v = xy(h);
                    if f { rev(v) } else { v }
                };
                prop_assert_eq!(
                    hole_rings_overlap(&to3(&ha, flip_a), &to3(&hb, flip_b), UP),
                    area > 1e-9,
                    "area={} a={:?} b={:?}", area, ha, hb
                );
            }
        }
    }

    /// A 6 x 6 square with two notches cut down from its top edge to
    /// y = 2, at x in [1, 2] and [4, 5]; each notch side carries an extra
    /// ring vertex at y = 3.
    fn comb() -> Vec<Point3> {
        xy(&[
            (0.0, 0.0),
            (6.0, 0.0),
            (6.0, 6.0),
            (5.0, 6.0),
            (5.0, 3.0),
            (5.0, 2.0),
            (4.0, 2.0),
            (4.0, 3.0),
            (4.0, 6.0),
            (2.0, 6.0),
            (2.0, 3.0),
            (2.0, 2.0),
            (1.0, 2.0),
            (1.0, 3.0),
            (1.0, 6.0),
            (0.0, 6.0),
        ])
    }

    #[test]
    fn a_hole_edge_along_several_collinear_outer_vertices_overlaps_only_where_allowed() {
        // The hole edge y = 2 from x = 0.5 to 5.5 passes through the four
        // notch-bottom corners: inside material, along notch A's bottom,
        // inside, along notch B's bottom, inside. Running along an outer
        // edge leaves only when overlap is not allowed.
        let hole = xy(&[(0.5, 2.0), (3.0, 0.5), (5.5, 2.0)]);
        assert!(!hole_leaves_outer(
            &comb(),
            &hole,
            UP,
            tol::POINT_MERGE,
            true
        ));
        assert!(hole_leaves_outer(
            &comb(),
            &hole,
            UP,
            tol::POINT_MERGE,
            false
        ));
    }

    #[test]
    fn a_hole_edge_through_several_outer_vertices_with_one_stretch_outside_leaves() {
        // The hole edge y = 3 from x = 0.5 to 3 passes through notch A's
        // side vertices (1, 3) and (2, 3); its ends and the stretches beside
        // the notch are in material, the stretch between them is in the
        // notch, outside the face, even with overlap allowed and a graze.
        let hole = xy(&[(0.5, 3.0), (3.0, 3.0), (2.0, 0.5)]);
        assert!(hole_leaves_outer(
            &comb(),
            &hole,
            UP,
            tol::POINT_MERGE,
            true
        ));
        assert!(hole_leaves_outer(&comb(), &hole, UP, 1e-3, true));
    }

    /// The L (0,0) (2,0) (2,1) (1,1) (1,2) (0,2), and a hole whose edge
    /// runs parallel to x + y = 2 at `beyond` past the reflex corner (1, 1)
    /// (positive: clipping the corner, outside the face).
    fn l_and_a_hole_clipping_its_corner(beyond: f64) -> (Vec<Point3>, Vec<Point3>) {
        let l = xy(&[
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 1.0),
            (1.0, 1.0),
            (1.0, 2.0),
            (0.0, 2.0),
        ]);
        let k = beyond * std::f64::consts::SQRT_2;
        let hole = xy(&[(1.5 + k, 0.5 + 0.0), (0.4, 0.4), (0.5, 1.5 + k)]);
        (l, hole)
    }

    #[test]
    fn an_outer_vertex_within_the_merge_tolerance_of_a_hole_edge_is_on_it() {
        // Half the merge tolerance past the corner: the corner is ON the
        // edge, a point contact; twice it: a crossing, which a native
        // (exact) ring refuses and an imported one grazes.
        let (l, hole) = l_and_a_hole_clipping_its_corner(0.5 * tol::POINT_MERGE);
        assert!(!hole_leaves_outer(&l, &hole, UP, tol::POINT_MERGE, false));
        let (l, hole) = l_and_a_hole_clipping_its_corner(2.0 * tol::POINT_MERGE);
        assert!(hole_leaves_outer(&l, &hole, UP, tol::POINT_MERGE, false));
        assert!(!hole_leaves_outer(&l, &hole, UP, 1e-3, false));
        // Just inside the corner: clear of it either way.
        let (l, hole) = l_and_a_hole_clipping_its_corner(-2.0 * tol::POINT_MERGE);
        assert!(!hole_leaves_outer(&l, &hole, UP, tol::POINT_MERGE, false));
    }

    #[test]
    fn a_hole_edge_over_a_slot_far_wider_than_the_graze_leaves() {
        // A 10 x 10 square with a slot 0.31 wide and 2 deep cut down from
        // its top edge at x in [5, 5.31]; the hole edge y = 9 from x = 1 to
        // x = 9 runs across the slot, 0.155 from its walls at the middle.
        // Within the import tolerance of a wall near each crossing, not
        // across the slot: it leaves, however the stretch is sampled.
        let outer = xy(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (5.31, 10.0),
            (5.31, 8.0),
            (5.0, 8.0),
            (5.0, 10.0),
            (0.0, 10.0),
        ]);
        let hole = xy(&[(1.0, 9.0), (5.0, 1.0), (9.0, 9.0)]);
        assert!(hole_leaves_outer(&outer, &hole, UP, 1e-3, false));
        // The same edge clear of the slot loads.
        let low = xy(&[(1.0, 7.0), (5.0, 1.0), (9.0, 7.0)]);
        assert!(!hole_leaves_outer(&outer, &low, UP, 1e-3, false));
    }

    #[test]
    fn a_tent_just_past_the_graze_leaves_and_just_inside_it_grazes() {
        // The ring dents in to a tent peak at (4 - peak, 2) between ring
        // vertices (4, 1) and (4, 3); the hole edge from (4, 1) to (4, 3)
        // runs straight past it, `peak` outside the face at its middle (to
        // within the tent's slope).
        let g = 1e-3;
        let ring = |peak: f64| {
            xy(&[
                (0.0, 0.0),
                (4.0, 0.0),
                (4.0, 1.0),
                (4.0 - peak, 2.0),
                (4.0, 3.0),
                (4.0, 4.0),
                (0.0, 4.0),
            ])
        };
        let hole = xy(&[(4.0, 1.0), (2.0, 2.0), (4.0, 3.0)]);
        assert!(hole_leaves_outer(&ring(1.02 * g), &hole, UP, g, false));
        assert!(!hole_leaves_outer(&ring(0.98 * g), &hole, UP, g, false));
    }

    #[test]
    fn a_degenerate_outer_edge_does_not_disturb_the_on_ring_judgement() {
        // The square's right edge split at (4, 2) and again a third of the
        // merge tolerance above it: an outer edge shorter than the merge
        // tolerance. The hole's edge along x = 4 runs on the ring through it:
        // an overlap, allowed or not as asked, and a hole clear of the ring
        // stays inside.
        //
        // What this does NOT test: a piece whose midpoint is decided by the
        // short edge alone (within POINT_MERGE of it, farther from every
        // other edge). Such a point exists, beside the short edge's middle,
        // but no piece's midpoint can land there: any hole edge passing
        // within POINT_MERGE of that point passes within POINT_MERGE of the
        // short edge's two ends, which become cuts on it (merged into one,
        // being closer than POINT_MERGE), so the piece midpoints fall
        // elsewhere. The degenerate branch of `point_near_segment` (taking
        // such an edge as its first vertex) is therefore never decisive
        // here; the native on-ring test uses it only for parity with the
        // predicate the containment check always used.
        let outer = xy(&[
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 2.0),
            (4.0, 2.0 + tol::POINT_MERGE / 3.0),
            (4.0, 4.0),
            (0.0, 4.0),
        ]);
        let hole = xy(&[(4.0, 1.0), (2.0, 2.0), (4.0, 3.0)]);
        assert!(!hole_leaves_outer(
            &outer,
            &hole,
            UP,
            tol::POINT_MERGE,
            true
        ));
        assert!(hole_leaves_outer(
            &outer,
            &hole,
            UP,
            tol::POINT_MERGE,
            false
        ));
        // A hole clear of the ring is inside, the short edge notwithstanding.
        let inner = xy(&[(3.0, 1.0), (2.0, 2.0), (3.0, 3.0)]);
        assert!(!hole_leaves_outer(
            &outer,
            &inner,
            UP,
            tol::POINT_MERGE,
            false
        ));
    }

    /// The sampled graze test this replaced, kept here as a reference: the
    /// piece is graze when 33 evenly spaced points and the feet of the
    /// outer vertices on it are all within `g` of the ring.
    fn sampled_reference(a: Point3, d: Vec3, ring: &[Point3], g: f64) -> bool {
        let n = ring.len();
        let dist = |p: Point3| {
            (0..n)
                .map(|k| {
                    let (c, e) = (ring[k], ring[(k + 1) % n]);
                    let f = e - c;
                    let t = ((p - c).dot(f) / f.dot(f)).clamp(0.0, 1.0);
                    (p - (c + f * t)).length()
                })
                .fold(f64::INFINITY, f64::min)
        };
        let len2 = d.dot(d);
        let mut ts: Vec<f64> = (0..=32).map(|j| f64::from(j) / 32.0).collect();
        for &v in ring {
            let t = (v - a).dot(d) / len2;
            if t > 0.0 && t < 1.0 {
                ts.push(t);
            }
        }
        ts.into_iter().all(|t| dist(a + d * t) <= g)
    }

    /// A ring whose bottom edge y = 0 runs from x = -1 to 11 but for a
    /// feature between `x0` and `x1` (its vertices in `feature`), and a hole
    /// whose bottom edge runs 10 m from (10, -g/4) to (0, -g/4), a quarter
    /// of the graze below the ring: within the graze of it everywhere but
    /// over the feature.
    fn ring_with_a_feature(feature: &[(f64, f64)]) -> (Vec<Point3>, Vec<Point3>) {
        let g = 1e-3;
        let mut pts = vec![(-1.0, 0.0)];
        pts.extend_from_slice(feature);
        pts.extend_from_slice(&[(11.0, 0.0), (11.0, 4.0), (-1.0, 4.0)]);
        let hole = xy(&[(0.0, -0.25 * g), (1.0, 3.0), (10.0, -0.25 * g)]);
        (xy(&pts), hole)
    }

    #[test]
    fn a_slot_narrower_than_the_old_sample_spacing_leaves() {
        // A slot 0.2 m wide and 2 m deep at x in [3.15, 3.35]: off every
        // multiple of the 10 m piece's 1/32 (3.125, 3.4375) and, its walls
        // being within the graze of the piece at their feet, invisible to
        // the old samples. The piece crosses its mouth 0.1 m from its walls:
        // it leaves. The sampled reference would have grazed it.
        let g = 1e-3;
        let (outer, hole) =
            ring_with_a_feature(&[(3.15, 0.0), (3.15, 2.0), (3.35, 2.0), (3.35, 0.0)]);
        assert!(hole_leaves_outer(&outer, &hole, UP, g, false));
        let (a, d) = (hole[2], hole[0] - hole[2]);
        assert!(!within_of_ring(a, d, 0.0, 1.0, &outer, g));
        assert!(
            sampled_reference(a, d, &outer, g),
            "the old sampled test misses this slot"
        );
    }

    #[test]
    fn a_narrow_off_centre_tent_spike_leaves_past_the_graze_and_grazes_inside_it() {
        // A tent spike 0.1 m wide (narrower than the piece's 1/32) at x in
        // [3.2, 3.3], its peak at 3.25, rising `rise` into the face: the
        // piece passes under it `rise + g/4` from the ring. 1.5 x graze
        // leaves; 0.5 x graze grazes. (The old samples happened to see a
        // tent: its peak is a vertex, whose foot they sampled.)
        let g = 1e-3;
        for (excursion, leaves) in [(1.5 * g, true), (0.5 * g, false)] {
            let rise = excursion - 0.25 * g;
            let (outer, hole) = ring_with_a_feature(&[(3.2, 0.0), (3.25, rise), (3.3, 0.0)]);
            assert_eq!(
                hole_leaves_outer(&outer, &hole, UP, g, false),
                leaves,
                "excursion {excursion}"
            );
        }
    }

    // ---- capsule_interval and within_of_ring

    fn p(x: f64, y: f64) -> Point3 {
        Point3::new(x, y, 0.0)
    }

    fn v(x: f64, y: f64) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn a_line_inside_an_edges_band_meets_its_capsule_over_the_edge_and_its_caps() {
        // The edge (0,0)-(10,0), g = 1; the line y = 0.5 along +x from x = -5.
        // Inside the band over the edge, plus the end caps' reach: x from
        // -sqrt(0.75) to 10 + sqrt(0.75), so t (per metre from x = -5) from
        // 5 - 0.866 to 15 + 0.866.
        let (lo, hi) = capsule_interval(p(-5.0, 0.5), v(1.0, 0.0), p(0.0, 0.0), p(10.0, 0.0), 1.0)
            .expect("meets");
        let r = 0.75f64.sqrt();
        assert!((lo - (5.0 - r)).abs() < 1e-12 && (hi - (15.0 + r)).abs() < 1e-12);
    }

    #[test]
    fn a_line_clipping_only_an_end_ball_meets_it_in_a_chord() {
        // The edge (0,0)-(10,0), g = 1; the vertical line x = -0.6 misses the
        // slab but cuts the ball about (0, 0): y in [-0.8, 0.8].
        let (lo, hi) = capsule_interval(p(-0.6, -5.0), v(0.0, 1.0), p(0.0, 0.0), p(10.0, 0.0), 1.0)
            .expect("meets the end ball");
        assert!((lo - 4.2).abs() < 1e-12 && (hi - 5.8).abs() < 1e-12);
        // Past the ball: nothing.
        assert_eq!(
            capsule_interval(p(-1.5, -5.0), v(0.0, 1.0), p(0.0, 0.0), p(10.0, 0.0), 1.0),
            None
        );
    }

    #[test]
    fn a_long_line_and_a_tiny_band_keep_their_ends() {
        // A 100 m line passing half a micron from a ball of radius 1 um:
        // half-width sqrt(1 - 0.25) um, at t = 0.5 +- 0.866e-8. Found from
        // the closest approach, the ends hold to a thousandth of the band.
        let g = 1e-6;
        let (lo, hi) =
            capsule_interval(p(-50.0, 0.5e-6), v(100.0, 0.0), p(0.0, 0.0), p(0.0, 0.0), g)
                .expect("meets");
        let half = 0.75f64.sqrt() * g / 100.0;
        assert!(((hi - lo) / 2.0 - half).abs() < 1e-3 * half, "{lo} {hi}");
        assert!(((lo + hi) / 2.0 - 0.5).abs() < 1e-3 * half);
    }

    #[test]
    fn a_line_tangent_to_an_end_ball_meets_it_in_one_point() {
        // x = -1 touches the ball about (0, 0) at (-1, 0): a zero
        // discriminant, one point.
        let (lo, hi) = capsule_interval(p(-1.0, -5.0), v(0.0, 1.0), p(0.0, 0.0), p(10.0, 0.0), 1.0)
            .expect("tangent");
        assert!((lo - 5.0).abs() < 1e-9 && (hi - 5.0).abs() < 1e-9);
    }

    #[test]
    fn within_of_ring_guards_a_zero_length_direction_and_covers_to_the_ends() {
        let square = xy(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        // A zero-length piece is trivially covered.
        assert!(within_of_ring(
            p(9.0, 9.0),
            v(0.0, 0.0),
            0.0,
            1.0,
            &square,
            1e-3
        ));
        // The piece y = -g along the bottom edge, x from 0 to 4: covered
        // exactly from t = 0 to t = 1 (the bottom edge's band, the corner
        // balls at both ends).
        let g = 1e-3;
        assert!(within_of_ring(
            p(0.0, -g),
            v(4.0, 0.0),
            0.0,
            1.0,
            &square,
            g
        ));
        // Reaching a hair past the corner ball at either end is not.
        assert!(!within_of_ring(
            p(-0.01, -g),
            v(4.02, 0.0),
            0.0,
            1.0,
            &square,
            g
        ));
    }

    #[test]
    fn a_gap_between_bands_is_bridged_only_within_the_merge_slop() {
        // Two collinear outer edges along y = 0 with a gap between x = 1 and
        // x = 1 + gap; the piece y = 0 from x = 0 to 2 (in both bands, but
        // for the gap, where only the end balls of radius g = POINT_MERGE / 4
        // reach). Coverage holds when the uncovered stretch is under the
        // POINT_MERGE join slop and fails above it.
        let g = tol::POINT_MERGE / 4.0;
        let ring = |gap: f64| {
            xy(&[
                (0.0, 0.0),
                (1.0, 0.0),
                (1.0, -1.0),
                (1.0 + gap, -1.0),
                (1.0 + gap, 0.0),
                (2.0, 0.0),
                (2.0, 1.0),
                (0.0, 1.0),
            ])
        };
        // Uncovered stretch = gap - 2g.
        let under = 2.0 * g + 0.9 * tol::POINT_MERGE;
        let over = 2.0 * g + 1.1 * tol::POINT_MERGE;
        assert!(within_of_ring(
            p(0.0, 0.0),
            v(2.0, 0.0),
            0.0,
            1.0,
            &ring(under),
            g
        ));
        assert!(!within_of_ring(
            p(0.0, 0.0),
            v(2.0, 0.0),
            0.0,
            1.0,
            &ring(over),
            g
        ));
    }

    #[test]
    fn a_crossing_within_graze_grazes_and_beyond_it_leaves() {
        // The square [0, 4]^2 and a hole whose vertex pokes past its right
        // edge by `out`.
        let square = xy(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        let hole = |out: f64| xy(&[(2.0, 1.0), (2.0, 3.0), (4.0 + out, 2.0)]);
        assert!(!hole_leaves_outer(&square, &hole(1e-6), UP, 1e-3, false));
        assert!(hole_leaves_outer(
            &square,
            &hole(1e-6),
            UP,
            tol::POINT_MERGE,
            false
        ));
        assert!(hole_leaves_outer(&square, &hole(1e-2), UP, 1e-3, false));
    }

    /// `a + b` as an exact two-term sum.
    fn two_sum(a: f64, b: f64) -> (f64, f64) {
        let s = a + b;
        let bv = s - a;
        let av = s - bv;
        (s, (a - av) + (b - bv))
    }

    /// `a * b` as an exact two-term product.
    fn two_product(a: f64, b: f64) -> (f64, f64) {
        let p = a * b;
        (p, a.mul_add(b, -p))
    }

    /// Adds `b` to the nonoverlapping expansion `e` exactly (Shewchuk's
    /// grow-expansion).
    fn grow(e: &[f64], b: f64) -> Vec<f64> {
        let mut q = b;
        let mut out = Vec::with_capacity(e.len() + 1);
        for &x in e {
            let (s, err) = two_sum(q, x);
            out.push(err);
            q = s;
        }
        out.push(q);
        out
    }

    /// The exact sign of the 2-D orientation `(b − a) × (c − a)` (z = 0
    /// inputs): every difference and product is kept as an exact expansion.
    fn exact_orient(a: Point3, b: Point3, c: Point3) -> i32 {
        let diff = |x: f64, y: f64| two_sum(x, -y);
        let (abx, abx_e) = diff(b.x, a.x);
        let (aby, aby_e) = diff(b.y, a.y);
        let (acx, acx_e) = diff(c.x, a.x);
        let (acy, acy_e) = diff(c.y, a.y);
        let mut e: Vec<f64> = Vec::new();
        for (u, v, sign) in [
            (abx, acy, 1.0),
            (abx, acy_e, 1.0),
            (abx_e, acy, 1.0),
            (abx_e, acy_e, 1.0),
            (aby, acx, -1.0),
            (aby, acx_e, -1.0),
            (aby_e, acx, -1.0),
            (aby_e, acx_e, -1.0),
        ] {
            let (p, perr) = two_product(u, v);
            e = grow(&e, sign * perr);
            e = grow(&e, sign * p);
        }
        match e.iter().rev().find(|&&x| x != 0.0) {
            Some(&x) if x > 0.0 => 1,
            Some(_) => -1,
            None => 0,
        }
    }

    /// Exact reference: a proper crossing by exact orientation signs, or an
    /// endpoint within `POINT_MERGE` of the other segment.
    fn reference(p: Point3, q: Point3, r: Point3, s: Point3) -> bool {
        let proper = exact_orient(r, s, p) * exact_orient(r, s, q) < 0
            && exact_orient(p, q, r) * exact_orient(p, q, s) < 0;
        let m = tol::POINT_MERGE;
        proper
            || point_near_segment(p, r, s, m)
            || point_near_segment(q, r, s, m)
            || point_near_segment(r, p, q, m)
            || point_near_segment(s, p, q, m)
    }

    /// Proper crossings at 2–4 km within nanometres of an end of each
    /// segment, every end more than `POINT_MERGE` from the other segment:
    /// once read as no contact at all (a fuzz of 3 million such pairs).
    #[test]
    fn crossings_near_both_ends_far_from_the_origin_are_contacts() {
        let pt = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let cases = [
            [
                pt(3526.0952849980645, 2468.43609094126),
                pt(3526.1192999042596, 2468.2835099329814),
                pt(3526.0856694564486, 2468.356381010453),
                pt(3526.1192999057585, 2468.28350993212),
            ],
            [
                pt(3705.319407149622, 2492.0640208240848),
                pt(3732.8821521849077, 2613.017506529435),
                pt(3790.8912924388733, 2466.1224924391518),
                pt(3732.88215218381, 2613.0175065291187),
            ],
            [
                pt(3927.5478617999415, 2742.9636127014583),
                pt(3917.233113590398, 2742.063179513278),
                pt(3919.774483388066, 2743.937489396721),
                pt(3917.2331135919044, 2742.063179512406),
            ],
            [
                pt(3358.0863456321754, 2350.518000812669),
                pt(3357.9526526662385, 2350.566856866367),
                pt(3358.0426655272045, 2350.5918940701404),
                pt(3357.9526526649247, 2350.5668568649635),
            ],
        ];
        for [p, q, r, s] in cases {
            assert!(reference(p, q, r, s), "the reference sees the crossing");
            assert!(segments_intersect(p, q, r, s), "{p:?} {q:?} / {r:?} {s:?}");
            assert!(segments_intersect(r, s, p, q), "symmetric");
        }
    }

    fn pt2(x: f64, y: f64) -> Point3 {
        Point3::new(x, y, 0.0)
    }

    /// Every argument order and pair swap must answer alike.
    fn proper_all_orders(p: Point3, q: Point3, r: Point3, s: Point3) -> bool {
        let v = segments_cross_properly(p, q, r, s);
        assert_eq!(v, segments_cross_properly(q, p, r, s), "reverse first");
        assert_eq!(v, segments_cross_properly(p, q, s, r), "reverse second");
        assert_eq!(v, segments_cross_properly(r, s, p, q), "swap pair");
        v
    }

    /// 1 mm segments crossing with one end 10 nm past the other: a real
    /// crossing, beyond `POINT_MERGE`. (The product-against-length form called it
    /// a touch: its dead band was ~1 um at this scale.)
    #[test]
    fn millimetre_crossing_ten_nanometres_from_an_end_is_proper() {
        let (p, q) = (pt2(0.0, 0.0), pt2(1e-3, 0.0));
        // r sits 10 nm past the first segment, s a millimetre the other way.
        let (r, s) = (pt2(5e-4, -1e-8), pt2(5e-4, 1e-3));
        assert!(proper_all_orders(p, q, r, s));
        assert!(segments_intersect(p, q, r, s));
    }

    /// 100 m segments, an end 0.5 nm from the other segment while the body
    /// crosses: a touch (within `POINT_MERGE`), not a proper crossing.
    #[test]
    fn long_segment_end_half_a_nanometre_away_is_a_touch() {
        let (p, q) = (pt2(0.0, 0.0), pt2(100.0, 0.0));
        let (r, s) = (pt2(50.0, -0.5e-9), pt2(50.0, 50.0));
        assert!(!proper_all_orders(p, q, r, s));
        assert!(segments_intersect(p, q, r, s));
        assert!(segments_intersect(r, s, p, q));
    }

    #[test]
    fn contacts_are_not_proper_crossings() {
        let (p, q) = (pt2(0.0, 0.0), pt2(2.0, 0.0));
        // End on end.
        assert!(!proper_all_orders(p, q, pt2(2.0, 0.0), pt2(3.0, 1.0)));
        // T-touch: an end exactly on the other's body.
        assert!(!proper_all_orders(p, q, pt2(1.0, 0.0), pt2(1.0, 1.0)));
        // Collinear overlap.
        assert!(!proper_all_orders(p, q, pt2(1.0, 0.0), pt2(3.0, 0.0)));
        // Shared endpoint.
        assert!(!proper_all_orders(p, q, pt2(0.0, 0.0), pt2(1.0, 1.0)));
        // A plain X still crosses.
        assert!(proper_all_orders(p, q, pt2(1.0, -1.0), pt2(1.0, 1.0)));
    }

    /// Hand-checked pairs `(p, q, r, s, proper, touch)`, expectations written
    /// as literals so the touch half is not checked only against itself.
    #[test]
    fn hand_checked_contact_table() {
        let cases = [
            // Plain X.
            ([0.0, 0.0], [2.0, 2.0], [0.0, 2.0], [2.0, 0.0], true, false),
            // T: end on the other's body.
            ([0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [1.0, 1.0], false, true),
            // Shared endpoint.
            ([0.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 1.0], false, true),
            // Collinear overlap.
            ([0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [3.0, 0.0], false, true),
            // Disjoint.
            ([0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0], false, false),
            // End 1 um short of the other's line: neither crossing nor touch.
            (
                [0.0, 0.0],
                [2.0, 0.0],
                [1.0, 1e-6],
                [1.0, 1.0],
                false,
                false,
            ),
            // End past the other's far end, on its line: the nearest point
            // of a segment is its end, not the foot on its line.
            ([0.0, 0.0], [1.0, 0.0], [1.5, 0.0], [1.5, 1.0], false, false),
            // End half a nanometre off the other's body: a touch.
            (
                [0.0, 0.0],
                [2.0, 0.0],
                [1.0, 0.5e-9],
                [1.0, 1.0],
                false,
                true,
            ),
            // End three nanometres off: not a touch.
            (
                [0.0, 0.0],
                [2.0, 0.0],
                [1.0, 3e-9],
                [1.0, 1.0],
                false,
                false,
            ),
        ];
        for (p, q, r, s, proper, touch) in cases {
            let [p, q, r, s] = [p, q, r, s].map(|c| pt2(c[0], c[1]));
            assert_eq!(
                segments_cross_properly(p, q, r, s),
                proper,
                "{p:?} {q:?} {r:?} {s:?}"
            );
            assert_eq!(segments_touch(p, q, r, s), touch, "{p:?} {q:?} {r:?} {s:?}");
            assert_eq!(segments_intersect(p, q, r, s), proper || touch);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20000))]

        /// `segments_cross_properly` is "exact proper crossing and no touch"
        /// and `segments_intersect` is "proper crossing or touch", at every
        /// scale from a micron to ten kilometres.
        #[test]
        fn proper_crossing_and_contact_decompose_exactly(
            exp in -6i32..5,
            far in 0.0f64..4000.0,
            ox in -1.0f64..1.0,
            oy in -1.0f64..1.0,
            ang in 0.0f64..PI,
            tilt in -1e-3f64..1e-3,
            t in -0.2f64..1.2,
            nudge in -3.0f64..3.0,
            shape in 0u8..3,
            turn in 0.01f64..3.1,
        ) {
            let scale = 10f64.powi(exp);
            let base = Point3::new(far + ox * scale, far * 0.5 + oy * scale, 0.0);
            let dir = Vec3::new(trig::cos(ang), trig::sin(ang), 0.0);
            let nrm = Vec3::new(-dir.y, dir.x, 0.0);
            let p = base;
            let q = base + dir * scale;
            let (r, s) = match shape {
                0 => {
                    let d2 = (dir + nrm * tilt).normalized().expect("direction");
                    let r = p + nrm * (nudge * 1e-9) + dir * (t * scale);
                    (r, r + d2 * scale)
                }
                1 => {
                    let foot = p + dir * (t * scale) + nrm * (nudge * 1e-9);
                    (foot, foot + nrm * scale)
                }
                _ => {
                    let d2 = Vec3::new(trig::cos(ang + turn), trig::sin(ang + turn), 0.0);
                    let x = p + dir * (t.clamp(0.05, 0.95) * scale);
                    (x - d2 * (scale * 0.5), x + d2 * (scale * 0.5 + nudge * 1e-9))
                }
            };
            let proper_exact = exact_orient(r, s, p) * exact_orient(r, s, q) < 0
                && exact_orient(p, q, r) * exact_orient(p, q, s) < 0;
            let m = tol::POINT_MERGE;
            let touch = point_near_segment(p, r, s, m)
                || point_near_segment(q, r, s, m)
                || point_near_segment(r, p, q, m)
                || point_near_segment(s, p, q, m);
            let proper = segments_cross_properly(p, q, r, s);
            prop_assert_eq!(proper, proper_exact && !touch, "{:?} {:?} / {:?} {:?}", p, q, r, s);
            prop_assert_eq!(
                segments_intersect(p, q, r, s),
                proper || touch,
                "{:?} {:?} / {:?} {:?}", p, q, r, s
            );
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20000))]

        /// `segments_intersect` agrees with the exact reference on
        /// near-parallel, T, and acute near-endpoint pairs from a micron to
        /// ten kilometres, offset by about a nanometre — no proper crossing
        /// missed, no contact invented.
        #[test]
        fn segment_contact_matches_an_exact_reference(
            exp in -6i32..5,
            far in 0.0f64..4000.0,
            ox in -1.0f64..1.0,
            oy in -1.0f64..1.0,
            ang in 0.0f64..PI,
            tilt in -1e-3f64..1e-3,
            t in -0.2f64..1.2,
            nudge in -3.0f64..3.0,
            shape in 0u8..4,
            turn in 0.01f64..3.1,
            a in 0.0f64..5e-9,
            b in 0.0f64..5e-9,
        ) {
            let scale = 10f64.powi(exp);
            let base = Point3::new(far + ox * scale, far * 0.5 + oy * scale, 0.0);
            let dir = Vec3::new(trig::cos(ang), trig::sin(ang), 0.0);
            let nrm = Vec3::new(-dir.y, dir.x, 0.0);
            let p = base;
            let q = base + dir * scale;
            let (r, s) = match shape {
                // Near-parallel, ~nudge nm off.
                0 => {
                    let d2 = (dir + nrm * tilt).normalized().expect("direction");
                    let r = p + nrm * (nudge * 1e-9) + dir * (t * scale);
                    (r, r + d2 * scale)
                }
                // T: an end ~nudge nm off the first segment's body.
                1 => {
                    let foot = p + dir * (t * scale) + nrm * (nudge * 1e-9);
                    (foot, foot + nrm * scale)
                }
                // Crossing within nanometres of the ENDS q and s, at any
                // angle, the segments micrometres to kilometres long.
                3 => {
                    let d2 = Vec3::new(trig::cos(ang + turn), trig::sin(ang + turn), 0.0);
                    let x = q - dir * a;
                    (x - d2 * (scale * (0.3 + t.abs())), x + d2 * b)
                }
                // Acute, crossing within nanometres of an end of each.
                _ => {
                    let d2 = (dir + nrm * (tilt * 50.0 + 1e-4))
                        .normalized()
                        .expect("direction");
                    let x = q - dir * (nudge.abs() * 1e-9);
                    (x - d2 * (scale * 0.5), x + d2 * ((nudge + 3.0) * 1e-9))
                }
            };
            prop_assert_eq!(
                segments_intersect(p, q, r, s),
                reference(p, q, r, s),
                "{:?} {:?} / {:?} {:?}", p, q, r, s
            );
        }
    }

    // ---- coplanar_polygons_overlap oracle ----

    fn z1(pts: &[(f64, f64)]) -> Vec<Point3> {
        pts.iter().map(|&(x, y)| Point3::new(x, y, 1.0)).collect()
    }

    fn rev(mut v: Vec<Point3>) -> Vec<Point3> {
        v.reverse();
        v
    }

    fn overlap(a: &[Point3], b: &[Point3], a_in_b: bool) -> bool {
        coplanar_polygons_overlap(
            a,
            b,
            Vec3::new(0.0, 0.0, 1.0),
            crate::tol::POINT_MERGE,
            a_in_b,
        )
    }

    fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point3> {
        z1(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    #[test]
    fn coplanar_overlap_pinwheel_shares_unit_square() {
        let a = z1(&[(1.0, 0.0), (1.0, 3.0), (0.0, 1.0), (0.0, -2.0)]);
        let b = z1(&[(0.0, 0.0), (3.0, 0.0), (1.0, 1.0), (-2.0, 1.0)]);
        assert!(overlap(&a, &b, true), "a,b");
        assert!(overlap(&b, &a, true), "b,a");
        assert!(overlap(&rev(a.clone()), &b, true), "rev a,b");
        assert!(overlap(&b, &rev(a), true), "b,rev a");
    }

    #[test]
    fn coplanar_overlap_edges_through_cap_corners() {
        let cap = sq(0.0, 0.0, 2.0, 2.0);
        let other = z1(&[(1.0, 2.0), (-1.0, -2.0), (3.0, -2.0)]);
        assert!(overlap(&cap, &other, false), "a_in_b=false");
        assert!(overlap(&cap, &other, true), "a_in_b=true");
        assert!(overlap(&rev(cap.clone()), &other, false), "rev cap false");
        assert!(overlap(&cap, &rev(other), true), "rev other true");
    }

    #[test]
    fn coplanar_overlap_controls_overlap() {
        let a = sq(0.0, 0.0, 2.0, 2.0);
        for f in [true, false] {
            assert!(overlap(&a, &a.clone(), f), "identical {f}");
        }
        // strictly inside, no contact
        let inner = sq(0.5, 0.5, 1.5, 1.5);
        assert!(overlap(&inner, &a, true), "inner in cap, a_in_b");
        assert!(
            overlap(&a, &inner, true),
            "cap in other? other inner, a_in_b"
        );
        // rotated congruent squares about shared center
        let d = z1(&[
            (1.0, -0.414213562373095),
            (2.414213562373095, 1.0),
            (1.0, 2.414213562373095),
            (-0.414213562373095, 1.0),
        ]);
        for f in [true, false] {
            assert!(overlap(&a, &d, f), "rotated {f}");
        }
        // cross-shaped rectangles
        let h = sq(0.0, 1.0, 4.0, 2.0);
        let v = sq(1.0, 0.0, 2.0, 4.0);
        for f in [true, false] {
            assert!(overlap(&h, &v, f), "cross {f}");
            assert!(overlap(&v, &h, f), "cross rev {f}");
        }
        // partial edge contact, side by side
        let l = sq(0.0, 0.0, 2.0, 2.0);
        let r = sq(2.0, 1.0, 4.0, 3.0);
        for f in [true, false] {
            assert!(overlap(&l, &r, f), "partial edge {f}");
            assert!(overlap(&r, &l, f), "partial edge rev {f}");
        }
        // full shared edge, side by side
        let r2 = sq(2.0, 0.0, 4.0, 2.0);
        assert!(
            overlap(&l, &r2, false) && overlap(&l, &r2, true),
            "shared edge"
        );
    }

    #[test]
    fn coplanar_overlap_controls_touch() {
        let a = sq(0.0, 0.0, 2.0, 2.0);
        for f in [true, false] {
            // vertex on vertex
            let c = sq(2.0, 2.0, 4.0, 4.0);
            assert!(!overlap(&a, &c, f), "corner-corner {f}");
            assert!(!overlap(&c, &a, f), "corner-corner rev {f}");
            // diamond apex on a square's edge interior, from outside
            let dia = z1(&[(2.0, 1.0), (3.0, 0.0), (4.0, 1.0), (3.0, 2.0)]);
            assert!(!overlap(&a, &dia, f), "apex on edge {f}");
            assert!(!overlap(&dia, &a, f), "apex on edge rev {f}");
            // T contact: triangle apex on an edge interior
            let t = z1(&[(2.0, 1.0), (4.0, 0.0), (4.0, 2.0)]);
            assert!(!overlap(&a, &t, f), "T {f}");
            // far apart
            let far = sq(5.0, 5.0, 6.0, 6.0);
            assert!(!overlap(&a, &far, f), "apart {f}");
            // reversed winding
            assert!(
                !overlap(&rev(a.clone()), &rev(c.clone()), f),
                "rev both {f}"
            );
        }
        // exemption: cap strictly inside other, a_in_b = false
        let outer = sq(-2.0, -2.0, 4.0, 4.0);
        assert!(!overlap(&a, &outer, false), "exempt");
        assert!(!overlap(&rev(a), &outer, false), "exempt rev");
    }

    // oracle helpers for convex integer polygons

    fn hull(pts: &[(i32, i32)]) -> Vec<(f64, f64)> {
        let mut p: Vec<(i32, i32)> = pts.to_vec();
        p.sort();
        p.dedup();
        if p.len() < 3 {
            return vec![];
        }
        let cr = |o: (i32, i32), a: (i32, i32), b: (i32, i32)| {
            (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
        };
        let mut h: Vec<(i32, i32)> = vec![];
        let mut lower: Vec<(i32, i32)> = vec![];
        for &q in &p {
            while lower.len() >= 2 && cr(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0 {
                lower.pop();
            }
            lower.push(q);
        }
        let mut upper: Vec<(i32, i32)> = vec![];
        for &q in p.iter().rev() {
            while upper.len() >= 2 && cr(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0 {
                upper.pop();
            }
            upper.push(q);
        }
        lower.pop();
        upper.pop();
        h.extend(lower);
        h.extend(upper);
        if h.len() < 3 {
            return vec![];
        }
        h.iter().map(|&(x, y)| (x as f64, y as f64)).collect()
    }

    type P2 = (f64, f64);

    fn cross2(o: P2, a: P2, b: P2) -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    }

    fn area2(p: &[P2]) -> f64 {
        let n = p.len();
        (0..n)
            .map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1)
            .sum::<f64>()
            / 2.0
    }

    /// Sutherland-Hodgman: subject clipped by CCW convex clip.
    fn clip(subject: &[P2], clipper: &[P2]) -> Vec<P2> {
        let mut out = subject.to_vec();
        let n = clipper.len();
        for i in 0..n {
            let (c0, c1) = (clipper[i], clipper[(i + 1) % n]);
            let input = std::mem::take(&mut out);
            if input.is_empty() {
                break;
            }
            let m = input.len();
            for k in 0..m {
                let (s, e) = (input[k], input[(k + 1) % m]);
                let (ds, de) = (cross2(c0, c1, s), cross2(c0, c1, e));
                let inter = || {
                    let t = ds / (ds - de);
                    (s.0 + t * (e.0 - s.0), s.1 + t * (e.1 - s.1))
                };
                if de >= 0.0 {
                    if ds < 0.0 {
                        out.push(inter());
                    }
                    out.push(e);
                } else if ds >= 0.0 {
                    out.push(inter());
                }
            }
        }
        out
    }

    fn shared_stretch(a: &[P2], b: &[P2]) -> bool {
        let (na, nb) = (a.len(), b.len());
        for i in 0..na {
            let (p, q) = (a[i], a[(i + 1) % na]);
            let d = (q.0 - p.0, q.1 - p.1);
            let l2 = d.0 * d.0 + d.1 * d.1;
            for j in 0..nb {
                let (r, s) = (b[j], b[(j + 1) % nb]);
                if cross2(p, q, r) != 0.0 || cross2(p, q, s) != 0.0 {
                    continue;
                }
                let tr = ((r.0 - p.0) * d.0 + (r.1 - p.1) * d.1) / l2;
                let ts = ((s.0 - p.0) * d.0 + (s.1 - p.1) * d.1) / l2;
                let lo = tr.min(ts).max(0.0);
                let hi = tr.max(ts).min(1.0);
                if (hi - lo) * l2.sqrt() > 1e-9 {
                    return true;
                }
            }
        }
        false
    }

    fn share_area(a: &[Point3], b: &[Point3], a_in_b: bool) -> bool {
        coplanar_polygons_share_area(
            a,
            b,
            Vec3::new(0.0, 0.0, 1.0),
            crate::tol::POINT_MERGE,
            a_in_b,
        )
    }

    #[test]
    fn share_area_controls() {
        let big = sq(0.0, 0.0, 4.0, 4.0);
        // Partial overlap: area shared.
        let part = sq(2.0, 2.0, 6.0, 6.0);
        assert!(share_area(&big, &part, false) && share_area(&big, &part, true));
        // Side by side along a whole edge, or a stretch of one: no area.
        let beside = sq(4.0, 0.0, 6.0, 4.0);
        assert!(!share_area(&big, &beside, false), "beside");
        assert!(!share_area(&big, &beside, true), "beside, a_in_b");
        assert!(overlap(&big, &beside, true), "overlap counts the run");
        let stretch = sq(4.0, 1.0, 6.0, 2.0);
        assert!(!share_area(&big, &stretch, true), "stretch");
        assert!(!share_area(&stretch, &big, true), "stretch, swapped");
        // A triangle filling the notch of an L, edges along the L's.
        let l = z1(&[
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 1.0),
            (1.0, 1.0),
            (1.0, 2.0),
            (0.0, 2.0),
        ]);
        let notch = z1(&[(1.0, 1.0), (2.0, 1.0), (1.0, 2.0)]);
        assert!(!share_area(&l, &notch, true), "notch");
        assert!(!share_area(&notch, &l, true), "notch, swapped");
        // Touching at a vertex, or a vertex on an edge: contact only.
        assert!(!share_area(&big, &sq(4.0, 4.0, 6.0, 6.0), true), "corner");
        assert!(
            !share_area(&big, &z1(&[(4.0, 1.0), (6.0, 0.0), (6.0, 2.0)]), true),
            "tip on edge"
        );
        // Apart.
        assert!(!share_area(&big, &sq(5.0, 5.0, 6.0, 6.0), true), "apart");
        // One outline traced twice, either winding, either order.
        assert!(share_area(&big, &big.clone(), false), "identical");
        assert!(
            share_area(&big, &rev(big.clone()), false),
            "identical reversed"
        );
        let with_mid = z1(&[(0.0, 0.0), (2.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        assert!(
            share_area(&big, &with_mid, false),
            "same outline, extra vertex"
        );
        assert!(
            share_area(&with_mid, &big, false),
            "same outline, extra vertex, swapped"
        );
        // One inside the other: area is shared, but only a_in_b says so.
        let small = sq(1.0, 1.0, 2.0, 2.0);
        assert!(share_area(&small, &big, true), "inside, a_in_b");
        assert!(!share_area(&small, &big, false), "inside");
        assert!(share_area(&big, &small, false), "holding the other");
        // Inside, sharing an edge stretch with the outer.
        let flush = sq(0.0, 0.0, 2.0, 2.0);
        assert!(share_area(&flush, &big, true), "flush inside, a_in_b");
        assert!(!share_area(&flush, &big, false), "flush inside");
        assert!(share_area(&big, &flush, false), "holding a flush one");
    }

    /// A star-shaped integer polygon about `(cx, cy)`: four arms on the axes
    /// plus extra vertices, sorted by angle. Returns its CCW ring and a fan
    /// of CCW triangles that tile it.
    fn star(arms: [i32; 4], extra: &[(i32, i32)], c: (i32, i32)) -> (Vec<P2>, Vec<Vec<P2>>) {
        let mut v: Vec<(i32, i32)> = vec![(arms[0], 0), (0, arms[1]), (-arms[2], 0), (0, -arms[3])];
        v.extend(extra.iter().copied().filter(|&p| p != (0, 0)));
        let half = |p: (i32, i32)| {
            if p.1 > 0 || (p.1 == 0 && p.0 > 0) {
                0
            } else {
                1
            }
        };
        let cmp = |a: (i32, i32), b: (i32, i32)| {
            half(a).cmp(&half(b)).then_with(|| {
                let x = a.0 * b.1 - a.1 * b.0;
                0.cmp(&x)
            })
        };
        v.sort_by(|&a, &b| cmp(a, b));
        v.dedup_by(|b, a| cmp(*a, *b).is_eq());
        let at = |p: (i32, i32)| ((p.0 + c.0) as f64, (p.1 + c.1) as f64);
        let ring: Vec<P2> = v.iter().map(|&p| at(p)).collect();
        let o = at((0, 0));
        let tris = (0..v.len())
            .map(|i| vec![o, ring[i], ring[(i + 1) % v.len()]])
            .collect();
        (ring, tris)
    }

    /// Fixed frames: (origin, u, v, normal); the plane is origin + x u + y v.
    fn frames() -> Vec<(Point3, Vec3, Vec3, Vec3)> {
        let p = Point3::new;
        let w = Vec3::new;
        vec![
            (
                p(0.0, 0.0, 1.0),
                w(1.0, 0.0, 0.0),
                w(0.0, 1.0, 0.0),
                w(0.0, 0.0, 1.0),
            ),
            (
                p(1.0, 0.0, 0.0),
                w(0.0, 1.0, 0.0),
                w(0.0, 0.0, 1.0),
                w(1.0, 0.0, 0.0),
            ),
            (
                p(0.0, 0.0, 0.0),
                w(0.6, 0.8, 0.0),
                w(-0.8, 0.6, 0.0),
                w(0.0, 0.0, 1.0),
            ),
            (
                p(0.0, 2.0, 0.0),
                w(1.0, 0.0, 0.0),
                w(0.0, 0.6, 0.8),
                w(0.0, -0.8, 0.6),
            ),
            (
                p(0.5, 0.25, 1.0),
                w(2.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0),
                w(-2.0 / 3.0, 2.0 / 3.0, 1.0 / 3.0),
                w(-1.0 / 3.0, -2.0 / 3.0, 2.0 / 3.0),
            ),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]

        /// Non-convex (star-shaped) rings with collinear vertices, in
        /// rotated and tilted planes, against an exact fan-triangle area
        /// oracle: overlap and share-area, both `a_in_b` values.
        #[test]
        fn coplanar_meet_matches_star_oracle(
            arms_a in prop::array::uniform4(1i32..=4),
            arms_b in prop::array::uniform4(1i32..=4),
            extra_a in prop::collection::vec((-4i32..=4, -4i32..=4), 0..=4),
            extra_b in prop::collection::vec((-4i32..=4, -4i32..=4), 0..=4),
            ca in (-2i32..=2, -2i32..=2),
            cb in (-2i32..=2, -2i32..=2),
            flip_a in any::<bool>(),
            flip_b in any::<bool>(),
            frame in 0usize..5,
        ) {
            let (ra, ta) = star(arms_a, &extra_a, ca);
            let (rb, tb) = star(arms_b, &extra_b, cb);
            let (aa, ab) = (area2(&ra), area2(&rb));
            prop_assume!(aa > 1e-9 && ab > 1e-9);
            let mut area = 0.0;
            for x in &ta {
                for y in &tb {
                    area += area2(&clip(x, y));
                }
            }
            let shared = shared_stretch(&ra, &rb);
            let a_in = (area - aa).abs() < 1e-9;
            let b_in = (area - ab).abs() < 1e-9;
            let (o, u, v, n) = frames()[frame];
            let to3 = |r: &[P2], f: bool| {
                let mut out: Vec<Point3> = r.iter().map(|&(x, y)| o + u * x + v * y).collect();
                if f { out.reverse(); }
                out
            };
            let (a3, b3) = (to3(&ra, flip_a), to3(&rb, flip_b));
            let w = crate::tol::POINT_MERGE;
            let ctx = format!("area={area} shared={shared} a_in={a_in} b_in={b_in} a={ra:?} b={rb:?} frame={frame}");
            let overlap_true = area > 1e-9 || shared;
            let overlap_false = (area > 1e-9 && !a_in) || shared || (a_in && b_in);
            prop_assert_eq!(coplanar_polygons_overlap(&a3, &b3, n, w, true), overlap_true, "overlap true {}", ctx);
            prop_assert_eq!(coplanar_polygons_overlap(&a3, &b3, n, w, false), overlap_false, "overlap false {}", ctx);
            let share_true = area > 1e-9;
            let share_false = area > 1e-9 && (!a_in || b_in);
            prop_assert_eq!(coplanar_polygons_share_area(&a3, &b3, n, w, true), share_true, "share true {}", ctx);
            prop_assert_eq!(coplanar_polygons_share_area(&a3, &b3, n, w, false), share_false, "share false {}", ctx);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]

        #[test]
        fn coplanar_overlap_matches_convex_oracle(
            pa in prop::collection::vec((-4i32..=4, -4i32..=4), 3..=6),
            pb in prop::collection::vec((-4i32..=4, -4i32..=4), 3..=6),
            flip_a in any::<bool>(),
            flip_b in any::<bool>(),
        ) {
            let ha = hull(&pa);
            let hb = hull(&pb);
            prop_assume!(ha.len() >= 3 && hb.len() >= 3);
            prop_assume!(area2(&ha) > 1e-9 && area2(&hb) > 1e-9);
            // ha, hb are CCW here.
            let area = area2(&clip(&ha, &hb));
            let shared = shared_stretch(&ha, &hb);
            let contained = ha.iter().all(|&v| {
                (0..hb.len()).all(|i| cross2(hb[i], hb[(i + 1) % hb.len()], v) >= 0.0)
            });
            let to3 = |h: &[P2], f: bool| {
                let mut v: Vec<Point3> = h.iter().map(|&(x, y)| Point3::new(x, y, 1.0)).collect();
                if f { v.reverse(); }
                v
            };
            let a3 = to3(&ha, flip_a);
            let b3 = to3(&hb, flip_b);
            let want_true = area > 1e-9 || shared;
            let want_false = (area > 1e-9 && !contained) || shared;
            prop_assert_eq!(
                overlap(&a3, &b3, true), want_true,
                "a_in_b=true area={} shared={} a={:?} b={:?}", area, shared, ha, hb
            );
            prop_assert_eq!(
                overlap(&a3, &b3, false), want_false,
                "a_in_b=false area={} shared={} contained={} a={:?} b={:?}", area, shared, contained, ha, hb
            );
        }
    }
}

#[cfg(test)]
mod ring_index_tests {
    use super::*;
    use proptest::prelude::*;

    /// A coordinate on a coarse lattice, so loops share vertices, touch,
    /// run along each other and lie collinear often, nudged now and then
    /// by just under or over the touch tolerance or the import graze.
    fn coord(steps: i32) -> impl Strategy<Value = f64> {
        let nudge = prop_oneof![
            6 => Just(0.0),
            1 => prop_oneof![
                Just(0.5e-9),
                Just(-0.5e-9),
                Just(0.99e-9),
                Just(-1.01e-9),
                Just(1.5e-9),
                Just(0.99e-3),
                Just(-1.01e-3),
                Just(0.5e-3),
            ],
        ];
        (-steps..=steps, nudge).prop_map(|(i, e)| f64::from(i) * 0.25 + e)
    }

    /// Off-plane offsets: none, or within the import planarity tolerance.
    fn lift() -> impl Strategy<Value = f64> {
        prop_oneof![4 => Just(0.0), 1 => -1e-3..1e-3f64]
    }

    fn loop2(
        steps: i32,
        len: std::ops::Range<usize>,
    ) -> impl Strategy<Value = Vec<(f64, f64, f64)>> {
        prop::collection::vec((coord(steps), coord(steps), lift()), len)
    }

    /// A plane frame `(origin, u, v, normal)`: axis-aligned, or tilted so
    /// the grid's projection and the ray's axes differ from the loops' own.
    fn frame(which: u8, far: bool) -> (Point3, Vec3, Vec3, Vec3) {
        let origin = if far {
            Point3::new(1000.0, -2000.0, 500.0)
        } else {
            Point3::ORIGIN
        };
        let n = match which {
            0 => Vec3::new(0.0, 0.0, 1.0),
            1 => Vec3::new(1.0, 2.0, 3.0).normalized().unwrap(),
            _ => Vec3::new(3.0, -1.0, 0.5).normalized().unwrap(),
        };
        let (u, v) = plane_axes(n);
        (origin, u, v, n)
    }

    fn place(pts: &[(f64, f64, f64)], f: &(Point3, Vec3, Vec3, Vec3)) -> Vec<Point3> {
        pts.iter()
            .map(|&(x, y, z)| f.0 + f.1 * x + f.2 * y + f.3 * z)
            .collect()
    }

    fn on_ring_direct(p: Point3, ring: &[Point3]) -> bool {
        let n = ring.len();
        (0..n).any(|k| point_near_segment(p, ring[k], ring[(k + 1) % n], tol::POINT_MERGE))
    }

    /// Holds both the index [`RingIndex::new`] builds (the direct scan for
    /// short rings) and the grid it would build without that shortcut to
    /// the direct routines.
    fn check(outer: &[Point3], hole: &[Point3], n: Vec3, graze: f64, allow: bool) {
        check_index(
            &RingIndex::new(outer, n, graze),
            outer,
            hole,
            n,
            graze,
            allow,
        );
        check_index(
            &RingIndex::indexed(outer, n, graze),
            outer,
            hole,
            n,
            graze,
            allow,
        );
    }

    fn check_index(
        index: &RingIndex,
        outer: &[Point3],
        hole: &[Point3],
        n: Vec3,
        graze: f64,
        allow: bool,
    ) {
        assert_eq!(
            index.hole_leaves(hole, graze, allow),
            hole_leaves_outer(outer, hole, n, graze, allow),
            "hole_leaves: outer {outer:?} hole {hole:?} graze {graze} allow {allow}"
        );
        let nh = hole.len();
        for i in 0..nh {
            let (a, b) = (hole[i], hole[(i + 1) % nh]);
            for p in [a, a + (b - a) * 0.5, a + (b - a) * 0.25] {
                assert_eq!(
                    index.inside(p),
                    point_inside_polygon(p, outer, n),
                    "inside {p:?} of {outer:?}"
                );
                assert_eq!(
                    index.on_ring(p),
                    on_ring_direct(p, outer),
                    "on_ring {p:?} of {outer:?}"
                );
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]

        /// The indexed checks give the direct scan's verdict on small
        /// lattice loops in every frame, touching and collinear cases and
        /// tolerance-edge nudges included.
        #[test]
        fn indexed_hole_checks_match_the_direct_scan(
            outer in loop2(4, 3..12),
            hole in loop2(4, 3..9),
            which in 0u8..3,
            far in any::<bool>(),
            graze in prop_oneof![Just(tol::POINT_MERGE), Just(1e-3)],
            allow in any::<bool>(),
        ) {
            let f = frame(which, far);
            check(&place(&outer, &f), &place(&hole, &f), f.3, graze, allow);
        }

        /// The same on longer loops, where the grid has many cells and
        /// most edges are filtered out.
        #[test]
        fn indexed_hole_checks_match_on_long_loops(
            outer in loop2(12, 20..80),
            hole in loop2(12, 3..30),
            which in 0u8..3,
            graze in prop_oneof![Just(tol::POINT_MERGE), Just(1e-3)],
            allow in any::<bool>(),
        ) {
            let f = frame(which, false);
            check(&place(&outer, &f), &place(&hole, &f), f.3, graze, allow);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1500))]

        /// The same at scales where edge lengths, their squares or the
        /// ring's extent overflow to infinity, or where rounding swamps
        /// the tolerances: the index either narrows exactly or falls
        /// back to scanning every edge.
        #[test]
        fn indexed_hole_checks_match_at_extreme_scales(
            outer in loop2(4, 3..12),
            hole in loop2(4, 3..9),
            which in 0u8..3,
            scale in prop_oneof![
                Just(1e100),
                Just(1e154),
                Just(1.4e154),
                Just(1e200),
                Just(1e300),
                Just(1e307),
            ],
            graze in prop_oneof![Just(tol::POINT_MERGE), Just(1e-3)],
            allow in any::<bool>(),
        ) {
            let f = frame(which, false);
            let big = |pts: &[(f64, f64, f64)]| -> Vec<Point3> {
                place(pts, &f).into_iter().map(|p| Point3::new(p.x * scale, p.y * scale, p.z * scale)).collect()
            };
            check(&big(&outer), &big(&hole), f.3, graze, allow);
        }
    }

    /// Valid faces: a fine circle with a hole that touches it, a hole
    /// running along its edge, and a hole with a vertex on it.
    #[test]
    fn indexed_hole_checks_match_on_circles() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let circle = |r: f64, n: usize, x0: f64| -> Vec<Point3> {
            (0..n)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n as f64;
                    Point3::new(x0 + r * crate::trig::cos(t), r * crate::trig::sin(t), 0.0)
                })
                .collect()
        };
        let outer = circle(10.0, 2000, 0.0);
        for graze in [tol::POINT_MERGE, 1e-3] {
            for allow in [false, true] {
                check(&outer, &circle(5.0, 700, 0.0), up, graze, allow);
                check(&outer, &circle(5.0, 700, 5.0), up, graze, allow);
                check(&outer, &circle(5.0, 700, 5.0 + 1e-10), up, graze, allow);
                check(&outer, &circle(5.0, 700, 6.0), up, graze, allow);
                check(&outer, &circle(30.0, 50, 0.0), up, graze, allow);
                let mut along = outer[..40].to_vec();
                along.push(Point3::new(5.0, 0.0, 0.0));
                check(&outer, &along, up, graze, allow);
            }
        }
    }

    /// The grid never holds more than a fixed multiple of the ring's
    /// vertex count, however long its edges: a comb whose teeth span the
    /// whole ring would otherwise put every tooth in a row of cells.
    #[test]
    fn the_grid_holds_entries_linear_in_the_ring() {
        const K: usize = 10_000;
        let up = Vec3::new(0.0, 0.0, 1.0);
        let mut ring = Vec::with_capacity(4 * K);
        for i in 0..K {
            let x = 2.0 * i as f64;
            ring.push(Point3::new(x, 0.0, 0.0));
            ring.push(Point3::new(x, K as f64, 0.0));
            ring.push(Point3::new(x + 1.0, K as f64, 0.0));
            ring.push(Point3::new(x + 1.0, 1.0, 0.0));
        }
        ring.push(Point3::new(2.0 * K as f64, 0.0, 0.0));
        ring.push(Point3::new(2.0 * K as f64, -1.0, 0.0));
        ring.push(Point3::new(0.0, -1.0, 0.0));
        let n = ring.len();
        let index = RingIndex::new(&ring, up, 1e-3);
        assert!(
            index.registrations() <= 16 * n + 256,
            "{} grid entries for {n} edges",
            index.registrations()
        );
        let hole = [
            Point3::new(0.25, 0.25, 0.0),
            Point3::new(0.75, 0.25, 0.0),
            Point3::new(0.5, 0.75, 0.0),
        ];
        assert_eq!(
            index.hole_leaves(&hole, 1e-3, false),
            hole_leaves_outer(&ring, &hole, up, 1e-3, false)
        );
    }

    /// A ring whose edges are too long for their squared length to be a
    /// finite number is indexed in bounded time and answers as the direct
    /// scan does. Run on a worker with a deadline, so a regression fails
    /// rather than stalls the suite.
    #[test]
    fn rings_with_overflowing_edge_lengths_are_indexed_promptly() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let up = Vec3::new(0.0, 0.0, 1.0);
            for w in [1e154, 1.4e154, 3e154, 1e300, f64::MAX] {
                let outer = vec![
                    Point3::new(0.0, 0.0, 0.0),
                    Point3::new(w, 0.0, 0.0),
                    Point3::new(w, 0.1, 0.0),
                    Point3::new(0.0, 0.1, 0.0),
                ];
                let hole = vec![
                    Point3::new(1.0, 0.02, 0.0),
                    Point3::new(1.0, 0.08, 0.0),
                    Point3::new(2.0, 0.05, 0.0),
                ];
                for graze in [tol::POINT_MERGE, 1e-3] {
                    check(&outer, &hole, up, graze, false);
                }
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .expect("indexing rings with huge edges finished in time");
    }

    /// A ring whose vertices crowd into one corner of its extent puts
    /// nearly every edge in one grid cell. A query there may read no more
    /// edge entries than the direct scan, which reads every edge once.
    #[test]
    fn a_clustered_ring_costs_no_more_than_the_direct_scan() {
        const N: usize = 2004;
        const M: usize = 400;
        let up = Vec3::new(0.0, 0.0, 1.0);
        let mut outer = vec![
            Point3::new(-1000.0, -1000.0, 0.0),
            Point3::new(1000.0, -1000.0, 0.0),
            Point3::new(1000.0, 1000.0, 0.0),
        ];
        // A zigzag of N - 4 vertices inside a 1 mm box at the origin.
        for i in 0..N - 4 {
            let x = -0.5e-3 + 1e-3 * i as f64 / (N - 5) as f64;
            let y = if i % 2 == 0 { 0.5e-3 } else { 0.45e-3 };
            outer.push(Point3::new(x, y, 0.0));
        }
        outer.push(Point3::new(-1000.0, 1000.0, 0.0));
        assert_eq!(outer.len(), N);
        // A hole of M short edges in the same box.
        let hole: Vec<Point3> = (0..M)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / M as f64;
                Point3::new(
                    0.3e-3 * crate::trig::cos(t),
                    0.3e-3 * crate::trig::sin(t),
                    0.0,
                )
            })
            .collect();
        for graze in [tol::POINT_MERGE, 1e-3] {
            for allow in [false, true] {
                let index = RingIndex::new(&outer, up, graze);
                assert_eq!(
                    index.hole_leaves(&hole, graze, allow),
                    hole_leaves_outer(&outer, &hole, up, graze, allow)
                );
                let (probes, queries) = (index.probes.get(), index.queries.get());
                assert!(queries > 0);
                assert!(
                    probes <= queries * N,
                    "{probes} edge entries read over {queries} queries of a {N}-edge ring"
                );
            }
        }
    }

    /// Around the small-ring threshold, the shortcut and the grid agree with
    /// the direct scan on holes that sit inside, touch, run along and leave
    /// a fine circle.
    #[test]
    fn rings_around_the_small_ring_threshold_match_the_direct_scan() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let circle = |r: f64, n: usize, x0: f64| -> Vec<Point3> {
            (0..n)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n as f64;
                    Point3::new(x0 + r * crate::trig::cos(t), r * crate::trig::sin(t), 0.0)
                })
                .collect()
        };
        for n in [SMALL_RING - 2, SMALL_RING - 1, SMALL_RING, SMALL_RING + 1] {
            let outer = circle(10.0, n, 0.0);
            assert_eq!(RingIndex::new(&outer, up, 1e-3).direct, n < SMALL_RING);
            assert!(!RingIndex::indexed(&outer, up, 1e-3).direct);
            let mut along = outer[..n / 2].to_vec();
            along.push(Point3::ORIGIN);
            let holes = [
                circle(5.0, 7, 0.0),
                circle(5.0, 9, 4.0),
                circle(5.0, 9, 5.0),
                circle(3.0, 5, 12.0),
                outer.clone(),
                along,
            ];
            for hole in &holes {
                for graze in [tol::POINT_MERGE, 1e-3] {
                    for allow in [false, true] {
                        check(&outer, hole, up, graze, allow);
                    }
                }
            }
        }
    }

    /// A face of 100 000 outer and 100 000 hole vertices is checked in a
    /// moment.
    #[test]
    fn a_long_hole_is_checked_in_near_linear_time() {
        const N: usize = 100_000;
        let up = Vec3::new(0.0, 0.0, 1.0);
        let ring = |r: f64| -> Vec<Point3> {
            (0..N)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / N as f64;
                    Point3::new(r * crate::trig::cos(t), r * crate::trig::sin(t), 0.0)
                })
                .collect()
        };
        let (outer, hole) = (ring(10.0), ring(5.0));
        let start = std::time::Instant::now();
        let index = RingIndex::new(&outer, up, 1e-3);
        assert!(!index.hole_leaves(&hole, 1e-3, true));
        assert!(hole.iter().all(|&p| index.inside(p)));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}
