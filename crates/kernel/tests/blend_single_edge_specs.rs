//! Executable specs for a blend on one straight edge at the base of a boss.
//!
//! The edge is concave and open: it ends at a convex corner vertex where the
//! boss's next wall meets the plate. The blend runs into that wall's plane,
//! which grows a flat ear with the blend's cross-section, and the corner
//! vertex goes, leaving the wall's base edge one longer straight edge.
//!
//! The expected volume is that of the section swept between the two end
//! planes: the section's area times the distance between the planes measured
//! at the section's centroid (the edge's length where the walls are
//! upright). The helpers are checked against blends of the same kind that
//! need no ear to be cut (the `reference_*` specs on an L-shaped prism).
//!
//! Two neighbors of these specs live elsewhere: `concave_inner_edge_fillet`
//! (an open concave chain whose end faces hold both rail ends) and
//! `an_equal_radius_tee_refuses_naming_where_its_walls_run_flush`.
//!
//! Lengths are meters.

use crate::common;
use kernel::trig;

use common::curves::*;
use kernel::{
    BlendError, BlendKind, BlendProfile, BlendPush, BlendSpec, BlendStops, BooleanOp, Convexity,
    CornerStyle, Document, EdgeId, EdgeSmoothness, FaceId, KernelOp, LimitFeature, Object,
    ObjectId, Plane, Point3, PushSite, RadiusHandle, Transform, Vec3,
};

// ------------------------------------------------------------- numbers

const MM: f64 = 1e-3;
/// The boss's base edge, and the reference prism's inner edge.
const LEN: f64 = 20.0 * MM;
const SIZES: [f64; 4] = [0.2 * MM, 0.5 * MM, 1.0 * MM, 3.0 * MM];
const SCALES: [f64; 3] = [1.0, 0.97, 0.85];

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn zdir() -> Vec3 {
    Vec3::new(0.0, 0.0, 1.0)
}

// ------------------------------------------------------------ profiles

fn round(r: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: r,
        segments: 6,
    }
}

fn chamfer(a: f64, b: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: a,
        setback_b: b,
    }
}

fn bundled(id: &str, width: f64) -> BlendProfile {
    let shape = kernel::bundled_profiles()
        .iter()
        .find(|b| b.0 == id)
        .expect("a bundled profile")
        .2;
    BlendProfile::Custom {
        shape: shape(),
        width,
        arc_segments: 4,
    }
}

