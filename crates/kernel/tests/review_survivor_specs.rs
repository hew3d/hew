//! Executable specs for wall offsets (`Document::push_pull_check` and the
//! push it judges) around contacts between the loops of one face: a moved rim
//! vertex landing on another loop's edge, a moved rim edge passing through a
//! fixed vertex, a sub-face drawn on a tunnel facet, a blended tunnel rim,
//! and undo on a file that already holds a coincident pair.

use kernel::trig;
use std::f64::consts::PI;

use kernel::{
    BlendPush, BlendSpec, CornerStyle, Document, DocumentError, FaceId, KernelOp, ObjectId, Plane,
    Point3, PushSite, SurfaceRef,
};

use crate::face_arrangement_support::*;

// ------------------------------------------------------------ builders

fn boxed(plane: Plane) -> Wall {
    wall_of_box(plane, 2.0, 2.0, 1.0, |n| n)
}

fn planes() -> Vec<(&'static str, Plane)> {
    let skew = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.2, 0.5),
        Point3::new(-0.3, 1.0, 0.4),
    ])
    .expect("a plane");
    vec![("ground", ground()), ("skew", skew)]
}

/// Draws a 24-gon circle on the face region holding `(sx, sy)`.
fn circle(w: &mut Wall, (cx, cy, r): (f64, f64, f64), (sx, sy): (f64, f64)) -> FaceId {
    let ring = w.ring(cx, cy, r, 24, 0.0);
    let g = w.circle_geom(cx, cy, r);
    let seed = face_at(w, sx, sy);
    draw_and_check(w, seed, ring, Some(g))
}

fn polygon(w: &mut Wall, ring: &[(f64, f64)], (sx, sy): (f64, f64)) -> FaceId {
    let path: Vec<Point3> = ring.iter().map(|&(x, y)| w.at(x, y)).collect();
    let seed = face_at(w, sx, sy);
    draw_and_check(w, seed, path, None)
}

fn rect(w: &mut Wall, x: f64, y: f64, dx: f64, dy: f64) -> FaceId {
    polygon(
        w,
        &[(x, y), (x + dx, y), (x + dx, y + dy), (x, y + dy)],
        (0.02, 1.98),
    )
}

fn tunnel(w: &mut Wall, face: FaceId) {
    let (results, _) = w.doc.push_pull_through(w.id, face, -1.0).expect("tunnel");
    w.id = results[0];
}

/// The facets of the cylinder wall about `(cx, cy)` of radius `r`.
fn wall_facets(w: &Wall, (cx, cy, r): (f64, f64, f64)) -> Vec<FaceId> {
    let center = w.at(cx, cy);
    let n = w.plane.normal();
    w.obj()
        .faces()
        .iter()
        .filter(|(_, f)| match f.surface {
            Some(SurfaceRef::Cylinder {
                axis_point, radius, ..
            }) => {
                let d = axis_point - center;
                f.blend.is_none() && (radius - r).abs() < 1e-9 && (d - n * d.dot(n)).length() < 1e-9
            }
            _ => false,
        })
        .map(|(id, _)| id)
        .collect()
}

fn wall_face(w: &Wall, at: (f64, f64, f64)) -> FaceId {
    *wall_facets(w, at).first().expect("the wall")
}

fn push(w: &mut Wall, face: FaceId, distance: f64) -> Result<(), DocumentError> {
    w.doc
        .apply_object_op(w.id, KernelOp::PushPull { face, distance })
        .map(|_| ())
}

// --------------------------------------- C1: vertex on another loop's edge

/// The circle that is offset, in every placement below.
const A: (f64, f64, f64) = (0.6, 1.0, 0.2);

/// A scene, the wall to offset, the offset at which the two loops touch and
/// the point (world) where they do.
type Placement = (Wall, FaceId, f64, Point3);

