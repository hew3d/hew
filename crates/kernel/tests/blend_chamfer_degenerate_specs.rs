//! Executable specs for the circles a face's boundary hands to a sweep of
//! that face. An edge of a solid may carry the circle it is a chord facet
//! of, but that circle lies in the plane of the face it was drawn on (a
//! cap, a boss's rim, a round's end wall). Swept from a face in another
//! plane (a round's strip facet, a boss's wall facet) the edge is no chord
//! of any circle in the profile's plane, and a wall swept from it is no
//! cylinder about the sweep: claiming one made a later chamfer of that
//! wall's edge answer the kernel-bug refusal `BlendDegenerate`.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendSpec, CornerStyle, CurveGeom, Document, FaceId, KernelOp, KernelOpReport,
    NodeId, Object, ObjectId, SurfaceRef, Vec3,
};

fn spec(edges: Vec<kernel::EdgeId>, profile: BlendProfile) -> BlendSpec {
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

fn add_box(doc: &mut Document) -> ObjectId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for k in 0..4 {
            let (a, b) = (c[k], c[(k + 1) % 4]);
            sk.add_segment(p3(a.0, a.1, 0.0), p3(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap().0
}

/// Every claim on `obj` holds on its face's own vertices.
fn claims_hold(obj: &Object) {
    for (id, f) in obj.faces() {
        if let Some(claim) = f.surface {
            let ring: Vec<_> = obj.loop_positions(f.outer_loop).collect();
            assert!(
                claim.holds_on(&ring, &f.plane, 1e-9),
                "face {id:?} claims {claim:?}, off its vertices {ring:?}"
            );
        }
    }
}

/// No face of `obj` claims a surface.
fn no_claims(obj: &Object) {
    let claimed: Vec<_> = obj.faces().values().filter_map(|f| f.surface).collect();
    assert!(claimed.is_empty(), "claims {claimed:?}");
}

/// The cylinders `obj` claims: (axis direction up to sign, axis point's x
/// and y, radius), each listed once.
fn cylinders(obj: &Object) -> Vec<(Vec3, f64, f64, f64)> {
    let mut out: Vec<(Vec3, f64, f64, f64)> = Vec::new();
    for f in obj.faces().values() {
        let Some(SurfaceRef::Cylinder {
            axis_point,
            axis,
            radius,
        }) = f.surface
        else {
            continue;
        };
        let axis = if axis.z < 0.0 { -axis } else { axis };
        let c = (axis, axis_point.x, axis_point.y, radius);
        if !out.iter().any(|d| {
            d.0.approx_eq(c.0, 1e-9)
                && (d.1 - c.1).abs() < 1e-9
                && (d.2 - c.2).abs() < 1e-9
                && (d.3 - c.3).abs() < 1e-9
        }) {
            out.push(c);
        }
    }
    out
}

/// The one cylinder a circle of radius 0.2 about x = y = 0.5 drawn on a
/// box's top makes, swept along z, claimed by all 24 of its walls.
fn assert_the_circles_cylinder(obj: &Object) {
    // Every one of the circle's 24 walls claims it.
    let walls = obj
        .faces()
        .values()
        .filter(|f| matches!(f.surface, Some(SurfaceRef::Cylinder { .. })))
        .count();
    assert_eq!(walls, 24);
    let found = cylinders(obj);
    assert_eq!(found.len(), 1, "{found:?}");
    let (axis, x, y, r) = found[0];
    assert!(axis.approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-9), "{axis:?}");
    assert!((x - 0.5).abs() < 1e-9 && (y - 0.5).abs() < 1e-9, "{x} {y}");
    assert!((r - 0.2).abs() < 1e-9, "{r}");
}

/// A unit box with a circle of radius 0.2 about (0.5, 0.5) drawn on its
/// top in 24 facets, carrying its circle; returns the circle's face.
fn circle_on_top(doc: &mut Document) -> (ObjectId, FaceId) {
    let o = add_box(doc);
    let top = doc
        .object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.5)
        .map(|(id, _)| id)
        .unwrap();
    let n = 24;
    let ring: Vec<_> = (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            p3(
                0.5 + 0.2 * kernel::trig::cos(a),
                0.5 + 0.2 * kernel::trig::sin(a),
                1.0,
            )
        })
        .collect();
    let circle = CurveGeom {
        center: p3(0.5, 0.5, 1.0),
        radius: 0.2,
    };
    let (report, _) = doc
        .apply_object_op(
            o,
            KernelOp::SplitFaceInner {
                face: top,
                loop_path: ring,
                restore: None,
                curves: vec![Some(circle); n],
                edge_attrs: Vec::new(),
            },
        )
        .unwrap();
    let KernelOpReport::FaceSplitInner(split) = report else {
        panic!("an inner split reports its sub-face");
    };
    (o, split.sub_face)
}