fn spec(edges: Vec<EdgeId>, profile: BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// What is asked of one edge, apart from which edge.
#[derive(Clone, Debug)]
struct Ask {
    profile: BlendProfile,
    stops: Option<(f64, f64)>,
    /// Radius at the chain's start and at its end.
    taper: Option<(f64, f64)>,
}

impl Ask {
    fn plain(profile: BlendProfile) -> Ask {
        Ask {
            profile,
            stops: None,
            taper: None,
        }
    }

    fn tapered(r0: f64, r1: f64) -> Ask {
        Ask {
            profile: round(r0),
            stops: None,
            taper: Some((r0, r1)),
        }
    }

    fn stopped(r: f64, start: f64, end: f64) -> Ask {
        Ask {
            profile: round(r),
            stops: Some((start, end)),
            taper: None,
        }
    }

    /// The spec on `edge`; side A (a chamfer's first setback, a profile's
    /// width) is the face `primary`.
    fn spec(&self, edge: EdgeId, primary: FaceId) -> BlendSpec {
        let mut s = spec(vec![edge], self.profile.clone());
        s.primary = Some(primary);
        s.stops = self.stops.map(|(start, end)| BlendStops { start, end });
        if let Some((r0, r1)) = self.taper {
            s.handles = vec![
                RadiusHandle {
                    at: 0.0,
                    radius: r0,
                },
                RadiusHandle {
                    at: LEN,
                    radius: r1,
                },
            ];
        }
        s
    }

    /// The same ask with every cross-section size times `k`.
    fn scaled(&self, k: f64) -> Ask {
        Ask {
            profile: self.profile.scaled(k),
            stops: self.stops,
            taper: self.taper.map(|(a, b)| (a * k, b * k)),
        }
    }

    /// The same ask measured from the edge's other end.
    fn reversed(&self) -> Ask {
        Ask {
            profile: match self.taper {
                Some((_, r1)) => round(r1),
                None => self.profile.clone(),
            },
            stops: self.stops.map(|(a, b)| (b, a)),
            taper: self.taper.map(|(a, b)| (b, a)),
        }
    }

    fn is_round(&self) -> bool {
        matches!(self.profile, BlendProfile::Round { .. })
    }
}

// ------------------------------------------------------------ fixtures

/// A concave edge between two vertices, the face on side A (the plate) and
/// side B (the boss wall), and the two walls it ends at.
#[derive(Clone, Copy)]
struct Site {
    /// The edge's ends.
    v: [Point3; 2],
    a: Plane,
    b: Plane,
    /// The end face's plane at each end of the edge.
    end: [Plane; 2],
}

fn faces_on(obj: &Object, plane: &Plane) -> Vec<FaceId> {
    obj.faces()
        .iter()
        .filter(|(_, f)| {
            f.blend.is_none()
                && f.plane.normal().approx_eq(plane.normal(), 1e-9)
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|p| plane.signed_distance(p).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .collect()
}

fn face_on(obj: &Object, plane: &Plane, what: &str) -> FaceId {
    let hits = faces_on(obj, plane);
    assert_eq!(hits.len(), 1, "exactly one face on {what}'s plane");
    hits[0]
}

fn has_point(obj: &Object, face: FaceId, p: Point3) -> bool {
    obj.loop_positions(obj.faces()[face].outer_loop)
        .any(|q| q.approx_eq(p, 1e-9))
}

/// The site of the edge from `v0` to `v1` of `obj`, `v0` first; side A is the
/// face beside it whose outward normal is `plate_normal`.
fn site_of(obj: &Object, v0: Point3, v1: Point3, plate_normal: Vec3) -> (Site, EdgeId) {
    let edge = edge_between(obj, v0, v1);
    let (f, g) = obj.edge_faces_for_test(edge).unwrap();
    let is_plate = |x: FaceId| obj.faces()[x].plane.normal().approx_eq(plate_normal, 1e-9);
    let (a, b) = if is_plate(f) { (f, g) } else { (g, f) };
    assert!(is_plate(a), "one side of the edge is the plate");
    let end = [v0, v1].map(|v| {
        let hits: Vec<Plane> = obj
            .faces()
            .iter()
            .filter(|&(id, _)| id != a && id != b && has_point(obj, id, v))
            .map(|(_, f)| f.plane)
            .collect();
        assert_eq!(hits.len(), 1, "one end face at {v:?}");
        hits[0]
    });
    let site = Site {
        v: [v0, v1],
        a: obj.faces()[a].plane,
        b: obj.faces()[b].plane,
        end,
    };
    (site, edge)
}

impl Site {
    /// The edge in `obj` where it still stands as first found.
    fn edge(&self, obj: &Object) -> EdgeId {
        edge_between(obj, self.v[0], self.v[1])
    }

    fn spec(&self, obj: &Object, ask: &Ask) -> BlendSpec {
        ask.spec(self.edge(obj), face_on(obj, &self.a, "side A"))
    }
}

/// A 60 mm square plate 4 mm thick and a 20 mm square boss standing 5 mm
/// above it, the boss's top ring `k` times the size of its foot (on the
/// plate's top), built by lofting each and joining them.
fn lofted_boss(k: f64) -> Object {
    use kernel::loft::{LoftProfile, LoftSpec};
    let ring = |half: f64, z: f64| LoftProfile {
        points: vec![
            mm(-half, -half, z),
            mm(half, -half, z),
            mm(half, half, z),
            mm(-half, half, z),
        ],
        curves: Vec::new(),
        smooth: Vec::new(),
        through: Vec::new(),
        start_offset: 0,
    };
    let loft = |a: LoftProfile, b: LoftProfile| {
        Object::from_loft(&LoftSpec {
            profiles: vec![a, b],
            apex: None,
            rails: Vec::new(),
            stations: None,
        })
        .unwrap()
    };
    let plate = loft(ring(30.0, 0.0), ring(30.0, 4.0));
    let boss = loft(ring(10.0 * foot_scale(k), 2.0), ring(10.0 * k, 9.0));
    join(&plate, &boss)
}

/// The scale of the boss's ring 2 mm below the plate's top, so that the
/// ring on the plate's top is the full size.
fn foot_scale(k: f64) -> f64 {
    1.0 + (1.0 - k) * 2.0 / 5.0
}

/// A box (its top ring `top` times its bottom ring's half width `half`),
/// built from its eight corners.
fn box_ring(half: f64, bottom: f64, top: f64, z0: f64, z1: f64) -> Object {
    let at = |k: f64, z: f64| {
        let h = half * k;
        [mm(-h, -h, z), mm(h, -h, z), mm(h, h, z), mm(-h, h, z)]
    };
    let points: Vec<Point3> = at(bottom, z0).into_iter().chain(at(top, z1)).collect();
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    convex_solid(&points, &faces)
}

/// [`lofted_boss`]'s shape built as two drawn boxes.
fn drawn_boss(k: f64) -> Object {
    join(
        &box_ring(30.0, 1.0, 1.0, 0.0, 4.0),
        &box_ring(10.0, foot_scale(k), k, 2.0, 9.0),
    )
}

fn join(a: &Object, b: &Object) -> Object {
    Object::boolean(BooleanOp::Union, a, b, &Transform::IDENTITY).unwrap()
}

/// The boss's base edge on its wall toward -y.
fn boss_site(obj: &Object) -> Site {
    site_of(obj, mm(-10.0, -10.0, 4.0), mm(10.0, -10.0, 4.0), zdir()).0
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Build {
    Loft,
    Drawn,
}

const BUILDS: [Build; 2] = [Build::Loft, Build::Drawn];

fn boss(build: Build, k: f64) -> (Object, Site) {
    let obj = match build {
        Build::Loft => lofted_boss(k),
        Build::Drawn => drawn_boss(k),
    };
    assert_valid_solid(&obj);
    let site = boss_site(&obj);
    (obj, site)
}

/// An L-shaped prism 20 mm tall, 40 mm along each outer side: its inner
/// vertical edge is concave, 20 mm long, between two faces square to each
/// other, and ends in faces that hold both rail ends.
fn l_prism() -> (Object, Site) {
    let obj = prism(
        &[
            (0.0, 0.0),
            (40.0 * MM, 0.0),
            (40.0 * MM, 20.0 * MM),
            (20.0 * MM, 20.0 * MM),
            (20.0 * MM, 40.0 * MM),
            (0.0, 40.0 * MM),
        ],
        LEN,
    );
    let (site, _) = site_of(
        &obj,
        mm(20.0, 20.0, 0.0),
        mm(20.0, 20.0, 20.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    (obj, site)
}

// ------------------------------------------------------ expected shape

/// The blend's cross-section at one end of the edge, as points `(s, t)`:
/// distances along the two in-face directions leaving the corner, `s` on
/// side A. Returns the in-section directions and the polygon.
struct Section {
    corner: Point3,
    along: Vec3,
    u: Vec3,
    w: Vec3,
    /// The region between the corner and the profile, corner first, the
    /// side-A rail point second and the side-B rail point last.
    points: Vec<Point3>,
}

/// 1 for a concave edge, -1 for a convex one: the sense of the material a
/// blend of the site's edge adds.
fn sense(before: &Object, site: &Site) -> f64 {
    match before.edge_convexity(site.edge(before)) {
        Some(Convexity::Concave) => 1.0,
        Some(Convexity::Convex) => -1.0,
        None => panic!("the site's edge is not sharp"),
    }
}

fn section(before: &Object, site: &Site, ask: &Ask) -> Section {
    let corner = site.v[0];
    let along = (site.v[1] - site.v[0]).normalized().unwrap();
    // The direction in one face leaving the edge: square to the edge, and in
    // front of the other face on a concave edge, behind it on a convex one.
    let sense = sense(before, site);
    let leaving = |own: &Plane, other: &Plane| {
        let d = own.normal().cross(along).normalized().unwrap();
        if d.dot(other.normal()) * sense > 0.0 {
            d
        } else {
            -d
        }
    };
    let u = leaving(&site.a, &site.b);
    let w = leaving(&site.b, &site.a);
    let theta = trig::acos(u.dot(w).clamp(-1.0, 1.0));
    let points = match &ask.profile {
        BlendProfile::Round { radius, segments } => {
            let d = radius / trig::tan(theta / 2.0);
            let bis = (u + w).normalized().unwrap();
            let center = corner + bis * (radius / trig::sin(theta / 2.0));
            let (p0, p1) = (corner + u * d, corner + w * d);
            let (e0, e1) = (p0 - center, p1 - center);
            let sweep = std::f64::consts::PI - theta;
            let mut pts = vec![corner];
            for i in 0..=*segments {
                let f = f64::from(i) / f64::from(*segments);
                pts.push(
                    center
                        + e0 * (trig::sin((1.0 - f) * sweep) / trig::sin(sweep))
                        + e1 * (trig::sin(f * sweep) / trig::sin(sweep)),
                );
            }
            pts
        }
        BlendProfile::Chamfer {
            setback_a,
            setback_b,
        } => vec![corner, corner + u * *setback_a, corner + w * *setback_b],
        BlendProfile::Custom {
            shape,
            width,
            arc_segments,
        } => {
            let mut pts = vec![corner];
            for (uv, _) in shape.sample(*arc_segments).unwrap() {
                pts.push(corner + u * (uv[0] * width) + w * (uv[1] * width));
            }
            pts
        }
        other => panic!("no section for {other:?}"),
    };
    Section {
        corner,
        along,
        u,
        w,
        points,
    }
}

impl Section {
    /// Area and centroid.
    fn area(&self) -> (f64, Point3) {
        let o = self.corner;
        let (mut area, mut c) = (0.0, Vec3::new(0.0, 0.0, 0.0));
        let sense = self.u.cross(self.w).normalized().unwrap();
        for i in 1..self.points.len() - 1 {
            let (a, b) = (self.points[i] - o, self.points[i + 1] - o);
            let s = a.cross(b).dot(sense) / 2.0;
            area += s;
            c = c + (a + b) * (s / 3.0);
        }
        (area.abs(), o + c * (1.0 / area))
    }

    /// Where the line along the edge through `p` crosses `plane`.
    fn onto(&self, p: Point3, plane: &Plane) -> Point3 {
        p - self.along * (plane.signed_distance(p) / plane.normal().dot(self.along))
    }

    fn rail_a(&self) -> Point3 {
        self.points[1]
    }

    fn rail_b(&self) -> Point3 {
        *self.points.last().unwrap()
    }
}

/// The volume added by the section swept from one end plane to the other.
fn swept_volume(sec: &Section, site: &Site) -> f64 {
    let (area, c) = sec.area();
    let length = (sec.onto(c, &site.end[1]) - sec.onto(c, &site.end[0])).dot(sec.along);
    area * length
}

// --------------------------------------------------------- shape checks

fn face_area(obj: &Object, f: FaceId) -> f64 {
    let face = &obj.faces()[f];
    let n = face.plane.normal();
    std::iter::once(face.outer_loop)
        .chain(face.inner_loops.iter().copied())
        .map(|l| {
            let ring: Vec<Point3> = obj.loop_positions(l).collect();
            let o = ring[0];
            (1..ring.len() - 1)
                .map(|i| (ring[i] - o).cross(ring[i + 1] - o).dot(n) / 2.0)
                .sum::<f64>()
        })
        .sum()
}

fn has_vertex(obj: &Object, p: Point3) -> bool {
    obj.vertices()
        .values()
        .any(|v| v.position.approx_eq(p, 1e-9))
}

/// Vertices with just two edges that run straight through them.
fn vertices_on_straight_edges(obj: &Object) -> Vec<Point3> {
    obj.vertices()
        .values()
        .filter_map(|v| {
            let p = v.position;
            let away: Vec<Vec3> = obj
                .edges()
                .keys()
                .filter_map(|e| {
                    let (a, b) = obj.edge_endpoints(e)?;
                    if a.approx_eq(p, 1e-12) {
                        (b - p).normalized().ok()
                    } else if b.approx_eq(p, 1e-12) {
                        (a - p).normalized().ok()
                    } else {
                        None
                    }
                })
                .collect();
            (away.len() == 2 && away[0].dot(away[1]) < -1.0 + 1e-9).then_some(p)
        })
        .collect()
}

/// Normals within this of each other are one tangent surface.
const TANGENT_MAX: f64 = 1e-6;
/// Normals at least this far apart make a crease.
const CREASE_MIN: f64 = 0.0175;
/// Normals this far apart (60 degrees) make a strip's end, not its rail.
const STRIP_END_MIN: f64 = 1.0;

/// What a swept strip facet `strip` should read against the plain face
/// across its rail `edge`, by the facet's lean off that face against the
/// strip's own turn; `None` where the geometry gives no reading.
fn swept_rail_want(
    obj: &Object,
    strip: FaceId,
    wall: FaceId,
    edge: EdgeId,
) -> Option<EdgeSmoothness> {
    if obj.edges()[edge].soft {
        return None;
    }
    let gap = obj.swept_rail_gap(strip, obj.faces()[strip].plane.normal(), edge, wall)?;
    if gap.turn < CREASE_MIN || gap.turn >= STRIP_END_MIN {
        None
    } else if gap.tangent() {
        Some(EdgeSmoothness::Tangent)
    } else if gap.lean >= STRIP_END_MIN {
        Some(EdgeSmoothness::Hard)
    } else {
        None
    }
}

/// Every interior edge that touches a claimed surface or joins two plain
/// faces, read against its geometry: the first that reads wrong.
fn wrong_edge_reading(obj: &Object) -> Option<String> {
    for edge in obj.edges().keys() {
        let e = &obj.edges()[edge];
        let Some((a, b)) = obj.edge_faces_for_test(edge) else {
            continue;
        };
        if e.crease {
            continue;
        }
        let (fa, fb) = (&obj.faces()[a], &obj.faces()[b]);
        let (p, q) = obj.edge_endpoints(edge).unwrap();
        let normal = |f: &kernel::topo::Face, x: Point3| {
            let n = f.plane.normal();
            match f.surface.and_then(|s| s.normal_at(x)) {
                Some(s) if s.dot(n) < 0.0 => -s,
                Some(s) => s,
                None => n,
            }
        };
        let got = obj.edge_smoothness(edge);
        let soft_or = |other| {
            if e.soft { EdgeSmoothness::Seam } else { other }
        };
        // The larger gap between the two true normals at the edge's ends.
        let gap = [p, q]
            .iter()
            .map(|&x| (normal(fa, x) - normal(fb, x)).length())
            .fold(0.0, f64::max);
        // A strip facet square against a face of no blend: the strip's end
        // in its end face (or a rail as sharp as one). A crease the blend
        // made, so no soft mark makes it a seam, claimed face or not, and it
        // needs no turn across the strip to be judged by.
        let strip_end = fa.blend.is_some() != fb.blend.is_some()
            && fa
                .blend
                .or(fb.blend)
                .is_some_and(|t| t.role == kernel::BlendRole::Strip)
            && gap >= STRIP_END_MIN;
        let want = match (fa.surface, fb.surface) {
            (Some(x), Some(y)) if x.same_surface(&y) => Some(EdgeSmoothness::Seam),
            _ if strip_end => Some(EdgeSmoothness::Hard),
            (None, None) => {
                let (strip, wall) = if fa.blend.is_some() { (a, b) } else { (b, a) };
                match obj.faces()[strip].blend {
                    Some(tag)
                        if fa.blend.is_some() != fb.blend.is_some()
                            && tag.kind == BlendKind::Fillet =>
                    {
                        match tag.role {
                            kernel::BlendRole::Strip => swept_rail_want(obj, strip, wall, edge),
                            // The fan a stopped round dies into meets the
                            // faces beside it at an angle: two unclaimed
                            // faces, a crease unless softened.
                            kernel::BlendRole::Runout => {
                                let gap = (fa.plane.normal() - fb.plane.normal()).length();
                                (e.soft || gap >= CREASE_MIN).then(|| soft_or(EdgeSmoothness::Hard))
                            }
                            kernel::BlendRole::Corner => None,
                        }
                    }
                    _ => Some(soft_or(EdgeSmoothness::Hard)),
                }
            }
            _ => {
                let one_blend = fa.blend.zip(fb.blend).is_some_and(|(x, y)| x.id == y.id);
                if e.soft && !one_blend {
                    Some(EdgeSmoothness::Seam)
                } else if gap <= TANGENT_MAX {
                    Some(EdgeSmoothness::Tangent)
                } else if e.soft {
                    Some(EdgeSmoothness::Seam)
                } else if gap >= CREASE_MIN {
                    Some(EdgeSmoothness::Hard)
                } else {
                    None
                }
            }
        };
        if want != Some(got) {
            return Some(format!("edge {p:?} - {q:?} reads {got:?}, wants {want:?}"));
        }
    }
    None
}

/// The readings of the edges where blend faces meet the face on `plane`.
fn rail_readings(obj: &Object, plane: &Plane) -> Vec<EdgeSmoothness> {
    let side = face_on(obj, plane, "a rail side");
    obj.edges()
        .keys()
        .filter(|&e| {
            obj.edge_faces_for_test(e).is_some_and(|(a, b)| {
                (a == side && obj.faces()[b].blend.is_some())
                    || (b == side && obj.faces()[a].blend.is_some())
            })
        })
        .map(|e| obj.edge_smoothness(e))
        .collect()
}

fn assert_rails(obj: &Object, site: &Site, want: EdgeSmoothness, what: &str) {
    for plane in [&site.a, &site.b] {
        let got = rail_readings(obj, plane);
        assert!(!got.is_empty(), "{what}: no rail on a side face");
        assert!(got.iter().all(|&g| g == want), "{what}: rails read {got:?}");
    }
}

/// The end of the blend in the end face at `site.end[i]`: the face grew by
/// the section (shrank, on a convex edge), holds both rail ends, and the
/// corner vertex is gone.
fn assert_ear(before: &Object, after: &Object, site: &Site, sec: &Section, i: usize, what: &str) {
    let plane = &site.end[i];
    let was = face_on(before, plane, "an end face");
    let now = face_on(after, plane, "an end face");
    let n = plane.normal();
    let grown = (face_area(after, now) - face_area(before, was)) * sense(before, site);
    let (area, _) = sec.area();
    let want = area / n.dot(sec.along).abs();
    assert!(
        (grown - want).abs() <= 1e-6 * want,
        "{what}: end {i} grew {grown:e}, the ear is {want:e}"
    );
    for rail in [sec.rail_a(), sec.rail_b()] {
        let at = sec.onto(rail, plane);
        assert!(
            has_point(after, now, at),
            "{what}: end face {i} misses the rail end {at:?}"
        );
    }
    assert!(
        !has_vertex(after, site.v[i]),
        "{what}: the corner vertex {:?} is left",
        site.v[i]
    );
}

/// The other end of the end face's base edge through `v`: the neighbor of
/// `v` in the end face that lies on side A's plane.
fn base_neighbor(before: &Object, site: &Site, i: usize) -> Point3 {
    let v = site.v[i];
    before
        .edges()
        .keys()
        .filter_map(|e| {
            let (a, b) = before.edge_endpoints(e)?;
            let other = if a.approx_eq(v, 1e-12) {
                b
            } else if b.approx_eq(v, 1e-12) {
                a
            } else {
                return None;
            };
            (!other.approx_eq(site.v[1 - i], 1e-12)
                && site.a.signed_distance(other).abs() < 1e-9
                && site.end[i].signed_distance(other).abs() < 1e-9)
                .then_some(other)
        })
        .next()
        .expect("the end face's base edge")
}

/// A boss's single base edge blended: everything the result must be.
fn assert_single_edge(before: &Object, after: &Object, site: &Site, ask: &Ask, what: &str) {
    assert_valid_solid(after);
    let sec = section(before, site, ask);
    for i in 0..2 {
        assert_ear(before, after, site, &sec, i, what);
        // The end face's base edge is one straight edge out to the plate
        // rail's end.
        let far = base_neighbor(before, site, i);
        let rail = sec.onto(sec.rail_a(), &site.end[i]);
        edge_between(after, rail, far);
    }
    // Both rail ends of side B, and the plate rail between the two ends.
    edge_between(
        after,
        sec.onto(sec.rail_a(), &site.end[0]),
        sec.onto(sec.rail_a(), &site.end[1]),
    );
    edge_between(
        after,
        sec.onto(sec.rail_b(), &site.end[0]),
        sec.onto(sec.rail_b(), &site.end[1]),
    );
    let straight = vertices_on_straight_edges(after);
    assert!(
        straight.is_empty(),
        "{what}: vertices on straight edges {straight:?}"
    );
    let added = (signed_volume(after) - signed_volume(before)) * sense(before, site);
    let want = swept_volume(&sec, site);
    assert!(
        (added - want).abs() <= 1e-6 * want,
        "{what}: added {added:e}, wants {want:e}"
    );
    let wrong = wrong_edge_reading(after);
    assert!(wrong.is_none(), "{what}: {}", wrong.unwrap());
    if ask.is_round() {
        assert_rails(after, site, EdgeSmoothness::Tangent, what);
    } else if matches!(ask.profile, BlendProfile::Chamfer { .. }) {
        assert_rails(after, site, EdgeSmoothness::Hard, what);
    }
}

fn blend_boss(build: Build, k: f64, ask: &Ask) -> Result<(Object, Object, Site), String> {
    let (obj, site) = boss(build, k);
    match obj.blend_edges(&site.spec(&obj, ask)) {
        Ok((after, report)) => {
            assert_eq!(report.blends.len(), 1);
            Ok((obj, after, site))
        }
        Err(e) => Err(format!("{build:?} top {k}: {ask:?}: {e:?}")),
    }
}

/// Blends every one of `asks` on every build at every top scale and checks
/// the result; reports every refusal at once.
fn single_edges(builds: &[Build], scales: &[f64], asks: &[Ask]) {
    let mut refused = Vec::new();
    for &build in builds {
        for &k in scales {
            for ask in asks {
                match blend_boss(build, k, ask) {
                    Ok((before, after, site)) => assert_single_edge(
                        &before,
                        &after,
                        &site,
                        ask,
                        &format!("{build:?} top {k} {ask:?}"),
                    ),
                    Err(e) => refused.push(e),
                }
            }
        }
    }
    assert!(
        refused.is_empty(),
        "{} refused:\n{}",
        refused.len(),
        refused.join("\n")
    );
}

// ------------------------------------------- the helpers, on solid ground

/// The helpers' section volume and end checks, on an open concave edge whose
/// end faces hold both rail ends.
fn reference(ask: &Ask) -> (Object, Object, Site) {
    let (obj, site) = l_prism();
    let (after, _) = obj
        .blend_edges(&site.spec(&obj, ask))
        .unwrap_or_else(|e| panic!("{ask:?}: {e:?}"));
    assert_valid_solid(&after);
    (obj, after, site)
}

#[test]
fn reference_section_volumes_and_rails_match_the_l_prism() {
    let asks = [
        Ask::plain(round(1.0 * MM)),
        Ask::plain(round(3.0 * MM)),
        Ask::plain(chamfer(1.0 * MM, 1.0 * MM)),
        Ask::plain(chamfer(1.0 * MM, 0.5 * MM)),
        Ask::plain(chamfer(0.5 * MM, 1.0 * MM)),
        Ask::plain(bundled("builtin:ogee", 1.0 * MM)),
        Ask::plain(bundled("builtin:cavetto", 1.0 * MM)),
    ];
    for ask in &asks {
        let (before, after, site) = reference(ask);
        let sec = section(&before, &site, ask);
        let added = signed_volume(&after) - signed_volume(&before);
        let want = swept_volume(&sec, &site);
        assert!(
            (added - want).abs() <= 1e-6 * want,
            "{ask:?}: {added:e} vs {want:e}"
        );
        for end in &site.end {
            // The end face holds the whole section: it grows by it.
            let was = face_on(&before, end, "an end");
            let now = face_on(&after, end, "an end");
            let grown = face_area(&after, now) - face_area(&before, was);
            assert!((grown - sec.area().0).abs() <= 1e-6 * grown, "{ask:?}");
            for rail in [sec.rail_a(), sec.rail_b()] {
                assert!(has_point(&after, now, sec.onto(rail, end)));
            }
        }
        assert_eq!(wrong_edge_reading(&after), None, "{ask:?}");
        if ask.is_round() {
            assert_rails(&after, &site, EdgeSmoothness::Tangent, "L");
        }
    }
}

#[test]
fn reference_one_millimeter_round_adds_the_stated_volume() {
    let ask = Ask::plain(round(1.0 * MM));
    let (before, after, _) = reference(&ask);
    let added = (signed_volume(&after) - signed_volume(&before)) * 1e9;
    assert!((added - 4.470_857).abs() < 1e-6, "{added} mm^3");
}

/// The whole single-edge check, end faces, volume and all, on an edge that
/// runs out into walls that lean: the convex top edge of a leaning boss,
/// whose end faces lose the section as a base edge's gain it.
#[test]
fn reference_single_edge_checks_pass_on_a_leaning_bosss_top_edge() {
    for build in BUILDS {
        for k in SCALES {
            let (obj, _) = boss(build, k);
            let h = 10.0 * k;
            let (site, _) = site_of(&obj, mm(-h, -h, 9.0), mm(h, -h, 9.0), zdir());
            for ask in [
                Ask::plain(round(1.0 * MM)),
                Ask::plain(chamfer(1.0 * MM, 0.5 * MM)),
            ] {
                let (after, _) = obj
                    .blend_edges(&site.spec(&obj, &ask))
                    .unwrap_or_else(|e| panic!("{build:?} {k} {ask:?}: {e:?}"));
                assert_single_edge(&obj, &after, &site, &ask, &format!("{build:?} top {k}"));
            }
        }
    }
}

/// The edge readings and rail checks on a blend at the boss's foot that
/// already builds: all four base edges in one command.
#[test]
fn reference_all_four_base_edges_read_clean() {
    for build in BUILDS {
        let (obj, site) = boss(build, 1.0);
        let c = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
        let edges = (0..4)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                edge_between(&obj, mm(a.0, a.1, 4.0), mm(b.0, b.1, 4.0))
            })
            .collect();
        let (after, _) = obj.blend_edges(&spec(edges, round(1.0 * MM))).unwrap();
        assert_valid_solid(&after);
        assert!(vertices_on_straight_edges(&after).is_empty());
        assert_eq!(wrong_edge_reading(&after), None);
        assert_rails(&after, &site, EdgeSmoothness::Tangent, "four edges");
        assert!(!has_vertex(&after, site.v[0]) && !has_vertex(&after, site.v[1]));
    }
}

/// The end checks must fail on a result that left the corner alone: here the
/// unblended boss.
#[test]
fn reference_end_checks_reject_an_unblended_boss() {
    let (obj, site) = boss(Build::Drawn, 1.0);
    assert!(has_vertex(&obj, site.v[0]) && has_vertex(&obj, site.v[1]));
    assert!(vertices_on_straight_edges(&obj).is_empty());
    assert_eq!(wrong_edge_reading(&obj), None);
    let sec = section(&obj, &site, &Ask::plain(round(1.0 * MM)));
    assert!((swept_volume(&sec, &site) * 1e9 - 4.470_857).abs() < 1e-6);
    assert!(
        sec.rail_a().approx_eq(mm(-10.0, -11.0, 4.0), 1e-9),
        "{:?}",
        sec.rail_a()
    );
    assert!(
        sec.rail_b().approx_eq(mm(-10.0, -10.0, 5.0), 1e-9),
        "{:?}",
        sec.rail_b()
    );
    assert_eq!(base_neighbor(&obj, &site, 1), mm(10.0, 10.0, 4.0));
}

// ------------------------------------------------------- one base edge

#[test]
fn a_single_base_edge_rounds_on_an_upright_boss() {
    let asks: Vec<Ask> = SIZES.iter().map(|&r| Ask::plain(round(r))).collect();
    single_edges(&BUILDS, &SCALES[..1], &asks);
}

#[test]
fn a_single_base_edge_rounds_on_a_boss_leaning_by_a_little() {
    let asks: Vec<Ask> = SIZES.iter().map(|&r| Ask::plain(round(r))).collect();
    single_edges(&BUILDS, &SCALES[1..2], &asks);
}

#[test]
fn a_single_base_edge_rounds_on_a_boss_leaning_by_much() {
    let asks: Vec<Ask> = SIZES.iter().map(|&r| Ask::plain(round(r))).collect();
    single_edges(&BUILDS, &SCALES[2..], &asks);
}

#[test]
fn a_one_millimeter_round_on_the_upright_boss_adds_the_stated_volume() {
    for build in BUILDS {
        let (before, after, _) =
            blend_boss(build, 1.0, &Ask::plain(round(1.0 * MM))).unwrap_or_else(|e| panic!("{e}"));
        let added = (signed_volume(&after) - signed_volume(&before)) * 1e9;
        assert!((added - 4.470_857).abs() < 1e-6, "{build:?}: {added} mm^3");
        // The next wall's base edge is one 21 mm edge.
        edge_between(&after, mm(10.0, -11.0, 4.0), mm(10.0, 10.0, 4.0));
    }
}

#[test]
fn a_single_base_edge_chamfers() {
    let asks: Vec<Ask> = SIZES.iter().map(|&d| Ask::plain(chamfer(d, d))).collect();
    single_edges(&BUILDS, &SCALES, &asks);
}

#[test]
fn a_single_base_edge_takes_an_asymmetric_chamfer_either_way() {
    single_edges(
        &BUILDS,
        &SCALES,
        &[
            Ask::plain(chamfer(1.0 * MM, 0.5 * MM)),
            Ask::plain(chamfer(0.5 * MM, 1.0 * MM)),
        ],
    );
}

#[test]
fn a_single_base_edge_takes_a_custom_profile() {
    single_edges(
        &BUILDS,
        &SCALES[..1],
        &[
            Ask::plain(bundled("builtin:ogee", 1.0 * MM)),
            Ask::plain(bundled("builtin:cavetto", 1.0 * MM)),
        ],
    );
}

/// The end section, in a plane square to the edge, of a round of 6 facets
/// whose radius changes by `k` per unit of length along a square corner,
/// where the radius there is `r`.
///
/// The balls of such a round envelope a cone, not a cylinder. The ball
/// centered at (r, r, z) touches the cone along the circle
/// (p - c) . (k, k, 1) = -r k, which runs from its foot on one face to its
/// foot on the other; the facets are spanned by the cone's generators, from
/// its apex on the edge line (where the radius is zero) through the points
/// that divide that circle evenly. The section is where those generators
/// cross the end plane.
fn tapered_section(before: &Object, site: &Site, r: f64, k: f64) -> Section {
    let mut sec = section(before, site, &Ask::plain(round(r)));
    assert!(sec.u.dot(sec.w).abs() < 1e-9, "a square corner");
    for end in &site.end {
        assert!(
            end.normal().cross(sec.along).length() < 1e-9,
            "ends square to the edge"
        );
    }
    // In (u, w, along) coordinates from the end of the edge.
    let apex = Vec3::new(0.0, 0.0, -r / k);
    let f = r * k / (1.0 + 2.0 * k * k);
    let center = Vec3::new(r - f * k, r - f * k, -f);
    let radius = r * (1.0 - k * k / (1.0 + 2.0 * k * k)).sqrt();
    let u = (Vec3::new(r, 0.0, 0.0) - center).normalized().unwrap();
    let v = (Vec3::new(0.0, r, 0.0) - center).normalized().unwrap();
    let cos = u.dot(v);
    let phi = trig::acos(cos);
    let w = (v - u * cos).normalized().unwrap();
    let mut points = vec![sec.corner];
    for i in 0..=6 {
        let a = phi * f64::from(i) / 6.0;
        let p = center + (u * trig::cos(a) + w * trig::sin(a)) * radius;
        let q = apex + (p - apex) * (-apex.z / (p.z - apex.z));
        points.push(sec.corner + sec.u * q.x + sec.w * q.y);
    }
    sec.points = points;
    sec
}

/// The cone's end sections, on the L-shaped prism whose end faces already
/// hold both rail ends.
#[test]
fn reference_tapered_end_sections_match_the_l_prism() {
    let ask = Ask::tapered(1.0 * MM, 2.0 * MM);
    let (before, after, site) = reference(&ask);
    let plain = section(&before, &site, &Ask::plain(round(1.0 * MM)));
    let one_first = has_vertex(&after, plain.onto(plain.rail_a(), &site.end[0]));
    let radii = if one_first {
        [1.0 * MM, 2.0 * MM]
    } else {
        [2.0 * MM, 1.0 * MM]
    };
    for (i, r) in radii.into_iter().enumerate() {
        let sec = tapered_section(&before, &site, r, 1.0 * MM / LEN);
        assert_ear(&before, &after, &site, &sec, i, "the L prism tapered");
    }
}

#[test]
fn a_single_base_edge_takes_a_tapered_round() {
    let ask = Ask::tapered(1.0 * MM, 2.0 * MM);
    let mut refused = Vec::new();
    for build in BUILDS {
        let (before, after, site) = match blend_boss(build, 1.0, &ask) {
            Ok(x) => x,
            Err(e) => {
                refused.push(e);
                continue;
            }
        };
        assert_valid_solid(&after);
        // One end of the chain is 1 mm, the other 2 mm.
        let at = |i: usize, r: f64| {
            let sec = section(&before, &site, &Ask::plain(round(r)));
            sec.onto(sec.rail_a(), &site.end[i])
        };
        let one_first = has_vertex(&after, at(0, 1.0 * MM));
        let radii = if one_first {
            [1.0 * MM, 2.0 * MM]
        } else {
            [2.0 * MM, 1.0 * MM]
        };
        for (i, r) in radii.into_iter().enumerate() {
            let sec = tapered_section(&before, &site, r, 1.0 * MM / LEN);
            assert_ear(
                &before,
                &after,
                &site,
                &sec,
                i,
                &format!("{build:?} tapered"),
            );
            edge_between(
                &after,
                sec.onto(sec.rail_a(), &site.end[i]),
                base_neighbor(&before, &site, i),
            );
        }
        assert!(vertices_on_straight_edges(&after).is_empty());
        // The same taper on the same 20 mm square edge, where both ends run
        // out into faces that already hold the section.
        let (l_before, l_after, _) = reference(&ask);
        let want = signed_volume(&l_after) - signed_volume(&l_before);
        let added = signed_volume(&after) - signed_volume(&before);
        assert!((added - want).abs() <= 1e-6 * want, "{added:e} vs {want:e}");
        let wrong = wrong_edge_reading(&after);
        assert!(wrong.is_none(), "{build:?}: {}", wrong.unwrap());
        assert_rails(&after, &site, EdgeSmoothness::Tangent, "tapered");
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// The fan edges of a stopped round read clean where no end needs an ear.
#[test]
fn reference_a_stopped_round_on_the_l_prism_reads_clean() {
    for ask in [
        Ask::stopped(1.0 * MM, 0.0, 5.0 * MM),
        Ask::stopped(1.0 * MM, 5.0 * MM, 0.0),
    ] {
        let (_, after, _) = reference(&ask);
        let fan = after
            .faces()
            .values()
            .any(|f| f.blend.is_some_and(|t| t.role == kernel::BlendRole::Runout));
        assert!(fan, "{ask:?}: no stop fan");
        assert_eq!(wrong_edge_reading(&after), None, "{ask:?}");
    }
}

#[test]
fn a_stopped_round_starting_at_the_corner_runs_into_the_next_wall() {
    let r = 1.0 * MM;
    let stop = 5.0 * MM;
    let mut refused = Vec::new();
    for build in BUILDS {
        let mut cornered = Vec::new();
        for ask in [Ask::stopped(r, 0.0, stop), Ask::stopped(r, stop, 0.0)] {
            let (before, after, site) = match blend_boss(build, 1.0, &ask) {
                Ok(x) => x,
                Err(e) => {
                    refused.push(e);
                    continue;
                }
            };
            assert_valid_solid(&after);
            // The unstopped end is at one corner: gone, with its ear. The
            // stopped end's corner stays, its wall untouched.
            let gone: Vec<usize> = (0..2).filter(|&i| !has_vertex(&after, site.v[i])).collect();
            assert_eq!(gone.len(), 1, "{build:?} {ask:?}: corners gone {gone:?}");
            let i = gone[0];
            let sec = section(&before, &site, &ask);
            assert_ear(
                &before,
                &after,
                &site,
                &sec,
                i,
                &format!("{build:?} {ask:?}"),
            );
            let far_end = face_on(&after, &site.end[1 - i], "the stopped end");
            let was = face_on(&before, &site.end[1 - i], "the stopped end");
            assert!((face_area(&after, far_end) - face_area(&before, was)).abs() <= 1e-12);
            edge_between(
                &after,
                sec.onto(sec.rail_a(), &site.end[i]),
                base_neighbor(&before, &site, i),
            );
            assert!(vertices_on_straight_edges(&after).is_empty());
            // The same stop on the same 20 mm square edge, where both ends
            // run out into faces that already hold the section.
            let (l_before, l_after, _) = reference(&ask);
            let want = signed_volume(&l_after) - signed_volume(&l_before);
            let added = signed_volume(&after) - signed_volume(&before);
            assert!((added - want).abs() <= 1e-6 * want, "{added:e} vs {want:e}");
            let wrong = wrong_edge_reading(&after);
            assert!(wrong.is_none(), "{build:?}: {}", wrong.unwrap());
            cornered.push(i);
        }
        if cornered.len() == 2 {
            assert_ne!(cornered[0], cornered[1], "each stop frees the other end");
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

#[test]
fn a_cove_on_a_single_base_edge_needs_a_convex_edge() {
    for build in BUILDS {
        for k in SCALES {
            let (obj, site) = boss(build, k);
            for r in SIZES {
                let ask = Ask::plain(BlendProfile::Cove {
                    radius: r,
                    segments: 6,
                });
                assert_eq!(
                    obj.blend_edges(&site.spec(&obj, &ask)).map(|_| ()),
                    Err(BlendError::ProfileNeedsConvexEdge),
                    "{build:?} {k} {r}"
                );
            }
        }
    }
}

// ------------------------------------------------- limits that must stay

/// The 60 mm plate with a 20 mm boss whose wall toward -y stands 2 mm from
/// the plate's edge.
fn boss_near_the_edge() -> (Object, Site) {
    let plate = box_ring(30.0, 1.0, 1.0, 0.0, 4.0);
    let boss = prism_at(
        &[(-10.0, -28.0), (10.0, -28.0), (10.0, -8.0), (-10.0, -8.0)],
        2.0,
        7.0,
    );
    let obj = join(&plate, &boss);
    let (site, _) = site_of(&obj, mm(-10.0, -28.0, 4.0), mm(10.0, -28.0, 4.0), zdir());
    (obj, site)
}

/// A prism of the millimeter outline `pts` from `z0`, `h` tall.
fn prism_at(pts: &[(f64, f64)], z0: f64, h: f64) -> Object {
    let outline: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (x * MM, y * MM)).collect();
    let mut o = prism(&outline, h * MM);
    o.apply_transform(&Transform::translation(Vec3::new(0.0, 0.0, z0 * MM)))
        .unwrap();
    o
}

#[test]
fn a_boss_two_millimeters_from_the_plates_edge_names_two_millimeters() {
    let (obj, site) = boss_near_the_edge();
    let ask = Ask::plain(round(2.5 * MM));
    match obj.blend_edges(&site.spec(&obj, &ask)).map(|_| ()) {
        Err(BlendError::RadiusTooLarge { max, limited_by }) => {
            assert!(
                max > 1.99 * MM && max <= 2.0 * MM + 1e-9,
                "max {} mm",
                max / MM
            );
            assert_eq!(limited_by, LimitFeature::AdjacentFace);
            // The size it names builds.
            obj.blend_edges(&site.spec(&obj, &Ask::plain(round(max))))
                .unwrap_or_else(|e| panic!("the named {max} refused: {e:?}"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_boss_near_the_plates_edge_still_rounds_inside_it() {
    let (obj, site) = boss_near_the_edge();
    for r in [1.0 * MM, 1.9 * MM] {
        let ask = Ask::plain(round(r));
        let (after, _) = obj
            .blend_edges(&site.spec(&obj, &ask))
            .unwrap_or_else(|e| panic!("{r}: {e:?}"));
        assert_single_edge(&obj, &after, &site, &ask, &format!("near the edge {r}"));
    }
}

/// The upright boss with a 0.3 mm pin hole through the plate at (10.2, -11)
/// mm, across the line the next wall's base edge extends along, where a
/// 1 mm round's plate rail ends.
fn boss_with_a_hole_at_the_rail_end() -> (Object, Site) {
    let obj = drawn_boss(1.0);
    let pin = Object::from_extrusion(
        &circle_profile(mm(10.2, -11.0, -1.0), zdir(), 0.3 * MM, 24),
        6.0 * MM,
    )
    .unwrap();
    let obj = Object::boolean(BooleanOp::Subtract, &obj, &pin, &Transform::IDENTITY).unwrap();
    assert_valid_solid(&obj);
    let site = {
        let (v0, v1) = (mm(-10.0, -10.0, 4.0), mm(10.0, -10.0, 4.0));
        site_of(&obj, v0, v1, zdir()).0
    };
    (obj, site)
}

#[test]
fn a_hole_at_the_rail_end_limits_the_size_and_is_named_as_hole() {
    let (obj, site) = boss_with_a_hole_at_the_rail_end();
    for r in [1.0 * MM, 2.0 * MM] {
        match obj
            .blend_edges(&site.spec(&obj, &Ask::plain(round(r))))
            .map(|_| ())
        {
            Err(BlendError::RadiusTooLarge { max, limited_by }) => {
                // The 24-sided hole crosses the line the next wall's base
                // edge extends along about 0.779 mm out, and the plate rail
                // ends on that line: no larger round fits.
                assert!(
                    max > 0.5 * MM && max <= 0.78 * MM,
                    "{r}: max {} mm",
                    max / MM
                );
                assert_eq!(limited_by, LimitFeature::Hole, "{r}");
                obj.blend_edges(&site.spec(&obj, &Ask::plain(round(max))))
                    .unwrap_or_else(|e| panic!("the named {max} refused: {e:?}"));
            }
            other => panic!("{r}: {other:?}"),
        }
    }
}

#[test]
fn a_round_clear_of_the_hole_at_the_rail_end_builds() {
    let (obj, site) = boss_with_a_hole_at_the_rail_end();
    let ask = Ask::plain(round(0.5 * MM));
    let (after, _) = obj
        .blend_edges(&site.spec(&obj, &ask))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_single_edge(&obj, &after, &site, &ask, "clear of the hole");
}

// ----------------------------------------------------- a half-round boss

/// A half disc of radius 10 mm (a drawn circle's wall, 12 facets on the
/// arc) standing 5 mm above the 60 mm plate, its straight wall toward -y.
fn half_round_boss() -> (Object, Site) {
    let z = 2.0 * MM;
    let plane = Plane::from_point_normal(p3(0.0, 0.0, z), zdir()).unwrap();
    let mut s = kernel::Sketch::on_plane(plane);
    add_arc(
        &mut s,
        p3(0.0, 0.0, z),
        10.0 * MM,
        0.0,
        std::f64::consts::PI,
        12,
    );
    s.add_segment(mm(-10.0, 0.0, 2.0), mm(10.0, 0.0, 2.0))
        .unwrap();
    let half = extrude_only_region(&s, 7.0 * MM);
    let obj = join(&box_ring(30.0, 1.0, 1.0, 0.0, 4.0), &half);
    assert_valid_solid(&obj);
    let site = half_round_site(&obj);
    (obj, site)
}

/// The half-round boss's straight base edge, its two end facets claimed.
fn half_round_site(obj: &Object) -> Site {
    let base: Vec<Point3> = obj
        .vertices()
        .values()
        .map(|v| v.position)
        .filter(|p| (p.z - 4.0 * MM).abs() < 1e-9 && p.y.abs() < 1e-9 && p.x.abs() < 0.02)
        .collect();
    assert_eq!(base.len(), 2, "the straight wall's two feet: {base:?}");
    let (a, b) = if base[0].x < base[1].x {
        (base[0], base[1])
    } else {
        (base[1], base[0])
    };
    let (site, _) = site_of(obj, a, b, zdir());
    for end in &site.end {
        let f = face_on(obj, end, "an end facet");
        assert!(obj.faces()[f].surface.is_some(), "the end facet is claimed");
    }
    site
}

#[test]
fn the_half_round_fixture_is_claimed_and_reads_clean() {
    let (obj, site) = half_round_boss();
    assert_eq!(wrong_edge_reading(&obj), None);
    let claimed = obj.faces().values().filter(|f| f.surface.is_some()).count();
    assert_eq!(claimed, 12);
    assert!(((site.v[1] - site.v[0]).length() - LEN).abs() < 1e-12);
}

#[test]
fn a_straight_base_edge_of_a_half_round_boss_rounds_into_its_curved_wall() {
    let (obj, site) = half_round_boss();
    let mut refused = Vec::new();
    for r in [0.2 * MM, 1.0 * MM, 3.0 * MM] {
        let ask = Ask::plain(round(r));
        match obj.blend_edges(&site.spec(&obj, &ask)) {
            Err(e) => refused.push(format!("{r}: {e:?}")),
            Ok((after, _)) => {
                assert_single_edge(&obj, &after, &site, &ask, &format!("half round {r}"));
                // The two end facets left the circle's claim; the ten other
                // facets keep it.
                for end in &site.end {
                    let f = face_on(&after, end, "an end facet");
                    assert!(after.faces()[f].surface.is_none(), "{r}: still claimed");
                }
                let claimed = after
                    .faces()
                    .values()
                    .filter(|f| f.blend.is_none() && f.surface.is_some())
                    .count();
                assert_eq!(claimed, 10, "{r}");
                assert_other_edges_keep_their_marks(&obj, &after, &site, r);
            }
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// Every edge of `before` that `after` still has between the same two points
/// reads as it did.
fn assert_other_edges_keep_their_marks(before: &Object, after: &Object, site: &Site, r: f64) {
    let mut kept = 0;
    for e in before.edges().keys() {
        let (p, q) = before.edge_endpoints(e).unwrap();
        if site
            .v
            .iter()
            .any(|v| p.approx_eq(*v, 1e-12) || q.approx_eq(*v, 1e-12))
        {
            continue;
        }
        let twin = after.edges().keys().find(|&f| {
            let (a, b) = after.edge_endpoints(f).unwrap();
            (a.approx_eq(p, 1e-9) && b.approx_eq(q, 1e-9))
                || (a.approx_eq(q, 1e-9) && b.approx_eq(p, 1e-9))
        });
        let twin = twin.unwrap_or_else(|| panic!("{r}: the edge {p:?} - {q:?} is gone"));
        assert_eq!(
            after.edge_smoothness(twin),
            before.edge_smoothness(e),
            "{r}: {p:?} - {q:?}"
        );
        assert_eq!(after.edges()[twin].soft, before.edges()[e].soft, "{r}");
        kept += 1;
    }
    assert!(kept > 30, "{r}: only {kept} edges compared");
}

// -------------------------------------------------------- the swept path

fn swept_asks() -> Vec<Ask> {
    let mut asks: Vec<Ask> = SIZES.iter().map(|&r| Ask::plain(round(r))).collect();
    asks.push(Ask::plain(chamfer(1.0 * MM, 1.0 * MM)));
    asks.push(Ask::plain(chamfer(1.0 * MM, 0.5 * MM)));
    asks.push(Ask::plain(chamfer(0.5 * MM, 1.0 * MM)));
    asks
}

/// `ask` on `site` builds with every edge forced onto the swept path, and
/// through each of the two swept attempts, and the forced result ends flat in
/// both end faces with the corner vertices gone. `Err` lists a refusal.
fn swept_end(obj: &Object, site: &Site, ask: &Ask, what: &str) -> Result<(), String> {
    let s = site.spec(obj, ask);
    let (after, findings) =
        kernel::swept_rail_check_for_test(|| obj.blend_swept_result_for_test(&s));
    let after = after.ok_or_else(|| {
        format!(
            "{what}: forced swept: {:?}",
            obj.blend_swept_refusal_for_test(&s).expect("a refusal")
        )
    })?;
    // This hook does not force the swept path: on plain planar walls it runs
    // whichever path the edge classifies for.
    for attempt in 0..2 {
        obj.blend_swept_attempt_for_test(&s, attempt)
            .map_err(|e| format!("{what}: attempt {attempt}: {e:?}"))?;
    }
    assert!(findings.is_empty(), "{what}: {findings:?}");
    assert_valid_solid(&after);
    let sec = section(obj, site, ask);
    for i in 0..2 {
        assert_ear(obj, &after, site, &sec, i, what);
        edge_between(
            &after,
            sec.onto(sec.rail_a(), &site.end[i]),
            base_neighbor(obj, site, i),
        );
    }
    let straight = vertices_on_straight_edges(&after);
    assert!(
        straight.is_empty(),
        "{what}: vertices on straight edges {straight:?}"
    );
    if let Some(wrong) = wrong_edge_reading(&after) {
        return Err(format!("{what}: {wrong}"));
    }
    let added = signed_volume(&after) - signed_volume(obj);
    let want = swept_volume(&sec, site);
    assert!(
        (added - want).abs() <= 1e-3 * want,
        "{what}: added {added:e}, wants {want:e}"
    );
    if ask.is_round() {
        assert_rails(&after, site, EdgeSmoothness::Tangent, what);
    }
    Ok(())
}

#[test]
fn reference_the_swept_checks_pass_on_the_l_prism() {
    let (obj, site) = l_prism();
    let mut refused = Vec::new();
    for ask in swept_asks() {
        let s = site.spec(&obj, &ask);
        for attempt in 0..2 {
            if let Err(e) = obj.blend_swept_attempt_for_test(&s, attempt) {
                refused.push(format!("{ask:?} attempt {attempt}: {e:?}"));
            }
        }
        let (after, findings) =
            kernel::swept_rail_check_for_test(|| obj.blend_swept_result_for_test(&s));
        let Some(after) = after else {
            refused.push(format!("{ask:?}: no result"));
            continue;
        };
        assert!(findings.is_empty(), "{ask:?}: {findings:?}");
        assert_valid_solid(&after);
        if let Some(wrong) = wrong_edge_reading(&after) {
            refused.push(format!("{ask:?}: {wrong}"));
        }
        let sec = section(&obj, &site, &ask);
        let added = signed_volume(&after) - signed_volume(&obj);
        let want = swept_volume(&sec, &site);
        assert!(
            (added - want).abs() <= 1e-3 * want,
            "{ask:?}: {added:e} {want:e}"
        );
        for end in &site.end {
            let now = face_on(&after, end, "an end");
            for rail in [sec.rail_a(), sec.rail_b()] {
                assert!(has_point(&after, now, sec.onto(rail, end)), "{ask:?}");
            }
        }
        if ask.is_round() {
            assert_rails(&after, &site, EdgeSmoothness::Tangent, "swept L");
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

fn swept_bosses(scales: &[f64]) {
    let mut refused = Vec::new();
    for build in BUILDS {
        for &k in scales {
            let (obj, site) = boss(build, k);
            for ask in swept_asks() {
                let what = format!("{build:?} top {k} {ask:?}");
                if let Err(e) = swept_end(&obj, &site, &ask, &what) {
                    refused.push(e);
                }
            }
        }
    }
    assert!(
        refused.is_empty(),
        "{} refused:\n{}",
        refused.len(),
        refused.join("\n")
    );
}

#[test]
fn the_swept_path_ends_a_single_base_edge_of_an_upright_boss_the_same_way() {
    swept_bosses(&SCALES[..1]);
}

#[test]
fn the_swept_path_ends_a_single_base_edge_of_a_leaning_boss_the_same_way() {
    swept_bosses(&SCALES[1..]);
}

#[test]
fn the_swept_path_rounds_a_single_base_edge_of_a_half_round_boss() {
    let (obj, site) = half_round_boss();
    let mut refused = Vec::new();
    for r in [0.2 * MM, 1.0 * MM, 3.0 * MM] {
        if let Err(e) = swept_end(&obj, &site, &Ask::plain(round(r)), &format!("half {r}")) {
            refused.push(e);
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// A profile unlike its own mirror image lays its width along the primary
/// face on the swept path too, whichever side face that is and whichever way
/// round the boss the chain then runs.
#[test]
fn the_swept_path_keeps_an_asymmetric_profile_on_the_primary_side() {
    let (obj, _) = boss(Build::Drawn, 1.0);
    let ask = Ask::plain(bundled("builtin:thumbnail", 1.0 * MM));
    let corners = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
    let mut refused = Vec::new();
    for side in 0..4 {
        let (p, q) = (corners[side], corners[(side + 1) % 4]);
        let (plate_first, _) = site_of(&obj, mm(p.0, p.1, 4.0), mm(q.0, q.1, 4.0), zdir());
        let wall_first = Site {
            a: plate_first.b,
            b: plate_first.a,
            ..plate_first
        };
        for (site, other, name) in [
            (plate_first, wall_first, "plate"),
            (wall_first, plate_first, "wall"),
        ] {
            let what = format!("side {side}, primary the {name}");
            let s = site.spec(&obj, &ask);
            let (after, findings) =
                kernel::swept_rail_check_for_test(|| obj.blend_swept_result_for_test(&s));
            let Some(after) = after else {
                refused.push(format!(
                    "{what}: {:?}",
                    obj.blend_swept_refusal_for_test(&s)
                ));
                continue;
            };
            assert!(findings.is_empty(), "{what}: {findings:?}");
            assert_valid_solid(&after);
            let sec = section(&obj, &site, &ask);
            let mirrored = section(&obj, &other, &ask);
            for i in 0..2 {
                assert_ear(&obj, &after, &site, &sec, i, &what);
                let end = face_on(&after, &site.end[i], "an end face");
                for &x in &sec.points[1..] {
                    let at = sec.onto(x, &site.end[i]);
                    assert!(
                        has_point(&after, end, at),
                        "{what}: end {i} misses the profile point {at:?}"
                    );
                }
                assert!(
                    !has_point(&after, end, mirrored.onto(mirrored.rail_a(), &site.end[i])),
                    "{what}: end {i} carries the mirrored profile"
                );
            }
            let added = signed_volume(&after) - signed_volume(&obj);
            let want = swept_volume(&sec, &site);
            assert!(
                (added - want).abs() <= 1e-3 * want,
                "{what}: added {added:e}, wants {want:e}"
            );
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

// -------------------------------------- the single-edge blend in a document

/// A rectangle drawn at height `z` mm and pushed up `h` mm.
fn draw_box(doc: &mut Document, half: f64, z: f64, h: f64) -> ObjectId {
    let s = doc.add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), zdir()).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(-half, -half), (half, -half), (half, half), (-half, half)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, h * MM).unwrap().0
}

fn drawn_document() -> (Document, ObjectId, Site) {
    let mut doc = Document::new();
    let plate = draw_box(&mut doc, 30.0, 0.0, 4.0);
    let boss = draw_box(&mut doc, 10.0, 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, boss).unwrap().0;
    let site = boss_site(doc.object(o).unwrap());
    (doc, o, site)
}

/// A loft between two drawn squares, `(half width, height)` in mm.
fn draw_loft(doc: &mut Document, rings: [(f64, f64); 2]) -> ObjectId {
    let mut sources = Vec::new();
    for (half, z) in rings {
        let s = doc.add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), zdir()).unwrap());
        doc.begin_sketch_gesture(s).unwrap();
        {
            let sk = doc.sketch_mut(s).unwrap();
            let c = [(-half, -half), (half, -half), (half, half), (-half, half)];
            for i in 0..4 {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
            }
        }
        doc.end_sketch_gesture(s).unwrap();
        let region = doc.extrudable_regions(s).unwrap()[0];
        sources.push(kernel::document::LoftSource::Region { sketch: s, region });
    }
    doc.loft(&sources, &[], &[], None).unwrap().0
}

fn lofted_document(k: f64) -> (Document, ObjectId, Site) {
    let mut doc = Document::new();
    let plate = draw_loft(&mut doc, [(30.0, 0.0), (30.0, 4.0)]);
    let boss = draw_loft(&mut doc, [(10.0 * foot_scale(k), 2.0), (10.0 * k, 9.0)]);
    let o = doc.boolean(BooleanOp::Union, plate, boss).unwrap().0;
    let site = boss_site(doc.object(o).unwrap());
    (doc, o, site)
}

/// [`half_round_boss`] drawn in a document: the arc and its chord drawn at
/// z = 2 mm, pushed up, and joined to the plate.
fn half_round_document() -> (Document, ObjectId, Site) {
    let mut doc = Document::new();
    let plate = draw_box(&mut doc, 30.0, 0.0, 4.0);
    let z = 2.0 * MM;
    let s = doc.add_sketch(Plane::from_point_normal(p3(0.0, 0.0, z), zdir()).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        add_arc(
            sk,
            p3(0.0, 0.0, z),
            10.0 * MM,
            0.0,
            std::f64::consts::PI,
            12,
        );
        sk.add_segment(mm(-10.0, 0.0, 2.0), mm(10.0, 0.0, 2.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let half = doc.extrude_region(s, r, 7.0 * MM).unwrap().0;
    let o = doc.boolean(BooleanOp::Union, plate, half).unwrap().0;
    let site = half_round_site(doc.object(o).unwrap());
    (doc, o, site)
}

/// The L-shaped prism drawn in a document, for the lifecycle's own check.
fn l_document() -> (Document, ObjectId, Site) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (20.0, 20.0),
            (20.0, 40.0),
            (0.0, 40.0),
        ];
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, LEN).unwrap().0;
    let (site, _) = site_of(
        doc.object(o).unwrap(),
        mm(20.0, 20.0, 0.0),
        mm(20.0, 20.0, 20.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    (doc, o, site)
}

struct Blended {
    plain: Document,
    doc: Document,
    o: ObjectId,
    site: Site,
    id: kernel::topo::BlendId,
    ask: Ask,
}

fn blended(fixture: (Document, ObjectId, Site), ask: &Ask) -> Result<Blended, String> {
    let (plain, o, site) = fixture;
    let mut doc = plain.clone();
    let s = site.spec(doc.object(o).unwrap(), ask);
    let (report, _) = doc
        .blend_edges(o, &s)
        .map_err(|e| format!("{ask:?}: {e:?}"))?;
    assert_eq!(report.blends.len(), 1);
    Ok(Blended {
        plain,
        doc,
        o,
        site,
        id: report.blends[0],
        ask: ask.clone(),
    })
}

fn assert_one_intact(doc: &Document, o: ObjectId, size: Option<f64>, what: &str) {
    let feats = doc.blend_features(o).unwrap();
    assert_eq!(feats.len(), 1, "{what}: {feats:?}");
    assert!(feats[0].intact, "{what}: {:?}", feats[0]);
    if let Some(size) = size {
        let got = feats[0].size.expect("a size");
        assert!(
            (got - size).abs() <= 1e-6 * size,
            "{what}: size {got}, wants {size}"
        );
    }
    assert_valid_solid(doc.object(o).unwrap());
}

fn same(a: &Object, b: &Object) -> bool {
    kernel::same_geometry_for_test(a, b, 1e-9)
}

/// The size a freshly made blend reads (a tapered round's is its own
/// business).
fn read_size(ask: &Ask) -> Option<f64> {
    if ask.taper.is_some() {
        None
    } else {
        ask.profile.size()
    }
}

fn check_intact(b: &Blended) {
    assert_one_intact(&b.doc, b.o, read_size(&b.ask), &format!("{:?}", b.ask));
}

fn check_remove(b: &Blended) {
    let mut doc = b.doc.clone();
    doc.remove_blend(b.o, b.id)
        .unwrap_or_else(|e| panic!("{:?}: remove: {e:?}", b.ask));
    assert!(doc.blend_features(b.o).unwrap().is_empty());
    let (back, was) = (doc.object(b.o).unwrap(), b.plain.object(b.o).unwrap());
    assert_valid_solid(back);
    assert!(same(back, was), "{:?}: another solid came back", b.ask);
    assert!(has_vertex(back, b.site.v[0]) && has_vertex(back, b.site.v[1]));
    assert_marks_came_back(back, was, &format!("{:?}: removed", b.ask));
    assert_eq!(
        doc.state_hash(),
        b.plain.state_hash(),
        "{:?}: the state hash differs",
        b.ask
    );
}

/// `back` carries as many claimed faces as `was`, each face on a plane of
/// `was` claiming the same surface, and every edge reads and is marked as it
/// was.
fn assert_marks_came_back(back: &Object, was: &Object, what: &str) {
    let claimed = |o: &Object| o.faces().values().filter(|f| f.surface.is_some()).count();
    assert_eq!(claimed(back), claimed(was), "{what}: claimed faces");
    for (_, f) in was.faces().iter() {
        let twin = back.faces().values().find(|g| {
            let ring: Vec<Point3> = back.loop_positions(g.outer_loop).collect();
            let old: Vec<Point3> = was.loop_positions(f.outer_loop).collect();
            ring.len() == old.len()
                && old
                    .iter()
                    .all(|p| ring.iter().any(|q| q.approx_eq(*p, 1e-9)))
        });
        let twin = twin.unwrap_or_else(|| panic!("{what}: a face did not come back"));
        match (twin.surface, f.surface) {
            (Some(x), Some(y)) => assert!(x.same_surface(&y), "{what}: another claim"),
            (x, y) => assert_eq!(x.is_some(), y.is_some(), "{what}: a claim"),
        }
    }
    for e in was.edges().keys() {
        let (p, q) = was.edge_endpoints(e).unwrap();
        let twin = back
            .edges()
            .keys()
            .find(|&f| {
                let (a, b) = back.edge_endpoints(f).unwrap();
                (a.approx_eq(p, 1e-9) && b.approx_eq(q, 1e-9))
                    || (a.approx_eq(q, 1e-9) && b.approx_eq(p, 1e-9))
            })
            .unwrap_or_else(|| panic!("{what}: the edge {p:?} - {q:?} did not come back"));
        assert_eq!(
            back.edge_smoothness(twin),
            was.edge_smoothness(e),
            "{what}: {p:?} - {q:?}"
        );
        assert_eq!(back.edges()[twin].soft, was.edges()[e].soft, "{what}");
        assert_eq!(back.edges()[twin].crease, was.edges()[e].crease, "{what}");
    }
}

fn check_resize(b: &Blended) {
    for k in [0.5, 1.5] {
        let ask = b.ask.scaled(k);
        let what = format!("{:?} resized by {k}", b.ask);
        let mut doc = b.doc.clone();
        let (report, _) = doc
            .resize_blend(b.o, b.id, &ask.profile)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(report.blends.len(), 1);
        assert_one_intact(&doc, b.o, read_size(&ask), &what);
        assert!(
            matches_fresh(b, &ask, doc.object(b.o).unwrap(), 1e-9),
            "{what}: not the blend made fresh"
        );
    }
}

/// Whether `got` is the blend `ask` made fresh on the plain solid. A stopped
/// or tapered ask may be measured from either end of the edge: which end a
/// re-blend counts from is not what these specs are about.
fn matches_fresh(b: &Blended, ask: &Ask, got: &Object, tolerance: f64) -> bool {
    let mut asks = vec![ask.clone()];
    if ask.stops.is_some() || ask.taper.is_some() {
        asks.push(ask.reversed());
    }
    asks.iter().any(|a| {
        let fresh = blended((b.plain.clone(), b.o, b.site), a).unwrap_or_else(|e| panic!("{e}"));
        kernel::same_geometry_for_test(got, fresh.doc.object(b.o).unwrap(), tolerance)
    })
}

/// A Push/Pull on a facet in the middle of the blend resizes it. A tapered
/// round has its own specs below.
fn check_push_facet(b: &Blended) {
    if b.ask.taper.is_some() {
        return;
    }
    let obj = b.doc.object(b.o).unwrap();
    let facets: Vec<FaceId> = {
        let feats = b.doc.blend_features(b.o).unwrap();
        feats[0].faces.clone()
    };
    let facet = facets
        .into_iter()
        .filter(|&f| obj.faces()[f].blend.unwrap().role == kernel::BlendRole::Strip)
        .nth(if b.ask.is_round() { 2 } else { 0 })
        .expect("a strip facet");
    let s0 = b.ask.profile.size().unwrap();
    // How far the blend's surface moves per unit of size: a round's arc
    // stands off the corner by its radius times 1/sin(θ/2) − 1, a chamfer's
    // flat by its distance from the corner.
    let travel = if b.ask.is_round() {
        let sec = section(b.plain.object(b.o).unwrap(), &b.site, &b.ask);
        let theta = trig::acos(sec.u.dot(sec.w).clamp(-1.0, 1.0));
        1.0 / trig::sin(theta / 2.0) - 1.0
    } else {
        obj.faces()[facet].plane.signed_distance(b.site.v[0]).abs() / s0
    };
    // Out along the facet's normal by a fifth of the size's travel, and in
    // by as much: out grows a concave blend and shrinks a convex one.
    let grows = sense(b.plain.object(b.o).unwrap(), &b.site);
    for sign in [1.0, -1.0] {
        let d = sign * 0.2 * s0 * travel;
        let what = format!("{:?} facet pushed {d:e}", b.ask);
        let mut doc = b.doc.clone();
        let before = doc.state_hash();
        let out = doc
            .push_pull_near_blend(PushSite::World, b.o, facet, d)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(matches!(out, BlendPush::Edited(_)), "{what}: {out:?}");
        assert_one_intact(&doc, b.o, None, &what);
        let feats = doc.blend_features(b.o).unwrap();
        let size = feats[0].size.expect("a size");
        assert!(
            (size - s0) * sign * grows > 0.01 * s0,
            "{what}: size {size} from {s0}"
        );
        // The profile is one shape: its facet's distance goes with its size.
        if !matches!(b.ask.profile, BlendProfile::Custom { .. }) {
            let want = s0 * (1.0 + sign * grows * 0.2);
            assert!(
                (size - want).abs() <= 1e-3 * want,
                "{what}: size {size}, wants {want}"
            );
        }
        let ask = b.ask.scaled(size / s0);
        assert!(
            matches_fresh(b, &ask, doc.object(b.o).unwrap(), 1e-8),
            "{what}: not the blend made fresh"
        );
        let after = doc.state_hash();
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), before, "{what}: undo");
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), after, "{what}: redo");
    }
}

/// A Push/Pull on a facet of a tapered round resizes the whole taper: the
/// solid changes, the material the blend adds grows or shrinks with the
/// size, and the result is the taper with both end radii scaled by the
/// factor the size changed by, made fresh.
fn check_push_tapered_facet(fixture: Fixture) {
    let ask = Ask::tapered(1.0 * MM, 2.0 * MM);
    let b = blended(fixture.make(), &ask).unwrap_or_else(|e| panic!("{e}"));
    let obj = b.doc.object(b.o).unwrap();
    let plain = b.plain.object(b.o).unwrap();
    let feats = b.doc.blend_features(b.o).unwrap();
    let s0 = feats[0].size.expect("a size");
    let facet = feats[0]
        .faces
        .iter()
        .copied()
        .filter(|&f| obj.faces()[f].blend.unwrap().role == kernel::BlendRole::Strip)
        .nth(2)
        .expect("a strip facet");
    let sec = section(plain, &b.site, &ask);
    let theta = trig::acos(sec.u.dot(sec.w).clamp(-1.0, 1.0));
    let travel = 1.0 / trig::sin(theta / 2.0) - 1.0;
    let grows = sense(plain, &b.site);
    let added = |o: &Object| (signed_volume(o) - signed_volume(plain)).abs();
    for sign in [1.0, -1.0] {
        let d = sign * 0.2 * s0 * travel;
        let what = format!("{ask:?} facet pushed {d:e}");
        let mut doc = b.doc.clone();
        let before = doc.state_hash();
        let out = doc
            .push_pull_near_blend(PushSite::World, b.o, facet, d)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(matches!(out, BlendPush::Edited(_)), "{what}: {out:?}");
        assert_one_intact(&doc, b.o, None, &what);
        let got = doc.object(b.o).unwrap();
        assert!(!same(got, obj), "{what}: the solid did not change");
        let (x, y) = (added(obj), added(got));
        assert!(
            (y - x) * sign * grows > 0.01 * x,
            "{what}: added {y:e} from {x:e}"
        );
        let size = doc.blend_features(b.o).unwrap()[0].size.expect("a size");
        assert!(
            (size - s0) * sign * grows > 0.01 * s0,
            "{what}: size {size} from {s0}"
        );
        assert!(
            matches_fresh(&b, &ask.scaled(size / s0), got, 1e-8),
            "{what}: not the taper scaled by {} made fresh",
            size / s0
        );
        let after = doc.state_hash();
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), before, "{what}: undo");
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), after, "{what}: redo");
    }
}

#[test]
fn a_push_pull_on_a_facet_of_a_tapered_round_resizes_it_on_the_l_prism() {
    check_push_tapered_facet(Fixture::LPrism);
}

#[test]
fn a_push_pull_on_a_facet_of_a_tapered_round_resizes_it_on_the_drawn_boss() {
    check_push_tapered_facet(Fixture::Drawn);
}

/// A Push/Pull on side A, side B and the end face carries the blend: the
/// result is the blend made on the solid pushed first.
fn check_push_neighbors(b: &Blended) {
    // The end face the blend reaches (a stopped blend leaves one corner).
    let blended_obj = b.doc.object(b.o).unwrap();
    let reached = usize::from(!has_vertex(blended_obj, b.site.v[1]));
    let planes = [
        ("side A", b.site.a),
        ("side B", b.site.b),
        ("the end face", b.site.end[reached]),
    ];
    for (name, plane) in planes {
        // Radius handles are lengths along the edge, so a push that shortens
        // or lengthens it is not asked of a tapered round.
        if name == "the end face" && b.ask.taper.is_some() {
            continue;
        }
        for d in [1.0 * MM, -0.5 * MM] {
            let what = format!("{:?}: {name} pushed {d:e}", b.ask);
            // The oracle: push the plain solid, then blend the same edge.
            let mut plain = b.plain.clone();
            let face = face_on(plain.object(b.o).unwrap(), &plane, name);
            plain
                .apply_object_op(b.o, KernelOp::PushPull { face, distance: d })
                .unwrap_or_else(|e| panic!("{what}: the plain push: {e:?}"));
            let moved = |p: &Plane| {
                if p.normal().approx_eq(plane.normal(), 1e-12)
                    && p.signed_distance(plane_point(&plane)).abs() < 1e-12
                {
                    let n = p.normal();
                    Plane::from_point_normal(plane_point(p) + n * d, n).unwrap()
                } else {
                    *p
                }
            };
            let (pa, pb) = (moved(&b.site.a), moved(&b.site.b));
            let ends = [moved(&b.site.end[0]), moved(&b.site.end[1])];
            let obj = plain.object(b.o).unwrap();
            let edge = obj
                .edges()
                .keys()
                .find(|&e| {
                    let (p, q) = obj.edge_endpoints(e).unwrap();
                    [p, q].iter().all(|&x| {
                        pa.signed_distance(x).abs() < 1e-9 && pb.signed_distance(x).abs() < 1e-9
                    }) && ends
                        .iter()
                        .all(|end| [p, q].iter().any(|&x| end.signed_distance(x).abs() < 1e-9))
                })
                .unwrap_or_else(|| panic!("{what}: the edge is not found after the plain push"));
            let primary = face_on(obj, &pa, "side A");
            let s = b.ask.spec(edge, primary);

            let mut doc = b.doc.clone();
            let face = face_on(doc.object(b.o).unwrap(), &plane, name);
            let before = doc.state_hash();
            let out = doc
                .push_pull_near_blend(PushSite::World, b.o, face, d)
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert!(matches!(out, BlendPush::Carried(_)), "{what}: {out:?}");
            assert_one_intact(&doc, b.o, read_size(&b.ask), &what);
            plain
                .blend_edges(b.o, &s)
                .unwrap_or_else(|e| panic!("{what}: the blend made fresh: {e:?}"));
            let (got, want) = (doc.object(b.o).unwrap(), plain.object(b.o).unwrap());
            if b.ask.taper.is_none() && b.ask.stops.is_none() {
                assert!(
                    same(got, want),
                    "{what}: not the blend made on the pushed solid"
                );
            } else {
                // Measured from either end, the same material is added.
                let (x, y) = (signed_volume(got), signed_volume(want));
                assert!((x - y).abs() <= 1e-6 * y, "{what}: volume {x:e} vs {y:e}");
            }
            let after = doc.state_hash();
            doc.undo().unwrap();
            assert_eq!(doc.state_hash(), before, "{what}: undo");
            doc.redo().unwrap();
            assert_eq!(doc.state_hash(), after, "{what}: redo");
        }
    }
}

fn plane_point(p: &Plane) -> Point3 {
    let o = p3(0.0, 0.0, 0.0);
    o - p.normal() * p.signed_distance(o)
}

fn check_undo_redo(b: &Blended) {
    let mut doc = b.doc.clone();
    let after = doc.state_hash();
    for _ in 0..3 {
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), b.plain.state_hash(), "{:?}: undo", b.ask);
        assert!(doc.blend_features(b.o).unwrap().is_empty());
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), after, "{:?}: redo", b.ask);
    }
    check_intact(b);
}

fn check_reopen(b: &Blended) {
    let bytes = b.doc.save();
    let loaded = Document::load(&bytes).unwrap_or_else(|e| panic!("{:?}: {e:?}", b.ask));
    assert_eq!(loaded.save(), bytes, "{:?}: saved again differently", b.ask);
    let ids: Vec<ObjectId> = loaded.visible_object_ids();
    assert_eq!(ids.len(), 1, "{:?}: one object reopens", b.ask);
    let o = ids[0];
    assert_one_intact(
        &loaded,
        o,
        read_size(&b.ask),
        &format!("{:?} reopened", b.ask),
    );
    assert!(same(loaded.object(o).unwrap(), b.doc.object(b.o).unwrap()));
    let id = loaded.blend_features(o).unwrap()[0].id;
    let mut doc = loaded;
    doc.remove_blend(o, id)
        .unwrap_or_else(|e| panic!("{:?}: remove after reopening: {e:?}", b.ask));
    assert!(same(doc.object(o).unwrap(), b.plain.object(b.o).unwrap()));
    assert_marks_came_back(
        doc.object(o).unwrap(),
        b.plain.object(b.o).unwrap(),
        &format!("{:?} removed after reopening", b.ask),
    );
}

fn lifecycle_asks() -> Vec<Ask> {
    vec![
        Ask::plain(round(1.0 * MM)),
        Ask::plain(round(3.0 * MM)),
        Ask::plain(chamfer(1.0 * MM, 1.0 * MM)),
        Ask::plain(chamfer(1.0 * MM, 0.5 * MM)),
        Ask::plain(bundled("builtin:ogee", 1.0 * MM)),
        Ask::plain(bundled("builtin:cavetto", 1.0 * MM)),
        Ask::tapered(1.0 * MM, 2.0 * MM),
        Ask::stopped(1.0 * MM, 0.0, 5.0 * MM),
    ]
}

#[derive(Clone, Copy)]
enum Fixture {
    Drawn,
    Leaning,
    LPrism,
    HalfRound,
}

impl Fixture {
    fn make(self) -> (Document, ObjectId, Site) {
        match self {
            Fixture::Drawn => drawn_document(),
            Fixture::Leaning => lofted_document(0.85),
            Fixture::LPrism => l_document(),
            Fixture::HalfRound => half_round_document(),
        }
    }

    fn asks(self) -> Vec<Ask> {
        match self {
            Fixture::Leaning => vec![
                Ask::plain(round(1.0 * MM)),
                Ask::plain(chamfer(1.0 * MM, 1.0 * MM)),
            ],
            Fixture::HalfRound => vec![
                Ask::plain(round(0.2 * MM)),
                Ask::plain(round(1.0 * MM)),
                Ask::plain(round(3.0 * MM)),
            ],
            _ => lifecycle_asks(),
        }
    }
}

/// Runs `check` on every blend of `fixture`, reporting every ask that did not
/// build; a failed check panics where it is.
fn lifecycle(fixture: Fixture, check: fn(&Blended)) {
    let mut refused = Vec::new();
    for ask in fixture.asks() {
        match blended(fixture.make(), &ask) {
            Ok(b) => check(&b),
            Err(e) => refused.push(e),
        }
    }
    assert!(
        refused.is_empty(),
        "{} refused:\n{}",
        refused.len(),
        refused.join("\n")
    );
}

macro_rules! lifecycle_specs {
    ($module:ident, $fixture:expr) => {
        mod $module {
            use super::*;

            #[test]
            fn reads_intact() {
                lifecycle($fixture, check_intact);
            }

            #[test]
            fn removes_to_the_original_solid() {
                lifecycle($fixture, check_remove);
            }

            #[test]
            fn resizes() {
                lifecycle($fixture, check_resize);
            }

            #[test]
            fn resizes_by_a_push_pull_on_a_facet() {
                lifecycle($fixture, check_push_facet);
            }

            #[test]
            fn undoes_and_redoes() {
                lifecycle($fixture, check_undo_redo);
            }

            #[test]
            fn saves_and_reopens_intact() {
                lifecycle($fixture, check_reopen);
            }
        }
    };
}

lifecycle_specs!(reference_on_the_l_prism, Fixture::LPrism);
lifecycle_specs!(on_the_drawn_boss, Fixture::Drawn);
lifecycle_specs!(on_the_leaning_boss, Fixture::Leaning);

mod on_the_half_round_boss {
    use super::*;

    #[test]
    fn reads_intact() {
        lifecycle(Fixture::HalfRound, check_intact);
    }

    #[test]
    fn removes_to_the_original_solid_with_its_claim_and_marks() {
        lifecycle(Fixture::HalfRound, check_remove);
    }

    #[test]
    fn undoes_and_redoes() {
        lifecycle(Fixture::HalfRound, check_undo_redo);
    }

    #[test]
    fn saves_and_reopens_intact() {
        lifecycle(Fixture::HalfRound, check_reopen);
    }
}

#[test]
fn reference_on_the_l_prism_carries_through_a_push_pull_beside_it() {
    lifecycle(Fixture::LPrism, check_push_neighbors);
}

// The leaning boss is not asked: a plain push beside its slanted walls
// raises step walls, which leaves no plain solid with the same edge to
// compare against.
#[test]
fn a_single_edge_blend_on_the_drawn_boss_carries_through_a_push_pull_beside_it() {
    lifecycle(Fixture::Drawn, check_push_neighbors);
}