/// `a`'s disc drawn inside the region holding `seed`, tunneled.
fn hole_scene(w: &mut Wall) {
    let disc = circle(w, A, (A.0, A.1));
    tunnel(w, disc);
}

/// `a`'s disc raised into a round boss 0.5 tall.
fn boss_scene(w: &mut Wall) {
    let disc = circle(w, A, (A.0, A.1));
    w.doc
        .apply_object_op(
            w.id,
            KernelOp::ExtrudeSubFace {
                sub_face: disc,
                distance: 0.5,
            },
        )
        .expect("the boss");
}

/// The hole's rim vertex reaches the right edge of the square drawn around
/// it (the outline of the face the hole is in).
fn in_square_outline(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    rect(&mut w, 0.1, 0.6, 0.8, 0.8);
    hole_scene(&mut w);
    let wall = wall_face(&w, A);
    let p = w.at(0.9, 1.0);
    (w, wall, -0.1, p)
}

/// The hole's rim vertex reaches the middle of a drawn rectangle's edge.
fn beside_drawn_rect(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    rect(&mut w, 0.9, 0.7, 0.5, 0.6);
    hole_scene(&mut w);
    let wall = wall_face(&w, A);
    let p = w.at(0.9, 1.0);
    (w, wall, -0.1, p)
}

/// The same, with the rectangle tunneled too (hole against hole).
fn beside_rect_tunnel(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    let r = rect(&mut w, 0.9, 0.7, 0.5, 0.6);
    hole_scene(&mut w);
    let r = region_face(
        &w,
        &[
            w.at(0.9, 0.7),
            w.at(1.4, 0.7),
            w.at(1.4, 1.3),
            w.at(0.9, 1.3),
        ],
    )
    .unwrap_or(r);
    tunnel(&mut w, r);
    let wall = wall_face(&w, A);
    let p = w.at(0.9, 1.0);
    (w, wall, -0.1, p)
}

/// A boss's base vertex reaches the edge of a rectangle drawn beside it.
fn boss_beside_drawn_rect(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    rect(&mut w, 0.9, 0.7, 0.5, 0.6);
    boss_scene(&mut w);
    let wall = wall_face(&w, A);
    let p = w.at(0.9, 1.0);
    (w, wall, 0.1, p)
}

/// A boss's base vertex reaches the right edge of the square around it.
fn boss_in_square_outline(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    rect(&mut w, 0.1, 0.6, 0.8, 0.8);
    boss_scene(&mut w);
    let wall = wall_face(&w, A);
    let p = w.at(0.9, 1.0);
    (w, wall, 0.1, p)
}

/// The point at the middle of the first rim edge of `A` grown to 0.3.
fn on_rim_edge() -> (f64, f64) {
    let half = PI / 24.0;
    let m = 0.3 * trig::cos(half);
    (A.0 + m * trig::cos(half), A.1 + m * trig::sin(half))
}

/// The grown hole's rim EDGE passes through the corner of a rectangle.
fn edge_through_rect_corner(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    let (x, y) = on_rim_edge();
    rect(&mut w, x, y, 0.4, 0.4);
    hole_scene(&mut w);
    let wall = wall_face(&w, A);
    let p = w.at(x, y);
    (w, wall, -0.1, p)
}

/// The grown hole's rim EDGE passes through the reflex corner of the
/// L-shaped outline drawn around it.
fn edge_through_outline_corner(plane: Plane) -> Placement {
    let mut w = boxed(plane);
    let (x, y) = on_rim_edge();
    polygon(
        &mut w,
        &[
            (0.1, 0.4),
            (1.4, 0.4),
            (1.4, y),
            (x, y),
            (x, 1.6),
            (0.1, 1.6),
        ],
        (0.02, 1.98),
    );
    hole_scene(&mut w);
    let wall = wall_face(&w, A);
    let p = w.at(x, y);
    (w, wall, -0.1, p)
}

type Build = fn(Plane) -> Placement;