/// [`circle_on_top`] pulled up 0.3 into a boss; returns the boss's top.
fn boss(doc: &mut Document) -> (ObjectId, FaceId) {
    let (o, disc) = circle_on_top(doc);
    doc.apply_object_op(
        o,
        KernelOp::ExtrudeSubFace {
            sub_face: disc,
            distance: 0.3,
        },
    )
    .unwrap();
    let top = doc
        .object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().z > 0.5 && f.plane.signed_distance(p3(0.5, 0.5, 1.3)).abs() < 1e-9
        })
        .map(|(id, _)| id)
        .unwrap();
    (o, top)
}

/// The strip facet of a unit box's front bottom round (radius 0.15, six
/// facets) that meets the bottom face. The round's end arcs carry their
/// circle, in the end walls' planes.
fn rounded_box(doc: &mut Document) -> (ObjectId, FaceId) {
    let o = add_box(doc);
    let edge = edge_between(doc.object(o).unwrap(), p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0));
    doc.blend_edges(
        o,
        &spec(
            vec![edge],
            BlendProfile::Round {
                radius: 0.15,
                segments: 6,
            },
        ),
    )
    .unwrap();
    let obj = doc.object(o).unwrap();
    let facet = obj
        .faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some())
        .min_by(|a, b| a.1.plane.normal().z.total_cmp(&b.1.plane.normal().z))
        .map(|(id, _)| id)
        .unwrap();
    // The facet's short sides are arc facets that carry their circle.
    assert!(
        obj.loop_half_edges(obj.faces()[facet].outer_loop)
            .any(|h| obj.edges()[obj.half_edges()[h].edge].curve.is_some()),
        "the facet's end edges carry the round's end circles"
    );
    (o, facet)
}

#[test]
fn a_round_facet_extruded_as_a_new_object_claims_no_cylinder() {
    let mut doc = Document::new();
    let (o, facet) = rounded_box(&mut doc);
    let (n, _) = doc.extrude_face_as_new_object(o, facet, -0.5).unwrap();
    claims_hold(doc.object(n).unwrap());
    no_claims(doc.object(n).unwrap());
}

#[test]
fn an_end_edge_of_an_extruded_round_facet_chamfers() {
    let mut doc = Document::new();
    let (o, facet) = rounded_box(&mut doc);
    let ring: Vec<_> = {
        let obj = doc.object(o).unwrap();
        obj.loop_positions(obj.faces()[facet].outer_loop).collect()
    };
    let (n, _) = doc.extrude_face_as_new_object(o, facet, -0.5).unwrap();
    // The facet's short side at x = 0: the edge the round's end arc ran
    // along, now between the new object's cap and its end wall.
    let ends: Vec<_> = ring.iter().copied().filter(|p| p.x.abs() < 1e-9).collect();
    assert_eq!(ends.len(), 2);
    let edge = edge_between(doc.object(n).unwrap(), ends[0], ends[1]);
    let s = 0.002;
    let (report, _) = doc
        .blend_edges(
            n,
            &spec(
                vec![edge],
                BlendProfile::Chamfer {
                    setback_a: s,
                    setback_b: s,
                },
            ),
        )
        .expect("a small chamfer of a plain slab's edge builds");
    assert_eq!(report.blends.len(), 1);
    assert_valid_solid(doc.object(n).unwrap());
}

