//! Executable specs for blends on adjacent base edges of a boss made one
//! command at a time.
//!
//! Where two blends meet at the boss's corner, the added material past both
//! walls is `h <= min(f1(w), f2(u))`: `w` and `u` are the distances past the
//! two walls, `h` the height above the plate, `f1` and `f2` the two
//! profiles. So the blends meet along a crease, the taller one keeps the
//! part of its flat end above the lower one, and the lower one runs on past
//! the old corner along that wall and end. Blends of one size and profile
//! are one blend (except at the leaning corners, which stay separate).
//!
//! The expected volume is that of each blend alone, swept between its two end
//! walls, plus the corner solid integrated from the two profiles. The
//! `reference_*` specs check the integral against stated volumes and against
//! blends of several edges made in one command.
//!
//! The base edges are numbered round the boss: 1 on the wall toward -y, 2
//! toward +x, 3 toward +y, 4 toward -x. The corner inspected is the one
//! between edges 1 and 2.
//!
//! Lengths are meters.

use crate::common;
use kernel::trig;

use common::curves::*;
use kernel::{
    BlendFeature, BlendKind, BlendProfile, BlendPush, BlendSpec, BooleanOp, Convexity, CornerStyle,
    Document, EdgeId, EdgeSmoothness, FaceId, Object, ObjectId, Plane, Point3, PushSite,
    RadiusHandle, Vec3,
};

// ------------------------------- shapes, sections and checks of one blend

const MM: f64 = 1e-3;

/// The boss's base edge, and the reference prism's inner edge.
const LEN: f64 = 20.0 * MM;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn zdir() -> Vec3 {
    Vec3::new(0.0, 0.0, 1.0)
}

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