fn placements(plane: Plane) -> Vec<(&'static str, Wall, FaceId, f64, Point3)> {
    let all: [(&'static str, Build); 7] = [
        ("square outline", in_square_outline),
        ("drawn rect", beside_drawn_rect),
        ("rect tunnel", beside_rect_tunnel),
        ("boss / drawn rect", boss_beside_drawn_rect),
        ("boss / square outline", boss_in_square_outline),
        ("edge through corner", edge_through_rect_corner),
        ("edge through outline corner", edge_through_outline_corner),
    ];
    all.into_iter()
        .map(|(name, f)| {
            let (w, face, d, p) = f(plane);
            (name, w, face, d, p)
        })
        .collect()
}

fn assert_refused_at_the_touch(build: Build) {
    let mut wrong = Vec::new();
    for (plane_name, plane) in planes() {
        let (mut w, wall, d, _) = build(plane);
        let bytes = w.doc.save();
        let verdict = w.doc.push_pull_check(w.id, wall, d);
        if verdict.is_ok() {
            wrong.push(format!("{plane_name}: check says Ok at the touch"));
        }
        match push(&mut w, wall, d) {
            Ok(()) => wrong.push(format!("{plane_name}: the offset to the touch commits")),
            Err(_) => assert_eq!(w.doc.save(), bytes, "{plane_name}: refused but touched"),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_hole_vertex_reaching_the_outline_edge_of_its_square_is_refused() {
    assert_refused_at_the_touch(in_square_outline);
}

#[test]
fn a_hole_vertex_reaching_a_drawn_rectangles_edge_is_refused() {
    assert_refused_at_the_touch(beside_drawn_rect);
}

#[test]
fn a_hole_vertex_reaching_another_tunnels_edge_is_refused() {
    assert_refused_at_the_touch(beside_rect_tunnel);
}

#[test]
fn a_boss_vertex_reaching_a_drawn_rectangles_edge_is_refused() {
    assert_refused_at_the_touch(boss_beside_drawn_rect);
}

#[test]
fn a_boss_vertex_reaching_the_outline_edge_of_its_square_is_refused() {
    assert_refused_at_the_touch(boss_in_square_outline);
}

#[test]
fn a_rim_edge_passing_through_a_rectangles_corner_is_refused() {
    assert_refused_at_the_touch(edge_through_rect_corner);
}

#[test]
fn a_rim_edge_passing_through_an_outline_corner_is_refused() {
    assert_refused_at_the_touch(edge_through_outline_corner);
}

#[test]
fn offsets_short_of_an_edge_touch_are_checked_ok_and_commit() {
    for (plane_name, plane) in planes() {
        for (name, mut w, wall, d, _) in placements(plane) {
            let what = format!("{plane_name} / {name}");
            let short = d - d.signum() * 0.01;
            assert_eq!(w.doc.push_pull_check(w.id, wall, short), Ok(()), "{what}");
            push(&mut w, wall, short).unwrap_or_else(|e| panic!("{what}: refused {e:?}"));
            w.obj().validate().expect("validates");
        }
    }
}

// ------------------------------------------- R1: a sub-face on a tunnel wall

fn sub_face_on_tunnel_wall(plane: Plane) -> (Wall, FaceId) {
    let a = (0.6, 1.0, 0.3);
    let mut w = boxed(plane);
    let disc = circle(&mut w, a, (0.02, 1.98));
    circle(&mut w, (1.4, 1.0, 0.3), (0.02, 1.98));
    tunnel(&mut w, disc);
    // The facet farthest from the second circle.
    let toward = w.u;
    let along = |f: &FaceId| {
        let ring: Vec<Point3> = w
            .obj()
            .loop_positions(w.obj().faces()[*f].outer_loop)
            .collect();
        ring.iter()
            .map(|p| (*p - w.origin).dot(toward))
            .sum::<f64>()
            / ring.len() as f64
    };
    let facet = wall_facets(&w, a)
        .into_iter()
        .min_by(|x, y| along(x).total_cmp(&along(y)))
        .expect("a facet");
    let plane = w.obj().faces()[facet].plane;
    let ring: Vec<Point3> = w
        .obj()
        .loop_positions(w.obj().faces()[facet].outer_loop)
        .collect();
    let mid = ring.iter().fold(ring[0], |m, p| {
        m + (*p - ring[0]) * (1.0 / ring.len() as f64)
    });
    let (u, v) = plane_basis(&plane);
    let r = 0.02;
    let path: Vec<Point3> = (0..12)
        .map(|i| {
            let a = 2.0 * PI * i as f64 / 12.0;
            mid + u * (r * trig::cos(a)) + v * (r * trig::sin(a))
        })
        .collect();
    let geom = kernel::CurveGeom {
        center: mid,
        radius: r,
    };
    w.draw_loop(facet, &path, Some(geom))
        .expect("the circle draws");
    let sub = region_face_in(&w.doc, None, w.id, plane, &path).expect("the circle's face");
    assert!(w.obj().is_flat_sub_face(sub), "a drawn sub-face");
    (w, sub)
}

#[test]
fn a_circle_drawn_on_a_tunnel_facet_pushes_to_the_neighbor_depth() {
    for (plane_name, plane) in planes() {
        // -0.2 is the radius change that would take the whole wall to the
        // second circle; the sub-face push moves no wall.
        for d in [-0.1, -0.2] {
            let (mut w, sub) = sub_face_on_tunnel_wall(plane);
            let what = format!("{plane_name} d={d}");
            assert_eq!(w.doc.push_pull_check(w.id, sub, d), Ok(()), "{what}");
            w.doc
                .apply_object_op(
                    w.id,
                    KernelOp::ExtrudeSubFace {
                        sub_face: sub,
                        distance: d,
                    },
                )
                .unwrap_or_else(|e| panic!("{what}: refused {e:?}"));
            w.obj().validate().expect("validates");
        }
    }
}

// --------------------------------------------- P1: a blended tunnel rim

/// The 2 x 2 x 1 box with two tunnels of radius 0.3, rim gap 0.2, and the
/// top rim of the first one chamfered or rounded by 0.05. Returns the wall
/// facets of the first tunnel.
fn blended(chamfer: bool) -> (Wall, Vec<FaceId>) {
    let a = (0.6, 1.0, 0.3);
    let b = (1.4, 1.0, 0.3);
    let mut w = boxed(ground());
    let disc_a = circle(&mut w, a, (0.02, 1.98));
    circle(&mut w, b, (0.02, 1.98));
    tunnel(&mut w, disc_a);
    let disc_b = face_at(&w, b.0, b.1);
    tunnel(&mut w, disc_b);
    let center = w.at(a.0, a.1);
    let n = w.plane.normal();
    let top = w.plane.signed_distance(w.origin);
    let edges: Vec<_> = w
        .obj()
        .edges()
        .keys()
        .filter(|&e| {
            let (p, q) = w.obj().edge_endpoints(e).expect("ends");
            [p, q].iter().all(|&x| {
                let d = x - center;
                (w.plane.signed_distance(x) - top).abs() < 1e-9
                    && ((d - n * d.dot(n)).length() - a.2).abs() < 1e-9
            })
        })
        .collect();
    assert_eq!(edges.len(), 24, "the first tunnel's top rim");
    let profile = if chamfer {
        kernel::BlendProfile::Chamfer {
            setback_a: 0.05,
            setback_b: 0.05,
        }
    } else {
        kernel::BlendProfile::Round {
            radius: 0.05,
            segments: 6,
        }
    };
    let spec = BlendSpec {
        edges,
        profile,
        pick: None,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    w.doc.blend_edges(w.id, &spec).expect("the blend");
    let walls = wall_facets(&w, a);
    assert!(!walls.is_empty(), "the wall below the blend");
    (w, walls)
}

/// The app's Push/Pull near a blend: whether the push commits.
fn push_near_blend(w: &mut Wall, face: FaceId, d: f64) -> Result<(), String> {
    match w.doc.push_pull_near_blend(PushSite::World, w.id, face, d) {
        Ok(BlendPush::Edited(_) | BlendPush::Carried(_) | BlendPush::Through(..)) => Ok(()),
        Ok(BlendPush::NoBlend) => push(w, face, d).map_err(|e| format!("{e:?}")),
        Ok(BlendPush::Fallback(e)) if e.is_sharp_push_refusal() => Err(format!("{e:?}")),
        Ok(BlendPush::Fallback(_)) => push(w, face, d).map_err(|e| format!("{e:?}")),
        Err(e) => Err(format!("{e:?}")),
    }
}

fn assert_blended_touch_is_judged(chamfer: bool) {
    let (mut w, walls) = blended(chamfer);
    let bytes = w.doc.save();
    let verdict = w.doc.push_pull_check(w.id, walls[0], -0.2);
    let pushed = push_near_blend(&mut w, walls[0], -0.2);
    assert!(pushed.is_err(), "the push to the touch commits");
    assert_eq!(w.doc.save(), bytes, "refused but touched");
    assert_ne!(
        verdict,
        Ok(()),
        "the check says Ok, the push then refuses: {pushed:?}"
    );
}

#[test]
fn a_blended_tunnel_rim_short_of_the_next_tunnel_is_checked_ok_and_commits() {
    for chamfer in [true, false] {
        for d in [-0.1, -0.19] {
            let (mut w, walls) = blended(chamfer);
            let what = format!("chamfer={chamfer} d={d}");
            assert_eq!(w.doc.push_pull_check(w.id, walls[0], d), Ok(()), "{what}");
            push_near_blend(&mut w, walls[0], d).unwrap_or_else(|e| panic!("{what}: {e}"));
            w.obj().validate().expect("validates");
        }
    }
}

#[test]
fn a_chamfered_tunnel_rim_reaching_the_next_tunnel_is_judged_before_the_click() {
    assert_blended_touch_is_judged(true);
}

#[test]
fn a_rounded_tunnel_rim_reaching_the_next_tunnel_is_judged_before_the_click() {
    assert_blended_touch_is_judged(false);
}

// ------------------------------------- R2: undo on a damaged file

/// A 2 x 2 x 1 box whose top holds a tunnel of radius 0.5 and a drawn
/// circle of radius 0.3 whose rim vertex coincides with one of the tunnel's
/// without being shared. No current operation produces this; the file was
/// written by a build without the wall offset's vertex check (tunnel of
/// radius 0.3 offset by -0.2).
const COINCIDENT_PAIR: &[u8] = include_bytes!("fixtures/coincident-rim-pair.hew");

#[test]
fn an_offset_on_a_file_holding_a_coincident_pair_undoes() {
    let mut doc = Document::load(COINCIDENT_PAIR).expect("the file opens");
    let ids = doc.live_object_ids();
    assert_eq!(ids.len(), 1);
    let id: ObjectId = ids[0];
    let wall = doc
        .object(id)
        .expect("object")
        .faces()
        .iter()
        .find(|(_, f)| {
            matches!(f.surface, Some(SurfaceRef::Cylinder { radius, .. }) if (radius - 0.5).abs() < 1e-9)
        })
        .map(|(f, _)| f)
        .expect("the tunnel wall");
    let before = doc.save();
    doc.apply_object_op(
        id,
        KernelOp::PushPull {
            face: wall,
            distance: 0.2,
        },
    )
    .expect("shrinking the tunnel parts the pair");
    let undone = doc.undo().map(|_| ());
    assert!(undone.is_ok(), "undo: {undone:?}");
    assert_eq!(doc.save(), before, "undo restores the file");
}