/// The same without a blend: a boss keeps its circle on its rims (in the
/// top's planes), and a wall facet of the boss swept as a new object is
/// no cylinder at its ends either.
#[test]
fn a_boss_wall_facet_extruded_as_a_new_object_claims_no_cylinder() {
    let mut doc = Document::new();
    let (o, _) = boss(&mut doc);
    let obj = doc.object(o).unwrap();
    let wall = obj
        .faces()
        .iter()
        .find(|(_, f)| f.surface.is_some())
        .map(|(id, _)| id)
        .expect("the boss walls claim their cylinder");
    assert!(
        obj.loop_half_edges(obj.faces()[wall].outer_loop)
            .any(|h| obj.edges()[obj.half_edges()[h].edge].curve.is_some()),
        "the boss wall's rims carry the circle"
    );
    let (new, _) = doc.extrude_face_as_new_object(o, wall, 0.1).unwrap();
    claims_hold(doc.object(new).unwrap());
    no_claims(doc.object(new).unwrap());
}

/// A circle drawn on a face and swept as a new object is a cylinder about
/// the face's normal, through the circle's center, of its radius.
#[test]
fn a_drawn_circle_extruded_as_a_new_object_is_its_cylinder() {
    let mut doc = Document::new();
    let (o, disc) = circle_on_top(&mut doc);
    let (n, _) = doc.extrude_face_as_new_object(o, disc, 0.4).unwrap();
    claims_hold(doc.object(n).unwrap());
    assert_the_circles_cylinder(doc.object(n).unwrap());
}

/// A boss's top keeps the circle on its rim, so swept as a new object it
/// is the same cylinder.
#[test]
fn a_boss_top_extruded_as_a_new_object_is_its_cylinder() {
    let mut doc = Document::new();
    let (o, top) = boss(&mut doc);
    let (n, _) = doc.extrude_face_as_new_object(o, top, 0.4).unwrap();
    claims_hold(doc.object(n).unwrap());
    assert_the_circles_cylinder(doc.object(n).unwrap());
}

/// A drawn circle pushed through the box is a tunnel whose wall is the
/// circle's cylinder.
#[test]
fn a_drawn_circle_pushed_through_is_a_cylinder_tunnel() {
    let mut doc = Document::new();
    let (o, disc) = circle_on_top(&mut doc);
    let through = doc.object(o).unwrap().push_through(disc, -1.5).unwrap();
    claims_hold(&through);
    assert_the_circles_cylinder(&through);
}

/// The same through a component: a round on a member of a placement, its
/// strip facet extruded as a new object through the placement, then an
/// ordinary Push/Pull of the new object's end wall. With the wall claiming
/// a cylinder about the sweep, the move left the claim off the wall.
#[test]
fn a_round_facet_extruded_through_a_placement_then_pushed_validates() {
    let mut doc = Document::new();
    let o = add_box(&mut doc);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let edge = edge_between(doc.object(o).unwrap(), p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0));
    doc.blend_edges_in_instance(
        inst,
        o,
        &spec(
            vec![edge],
            BlendProfile::Round {
                radius: 0.15,
                segments: 6,
            },
        ),
    )
    .unwrap();
    let obj = doc.object(o).unwrap();
    let facet = obj
        .faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some())
        .min_by(|a, b| a.1.plane.normal().z.total_cmp(&b.1.plane.normal().z))
        .map(|(id, _)| id)
        .unwrap();
    let (n, _) = doc
        .extrude_face_as_new_object_in_instance(inst, o, facet, -0.5)
        .unwrap();
    claims_hold(doc.object(n).unwrap());
    no_claims(doc.object(n).unwrap());
    let end = doc
        .object(n)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().x < -0.5)
        .map(|(id, _)| id)
        .unwrap();
    doc.apply_object_op(
        n,
        KernelOp::PushPull {
            face: end,
            distance: 0.1,
        },
    )
    .unwrap();
    assert_valid_solid(doc.object(n).unwrap());
}
