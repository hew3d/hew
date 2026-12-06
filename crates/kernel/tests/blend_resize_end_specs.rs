//! Executable specs for which way round a resized blend is built. A tapered
//! radius and a stopped end are distances from the chain's ends, and a
//! profile that is not its own mirror image has a first side, so a resize has
//! to count from the same end and keep the same side the blend was made with:
//! resizing blend `X` to the ask `S` equals a fresh blend of `S` on the solid
//! with `X` removed.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendSpec, BlendStops, BooleanOp, CornerStyle, Document, FaceId, ObjectId, Plane,
    Point3, RadiusHandle, Vec3,
};

const MM: f64 = 1e-3;
const LEN: f64 = 20.0 * MM;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

#[derive(Clone, Copy, Debug)]
enum Ask {
    Plain(f64),
    /// Radius at the chain's start and at its end.
    Taper(f64, f64),
    /// Radius, stop at the chain's start and at its end.
    Stop(f64, f64, f64),
    /// A custom profile by its bundled id, and its width.
    Shape(&'static str, f64),
    /// Setbacks on side A and on side B.
    Chamfer(f64, f64),
}

impl Ask {
    fn scaled(self, k: f64) -> Ask {
        match self {
            Ask::Plain(r) => Ask::Plain(r * k),
            Ask::Taper(a, b) => Ask::Taper(a * k, b * k),
            Ask::Stop(r, a, b) => Ask::Stop(r * k, a, b),
            Ask::Shape(id, w) => Ask::Shape(id, w * k),
            Ask::Chamfer(a, b) => Ask::Chamfer(a * k, b * k),
        }
    }