impl Site {
    /// The edge in `obj` where it still stands as first found.
    fn edge(&self, obj: &Object) -> EdgeId {
        edge_between(obj, self.v[0], self.v[1])
    }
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

fn section(before: &Object, site: &Site, profile: &BlendProfile) -> Section {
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
    let points = match profile {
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
}

/// The volume added by the section swept from one end plane to the other.
fn swept_volume(sec: &Section, site: &Site) -> f64 {
    let (area, c) = sec.area();
    let length = (sec.onto(c, &site.end[1]) - sec.onto(c, &site.end[0])).dot(sec.along);
    area * length
}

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
        let want = match (fa.surface, fb.surface) {
            (Some(x), Some(y)) if x.same_surface(&y) => Some(EdgeSmoothness::Seam),
            (None, None) => {
                if fa.blend.is_some() != fb.blend.is_some()
                    && fa
                        .blend
                        .or(fb.blend)
                        .is_some_and(|t| t.kind == BlendKind::Fillet)
                {
                    None
                } else {
                    Some(soft_or(EdgeSmoothness::Hard))
                }
            }
            _ => {
                let gap = [p, q]
                    .iter()
                    .map(|&x| (normal(fa, x) - normal(fb, x)).length())
                    .fold(0.0, f64::max);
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

/// The scale of the boss's ring 2 mm below the plate's top, so that the
/// ring on the plate's top is the full size.
fn foot_scale(k: f64) -> f64 {
    1.0 + (1.0 - k) * 2.0 / 5.0
}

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

fn same(a: &Object, b: &Object) -> bool {
    kernel::same_geometry_for_test(a, b, 1e-9)
}

// ------------------------------------------------------------ fixtures

/// A top ring this many times the foot's: upright, and leaning two ways.
const UPRIGHT: f64 = 1.0;
const LEANING: [f64; 2] = [0.97, 0.85];

/// The boss on its plate in a document: drawn boxes when upright, lofts when
/// the walls lean.
#[derive(Clone)]
struct Boss {
    plain: Document,
    /// The boss's id in `plain`, where the unblended baseline is read.
    plain_o: ObjectId,
    /// The boss's id in the documents under test: `plain_o` in clones of
    /// `plain`, another in a reloaded file.
    o: ObjectId,
    /// How far a wall moves in per unit of height.
    lean: f64,
}

fn boss(k: f64) -> Boss {
    let mut doc = Document::new();
    let (plate, stem) = if k == UPRIGHT {
        (
            draw_box(&mut doc, 30.0, 0.0, 4.0),
            draw_box(&mut doc, 10.0, 2.0, 7.0),
        )
    } else {
        (
            draw_loft(&mut doc, [(30.0, 0.0), (30.0, 4.0)]),
            draw_loft(&mut doc, [(10.0 * foot_scale(k), 2.0), (10.0 * k, 9.0)]),
        )
    };
    let o = doc.boolean(BooleanOp::Union, plate, stem).unwrap().0;
    assert_valid_solid(doc.object(o).unwrap());
    Boss {
        plain: doc,
        plain_o: o,
        o,
        lean: 10.0 * (1.0 - k) / 5.0,
    }
}

fn plate_plane() -> Plane {
    Plane::from_point_normal(mm(0.0, 0.0, 4.0), zdir()).unwrap()
}

/// A point given in the frame of base edge 1 (the wall toward -y), turned to
/// base edge `side`.
fn turned(side: usize, p: Point3) -> Point3 {
    let mut p = p;
    for _ in 1..side {
        p = p3(-p.y, p.x, p.z);
    }
    p
}

/// Base edge `side` of the boss: the concave edge on the plate's top along
/// that wall that spans its middle, however far its ends have moved.
fn base_edge(obj: &Object, side: usize) -> EdgeId {
    let (a, b) = (mm(-10.0, -10.0, 4.0), mm(10.0, -10.0, 4.0));
    let (a, b) = (turned(side, a), turned(side, b));
    let mid = a + (b - a) * 0.5;
    let along = (b - a).normalized().unwrap();
    let hits: Vec<EdgeId> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let on_line = |x: Point3| {
                let d = x - mid;
                (d - along * d.dot(along)).length() < 1e-9
            };
            on_line(p)
                && on_line(q)
                && (p - mid).dot(along) * (q - mid).dot(along) < 0.0
                && obj.edge_convexity(e) == Some(Convexity::Concave)
        })
        .collect();
    assert_eq!(hits.len(), 1, "one base edge on side {side}");
    hits[0]
}

fn spec(edges: Vec<EdgeId>, primary: FaceId, profile: &BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile: profile.clone(),
        primary: Some(primary),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// One fillet command on base edge `side`, picked with the default
/// propagation, side A the plate.
fn try_add(doc: &mut Document, o: ObjectId, side: usize, s: BlendSpec) -> Result<(), String> {
    let what = format!("edge {side} {:?}", s.profile);
    doc.blend_edges(o, &s)
        .map(|_| ())
        .map_err(|e| format!("{what}: {e:?}"))
}

fn picked_spec(doc: &Document, o: ObjectId, side: usize, profile: &BlendProfile) -> BlendSpec {
    let obj = doc.object(o).unwrap();
    let chain = obj.picked_edge(base_edge(obj, side), true);
    assert_eq!(chain.len(), 1, "edge {side} picks itself alone");
    spec(chain, face_on(obj, &plate_plane(), "the plate"), profile)
}

/// The boss after one command per entry of `steps`, in order.
fn made(b: &Boss, steps: &[(usize, &BlendProfile)]) -> Result<Document, String> {
    let mut doc = b.plain.clone();
    for (i, &(side, profile)) in steps.iter().enumerate() {
        let s = picked_spec(&doc, b.o, side, profile);
        try_add(&mut doc, b.o, side, s).map_err(|e| format!("step {}: {e}", i + 1))?;
    }
    Ok(doc)
}

fn must(b: &Boss, steps: &[(usize, &BlendProfile)]) -> Document {
    made(b, steps).unwrap_or_else(|e| panic!("{e}"))
}

/// Blends on edges 1 and 2, made in that order.
fn pair(b: &Boss, p1: &BlendProfile, p2: &BlendProfile) -> Document {
    must(b, &[(1, p1), (2, p2)])
}

/// Several base edges in one command at one profile.
fn one_command(b: &Boss, sides: &[usize], profile: &BlendProfile) -> Document {
    let mut doc = b.plain.clone();
    let obj = doc.object(b.o).unwrap();
    let edges = sides.iter().map(|&s| base_edge(obj, s)).collect();
    let s = spec(edges, face_on(obj, &plate_plane(), "the plate"), profile);
    doc.blend_edges(b.o, &s)
        .unwrap_or_else(|e| panic!("{sides:?} {profile:?} in one command: {e:?}"));
    doc
}

// ------------------------------------------------------ expected shape

/// Base edge 1 of the unblended boss and the section of `profile` there.
fn edge_one(b: &Boss, profile: &BlendProfile) -> (Site, Section) {
    let obj = b.plain.object(b.plain_o).unwrap();
    let h = 10.0;
    let (site, _) = site_of(obj, mm(-h, -h, 4.0), mm(h, -h, 4.0), zdir());
    let sec = section(obj, &site, profile);
    (site, sec)
}

/// A profile as `(h, l)` pairs from the plate rail to the wall rail: `h` the
/// height above the plate, `l` how far past the wall, measured level.
fn level_profile(b: &Boss, profile: &BlendProfile) -> Vec<(f64, f64)> {
    let (_, sec) = edge_one(b, profile);
    let pts: Vec<(f64, f64)> = sec.points[1..]
        .iter()
        .map(|p| {
            let h = p.z - 4.0 * MM;
            (h, (-10.0 * MM + h * b.lean) - p.y)
        })
        .collect();
    assert!(pts[0].0.abs() < 1e-12, "the profile starts on the plate");
    assert!(
        pts.last().unwrap().1.abs() < 1e-12,
        "the profile ends on the wall: {pts:?}"
    );
    assert!(
        pts.windows(2).all(|w| w[1].0 >= w[0].0 - 1e-12),
        "the profile climbs: {pts:?}"
    );
    pts
}

/// The height of the wall rail.
fn top(p: &[(f64, f64)]) -> f64 {
    p.last().unwrap().0
}

/// The level reach past the wall at height `h`, along the stretch of the
/// profile that spans height `at`.
fn reach_on(p: &[(f64, f64)], at: f64, h: f64) -> f64 {
    let s = p
        .windows(2)
        .find(|w| w[0].0 <= at && at <= w[1].0 && w[1].0 - w[0].0 > 1e-12)
        .expect("a stretch of the profile at that height");
    s[0].1 + (s[1].1 - s[0].1) * (h - s[0].0) / (s[1].0 - s[0].0)
}

fn reach(p: &[(f64, f64)], h: f64) -> f64 {
    reach_on(p, h, h)
}

/// The heights at which either profile bends, from the plate up to `to`.
fn bends(a: &[(f64, f64)], b: &[(f64, f64)], from: f64, to: f64) -> Vec<f64> {
    let mut hs: Vec<f64> = a
        .iter()
        .chain(b)
        .map(|p| p.0)
        .filter(|&h| h > from + 1e-12 && h < to - 1e-12)
        .chain([from, to])
        .collect();
    hs.sort_by(f64::total_cmp);
    hs.dedup_by(|x, y| (*x - *y).abs() < 1e-12);
    hs
}

/// The volume past both walls of a square corner under both profiles: at
/// each height a rectangle of the two reaches. Simpson's rule is exact
/// between bends, where each reach is linear in height.
fn corner_volume(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    bends(a, b, 0.0, top(a).min(top(b)))
        .windows(2)
        .map(|w| {
            let (lo, hi) = (w[0], w[1]);
            let mid = (lo + hi) / 2.0;
            let area = |h: f64| reach_on(a, mid, h) * reach_on(b, mid, h);
            (hi - lo) / 6.0 * (area(lo) + 4.0 * area(mid) + area(hi))
        })
        .sum()
}

/// One blend alone on one base edge: the section between the two end walls.
fn single_volume(b: &Boss, profile: &BlendProfile) -> f64 {
    let (site, sec) = edge_one(b, profile);
    swept_volume(&sec, &site)
}

fn corner_of(b: &Boss, p: &BlendProfile, q: &BlendProfile) -> f64 {
    corner_volume(&level_profile(b, p), &level_profile(b, q))
}

/// What blends on edges 1 and 2 add together.
fn pair_volume(b: &Boss, p: &BlendProfile, q: &BlendProfile) -> f64 {
    single_volume(b, p) + single_volume(b, q) + corner_of(b, p, q)
}

/// What blends on all four base edges add together.
fn ring_volume(b: &Boss, p: [&BlendProfile; 4]) -> f64 {
    (0..4)
        .map(|i| single_volume(b, p[i]) + corner_of(b, p[i], p[(i + 1) % 4]))
        .sum()
}

fn added(b: &Boss, doc: &Document) -> f64 {
    signed_volume(doc.object(b.o).unwrap()) - signed_volume(b.plain.object(b.plain_o).unwrap())
}

fn assert_volume(b: &Boss, doc: &Document, want: f64, what: &str) {
    let got = added(b, doc);
    assert!(
        (got - want).abs() <= 1e-6 * want,
        "{what}: added {:.6} mm^3, wants {:.6}",
        got * 1e9,
        want * 1e9
    );
}

/// The point of the corner between edges 1 and 2 at height `h`, `past_y`
/// beyond the wall of edge 1 and `past_x` beyond the wall of edge 2.
fn corner_point(b: &Boss, h: f64, past_x: f64, past_y: f64) -> Point3 {
    let wall = 10.0 * MM - h * b.lean;
    p3(wall + past_x, -wall - past_y, 4.0 * MM + h)
}

/// The corners of the crease where the two surfaces meet, from the plate up,
/// one at each height where a ruling of either blend ends on it, including
/// where the crease runs straight through that height.
fn crease(b: &Boss, p: &BlendProfile, q: &BlendProfile) -> Vec<Point3> {
    let (a, c) = (level_profile(b, p), level_profile(b, q));
    let mut pts: Vec<Point3> = Vec::new();
    for w in bends(&a, &c, 0.0, top(&a).min(top(&c))).windows(2) {
        let mid = (w[0] + w[1]) / 2.0;
        for h in [w[0], w[1]] {
            let x = corner_point(b, h, reach_on(&c, mid, h), reach_on(&a, mid, h));
            if pts.last().is_none_or(|l| !l.approx_eq(x, 1e-10)) {
                pts.push(x);
            }
        }
    }
    pts
}

fn edge_at(obj: &Object, a: Point3, b: Point3) -> Option<EdgeId> {
    obj.edges().keys().find(|&e| {
        let (p, q) = obj.edge_endpoints(e).unwrap();
        (p.approx_eq(a, 1e-9) && q.approx_eq(b, 1e-9))
            || (p.approx_eq(b, 1e-9) && q.approx_eq(a, 1e-9))
    })
}

fn reading(obj: &Object, a: Point3, b: Point3, what: &str) -> EdgeSmoothness {
    let e = edge_at(obj, a, b).unwrap_or_else(|| panic!("{what}: no edge {a:?} - {b:?}"));
    obj.edge_smoothness(e)
}

/// The blend feature on base edge `side`: the one reaching that edge's far
/// plate rail end.
fn feature_on(b: &Boss, doc: &Document, side: usize, profile: &BlendProfile) -> BlendFeature {
    let setback = level_profile(b, profile)[0].1;
    // Edge 1's frame puts its far end at -x and its near end at +x; edges 2
    // and 4 are read from the end away from the corner with edge 1 or 3.
    let x = if side % 2 == 1 { -10.0 } else { 10.0 };
    let far = turned(side, p3(x * MM, -10.0 * MM - setback, 4.0 * MM));
    let obj = doc.object(b.o).unwrap();
    let mut hits: Vec<BlendFeature> = doc
        .blend_features(b.o)
        .unwrap()
        .into_iter()
        .filter(|f| {
            f.faces.iter().any(|&x| {
                obj.loop_positions(obj.faces()[x].outer_loop)
                    .any(|p| p.approx_eq(far, 1e-9))
            })
        })
        .collect();
    assert_eq!(hits.len(), 1, "one blend on edge {side} reaching {far:?}");
    hits.remove(0)
}

fn assert_features(b: &Boss, doc: &Document, count: usize, what: &str) {
    let feats = doc.blend_features(b.o).unwrap();
    assert_eq!(feats.len(), count, "{what}: {feats:?}");
    assert!(feats.iter().all(|f| f.intact), "{what}: {feats:?}");
}

fn assert_size(f: &BlendFeature, profile: &BlendProfile, what: &str) {
    let want = profile.size().unwrap();
    let got = f.size.expect("a size");
    assert!(
        (got - want).abs() <= 1e-6 * want,
        "{what}: size {got}, wants {want}"
    );
    let kind = matches!(profile, BlendProfile::Chamfer { .. });
    assert_eq!(f.kind == BlendKind::Chamfer, kind, "{what}: {:?}", f.kind);
}

fn assert_clean(obj: &Object, what: &str) {
    assert_valid_solid(obj);
    let straight = vertices_on_straight_edges(obj);
    assert!(
        straight.is_empty(),
        "{what}: vertices on straight edges {straight:?}"
    );
    let wrong = wrong_edge_reading(obj);
    assert!(wrong.is_none(), "{what}: {}", wrong.unwrap());
}

/// The boss's vertical edge at the corner still stands sharp from its top
/// down to height `h`.
fn assert_corner_edge_stands(b: &Boss, obj: &Object, h: f64, what: &str) {
    let down = corner_point(b, h, 0.0, 0.0);
    let up = corner_point(b, 5.0 * MM, 0.0, 0.0);
    let e = edge_at(obj, up, down)
        .unwrap_or_else(|| panic!("{what}: the corner edge down to {down:?} is not there"));
    assert_eq!(obj.edge_smoothness(e), EdgeSmoothness::Hard, "{what}");
    let (f, g) = obj.edge_faces_for_test(e).unwrap();
    assert!(
        obj.faces()[f].blend.is_none() && obj.faces()[g].blend.is_none(),
        "{what}: the corner edge was blended"
    );
}

/// Everything the corner between blends `p` on edge 1 and `q` on edge 2 must
/// be, the two made as `blends` features.
fn assert_corner(
    b: &Boss,
    doc: &Document,
    p: &BlendProfile,
    q: &BlendProfile,
    blends: usize,
    what: &str,
) {
    let obj = doc.object(b.o).unwrap();
    assert_clean(obj, what);
    assert_features(b, doc, blends, what);
    if blends == 2 {
        let (one, two) = (feature_on(b, doc, 1, p), feature_on(b, doc, 2, q));
        assert_ne!(one.id, two.id, "{what}");
        assert_size(&one, p, what);
        assert_size(&two, q, what);
    }
    assert_volume(b, doc, pair_volume(b, p, q), what);

    let (a, c) = (level_profile(b, p), level_profile(b, q));
    let (h1, h2) = (top(&a), top(&c));
    // The crease: every corner a vertex, each stretch a sharp edge.
    let line = crease(b, p, q);
    for w in line.windows(2) {
        assert_eq!(
            reading(obj, w[0], w[1], what),
            EdgeSmoothness::Hard,
            "{what}: the crease at {w:?}"
        );
    }
    // The old corner at the foot is gone.
    assert!(
        !has_vertex(obj, corner_point(b, 0.0, 0.0, 0.0)),
        "{what}: the old corner is left"
    );
    assert_corner_edge_stands(b, obj, h1.max(h2), what);

    // The four rails run from the far ends to the corner.
    let far = |h: f64| 10.0 * MM - h * b.lean;
    let foot = *line.first().unwrap();
    // A wall rail: the taller blend ends in the other wall's plane, the
    // lower one runs on until it meets the taller one's profile.
    let past = |mine: f64, theirs: f64, other: &[(f64, f64)]| {
        if mine >= theirs - 1e-12 {
            0.0
        } else {
            reach(other, mine)
        }
    };
    let rails = [
        (p, "plate rail 1", p3(-far(0.0), foot.y, foot.z), foot),
        (q, "plate rail 2", p3(foot.x, far(0.0), foot.z), foot),
        (
            p,
            "wall rail 1",
            p3(-far(h1), -far(h1), 4.0 * MM + h1),
            corner_point(b, h1, past(h1, h2, &c), 0.0),
        ),
        (
            q,
            "wall rail 2",
            p3(far(h2), far(h2), 4.0 * MM + h2),
            corner_point(b, h2, 0.0, past(h2, h1, &a)),
        ),
    ];
    for (profile, name, from, to) in rails {
        let got = reading(obj, from, to, &format!("{what}: {name}"));
        match profile {
            BlendProfile::Round { .. } => {
                assert_eq!(got, EdgeSmoothness::Tangent, "{what}: {name}")
            }
            BlendProfile::Chamfer { .. } => {
                assert_eq!(got, EdgeSmoothness::Hard, "{what}: {name}")
            }
            _ => {}
        }
    }

    // Upright walls: each loses the band under its own blend, and keeps the
    // part of the other blend's flat end that stands above that band.
    if b.lean == 0.0 {
        for (side, mine, other) in [(1, &a, &c), (2, &c, &a)] {
            let n = turned(side, p3(0.0, -1.0, 0.0)) - p3(0.0, 0.0, 0.0);
            let plane = Plane::from_point_normal(turned(side, mm(0.0, -10.0, 4.0)), n).unwrap();
            let was = face_area(
                b.plain.object(b.plain_o).unwrap(),
                face_on(b.plain.object(b.plain_o).unwrap(), &plane, "a wall"),
            );
            let now = face_area(obj, face_on(obj, &plane, "a wall"));
            let (lo, hi) = (top(mine), top(other));
            let ear: f64 = if hi > lo + 1e-12 {
                bends(other, &[], lo, hi)
                    .windows(2)
                    .map(|w| {
                        let mid = (w[0] + w[1]) / 2.0;
                        (w[1] - w[0]) * reach_on(other, mid, mid)
                    })
                    .sum()
            } else {
                0.0
            };
            let want = was - LEN * lo + ear;
            assert!(
                (now - want).abs() <= 1e-6 * want,
                "{what}: wall {side} has {:.6} mm^2, wants {:.6}",
                now * 1e6,
                want * 1e6
            );
            // The end's own outline above the lower rail.
            if hi > lo + 1e-12 {
                let face = face_on(obj, &plane, "a wall");
                for &(h, l) in other.iter().filter(|v| v.0 > lo + 1e-12) {
                    let x = if side == 2 {
                        corner_point(b, h, 0.0, l)
                    } else {
                        corner_point(b, h, l, 0.0)
                    };
                    assert!(
                        has_point(obj, face, x),
                        "{what}: wall {side} misses the end's point {x:?}"
                    );
                }
            }
        }
    }
}

// ------------------------------------------- the helpers, on solid ground

fn assert_mm3(got: f64, want: f64, what: &str) {
    assert!(
        (got * 1e9 - want).abs() < 1e-6,
        "{what}: {} mm^3",
        got * 1e9
    );
}

#[test]
fn reference_the_corner_integral_gives_the_stated_volumes() {
    let b = boss(UPRIGHT);
    let v = |x: f64, y: f64| pair_volume(&b, &round(x * MM), &round(y * MM));
    assert_mm3(v(1.0, 0.2), 4.656_506, "1 and 0.2");
    assert_mm3(v(0.2, 1.0), 4.656_506, "0.2 and 1");
    assert_mm3(v(3.0, 1.0), 45.166_019, "3 and 1");
    assert_mm3(v(1.0, 3.0), 45.166_019, "1 and 3");
    let r = round(1.0 * MM);
    assert_mm3(ring_volume(&b, [&r; 4]), 18.293_007, "four at 1");
}

#[test]
fn reference_the_integral_matches_four_edges_in_one_command() {
    for k in [UPRIGHT] {
        let b = boss(k);
        for profile in [
            round(1.0 * MM),
            round(3.0 * MM),
            chamfer(1.0 * MM, 1.0 * MM),
            chamfer(1.0 * MM, 0.5 * MM),
        ] {
            let doc = one_command(&b, &[1, 2, 3, 4], &profile);
            assert_volume(
                &b,
                &doc,
                ring_volume(&b, [&profile; 4]),
                &format!("{profile:?}"),
            );
        }
    }
    let b = boss(UPRIGHT);
    let doc = one_command(&b, &[1, 2, 3, 4], &round(1.0 * MM));
    assert_eq!(doc.object(b.o).unwrap().faces().len(), 35);
}

/// The whole corner check, on corners that need no trimming: two edges
/// rounded in one command.
#[test]
fn reference_the_corner_check_passes_on_two_edges_in_one_command() {
    let b = boss(UPRIGHT);
    for profile in [round(1.0 * MM), chamfer(1.0 * MM, 1.0 * MM)] {
        let doc = one_command(&b, &[1, 2], &profile);
        assert_corner(&b, &doc, &profile, &profile, 1, &format!("{profile:?}"));
    }
}

#[test]
fn reference_every_profile_used_here_climbs_from_plate_to_wall() {
    for k in [UPRIGHT, LEANING[0], LEANING[1]] {
        let b = boss(k);
        for p in [
            round(1.0 * MM),
            chamfer(1.0 * MM, 0.5 * MM),
            bundled("builtin:ogee", 1.0 * MM),
            bundled("builtin:cavetto", 0.5 * MM),
        ] {
            level_profile(&b, &p);
        }
    }
}

// ------------------------------------------------- unequal rounds in pairs

fn check_builds(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let doc = pair(b, p, q);
    assert_corner(b, &doc, p, q, 2, &format!("{p:?} then {q:?}"));
}

/// The same two blends made in the other order: the same solid, the same
/// volume.
fn check_order(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let one = pair(b, p, q);
    let other = must(b, &[(2, q), (1, p)]);
    assert!(
        same(one.object(b.o).unwrap(), other.object(b.o).unwrap()),
        "{p:?} and {q:?}: the order of the commands changed the solid"
    );
    let (x, y) = (added(b, &one), added(b, &other));
    assert!((x - y).abs() <= 1e-9 * x, "{x:e} vs {y:e}");
}

/// The blends of the mirrored pair add the same volume.
fn check_mirrored(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let (x, y) = (added(b, &pair(b, p, q)), added(b, &pair(b, q, p)));
    assert!((x - y).abs() <= 1e-9 * x, "{p:?} {q:?}: {x:e} vs {y:e}");
    assert_volume(b, &pair(b, p, q), pair_volume(b, p, q), "mirrored");
}

/// Removing either blend leaves the other as it is made alone.
fn check_remove_either(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let doc = pair(b, p, q);
    for (gone, kept_side, kept) in [(1, 2, q), (2, 1, p)] {
        let what = format!("{p:?} {q:?}, edge {gone} removed");
        let removed = if gone == 1 { p } else { q };
        let id = feature_on(b, &doc, gone, removed).id;
        let mut d = doc.clone();
        d.remove_blend(b.o, id)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_features(b, &d, 1, &what);
        assert_size(&d.blend_features(b.o).unwrap()[0], kept, &what);
        let alone = must(b, &[(kept_side, kept)]);
        let (got, want) = (d.object(b.o).unwrap(), alone.object(b.o).unwrap());
        assert_clean(got, &what);
        assert!(same(got, want), "{what}: not the other blend made alone");
        // Then the other comes off too: the boss as it was.
        let last = d.blend_features(b.o).unwrap()[0].id;
        d.remove_blend(b.o, last)
            .unwrap_or_else(|e| panic!("{what}: the second removal: {e:?}"));
        assert!(
            same(d.object(b.o).unwrap(), b.plain.object(b.plain_o).unwrap()),
            "{what}: the boss did not come back"
        );
    }
}

fn check_remove_both_hash(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let doc = pair(b, p, q);
    for first in [1, 2] {
        let mut d = doc.clone();
        let id = feature_on(b, &d, first, if first == 1 { p } else { q }).id;
        d.remove_blend(b.o, id).unwrap();
        let last = d.blend_features(b.o).unwrap()[0].id;
        d.remove_blend(b.o, last).unwrap();
        assert_eq!(
            d.state_hash(),
            b.plain.state_hash(),
            "{p:?} {q:?}, edge {first} removed first: the state hash differs"
        );
    }
}

/// Resizes the blend on edge `side` to `to` and checks the corner that
/// results against the pair made fresh at those sizes.
fn check_one_resize(b: &Boss, doc: &Document, sizes: [&BlendProfile; 2], side: usize, to: f64) {
    let [p, q] = sizes;
    let old = sizes[side - 1];
    let new = old.scaled(to / old.size().unwrap());
    let (np, nq) = if side == 1 {
        (new.clone(), q.clone())
    } else {
        (p.clone(), new.clone())
    };
    let what = format!("{p:?} {q:?}, edge {side} resized to {to}");
    let id = feature_on(b, doc, side, old).id;
    let mut d = doc.clone();
    let before = d.state_hash();
    d.resize_blend(b.o, id, &new)
        .unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let merged =
        (np.size().unwrap() - nq.size().unwrap()).abs() < 1e-12 && np.scaled(1.0) == nq.scaled(1.0);
    if merged {
        assert_features(b, &d, 1, &what);
        assert_size(&d.blend_features(b.o).unwrap()[0], &np, &what);
        assert_corner(b, &d, &np, &nq, 1, &what);
        let both = one_command(b, &[1, 2], &np);
        assert!(
            same(d.object(b.o).unwrap(), both.object(b.o).unwrap()),
            "{what}: not both edges in one command"
        );
    } else {
        assert_corner(b, &d, &np, &nq, 2, &what);
        let fresh = pair(b, &np, &nq);
        assert!(
            same(d.object(b.o).unwrap(), fresh.object(b.o).unwrap()),
            "{what}: not the pair made fresh"
        );
    }
    let after = d.state_hash();
    d.undo().unwrap();
    assert_eq!(d.state_hash(), before, "{what}: undo");
    d.redo().unwrap();
    assert_eq!(d.state_hash(), after, "{what}: redo");
}

/// Each blend grown, shrunk, and taken past the other.
fn check_resize(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let doc = pair(b, p, q);
    for side in [1, 2] {
        let (mine, other) = if side == 1 { (p, q) } else { (q, p) };
        let (s, o) = (mine.size().unwrap(), other.size().unwrap());
        let past = if s < o { o * 1.25 } else { o * 0.75 };
        for to in [s * 0.8, s * 1.4, past] {
            check_one_resize(b, &doc, [p, q], side, to);
        }
    }
}

/// Resizing either blend to the other's size makes them one.
fn check_resize_to_merge(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let doc = pair(b, p, q);
    check_one_resize(b, &doc, [p, q], 1, q.size().unwrap());
    check_one_resize(b, &doc, [p, q], 2, p.size().unwrap());
}

macro_rules! unequal_rounds {
    ($module:ident, $a:expr, $b:expr) => {
        mod $module {
            use super::*;

            fn run(check: fn(&Boss, &BlendProfile, &BlendProfile)) {
                check(&boss(UPRIGHT), &round($a * MM), &round($b * MM));
            }

            #[test]
            fn builds_as_two_blends_meeting_in_a_crease() {
                run(check_builds);
            }

            #[test]
            fn does_not_depend_on_the_order_of_the_commands() {
                run(check_order);
            }

            #[test]
            fn adds_what_the_mirrored_pair_adds() {
                run(check_mirrored);
            }

            #[test]
            fn removing_either_leaves_the_other_as_made_alone() {
                run(check_remove_either);
            }

            #[test]
            fn removing_both_returns_the_state_hash() {
                run(check_remove_both_hash);
            }

            #[test]
            fn resizes_either_way() {
                run(check_resize);
            }

            #[test]
            fn resized_to_the_others_size_merges() {
                run(check_resize_to_merge);
            }
        }
    };
}

unequal_rounds!(rounds_1_and_02, 1.0, 0.2);
unequal_rounds!(rounds_02_and_1, 0.2, 1.0);
unequal_rounds!(rounds_3_and_1, 3.0, 1.0);
unequal_rounds!(rounds_1_and_3, 1.0, 3.0);
unequal_rounds!(rounds_1_and_05, 1.0, 0.5);
unequal_rounds!(rounds_2_and_1, 2.0, 1.0);
unequal_rounds!(rounds_05_and_1, 0.5, 1.0);

#[test]
fn the_stated_volumes_are_added_by_unequal_rounds() {
    let b = boss(UPRIGHT);
    for (x, y, want) in [
        (1.0, 0.2, 4.656_506),
        (0.2, 1.0, 4.656_506),
        (3.0, 1.0, 45.166_019),
        (1.0, 3.0, 45.166_019),
    ] {
        let doc = pair(&b, &round(x * MM), &round(y * MM));
        assert_mm3(added(&b, &doc), want, &format!("{x} and {y}"));
    }
}

/// At a ratio of one half the lower round's wall rail lands exactly on a
/// corner of the taller one's end: one vertex there, shared.
#[test]
fn a_rail_landing_on_a_corner_of_the_other_end_shares_the_vertex() {
    let b = boss(UPRIGHT);
    for (x, y) in [(1.0, 0.5), (0.5, 1.0)] {
        let (p, q) = (round(x * MM), round(y * MM));
        // Four sixths of the way up the 1 mm arc stands 0.5 mm high.
        let tall = level_profile(&b, &round(1.0 * MM));
        let (h, l) = tall[4];
        assert!((h - 0.5 * MM).abs() < 1e-12, "{h}");
        let at = if x > y {
            corner_point(&b, h, 0.0, l)
        } else {
            corner_point(&b, h, l, 0.0)
        };
        let doc = pair(&b, &p, &q);
        let obj = doc.object(b.o).unwrap();
        let near: Vec<Point3> = obj
            .vertices()
            .values()
            .map(|v| v.position)
            .filter(|v| v.approx_eq(at, 1e-6))
            .collect();
        assert_eq!(near.len(), 1, "{x} and {y}: vertices at {at:?}: {near:?}");
        let all: Vec<Point3> = obj.vertices().values().map(|v| v.position).collect();
        for (i, u) in all.iter().enumerate() {
            assert!(
                all[i + 1..].iter().all(|v| !u.approx_eq(*v, 1e-7)),
                "{x} and {y}: two vertices at {u:?}"
            );
        }
        assert_corner(&b, &doc, &p, &q, 2, &format!("{x} and {y}"));
    }
}

// ---------------------------------------------------------- equal blends

fn equal_in_turn(profiles: &[BlendProfile]) {
    let b = boss(UPRIGHT);
    for profile in profiles {
        let what = format!("{profile:?} twice");
        let doc = pair(&b, profile, profile);
        assert_corner(&b, &doc, profile, profile, 1, &what);
        assert_size(&doc.blend_features(b.o).unwrap()[0], profile, &what);
        let both = one_command(&b, &[1, 2], profile);
        assert!(
            same(doc.object(b.o).unwrap(), both.object(b.o).unwrap()),
            "{what}: not both edges in one command"
        );
    }
}

#[test]
fn equal_blends_made_one_at_a_time_are_both_edges_in_one_command() {
    equal_in_turn(&[round(MM), round(0.5 * MM), chamfer(MM, MM)]);
}

/// The first setback stays on the plate when the two merge.
#[test]
fn equal_asymmetric_chamfers_merge_without_swapping_their_setbacks() {
    equal_in_turn(&[chamfer(MM, 0.5 * MM)]);
}

/// What the equal blends of three edges in turn must come to.
#[test]
fn three_base_edges_in_one_command_run_out_at_both_ends() {
    let b = boss(UPRIGHT);
    let r = round(MM);
    let doc = one_command(&b, &[1, 2, 3], &r);
    assert_clean(doc.object(b.o).unwrap(), "three edges");
    let want = 3.0 * single_volume(&b, &r) + 2.0 * corner_of(&b, &r, &r);
    assert_volume(&b, &doc, want, "three edges");
}

/// Rounds of one radius along straight edges of the upright boss have planar
/// facets, even where they run on into the corner: each facet of each edge
/// stays one face, none cut into a fan of triangles.
#[test]
fn straight_rounds_of_constant_size_keep_their_facets_whole_at_the_corner() {
    let b = boss(UPRIGHT);
    for (x, y) in [(1.0, 1.0), (1.0, 0.5), (0.5, 1.0), (1.0, 0.2), (3.0, 1.0)] {
        let what = format!("{x} and {y} mm");
        let doc = pair(&b, &round(x * MM), &round(y * MM));
        let obj = doc.object(b.o).unwrap();
        let strips: Vec<FaceId> = obj
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| t.role == kernel::BlendRole::Strip))
            .map(|(id, _)| id)
            .collect();
        // Six facets along each of the two edges.
        assert_eq!(strips.len(), 12, "{what}: strip faces");
        for f in strips {
            let ring: Vec<Point3> = obj.loop_positions(obj.faces()[f].outer_loop).collect();
            assert!(ring.len() >= 4, "{what}: a fan triangle {ring:?}");
        }
    }
}

/// A whole facet chord of a round's flat end, in a face square to its edge,
/// is marked as a chord of that circle, on the ear a round grows past an
/// earlier blend's end as on the ear of a round alone.
#[test]
fn the_ear_past_an_earlier_end_is_marked_like_a_single_edges_ear() {
    let b = boss(UPRIGHT);
    let r = 0.75 * MM;
    // The center of the round on edge 2 in the plane of edge 1's wall, past
    // the old corner.
    let center = corner_point(&b, r, r, 0.0);
    let unmarked = |doc: &Document| {
        let obj = doc.object(b.o).unwrap();
        let on_end =
            |p: Point3| (p.y - center.y).abs() < 1e-9 && ((p - center).length() - r).abs() < 1e-9;
        let ear: Vec<EdgeId> = obj
            .edges()
            .keys()
            .filter(|&e| {
                let (p, q) = obj.edge_endpoints(e).unwrap();
                let (f, g) = obj.edge_faces_for_test(e).unwrap();
                on_end(p)
                    && on_end(q)
                    && (obj.faces()[f].blend.is_some() != obj.faces()[g].blend.is_some())
            })
            .collect();
        assert!(!ear.is_empty(), "no chord of the ear");
        ear.into_iter()
            .filter(|&e| {
                !obj.edges()[e].curve.is_some_and(|c| {
                    c.center.approx_eq(center, 1e-9) && (c.radius - r).abs() < 1e-9
                })
            })
            .map(|e| obj.edge_endpoints(e).unwrap())
            .collect::<Vec<_>>()
    };
    // The reference: the same ear on the round alone, whose edge ends at the
    // old corner and whose end face is the wall of edge 1.
    let alone = must(&b, &[(2, &round(r))]);
    let left = unmarked(&alone);
    assert!(left.is_empty(), "alone: unmarked chords {left:?}");
    // Past an earlier chamfer lower than it, at two heights.
    let mut wrong = Vec::new();
    for low in [0.5 * MM, 0.2 * MM] {
        let doc = pair(&b, &chamfer(MM, low), &round(r));
        let left = unmarked(&doc);
        if !left.is_empty() {
            wrong.push(format!(
                "past a chamfer {low:e} high: unmarked chords {left:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// ------------------------------------------------- unlike profiles in pairs

macro_rules! unlike_pair {
    ($module:ident, $p:expr, $q:expr) => {
        mod $module {
            use super::*;

            fn run(check: fn(&Boss, &BlendProfile, &BlendProfile)) {
                check(&boss(UPRIGHT), &$p, &$q);
            }

            #[test]
            fn builds_as_two_blends_meeting_in_a_crease() {
                run(check_builds);
            }

            #[test]
            fn does_not_depend_on_the_order_of_the_commands() {
                run(check_order);
            }

            #[test]
            fn removing_either_leaves_the_other_as_made_alone() {
                run(check_remove_either);
            }

            #[test]
            fn resizes_the_first() {
                run(|b, p, q| {
                    let doc = pair(b, p, q);
                    check_one_resize(b, &doc, [p, q], 1, p.size().unwrap() * 1.4);
                });
            }
        }
    };
}

unlike_pair!(
    chamfers_1_and_05,
    chamfer(MM, MM),
    chamfer(0.5 * MM, 0.5 * MM)
);
unlike_pair!(
    chamfers_05_and_1,
    chamfer(0.5 * MM, 0.5 * MM),
    chamfer(MM, MM)
);
unlike_pair!(
    chamfers_2_and_1,
    chamfer(2.0 * MM, 2.0 * MM),
    chamfer(MM, MM)
);
unlike_pair!(
    asymmetric_chamfer_and_chamfer,
    chamfer(MM, 0.5 * MM),
    chamfer(MM, MM)
);
unlike_pair!(round_1_and_chamfer_1, round(MM), chamfer(MM, MM));
unlike_pair!(
    round_1_and_chamfer_05,
    round(MM),
    chamfer(0.5 * MM, 0.5 * MM)
);
unlike_pair!(chamfer_1_and_round_05, chamfer(MM, MM), round(0.5 * MM));
// The chamfer is the larger by size and the lower at the wall.
unlike_pair!(
    low_chamfer_1_and_round_075,
    chamfer(MM, 0.5 * MM),
    round(0.75 * MM)
);
unlike_pair!(
    round_1_and_ogee_05,
    round(MM),
    bundled("builtin:ogee", 0.5 * MM)
);
unlike_pair!(
    ogee_1_and_round_05,
    bundled("builtin:ogee", MM),
    round(0.5 * MM)
);
unlike_pair!(
    cavetto_05_and_round_1,
    bundled("builtin:cavetto", 0.5 * MM),
    round(MM)
);

// Two shapes of one width are two profiles, not one.
unlike_pair!(
    ogee_1_and_cavetto_1,
    bundled("builtin:ogee", MM),
    bundled("builtin:cavetto", MM)
);

#[test]
fn a_chamfer_pair_resizes_past_either_chamfers_size() {
    check_resize(
        &boss(UPRIGHT),
        &chamfer(MM, MM),
        &chamfer(0.5 * MM, 0.5 * MM),
    );
}

// ------------------------------------------------------- a tapered round

/// A round on `side` picked as it stands, with `radii` at the start and the
/// end of its chain. The handles are given at the ends of the edge as it is
/// now, whatever its length.
fn add_taper(doc: &mut Document, o: ObjectId, side: usize, radii: [f64; 2]) -> Result<(), String> {
    let mut s = picked_spec(doc, o, side, &round(MM));
    let (p, q) = doc.object(o).unwrap().edge_endpoints(s.edges[0]).unwrap();
    s.handles = vec![
        RadiusHandle {
            at: 0.0,
            radius: radii[0],
        },
        RadiusHandle {
            at: (q - p).length(),
            radius: radii[1],
        },
    ];
    try_add(doc, o, side, s)
}

/// The taper alone on edge 1, from 1 mm at the start of its 20 mm chain to
/// 2 mm at the end, and its radius at the corner with edge 2.
fn taper_alone(b: &Boss) -> (Document, f64) {
    let mut doc = b.plain.clone();
    add_taper(&mut doc, b.o, 1, [MM, 2.0 * MM]).unwrap_or_else(|e| panic!("{e}"));
    // Which radius the taper has at the corner.
    let obj = doc.object(b.o).unwrap();
    let at_corner: Vec<f64> = [1.0, 2.0]
        .into_iter()
        .filter(|&x| has_vertex(obj, corner_point(b, 0.0, 0.0, x * MM)))
        .collect();
    assert_eq!(at_corner.len(), 1, "{at_corner:?}");
    (doc, at_corner[0] * MM)
}

/// `end` is the taper's radius at the corner, `r` the constant round's.
fn assert_tapered_corner(b: &Boss, doc: &Document, end: f64, r: f64, what: &str) {
    let obj = doc.object(b.o).unwrap();
    assert_clean(obj, what);
    assert_features(b, doc, 2, what);
    assert_corner_edge_stands(b, obj, end.max(r), what);
    assert!(
        !has_vertex(obj, corner_point(b, 0.0, 0.0, 0.0)),
        "{what}: the old corner is left"
    );
}

/// The volume of the taper beside the constant round: the taper's radius
/// past the corner is within what its slope gives over the other round's
/// size, which bounds the corner's volume both ways.
fn assert_tapered_volume(b: &Boss, doc: &Document, alone: &Document, end: f64, r: f64, what: &str) {
    // The taper on its own is specified with the single edge's blends; here
    // it is the base the pair's volume is measured from: similar sections
    // growing linearly along the edge.
    let taper = added(b, alone);
    let nominal = single_volume(b, &round(MM)) * 7.0 / 3.0;
    assert!((taper - nominal).abs() <= 2e-3 * nominal, "{taper:e}");
    let slope = MM / LEN;
    let corner = |end: f64| corner_of(b, &round(end), &round(r));
    let base = taper + single_volume(b, &round(r));
    let (lo, hi) = (
        base + corner(end - slope * r),
        base + corner(end + slope * r),
    );
    let got = added(b, doc);
    assert!(
        got >= lo * (1.0 - 1e-6) && got <= hi * (1.0 + 1e-6),
        "{what}: added {:.6} mm^3, wants {:.6} to {:.6}",
        got * 1e9,
        lo * 1e9,
        hi * 1e9
    );
}

/// The tapered round first, then a constant round beside it.
fn taper_then_round(b: &Boss, r: f64, what: &str) -> (Document, Document, f64) {
    let (alone, end) = taper_alone(b);
    let mut doc = alone.clone();
    let s = picked_spec(&doc, b.o, 2, &round(r));
    try_add(&mut doc, b.o, 2, s).unwrap_or_else(|e| panic!("{what}: {e}"));
    (doc, alone, end)
}

fn tapered_then_round(r: f64) {
    let b = boss(UPRIGHT);
    let what = format!("a taper then {} mm", r / MM);
    let (mut doc, alone, end) = taper_then_round(&b, r, &what);
    assert_tapered_corner(&b, &doc, end, r, &what);
    assert_tapered_volume(&b, &doc, &alone, end, r, &what);
    // Taking the constant round off leaves the taper as it was.
    let id = feature_on(&b, &doc, 2, &round(r)).id;
    doc.remove_blend(b.o, id)
        .unwrap_or_else(|e| panic!("{what}: remove: {e:?}"));
    assert!(
        same(doc.object(b.o).unwrap(), alone.object(b.o).unwrap()),
        "{what}: not the taper made alone"
    );
}

/// The constant round first, then the taper on the edge it has lengthened
/// by its own size past the old corner. The radii asked at the ends of that
/// longer edge are those of the same straight-line radius law as the taper
/// made first, so the two orders describe one solid.
fn round_then_tapered(r: f64) {
    let b = boss(UPRIGHT);
    let what = format!("{} mm then a taper", r / MM);
    let (first, alone, end) = taper_then_round(&b, r, &what);
    let far = 3.0 * MM - end;
    // The law carried on past the old corner to the new end of the edge.
    let beyond = end + (end - far) * r / LEN;
    // The taper's chain starts where it has its 1 mm radius.
    let radii = if end < far {
        [beyond, far]
    } else {
        [far, beyond]
    };
    let round_alone = must(&b, &[(2, &round(r))]);
    let mut doc = round_alone.clone();
    let obj = doc.object(b.o).unwrap();
    let (p, q) = obj.edge_endpoints(base_edge(obj, 1)).unwrap();
    assert!(
        ((q - p).length() - (LEN + r)).abs() < 1e-9,
        "{what}: edge 1 runs on past the old corner"
    );
    add_taper(&mut doc, b.o, 1, radii).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_tapered_corner(&b, &doc, end, r, &what);
    assert_tapered_volume(&b, &doc, &alone, end, r, &what);
    assert!(
        same(doc.object(b.o).unwrap(), first.object(b.o).unwrap()),
        "{what}: the order of the commands changed the solid"
    );
    // Either comes off and leaves the other as it is made alone.
    for (side, size, kept, name) in [
        (1, far, &round_alone, "the round"),
        (2, r, &alone, "the taper"),
    ] {
        let id = feature_on(&b, &doc, side, &round(size)).id;
        let mut d = doc.clone();
        d.remove_blend(b.o, id)
            .unwrap_or_else(|e| panic!("{what}: remove edge {side}: {e:?}"));
        assert!(
            same(d.object(b.o).unwrap(), kept.object(b.o).unwrap()),
            "{what}: not {name} made alone"
        );
    }
}

#[test]
fn a_round_smaller_than_an_earlier_taper_is_trimmed_against_it() {
    tapered_then_round(0.5 * MM);
}

#[test]
fn a_round_larger_than_an_earlier_taper_builds() {
    tapered_then_round(3.0 * MM);
}

#[test]
fn a_taper_beside_an_earlier_smaller_round_builds() {
    round_then_tapered(0.5 * MM);
}

#[test]
fn a_taper_beside_an_earlier_larger_round_builds() {
    round_then_tapered(3.0 * MM);
}

/// A round on the next edge larger than the taper is built first, and the
/// taper's straight-line radius law is carried on past the old corner. Where
/// that law would reach zero or less before it gets to the new end of the
/// edge, the round is refused as too large.
#[test]
fn a_taper_that_would_run_out_of_radius_in_the_corner_is_a_size_refusal() {
    let b = boss(UPRIGHT);
    // From 3 mm at the far end to 0.1 mm at the corner: carried 3 mm past
    // the corner, the law is below zero.
    let (far, end) = (3.0 * MM, 0.1 * MM);
    assert!(end - (far - end) / LEN * 3.0 * MM < 0.0);
    let tapered = |radii: [f64; 2]| {
        let mut doc = b.plain.clone();
        add_taper(&mut doc, b.o, 1, radii).unwrap_or_else(|e| panic!("{radii:?}: {e}"));
        has_vertex(doc.object(b.o).unwrap(), corner_point(&b, 0.0, 0.0, end)).then_some(doc)
    };
    let mut doc = tapered([far, end])
        .or_else(|| tapered([end, far]))
        .expect("a taper with its small end at the corner");
    let s = picked_spec(&doc, b.o, 2, &round(3.0 * MM));
    let hash = doc.state_hash();
    match doc.blend_edges(b.o, &s) {
        Err(kernel::DocumentError::Blend(kernel::BlendError::RadiusTooLarge { max, .. })) => {
            assert!(max > 0.0 && max < 3.0 * MM, "max {max}");
        }
        other => panic!("wants a size refusal, got {:?}", other.map(|(r, _)| r)),
    }
    assert_eq!(doc.state_hash(), hash, "the document changed");
}

// ------------------------------------------------------- four in sequence

const ORDERS: [[usize; 4]; 2] = [[1, 2, 3, 4], [1, 3, 2, 4]];

/// The four edges one command each, edge `i` at `p[i - 1]`.
fn ring(b: &Boss, order: [usize; 4], p: [&BlendProfile; 4]) -> Document {
    let steps: Vec<(usize, &BlendProfile)> = order.iter().map(|&s| (s, p[s - 1])).collect();
    made(b, &steps).unwrap_or_else(|e| panic!("order {order:?}: {e}"))
}

fn four_equal(profile: BlendProfile, order: [usize; 4]) {
    let b = boss(UPRIGHT);
    let what = format!("{profile:?} four in order {order:?}");
    let doc = ring(&b, order, [&profile; 4]);
    let obj = doc.object(b.o).unwrap();
    assert_clean(obj, &what);
    assert_features(&b, &doc, 1, &what);
    assert_size(&doc.blend_features(b.o).unwrap()[0], &profile, &what);
    assert_volume(&b, &doc, ring_volume(&b, [&profile; 4]), &what);
    let all = one_command(&b, &[1, 2, 3, 4], &profile);
    let all = all.object(b.o).unwrap();
    assert_eq!(obj.faces().len(), all.faces().len(), "{what}");
    assert!(same(obj, all), "{what}: not all four in one command");
}

#[test]
fn four_equal_rounds_in_turn_are_all_four_in_one_command() {
    for order in ORDERS {
        four_equal(round(MM), order);
        let b = boss(UPRIGHT);
        let r = round(MM);
        let doc = ring(&b, order, [&r; 4]);
        assert_eq!(doc.object(b.o).unwrap().faces().len(), 35);
        assert_mm3(added(&b, &doc), 18.293_007, "four at 1 mm");
    }
}

#[test]
fn four_equal_chamfers_in_turn_are_all_four_in_one_command() {
    for order in ORDERS {
        four_equal(chamfer(MM, MM), order);
    }
}

fn four_rounds() -> [BlendProfile; 4] {
    [1.0, 0.5, 2.0, 0.2].map(|r| round(r * MM))
}

fn four_unequal(order: [usize; 4]) {
    let b = boss(UPRIGHT);
    let owned = four_rounds();
    let p = [&owned[0], &owned[1], &owned[2], &owned[3]];
    let what = format!("unequal four in order {order:?}");
    let doc = ring(&b, order, p);
    assert_clean(doc.object(b.o).unwrap(), &what);
    assert_features(&b, &doc, 4, &what);
    let feats = doc.blend_features(b.o).unwrap();
    let mut sizes: Vec<f64> = feats.iter().map(|f| f.size.expect("a size")).collect();
    sizes.sort_by(f64::total_cmp);
    for (got, want) in sizes.iter().zip([0.2, 0.5, 1.0, 2.0]) {
        assert!((got - want * MM).abs() <= 1e-6 * MM, "{what}: {sizes:?}");
    }
    assert_volume(&b, &doc, ring_volume(&b, p), &what);
}

#[test]
fn four_unequal_rounds_in_turn_round_the_boss() {
    four_unequal(ORDERS[0]);
}

#[test]
fn four_unequal_rounds_in_the_other_order_round_the_boss() {
    four_unequal(ORDERS[1]);
}

#[test]
fn four_unequal_rounds_do_not_depend_on_the_order() {
    let b = boss(UPRIGHT);
    let owned = four_rounds();
    let p = [&owned[0], &owned[1], &owned[2], &owned[3]];
    let (x, y) = (ring(&b, ORDERS[0], p), ring(&b, ORDERS[1], p));
    let (u, v) = (added(&b, &x), added(&b, &y));
    assert!((u - v).abs() <= 1e-9 * u, "{u:e} vs {v:e}");
    assert!(same(x.object(b.o).unwrap(), y.object(b.o).unwrap()));
}

// ------------------------------------------------------- a re-solve and ears

/// Every command here is picked with the default propagation, and every one
/// after the first, and each resize, solves the corner again beside a flat
/// end. None may carry a blend round that end and up the boss's corner.
#[test]
fn a_corner_solved_again_beside_a_flat_end_does_not_wrap_it() {
    let b = boss(UPRIGHT);
    let (r1, r2, r3) = (round(MM), round(0.5 * MM), round(2.0 * MM));
    let mut doc = pair(&b, &r1, &r2);
    assert_corner(&b, &doc, &r1, &r2, 2, "1 then 0.5");
    let id = feature_on(&b, &doc, 2, &r2).id;
    let r2b = round(0.7 * MM);
    doc.resize_blend(b.o, id, &r2b)
        .unwrap_or_else(|e| panic!("resize: {e:?}"));
    assert_corner(&b, &doc, &r1, &r2b, 2, "the smaller resized");
    let id = feature_on(&b, &doc, 1, &r1).id;
    let r1b = round(1.5 * MM);
    doc.resize_blend(b.o, id, &r1b)
        .unwrap_or_else(|e| panic!("resize: {e:?}"));
    assert_corner(&b, &doc, &r1b, &r2b, 2, "the larger resized");
    let s = picked_spec(&doc, b.o, 3, &r3);
    try_add(&mut doc, b.o, 3, s).unwrap_or_else(|e| panic!("{e}"));
    let obj = doc.object(b.o).unwrap();
    assert_clean(obj, "a third edge");
    assert_features(&b, &doc, 3, "a third edge");
    assert_corner_edge_stands(&b, obj, 1.5 * MM, "a third edge");
    let want = single_volume(&b, &r1b)
        + single_volume(&b, &r2b)
        + single_volume(&b, &r3)
        + corner_of(&b, &r1b, &r2b)
        + corner_of(&b, &r2b, &r3);
    assert_volume(&b, &doc, want, "a third edge");
}

// --------------------------------------------------------- leaning walls

fn leaning_pair(x: f64, y: f64) {
    for k in LEANING {
        let b = boss(k);
        let (p, q) = (round(x * MM), round(y * MM));
        let doc = made(&b, &[(1, &p), (2, &q)]).unwrap_or_else(|e| panic!("top {k}: {e}"));
        assert_corner(&b, &doc, &p, &q, 2, &format!("top {k}: {x} then {y}"));
    }
}

#[test]
fn equal_rounds_at_a_leaning_corner_meet_and_stay_two() {
    leaning_pair(1.0, 1.0);
    leaning_pair(0.5, 0.5);
}

#[test]
fn a_smaller_round_second_builds_at_a_leaning_corner() {
    leaning_pair(1.0, 0.5);
    leaning_pair(3.0, 1.0);
}

#[test]
fn a_larger_round_second_builds_at_a_leaning_corner() {
    leaning_pair(0.5, 1.0);
    leaning_pair(1.0, 3.0);
}

#[test]
fn removing_either_round_at_a_leaning_corner_leaves_the_other_as_made_alone() {
    let b = boss(0.85);
    check_remove_either(&b, &round(MM), &round(0.5 * MM));
    check_remove_either(&b, &round(MM), &round(MM));
}

#[test]
fn four_equal_rounds_in_turn_on_a_leaning_boss_stay_four() {
    let b = boss(0.85);
    let r = round(MM);
    let doc = ring(&b, ORDERS[0], [&r; 4]);
    assert_clean(doc.object(b.o).unwrap(), "leaning four");
    assert_features(&b, &doc, 4, "leaning four");
    assert_volume(&b, &doc, ring_volume(&b, [&r; 4]), "leaning four");
}

// ------------------------------------------------------- save and reopen

fn check_reopen(b: &Boss, p: &BlendProfile, q: &BlendProfile) {
    let doc = pair(b, p, q);
    let what = format!("{p:?} {q:?} reopened");
    let bytes = doc.save();
    let loaded = Document::load(&bytes).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(loaded.save(), bytes, "{what}: saved again differently");
    let ids = loaded.visible_object_ids();
    assert_eq!(ids.len(), 1, "{what}");
    let o = ids[0];
    let again = Boss { o, ..b.clone() };
    assert_corner(&again, &loaded, p, q, 2, &what);
    assert!(same(loaded.object(o).unwrap(), doc.object(b.o).unwrap()));
    // Still editable: each resizes, each comes off.
    for (side, mine, other_side, other) in [(1, p, 2, q), (2, q, 1, p)] {
        let id = feature_on(&again, &loaded, side, mine).id;
        let bigger = mine.scaled(1.4);
        let mut d = loaded.clone();
        d.resize_blend(o, id, &bigger)
            .unwrap_or_else(|e| panic!("{what}: resize edge {side}: {e:?}"));
        let (np, nq) = if side == 1 {
            (bigger.clone(), q.clone())
        } else {
            (p.clone(), bigger.clone())
        };
        assert_corner(&again, &d, &np, &nq, 2, &what);
        let mut d = loaded.clone();
        d.remove_blend(o, id)
            .unwrap_or_else(|e| panic!("{what}: remove edge {side}: {e:?}"));
        assert_features(&again, &d, 1, &what);
        let alone = must(b, &[(other_side, other)]);
        assert!(
            same(d.object(o).unwrap(), alone.object(b.o).unwrap()),
            "{what}: edge {side} removed"
        );
    }
}

#[test]
fn an_unequal_corner_saves_and_reopens_intact_and_editable() {
    let b = boss(UPRIGHT);
    for (x, y) in [(1.0, 0.5), (0.2, 1.0), (3.0, 1.0)] {
        check_reopen(&b, &round(x * MM), &round(y * MM));
    }
}

#[test]
fn an_unequal_leaning_corner_saves_and_reopens_intact_and_editable() {
    check_reopen(&boss(0.85), &round(MM), &round(0.5 * MM));
}

// ------------------------------------------------- Push/Pull on a facet

/// A Push/Pull on a strip facet of the round on edge `side` resizes that
/// round alone, and undoes.
fn check_push_facet(b: &Boss, p: &BlendProfile, q: &BlendProfile, side: usize) {
    let doc = pair(b, p, q);
    let mine = if side == 1 { p } else { q };
    let s0 = mine.size().unwrap();
    let obj = doc.object(b.o).unwrap();
    let facet: FaceId = feature_on(b, &doc, side, mine)
        .faces
        .into_iter()
        .filter(|&f| obj.faces()[f].blend.unwrap().role == kernel::BlendRole::Strip)
        .nth(2)
        .expect("a strip facet");
    // A Push/Pull moves the middle of the round's arc, which stands off the
    // corner by the radius times 1/sin(θ/2) − 1; pushing out along a
    // facet's normal grows a concave round.
    let (_, sec) = edge_one(b, mine);
    let theta = trig::acos(sec.u.dot(sec.w).clamp(-1.0, 1.0));
    let gap = 1.0 / trig::sin(theta / 2.0) - 1.0;
    // The facet's plane runs along the edge; push by a fifth of its distance
    // from it.
    let edge_point = turned(side, mm(0.0, -10.0, 4.0));
    let travel = obj.faces()[facet].plane.signed_distance(edge_point).abs();
    for sign in [1.0, -1.0] {
        let d = sign * 0.2 * travel;
        let what = format!("{p:?} {q:?}: facet of edge {side} pushed {d:e}");
        let new = round(s0 + d / gap);
        let (np, nq) = if side == 1 {
            (new.clone(), q.clone())
        } else {
            (p.clone(), new.clone())
        };
        let mut pushed = doc.clone();
        let before = pushed.state_hash();
        let out = pushed
            .push_pull_near_blend(PushSite::World, b.o, facet, d)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(matches!(out, BlendPush::Edited(_)), "{what}: {out:?}");
        assert_corner(b, &pushed, &np, &nq, 2, &what);
        let fresh = pair(b, &np, &nq);
        assert!(
            kernel::same_geometry_for_test(
                pushed.object(b.o).unwrap(),
                fresh.object(b.o).unwrap(),
                1e-8
            ),
            "{what}: not the pair made fresh"
        );
        let after = pushed.state_hash();
        pushed.undo().unwrap();
        assert_eq!(pushed.state_hash(), before, "{what}: undo");
        pushed.redo().unwrap();
        assert_eq!(pushed.state_hash(), after, "{what}: redo");
    }
}

#[test]
fn a_push_pull_on_the_larger_rounds_facet_resizes_it_and_undoes() {
    let b = boss(UPRIGHT);
    check_push_facet(&b, &round(MM), &round(0.5 * MM), 1);
    check_push_facet(&b, &round(MM), &round(3.0 * MM), 2);
}

#[test]
fn a_push_pull_on_the_smaller_rounds_facet_resizes_it_and_undoes() {
    let b = boss(UPRIGHT);
    check_push_facet(&b, &round(MM), &round(0.5 * MM), 2);
    check_push_facet(&b, &round(MM), &round(3.0 * MM), 1);
}

#[test]
fn undo_and_redo_walk_an_unequal_corner() {
    let b = boss(UPRIGHT);
    let (p, q) = (round(MM), round(0.5 * MM));
    let one = must(&b, &[(1, &p)]);
    let mut doc = pair(&b, &p, &q);
    let after = doc.state_hash();
    for _ in 0..3 {
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), one.state_hash());
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), after);
    }
    assert_corner(&b, &doc, &p, &q, 2, "after undo and redo");
}