    fn profile(self) -> BlendProfile {
        match self {
            Ask::Plain(radius) | Ask::Taper(radius, _) | Ask::Stop(radius, _, _) => {
                BlendProfile::Round {
                    radius,
                    segments: 6,
                }
            }
            Ask::Shape(id, width) => {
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
            Ask::Chamfer(setback_a, setback_b) => BlendProfile::Chamfer {
                setback_a,
                setback_b,
            },
        }
    }
}

/// An edge by its ends, and the plane of the face to name as side A (`None`
/// leaves side A to the edge itself).
#[derive(Clone, Copy)]
struct Site {
    v: [Point3; 2],
    primary: Option<Vec3>,
}

impl Site {
    fn spec(&self, doc: &Document, o: ObjectId, ask: Ask) -> BlendSpec {
        let obj = doc.object(o).unwrap();
        let edge = edge_between(obj, self.v[0], self.v[1]);
        let primary: Option<FaceId> = self.primary.map(|n| {
            let (f, g) = obj.edge_faces_for_test(edge).unwrap();
            let hits: Vec<FaceId> = [f, g]
                .into_iter()
                .filter(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
                .collect();
            assert_eq!(hits.len(), 1, "one face of the edge faces {n:?}");
            hits[0]
        });
        BlendSpec {
            edges: vec![edge],
            profile: ask.profile(),
            primary,
            corners: CornerStyle::Default,
            stops: match ask {
                Ask::Stop(_, start, end) => Some(BlendStops { start, end }),
                _ => None,
            },
            handles: match ask {
                Ask::Taper(r0, r1) => vec![
                    RadiusHandle {
                        at: 0.0,
                        radius: r0,
                    },
                    RadiusHandle {
                        at: LEN,
                        radius: r1,
                    },
                ],
                _ => Vec::new(),
            },
        }
    }
}

fn draw_prism(doc: &mut Document, pts: &[(f64, f64)], z: f64, h: f64) -> ObjectId {
    let plane = Plane::from_point_normal(mm(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, h * MM).unwrap().0
}

/// An L-shaped prism 20 mm tall; its inner vertical edge is concave, between
/// the faces toward +y and +x.
fn l_prism() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let o = draw_prism(
        &mut doc,
        &[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (20.0, 20.0),
            (20.0, 40.0),
            (0.0, 40.0),
        ],
        0.0,
        20.0,
    );
    (doc, o)
}

fn l_site(primary: Option<Vec3>) -> Site {
    Site {
        v: [mm(20.0, 20.0, 0.0), mm(20.0, 20.0, 20.0)],
        primary,
    }
}

/// A 60 mm square plate 4 mm thick under a 20 mm square boss 5 mm tall.
fn boss() -> (Document, ObjectId) {
    let square = |h: f64| [(-h, -h), (h, -h), (h, h), (-h, h)];
    let mut doc = Document::new();
    let plate = draw_prism(&mut doc, &square(30.0), 0.0, 4.0);
    let top = draw_prism(&mut doc, &square(10.0), 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, top).unwrap().0;
    (doc, o)
}

/// The boss's top edge on its wall toward -y: convex, and ending in walls.
fn boss_site(primary: Option<Vec3>) -> Site {
    Site {
        v: [mm(-10.0, -10.0, 9.0), mm(10.0, -10.0, 9.0)],
        primary,
    }
}

const PLUS_X: Vec3 = Vec3 {
    x: 1.0,
    y: 0.0,
    z: 0.0,
};
const PLUS_Y: Vec3 = Vec3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};
const PLUS_Z: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: 1.0,
};
const MINUS_Y: Vec3 = Vec3 {
    x: 0.0,
    y: -1.0,
    z: 0.0,
};

/// The vertices of `obj` as millimeters, those away from the plain solid's:
/// what a failure shows.
fn new_points(doc: &Document, o: ObjectId, plain: &Document) -> Vec<(i64, i64, i64)> {
    let was = plain.object(o).unwrap();
    let mut out: Vec<(i64, i64, i64)> = doc
        .object(o)
        .unwrap()
        .vertices()
        .values()
        .map(|v| v.position)
        .filter(|p| {
            !was.vertices()
                .values()
                .any(|q| q.position.approx_eq(*p, 1e-9))
        })
        .map(|p| {
            let um = |x: f64| (x / MM * 1000.0).round() as i64;
            (um(p.x), um(p.y), um(p.z))
        })
        .collect();
    out.sort_unstable();
    out
}

/// Resizing `ask` by each factor equals the resized ask made fresh on the
/// solid with the blend removed. Reports every case that differs.
///
/// A site that names side A is compared by `state_hash`. One that leaves it
/// to the edge means the face the edge picked on the solid first blended, so
/// the fresh blend names that face; its record then names it too, and the
/// two are compared as solids.
fn resize_equals_fresh(name: &str, make: fn() -> (Document, ObjectId), site: Site, asks: &[Ask]) {
    let mut wrong = Vec::new();
    for &ask in asks {
        for k in [0.5, 1.5] {
            let what = format!("{name} {ask:?} resized by {k}");
            let (mut doc, o) = make();
            let named = Site {
                primary: Some(site.primary.unwrap_or_else(|| {
                    let obj = doc.object(o).unwrap();
                    let edge = edge_between(obj, site.v[0], site.v[1]);
                    let (f, _) = obj.edge_faces_for_test(edge).unwrap();
                    obj.faces()[f].plane.normal()
                })),
                ..site
            };
            let s = site.spec(&doc, o, ask);
            let id = doc
                .blend_edges(o, &s)
                .unwrap_or_else(|e| panic!("{what}: make: {e:?}"))
                .0
                .blends[0];
            let mut fresh = doc.clone();
            fresh
                .remove_blend(o, id)
                .unwrap_or_else(|e| panic!("{what}: remove: {e:?}"));
            let plain = fresh.clone();
            let s = named.spec(&fresh, o, ask.scaled(k));
            fresh
                .blend_edges(o, &s)
                .unwrap_or_else(|e| panic!("{what}: fresh: {e:?}"));
            doc.resize_blend(o, id, &ask.scaled(k).profile())
                .unwrap_or_else(|e| panic!("{what}: resize: {e:?}"));
            assert_valid_solid(doc.object(o).unwrap());
            let same = kernel::same_geometry_for_test(
                doc.object(o).unwrap(),
                fresh.object(o).unwrap(),
                1e-9,
            );
            let hashed = site.primary.is_none() || doc.state_hash() == fresh.state_hash();
            if !(same && hashed) {
                wrong.push(format!(
                    "{what}: same solid: {same}, same state hash: {}\n  resized (um) {:?}\n  fresh   (um) {:?}",
                    doc.state_hash() == fresh.state_hash(),
                    new_points(&doc, o, &plain),
                    new_points(&fresh, o, &plain),
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const TAPERS: [Ask; 2] = [Ask::Taper(MM, 2.0 * MM), Ask::Taper(2.0 * MM, MM)];
const STOPS: [Ask; 2] = [Ask::Stop(MM, 0.0, 5.0 * MM), Ask::Stop(MM, 5.0 * MM, 0.0)];

/// The control: a blend with no direction resizes to the fresh blend.
#[test]
fn reference_a_plain_round_resizes_to_the_fresh_blend() {
    for primary in [Some(PLUS_Y), Some(PLUS_X), None] {
        resize_equals_fresh("L", l_prism, l_site(primary), &[Ask::Plain(MM)]);
    }
}

#[test]
fn a_taper_resizes_from_the_same_end_with_side_a_toward_y() {
    resize_equals_fresh("L +y", l_prism, l_site(Some(PLUS_Y)), &TAPERS);
}

#[test]
fn a_taper_resizes_from_the_same_end_with_side_a_toward_x() {
    resize_equals_fresh("L +x", l_prism, l_site(Some(PLUS_X)), &TAPERS);
}

#[test]
fn a_taper_resizes_from_the_same_end_with_no_primary_face() {
    resize_equals_fresh("L none", l_prism, l_site(None), &TAPERS);
}

#[test]
fn stops_resize_from_the_same_end_with_side_a_toward_y() {
    resize_equals_fresh("L +y", l_prism, l_site(Some(PLUS_Y)), &STOPS);
}

#[test]
fn stops_resize_from_the_same_end_with_side_a_toward_x() {
    resize_equals_fresh("L +x", l_prism, l_site(Some(PLUS_X)), &STOPS);
}

#[test]
fn stops_resize_from_the_same_end_with_no_primary_face() {
    resize_equals_fresh("L none", l_prism, l_site(None), &STOPS);
}

#[test]
fn a_taper_on_a_bosss_top_edge_resizes_from_the_same_end() {
    for primary in [Some(PLUS_Z), Some(MINUS_Y), None] {
        resize_equals_fresh("boss", boss, boss_site(primary), &TAPERS[..1]);
    }
}

#[test]
fn stops_on_a_bosss_top_edge_resize_from_the_same_end() {
    for primary in [Some(PLUS_Z), Some(MINUS_Y), None] {
        resize_equals_fresh("boss", boss, boss_site(primary), &STOPS[..1]);
    }
}

const OGEE: [Ask; 1] = [Ask::Shape("builtin:ogee", MM)];
/// Its own mirror image across the corner's bisector.
const CAVETTO: [Ask; 1] = [Ask::Shape("builtin:cavetto", MM)];
const CHAMFERS: [Ask; 2] = [Ask::Chamfer(MM, 0.5 * MM), Ask::Chamfer(0.5 * MM, MM)];

#[test]
fn an_ogee_resizes_keeping_its_sides_with_no_primary_face() {
    resize_equals_fresh("L none", l_prism, l_site(None), &OGEE);
}

#[test]
fn an_ogee_on_a_bosss_top_edge_resizes_keeping_its_sides() {
    resize_equals_fresh("boss none", boss, boss_site(None), &OGEE);
}

#[test]
fn an_ogee_resizes_keeping_its_sides_with_a_named_side_a() {
    for primary in [Some(PLUS_Y), Some(PLUS_X)] {
        resize_equals_fresh("L", l_prism, l_site(primary), &OGEE);
    }
}

#[test]
fn a_cavetto_resizes_to_the_fresh_blend_with_no_primary_face() {
    resize_equals_fresh("L none", l_prism, l_site(None), &CAVETTO);
}

#[test]
fn an_asymmetric_chamfer_resizes_keeping_its_sides_with_no_primary_face() {
    resize_equals_fresh("L none", l_prism, l_site(None), &CHAMFERS);
}

/// A blend that names no side A means the sides its edges have on the solid
/// as first drawn, so resizing it equals that same unnamed ask at the new
/// size made on the untouched solid, however the edges are listed.
fn unnamed_resize_equals_fresh(
    name: &str,
    make: fn() -> (Document, ObjectId),
    edges: &[[Point3; 2]],
    asks: &[Ask],
) {
    let spec = |doc: &Document, o: ObjectId, ask: Ask| {
        let obj = doc.object(o).unwrap();
        BlendSpec {
            edges: edges
                .iter()
                .map(|v| edge_between(obj, v[0], v[1]))
                .collect(),
            profile: ask.profile(),
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        }
    };
    let mut wrong = Vec::new();
    for &ask in asks {
        for k in [0.5, 1.5] {
            let what = format!("{name} {ask:?} resized by {k}");
            let (mut doc, o) = make();
            let plain = doc.clone();
            let mut fresh = doc.clone();
            let s = spec(&doc, o, ask);
            let id = doc
                .blend_edges(o, &s)
                .unwrap_or_else(|e| panic!("{what}: make: {e:?}"))
                .0
                .blends[0];
            let s = spec(&fresh, o, ask.scaled(k));
            fresh
                .blend_edges(o, &s)
                .unwrap_or_else(|e| panic!("{what}: fresh: {e:?}"));
            doc.resize_blend(o, id, &ask.scaled(k).profile())
                .unwrap_or_else(|e| panic!("{what}: resize: {e:?}"));
            assert_valid_solid(doc.object(o).unwrap());
            if !kernel::same_geometry_for_test(
                doc.object(o).unwrap(),
                fresh.object(o).unwrap(),
                1e-9,
            ) {
                wrong.push(format!(
                    "{what}:\n  resized (um) {:?}\n  fresh   (um) {:?}",
                    new_points(&doc, o, &plain),
                    new_points(&fresh, o, &plain),
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Push/Pull on a facet of an unnamed asymmetric chamfer scales both
/// setbacks, each staying on its own side.
fn unnamed_facet_push_equals_fresh(
    name: &str,
    make: fn() -> (Document, ObjectId),
    edges: &[[Point3; 2]],
    (a, b): (f64, f64),
) {
    let spec = |doc: &Document, o: ObjectId, k: f64| {
        let obj = doc.object(o).unwrap();
        BlendSpec {
            edges: edges
                .iter()
                .map(|v| edge_between(obj, v[0], v[1]))
                .collect(),
            profile: Ask::Chamfer(a * k, b * k).profile(),
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        }
    };
    let mut wrong = Vec::new();
    for k in [0.5, 1.5] {
        let what = format!("{name} chamfer ({a}, {b}) facet pushed to {k}");
        let (mut doc, o) = make();
        let plain = doc.clone();
        let mut fresh = doc.clone();
        // The corner angle at the first edge, and the chamfer face's
        // distance from that corner, which a push moves.
        let theta = {
            let obj = doc.object(o).unwrap();
            let e = edge_between(obj, edges[0][0], edges[0][1]);
            let (f, g) = obj.edge_faces_for_test(e).unwrap();
            let (m, n) = (obj.faces()[f].plane.normal(), obj.faces()[g].plane.normal());
            std::f64::consts::PI - kernel::trig::acos(m.dot(n))
        };
        let chord = (a * a + b * b - 2.0 * a * b * kernel::trig::cos(theta)).sqrt();
        let h = a * b * kernel::trig::sin(theta) / chord;
        let s = spec(&doc, o, 1.0);
        let id = doc
            .blend_edges(o, &s)
            .unwrap_or_else(|e| panic!("{what}: make: {e:?}"))
            .0
            .blends[0];
        let s = spec(&fresh, o, k);
        fresh
            .blend_edges(o, &s)
            .unwrap_or_else(|e| panic!("{what}: fresh: {e:?}"));
        let facet = doc
            .object(o)
            .unwrap()
            .faces()
            .iter()
            .find(|(_, f)| f.blend.is_some_and(|t| t.id == id))
            .map(|(f, _)| f)
            .expect("a chamfer face");
        doc.push_pull_blend(o, facet, h * (1.0 - k))
            .unwrap_or_else(|e| panic!("{what}: push: {e:?}"));
        assert_valid_solid(doc.object(o).unwrap());
        if !kernel::same_geometry_for_test(doc.object(o).unwrap(), fresh.object(o).unwrap(), 1e-9) {
            wrong.push(format!(
                "{what}:\n  pushed (um) {:?}\n  fresh  (um) {:?}",
                new_points(&doc, o, &plain),
                new_points(&fresh, o, &plain),
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// A post 1 m tall on the half disc `x >= 0` of radius 0.5 m: its two
/// vertical edges on the diameter run along the faceted wall.
fn doc_d_post() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let pi = std::f64::consts::PI;
        add_arc(sk, p3(0.0, 0.0, 0.0), 0.5, -pi / 2.0, pi, 24);
        sk.add_segment(p3(0.0, 0.5, 0.0), p3(0.0, -0.5, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 1.0).unwrap().0;
    (doc, o)
}

fn d_post_side(y: f64) -> [[Point3; 2]; 1] {
    [[p3(0.0, y, 0.0), p3(0.0, y, 1.0)]]
}

const D_CHAMFERS: [Ask; 2] = [Ask::Chamfer(0.05, 0.025), Ask::Chamfer(0.025, 0.05)];

#[test]
fn a_d_posts_far_edge_chamfer_resizes_keeping_its_sides() {
    unnamed_resize_equals_fresh("D +y", doc_d_post, &d_post_side(0.5), &D_CHAMFERS);
}

#[test]
fn a_d_posts_near_edge_chamfer_resizes_keeping_its_sides() {
    unnamed_resize_equals_fresh("D -y", doc_d_post, &d_post_side(-0.5), &D_CHAMFERS);
}

#[test]
fn an_ogee_on_either_d_post_edge_resizes_keeping_its_sides() {
    for y in [0.5, -0.5] {
        unnamed_resize_equals_fresh(
            "D",
            doc_d_post,
            &d_post_side(y),
            &[Ask::Shape("builtin:ogee", 0.05)],
        );
    }
}

#[test]
fn a_facet_push_on_a_d_posts_far_edge_chamfer_keeps_its_sides() {
    unnamed_facet_push_equals_fresh("D +y", doc_d_post, &d_post_side(0.5), (0.05, 0.025));
}

#[test]
fn a_facet_push_on_a_d_posts_near_edge_chamfer_keeps_its_sides() {
    unnamed_facet_push_equals_fresh("D -y", doc_d_post, &d_post_side(-0.5), (0.05, 0.025));
}

/// A 40 x 30 x 20 mm block whose front wall is two coplanar faces meeting
/// at x = 20, so its top front edge is two collinear edges. The footprint is
/// drawn from corner `start`, which decides the edges' ids and which way
/// each is stored.
fn split_block(start: usize) -> (Document, ObjectId) {
    let mut p = [
        (0.0, 0.0),
        (20.0, 0.0),
        (40.0, 0.0),
        (40.0, 30.0),
        (0.0, 30.0),
    ];
    p.rotate_left(start);
    let mut doc = Document::new();
    let o = draw_prism(&mut doc, &p, 0.0, 20.0);
    (doc, o)
}

/// Here the lower-numbered half of the front edge is stored along the top.
fn block_side_a_top() -> (Document, ObjectId) {
    split_block(1)
}

/// Here the lower-numbered half is stored along its front wall.
fn block_side_a_wall() -> (Document, ObjectId) {
    split_block(2)
}

fn front_left() -> [Point3; 2] {
    [mm(0.0, 0.0, 20.0), mm(20.0, 0.0, 20.0)]
}

fn front_right() -> [Point3; 2] {
    [mm(20.0, 0.0, 20.0), mm(40.0, 0.0, 20.0)]
}

/// `first` is not the lowest-numbered of the two edges, and the two are
/// stored along different sides: what the multi-edge specs rest on.
fn assert_mixed(make: fn() -> (Document, ObjectId), first: [Point3; 2], second: [Point3; 2]) {
    let (doc, o) = make();
    let obj = doc.object(o).unwrap();
    let a = edge_between(obj, first[0], first[1]);
    let b = edge_between(obj, second[0], second[1]);
    assert!(b < a, "the first listed edge is not the lowest");
    let along_top = |e| {
        let (f, _) = obj.edge_faces_for_test(e).unwrap();
        obj.faces()[f].plane.normal().approx_eq(PLUS_Z, 1e-9)
    };
    assert_ne!(along_top(a), along_top(b), "stored along different sides");
}

#[test]
fn a_two_edge_chamfer_listed_high_edge_first_resizes_keeping_its_sides() {
    assert_mixed(block_side_a_top, front_left(), front_right());
    unnamed_resize_equals_fresh(
        "top",
        block_side_a_top,
        &[front_left(), front_right()],
        &CHAMFERS,
    );
}

#[test]
fn a_two_edge_chamfer_listed_low_edge_first_resizes_keeping_its_sides() {
    unnamed_resize_equals_fresh(
        "top",
        block_side_a_top,
        &[front_right(), front_left()],
        &CHAMFERS,
    );
}

#[test]
fn a_two_edge_ogee_resizes_keeping_its_sides() {
    assert_mixed(block_side_a_top, front_left(), front_right());
    unnamed_resize_equals_fresh(
        "top",
        block_side_a_top,
        &[front_left(), front_right()],
        &OGEE,
    );
}

#[test]
fn a_two_edge_chamfer_with_side_a_on_the_split_wall_resizes_keeping_its_sides() {
    assert_mixed(block_side_a_wall, front_left(), front_right());
    unnamed_resize_equals_fresh(
        "wall",
        block_side_a_wall,
        &[front_left(), front_right()],
        &CHAMFERS,
    );
}

#[test]
fn a_two_edge_chamfer_on_the_split_wall_listed_low_edge_first_keeps_its_sides() {
    unnamed_resize_equals_fresh(
        "wall",
        block_side_a_wall,
        &[front_right(), front_left()],
        &CHAMFERS,
    );
}

#[test]
fn a_two_edge_ogee_with_side_a_on_the_split_wall_resizes_keeping_its_sides() {
    assert_mixed(block_side_a_wall, front_left(), front_right());
    unnamed_resize_equals_fresh(
        "wall",
        block_side_a_wall,
        &[front_left(), front_right()],
        &OGEE,
    );
}

/// A plain 40 x 30 x 20 mm block.
fn plain_block() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let o = draw_prism(
        &mut doc,
        &[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)],
        0.0,
        20.0,
    );
    (doc, o)
}

fn top_front() -> [Point3; 2] {
    [mm(0.0, 0.0, 20.0), mm(40.0, 0.0, 20.0)]
}

fn bottom_back() -> [Point3; 2] {
    [mm(40.0, 30.0, 0.0), mm(0.0, 30.0, 0.0)]
}

/// One edge is stored along the top and the other along its wall, and they
/// share no face: no one face is side A of both.
fn assert_apart() {
    let (doc, o) = plain_block();
    let obj = doc.object(o).unwrap();
    let sides = |v: [Point3; 2]| {
        let (f, g) = obj
            .edge_faces_for_test(edge_between(obj, v[0], v[1]))
            .unwrap();
        (f, g)
    };
    let (a, b) = (sides(top_front()), sides(bottom_back()));
    assert!(obj.faces()[a.0].plane.normal().approx_eq(PLUS_Z, 1e-9));
    assert!(obj.faces()[b.0].plane.normal().approx_eq(PLUS_Y, 1e-9));
    assert!([a.0, a.1].iter().all(|f| *f != b.0 && *f != b.1));
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn a_chamfer_on_two_separate_edges_resizes_keeping_each_edges_sides() {
    assert_apart();
    for edges in [[top_front(), bottom_back()], [bottom_back(), top_front()]] {
        unnamed_resize_equals_fresh("apart", plain_block, &edges, &CHAMFERS);
    }
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn an_ogee_on_two_separate_edges_resizes_keeping_each_edges_sides() {
    assert_apart();
    unnamed_resize_equals_fresh("apart", plain_block, &[top_front(), bottom_back()], &OGEE);
}

#[test]
fn a_facet_push_on_a_two_edge_chamfer_keeps_its_sides() {
    assert_mixed(block_side_a_top, front_left(), front_right());
    unnamed_facet_push_equals_fresh(
        "top",
        block_side_a_top,
        &[front_left(), front_right()],
        (MM, 0.5 * MM),
    );
}

const MINUS_Z: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: -1.0,
};

const FAR_CHAMFER: (f64, f64) = (MM, 3.0 * MM);

/// An ask on several edges, with side A named as the face of `named.0` whose
/// normal is `named.1`, or left to the edges.
fn spec_on(
    doc: &Document,
    o: ObjectId,
    edges: &[[Point3; 2]],
    named: Option<([Point3; 2], Vec3)>,
    ask: Ask,
) -> BlendSpec {
    let primary = named.map(|(v, n)| {
        Site {
            v,
            primary: Some(n),
        }
        .spec(doc, o, ask)
        .primary
        .unwrap()
    });
    let obj = doc.object(o).unwrap();
    BlendSpec {
        edges: edges
            .iter()
            .map(|v| edge_between(obj, v[0], v[1]))
            .collect(),
        profile: ask.profile(),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// Which new vertices (um) lie on one edge's blend.
type Near = fn(&(i64, i64, i64)) -> bool;

/// How `doc` differs from `fresh`, if it does: as a whole solid, or only in
/// the new vertices `near` one edge.
fn differs(
    what: &str,
    doc: &Document,
    fresh: &Document,
    o: ObjectId,
    plain: &Document,
    near: Option<Near>,
) -> Option<String> {
    assert_valid_solid(doc.object(o).unwrap());
    let points = |d: &Document| {
        let mut p = new_points(d, o, plain);
        p.retain(|q| near.is_none_or(|f| f(q)));
        p
    };
    let (got, want) = (points(doc), points(fresh));
    assert!(!want.is_empty(), "{what}: nothing to compare");
    let same = match near {
        Some(_) => got == want,
        None => {
            kernel::same_geometry_for_test(doc.object(o).unwrap(), fresh.object(o).unwrap(), 1e-9)
        }
    };
    (!same).then(|| format!("{what}:\n  got   (um) {got:?}\n  fresh (um) {want:?}"))
}

fn assert_none_differ(wrong: Vec<String>) {
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The plain block extruded downward from its top, which numbers the top
/// edges below the bottom ones.
fn block_from_top() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let o = draw_prism(
        &mut doc,
        &[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)],
        20.0,
        -20.0,
    );
    (doc, o)
}

/// The two edges share no face, the top front edge has the lower id, and
/// the bottom back edge is stored along its wall.
fn assert_apart_front_lower() {
    let (doc, o) = block_from_top();
    let obj = doc.object(o).unwrap();
    let id = |v: [Point3; 2]| edge_between(obj, v[0], v[1]);
    assert!(id(top_front()) < id(bottom_back()));
    let faces = |v| obj.edge_faces_for_test(id(v)).unwrap();
    let (a, b) = (faces(top_front()), faces(bottom_back()));
    assert!(obj.faces()[a.0].plane.normal().approx_eq(PLUS_Z, 1e-9));
    assert!(obj.faces()[b.0].plane.normal().approx_eq(PLUS_Y, 1e-9));
    assert!([a.0, a.1].iter().all(|f| *f != b.0 && *f != b.1));
}

const BACK_SIDES: [Vec3; 2] = [PLUS_Y, MINUS_Z];

fn on_bottom_back(p: &(i64, i64, i64)) -> bool {
    p.1 > 15_000 && p.2 < 10_000
}

/// The two-edge chamfer with side A named on the bottom back edge, resized,
/// against the fresh blend.
fn resized_apart_chamfer(near: Option<Near>) -> Vec<String> {
    assert_apart_front_lower();
    let edges = [top_front(), bottom_back()];
    let (a, b) = FAR_CHAMFER;
    let mut wrong = Vec::new();
    for n in BACK_SIDES {
        let named = Some((bottom_back(), n));
        for k in [0.5, 1.5] {
            let what = format!("side A {n:?} resized by {k}");
            let (mut doc, o) = block_from_top();
            let plain = doc.clone();
            let mut fresh = doc.clone();
            let s = spec_on(&doc, o, &edges, named, Ask::Chamfer(a, b));
            let id = doc.blend_edges(o, &s).unwrap().0.blends[0];
            let ask = Ask::Chamfer(a, b).scaled(k);
            let s = spec_on(&fresh, o, &edges, named, ask);
            fresh.blend_edges(o, &s).unwrap();
            doc.resize_blend(o, id, &ask.profile()).unwrap();
            wrong.extend(differs(&what, &doc, &fresh, o, &plain, near));
        }
    }
    wrong
}

#[test]
fn a_two_separate_edge_chamfer_resizes_keeping_the_named_edges_setbacks() {
    assert_none_differ(resized_apart_chamfer(Some(on_bottom_back)));
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn a_two_separate_edge_chamfer_named_on_the_high_edge_resizes_to_the_fresh_blend() {
    assert_none_differ(resized_apart_chamfer(None));
}

/// The same chamfer resized by Push/Pull on one of its facets.
fn pushed_apart_chamfer(near: Option<Near>) -> Vec<String> {
    assert_apart_front_lower();
    let edges = [top_front(), bottom_back()];
    let (a, b) = FAR_CHAMFER;
    // The chamfer face's distance from its square corner.
    let h = a * b / (a * a + b * b).sqrt();
    let mut wrong = Vec::new();
    for n in BACK_SIDES {
        let named = Some((bottom_back(), n));
        for k in [0.5, 1.5] {
            let what = format!("side A {n:?} facet pushed to {k}");
            let (mut doc, o) = block_from_top();
            let plain = doc.clone();
            let mut fresh = doc.clone();
            let s = spec_on(&doc, o, &edges, named, Ask::Chamfer(a, b));
            let id = doc.blend_edges(o, &s).unwrap().0.blends[0];
            let s = spec_on(&fresh, o, &edges, named, Ask::Chamfer(a, b).scaled(k));
            fresh.blend_edges(o, &s).unwrap();
            let facet = doc
                .object(o)
                .unwrap()
                .faces()
                .iter()
                .find(|(_, f)| f.blend.is_some_and(|t| t.id == id))
                .map(|(f, _)| f)
                .expect("a chamfer face");
            doc.push_pull_blend(o, facet, h * (1.0 - k)).unwrap();
            wrong.extend(differs(&what, &doc, &fresh, o, &plain, near));
        }
    }
    wrong
}

#[test]
fn a_facet_push_on_a_two_separate_edge_chamfer_keeps_the_named_edges_setbacks() {
    assert_none_differ(pushed_apart_chamfer(Some(on_bottom_back)));
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn a_facet_push_on_a_two_separate_edge_chamfer_named_on_the_high_edge_equals_the_fresh_blend() {
    assert_none_differ(pushed_apart_chamfer(None));
}

fn top_back() -> [Point3; 2] {
    [mm(40.0, 30.0, 20.0), mm(0.0, 30.0, 20.0)]
}

/// A round `under` made first and `ask` on `edges` after it: removing or
/// resizing the round takes the later blend off and puts it back, which
/// equals making it after the new round, or on the sharp solid.
fn rewound_equals_fresh(
    name: &str,
    make: fn() -> (Document, ObjectId),
    under: ([Point3; 2], f64),
    edges: &[[Point3; 2]],
    named: Option<([Point3; 2], Vec3)>,
    ask: Ask,
    near: Option<Near>,
) -> Vec<String> {
    let mut wrong = Vec::new();
    for new in [None, Some(0.5), Some(1.5)] {
        let what = format!("{name} {ask:?} over a round changed by {new:?}");
        let (mut doc, o) = make();
        let plain = doc.clone();
        let mut fresh = doc.clone();
        let (edge, r) = under;
        let s = spec_on(&doc, o, &[edge], None, Ask::Plain(r));
        let id = doc.blend_edges(o, &s).unwrap().0.blends[0];
        let s = spec_on(&doc, o, edges, named, ask);
        doc.blend_edges(o, &s)
            .unwrap_or_else(|e| panic!("{what}: make: {e:?}"));
        match new {
            None => {
                doc.remove_blend(o, id)
                    .unwrap_or_else(|e| panic!("{what}: remove: {e:?}"));
            }
            Some(k) => {
                let profile = Ask::Plain(r * k).profile();
                doc.resize_blend(o, id, &profile)
                    .unwrap_or_else(|e| panic!("{what}: resize: {e:?}"));
                let s = spec_on(&fresh, o, &[edge], None, Ask::Plain(r * k));
                fresh.blend_edges(o, &s).unwrap();
            }
        }
        let s = spec_on(&fresh, o, edges, named, ask);
        fresh
            .blend_edges(o, &s)
            .unwrap_or_else(|e| panic!("{what}: fresh: {e:?}"));
        wrong.extend(differs(&what, &doc, &fresh, o, &plain, near));
    }
    wrong
}

/// The same chamfer taken off and put back around a round made before it.
fn put_back_apart_chamfer(near: Option<Near>) -> Vec<String> {
    assert_apart_front_lower();
    let (a, b) = FAR_CHAMFER;
    let mut wrong = Vec::new();
    for n in BACK_SIDES {
        wrong.extend(rewound_equals_fresh(
            &format!("side A {n:?}"),
            block_from_top,
            (top_back(), 2.0 * MM),
            &[top_front(), bottom_back()],
            Some((bottom_back(), n)),
            Ask::Chamfer(a, b),
            near,
        ));
    }
    wrong
}

#[test]
fn a_two_separate_edge_chamfer_is_put_back_keeping_the_named_edges_setbacks() {
    assert_none_differ(put_back_apart_chamfer(Some(on_bottom_back)));
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn a_two_separate_edge_chamfer_named_on_the_high_edge_is_put_back_as_the_fresh_blend() {
    assert_none_differ(put_back_apart_chamfer(None));
}

/// A post 1 m tall on the half disc `x >= 0` of radius 0.5 m with a square
/// tab on its flat side: the vertical edges at `y = ±0.5` run along the
/// faceted wall, and the tab's are plain box edges.
fn tabbed_d_post() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let pi = std::f64::consts::PI;
        let tab = [
            (0.0, 0.5),
            (0.0, 0.2),
            (-0.4, 0.2),
            (-0.4, -0.2),
            (0.0, -0.2),
            (0.0, -0.5),
        ];
        for w in tab.windows(2) {
            sk.add_segment(p3(w[0].0, w[0].1, 0.0), p3(w[1].0, w[1].1, 0.0))
                .unwrap();
        }
        add_arc(sk, p3(0.0, 0.0, 0.0), 0.5, -pi / 2.0, pi, 24);
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 1.0).unwrap().0;
    (doc, o)
}

fn upright(x: f64, y: f64) -> [Point3; 2] {
    [p3(x, y, 0.0), p3(x, y, 1.0)]
}

/// Each pairing of a plain tab edge with an edge along the faceted wall in
/// which the plain edge has the lower id.
fn plain_below_wall() -> Vec<[[Point3; 2]; 2]> {
    let (doc, o) = tabbed_d_post();
    let obj = doc.object(o).unwrap();
    let id = |v: [Point3; 2]| edge_between(obj, v[0], v[1]);
    let mut out = Vec::new();
    for plain in [upright(-0.4, 0.2), upright(-0.4, -0.2)] {
        for wall in [upright(0.0, 0.5), upright(0.0, -0.5)] {
            if id(plain) < id(wall) {
                out.push([plain, wall]);
            }
        }
    }
    assert!(!out.is_empty(), "a plain edge with the lower id");
    assert!(out.iter().all(|e| e[1][0].y < 0.0));
    out
}

/// The blend along the wall edge at `y = -0.5`, the one each pairing uses.
fn on_wall(p: &(i64, i64, i64)) -> bool {
    p.1 < -250_000
}

/// An ogee on a plain edge and a faceted wall edge, resized, against the
/// fresh blend.
fn resized_wall_ogee(near: Option<Near>) -> Vec<String> {
    let ask = Ask::Shape("builtin:ogee", 0.05);
    let mut wrong = Vec::new();
    for edges in plain_below_wall() {
        for k in [0.5, 1.5] {
            let what = format!(
                "plain y={} wall y={} resized by {k}",
                edges[0][0].y, edges[1][0].y
            );
            let (mut doc, o) = tabbed_d_post();
            let plain = doc.clone();
            let mut fresh = doc.clone();
            let s = spec_on(&doc, o, &edges, None, ask);
            let id = doc
                .blend_edges(o, &s)
                .unwrap_or_else(|e| panic!("{what}: make: {e:?}"))
                .0
                .blends[0];
            let s = spec_on(&fresh, o, &edges, None, ask.scaled(k));
            fresh
                .blend_edges(o, &s)
                .unwrap_or_else(|e| panic!("{what}: fresh: {e:?}"));
            doc.resize_blend(o, id, &ask.scaled(k).profile())
                .unwrap_or_else(|e| panic!("{what}: resize: {e:?}"));
            wrong.extend(differs(&what, &doc, &fresh, o, &plain, near));
        }
    }
    wrong
}

#[test]
fn an_ogee_resizes_keeping_a_faceted_wall_edges_profile_beside_a_plain_edge() {
    assert_none_differ(resized_wall_ogee(Some(on_wall)));
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn an_ogee_on_a_plain_edge_and_a_faceted_wall_edge_resizes_to_the_fresh_blend() {
    assert_none_differ(resized_wall_ogee(None));
}

/// The same ogee taken off and put back around a round made before it.
fn put_back_wall_ogee(near: Option<Near>) -> Vec<String> {
    let ask = Ask::Shape("builtin:ogee", 0.05);
    let mut wrong = Vec::new();
    for edges in plain_below_wall() {
        // The tab's other upright edge, which shares faces with the plain
        // edge's blend but no vertex.
        let other = upright(-0.4, -edges[0][0].y);
        wrong.extend(rewound_equals_fresh(
            &format!("plain y={} wall y={}", edges[0][0].y, edges[1][0].y),
            tabbed_d_post,
            (other, 0.04),
            &edges,
            None,
            ask,
            near,
        ));
    }
    wrong
}

#[test]
fn an_ogee_is_put_back_keeping_a_faceted_wall_edges_profile_beside_a_plain_edge() {
    assert_none_differ(put_back_wall_ogee(Some(on_wall)));
}

#[test]
#[ignore = "several separate chains cannot name each side A in the record"]
fn an_ogee_on_a_plain_edge_and_a_faceted_wall_edge_is_put_back_as_the_fresh_blend() {
    assert_none_differ(put_back_wall_ogee(None));
}
