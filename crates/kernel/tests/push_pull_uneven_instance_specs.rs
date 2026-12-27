//! Executable specs for the two Push/Pull gestures that make a new solid
//! through an unevenly scaled component instance: a face extruded as a new
//! Object ([`Document::extrude_face_as_new_object_in_instance`]) and a
//! drawn region pulled into a new member of the definition
//! ([`Document::extrude_region_in_instance`]).
//!
//! A world distance along a flat face's world normal is one length in the
//! definition, `world * |M^-T n|`, so the far side of the new solid stands
//! that far from the face in the world. The checks measure in the world,
//! from the mapped boundary itself, not with the mapping under test.

// The poses built here are test inputs: std's trigonometry need not agree
// bit for bit across platforms for them.
#![allow(clippy::disallowed_methods)]

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, ExtrudeError, FaceId,
    InstanceId, NodeId, ObjectId, Plane, Point3, SketchId, SketchRegionId, Transform, Vec3,
    WatertightState,
};
use proptest::prelude::*;

/// An irregular pentagon, so most sides are oblique to every axis.
const FOOTPRINT: [(f64, f64); 5] = [(0.0, 0.0), (1.0, 0.1), (1.3, 0.8), (0.6, 1.3), (-0.2, 0.7)];

fn draw(doc: &mut Document, s: SketchId, ring: &[Point3]) -> SketchRegionId {
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..ring.len() {
        sk.add_segment(ring[i], ring[(i + 1) % ring.len()]).unwrap();
    }
    doc.extrudable_regions(s).unwrap()[0]
}

/// A prism 1 high over `FOOTPRINT`, placed as a component at `m`.
fn placed(doc: &mut Document, m: &Transform) -> (InstanceId, ObjectId) {
    let s = doc.add_sketch(ground());
    let ring = FOOTPRINT.map(|(x, y)| p3(x, y, 0.0));
    let r = draw(doc, s, &ring);
    let o = doc.extrude_region(s, r, 1.0).unwrap().0;
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.transform_instance(inst, m).unwrap();
    (inst, o)
}

/// `scale`, then a tilt about x and a turn about z, then a move.
fn pose(scale: [f64; 3], yaw: f64, tilt: f64, at: [f64; 3]) -> Transform {
    Transform::scale(Vec3::new(scale[0], scale[1], scale[2]))
        .then(&Transform::rotation(Vec3::new(1.0, 0.0, 0.0), tilt).unwrap())
        .then(&Transform::rotation(Vec3::new(0.0, 0.0, 1.0), yaw).unwrap())
        .then(&Transform::translation(Vec3::new(at[0], at[1], at[2])))
}

fn faces(doc: &Document, o: ObjectId) -> Vec<FaceId> {
    doc.object(o).unwrap().faces().keys().collect()
}

/// The outer ring of `face` in the world, and its outward unit normal,
/// measured on the mapped ring and turned to the side `m` puts the
/// definition's outward side on.
fn world_face(doc: &Document, m: &Transform, o: ObjectId, face: FaceId) -> (Vec<Point3>, Vec3) {
    let obj = doc.object(o).unwrap();
    let f = &obj.faces()[face];
    let ring: Vec<Point3> = obj
        .loop_positions(f.outer_loop)
        .map(|p| m.apply_point(p))
        .collect();
    let n = ring_normal(&ring);
    let out = m.apply_vector(f.plane.normal());
    (ring, if n.dot(out) < 0.0 { -n } else { n })
}

fn ring_normal(ring: &[Point3]) -> Vec3 {
    let mut n = Vec3::new(0.0, 0.0, 0.0);
    for i in 1..ring.len() - 1 {
        n = n + (ring[i] - ring[0]).cross(ring[i + 1] - ring[0]);
    }
    n / n.length()
}

fn assert_same_points(got: Vec<Point3>, mut want: Vec<Point3>) {
    assert_eq!(got.len(), want.len());
    for p in got {
        let i = want
            .iter()
            .position(|q| p.approx_eq(*q, 1e-7))
            .unwrap_or_else(|| panic!("{p:?} is not among {want:?}"));
        want.swap_remove(i);
    }
}

fn vertices(doc: &Document, o: ObjectId) -> Vec<Point3> {
    let obj = doc.object(o).unwrap();
    obj.vertices().values().map(|v| v.position).collect()
}

/// Extrudes `face` as a new Object by the world `distance` and checks that
/// it is the prism the preview draws: the face as it stands in the world,
/// swept straight along its world normal by that distance.
fn assert_new_object(doc: &mut Document, inst: InstanceId, o: ObjectId, face: FaceId, d: f64) {
    let m = doc.instance_pose(inst).unwrap();
    let (ring, n) = world_face(doc, &m, o, face);
    let member = vertices(doc, o);
    let (made, _) = doc
        .extrude_face_as_new_object_in_instance(inst, o, face, d)
        .unwrap_or_else(|e| panic!("extrude by {d} refused: {e}"));
    assert!(doc.is_world_object(made));
    let far = ring.iter().map(|&p| p + n * d);
    let want = ring.iter().copied().chain(far).collect();
    assert_same_points(vertices(doc, made), want);
    let obj = doc.object(made).unwrap();
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    assert!(obj.signed_volume() > 0.0, "inside out");
    assert_same_points(vertices(doc, o), member);
}

/// Draws `ring` (definition-local, on the world plane `plane`) inside the
/// instance and pulls it by the world `distance`. Checks that the far side
/// stands that far from the drawing in the world, that the drawing's
/// outline is the near side, and that the new member is a straight prism in
/// the definition.
fn assert_region(doc: &mut Document, inst: InstanceId, plane: Plane, ring: &[Point3], d: f64) {
    let m = doc.instance_pose(inst).unwrap();
    let (s, _) = doc.begin_sketch_on_plane_in_instance(inst, plane).unwrap();
    let region = draw(doc, s, ring);
    let (made, _) = doc
        .extrude_region_in_instance(inst, s, region, d)
        .unwrap_or_else(|e| panic!("extrude by {d} refused: {e}"));
    let obj = doc.object(made).unwrap();
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    assert!(obj.signed_volume() > 0.0, "inside out");
    let (near, far): (Vec<Point3>, Vec<Point3>) = vertices(doc, made)
        .into_iter()
        .partition(|p| ring.iter().any(|q| q.approx_eq(*p, 1e-7)));
    assert_same_points(near, ring.to_vec());
    assert_eq!(far.len(), ring.len());
    let local_up = ring_normal(ring);
    for p in far {
        let risen = plane.signed_distance(m.apply_point(p));
        assert!((risen - d).abs() < 1e-7, "asked {d}, rose {risen}");
        let h = (p - ring[0]).dot(local_up);
        assert!(
            ring.iter().any(|q| (p - local_up * h).approx_eq(*q, 1e-7)),
            "leans in the definition"
        );
    }
}

/// The plane of the prism's face `face` in the world, and a small triangle
/// on it in the definition's frame, floating clear of the prism so the
/// drawing is a region of its own.
fn drawing_beside(
    doc: &Document,
    m: &Transform,
    o: ObjectId,
    face: FaceId,
) -> (Plane, Vec<Point3>) {
    let (ring, n) = world_face(doc, m, o, face);
    let plane = Plane::from_point_normal(ring[0], n).unwrap();
    let local = doc.object(o).unwrap().faces()[face].plane;
    let (a, b) = {
        let l: Vec<Point3> = doc
            .object(o)
            .unwrap()
            .loop_positions(doc.object(o).unwrap().faces()[face].outer_loop)
            .collect();
        (l[0], l[1])
    };
    let u = (b - a) / (b - a).length();
    let v = local.normal().cross(u);
    let c = a + u * 7.0 + v * 5.0;
    (plane, vec![c, c + u * 0.8, c + u * 0.3 + v * 0.6])
}

const UNEVEN: [[f64; 3]; 2] = [[2.0, 1.0, 1.0], [0.5, 3.0, 1.5]];
const MIRRORED: [[f64; 3]; 3] = [[-2.0, 1.0, 1.0], [2.0, -1.0, 0.5], [-2.0, -1.0, -0.5]];

fn every_face(
    scales: &[[f64; 3]],
    check: impl Fn(&mut Document, InstanceId, ObjectId, FaceId, f64),
) {
    for &scale in scales {
        let m = pose(scale, 0.7, 0.3, [1.0, 2.0, 3.0]);
        for i in 0..7 {
            for d in [0.5, -0.25] {
                let mut doc = Document::new();
                let (inst, o) = placed(&mut doc, &m);
                let face = faces(&doc, o)[i];
                check(&mut doc, inst, o, face, d);
            }
        }
    }
}

fn check_region(doc: &mut Document, inst: InstanceId, o: ObjectId, face: FaceId, d: f64) {
    let m = doc.instance_pose(inst).unwrap();
    let (plane, ring) = drawing_beside(doc, &m, o, face);
    assert_region(doc, inst, plane, &ring, d);
}

#[test]
fn a_new_object_from_an_uneven_instance_is_the_prism_the_preview_drew() {
    every_face(&UNEVEN, assert_new_object);
}

#[test]
fn a_new_object_from_a_mirrored_uneven_instance_keeps_its_side() {
    every_face(&MIRRORED, assert_new_object);
}

#[test]
fn a_region_in_an_uneven_instance_rises_by_the_world_distance() {
    every_face(&UNEVEN, check_region);
}

#[test]
fn a_region_in_a_mirrored_uneven_instance_keeps_its_side() {
    every_face(&MIRRORED, check_region);
}

/// A turned instance inside a stretched one, once the outer is exploded,
/// is placed by the whole chain: a sheared pose.
fn nested(doc: &mut Document) -> (InstanceId, ObjectId) {
    let (inner, o) = placed(doc, &pose([1.0, 1.0, 1.0], 0.6, 0.4, [0.0; 3]));
    let (_, outer, _) = doc.make_component(&[NodeId::Instance(inner)]).unwrap();
    doc.transform_instance(outer, &pose([3.0, 1.0, 0.5], 0.0, 0.0, [2.0, 0.0, 0.0]))
        .unwrap();
    doc.explode_instance(outer).unwrap();
    let inst = doc.instance_ids()[0];
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .similarity_scale()
            .is_none()
    );
    (inst, o)
}

#[test]
fn a_new_object_from_a_nested_uneven_instance_uses_the_whole_pose() {
    for i in 0..7 {
        let mut doc = Document::new();
        let (inst, o) = nested(&mut doc);
        let face = faces(&doc, o)[i];
        assert_new_object(&mut doc, inst, o, face, 0.3);
    }
}

#[test]
fn a_region_in_a_nested_uneven_instance_uses_the_whole_pose() {
    for i in 0..7 {
        let mut doc = Document::new();
        let (inst, o) = nested(&mut doc);
        let face = faces(&doc, o)[i];
        check_region(&mut doc, inst, o, face, 0.3);
    }
}

/// A distance typed after the commit undoes and redoes the step at the new
/// distance; undoing it leaves the document as it was.
#[test]
fn a_typed_distance_after_undo_lands_at_the_new_distance() {
    let mut doc = Document::new();
    let (inst, o) = placed(&mut doc, &pose([2.0, 1.0, 3.0], 0.0, 0.0, [5.0, 2.0, 0.0]));
    let face = faces(&doc, o)[3];
    let before = doc.state_hash();
    assert_new_object(&mut doc, inst, o, face, 0.4);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_new_object(&mut doc, inst, o, face, 0.7);
    doc.undo().unwrap();

    let m = doc.instance_pose(inst).unwrap();
    let (plane, ring) = drawing_beside(&doc, &m, o, face);
    let (s, _) = doc.begin_sketch_on_plane_in_instance(inst, plane).unwrap();
    draw(&mut doc, s, &ring);
    for d in [0.4, 0.7] {
        // Undo puts the outline back under a new region handle.
        let region = doc.extrudable_regions(s).unwrap()[0];
        let drawn = doc.state_hash();
        let (made, _) = doc.extrude_region_in_instance(inst, s, region, d).unwrap();
        let top = vertices(&doc, made)
            .into_iter()
            .map(|p| plane.signed_distance(m.apply_point(p)))
            .fold(f64::MIN, f64::max);
        assert!((top - d).abs() < 1e-9, "asked {d}, rose {top}");
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), drawn);
    }
}

/// The box's round on its top-front edge, placed under `m`.
fn rounded(doc: &mut Document, m: &Transform) -> (InstanceId, ObjectId) {
    let s = doc.add_sketch(ground());
    let ring = [
        p3(0.0, 0.0, 0.0),
        p3(1.0, 0.0, 0.0),
        p3(1.0, 1.0, 0.0),
        p3(0.0, 1.0, 0.0),
    ];
    let r = draw(doc, s, &ring);
    let o = doc.extrude_region(s, r, 1.0).unwrap().0;
    let edge = edge_between(doc.object(o).unwrap(), p3(0.0, 0.0, 1.0), p3(1.0, 0.0, 1.0));
    let spec = BlendSpec {
        pick: None,
        edges: vec![edge],
        profile: BlendProfile::Round {
            radius: 0.1,
            segments: 6,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).unwrap();
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.transform_instance(inst, m).unwrap();
    (inst, o)
}

/// Only a flat face has one answer: a facet of a round still refuses, and
/// nothing changes. The flat face beside it extrudes; its new Object claims
/// no circle the stretch made an ellipse.
#[test]
fn a_round_facet_still_refuses_and_the_flat_face_beside_it_extrudes() {
    let mut doc = Document::new();
    let (inst, o) = rounded(&mut doc, &pose([1.0, 2.0, 1.0], 0.0, 0.0, [5.0, 2.0, 0.0]));
    let before = doc.state_hash();
    let obj = doc.object(o).unwrap();
    let round = obj
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_some())
        .unwrap()
        .0;
    let end = obj
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().x > 0.999)
        .unwrap()
        .0;
    assert_eq!(
        doc.extrude_face_as_new_object_in_instance(inst, o, round, 0.2),
        Err(DocumentError::AmbiguousInstanceScale)
    );
    assert_eq!(doc.state_hash(), before);
    let (made, _) = doc
        .extrude_face_as_new_object_in_instance(inst, o, end, 0.2)
        .unwrap();
    let made = doc.object(made).unwrap();
    assert!(made.faces().values().all(|f| f.surface.is_none()));
    assert!(made.edges().values().all(|e| e.curve.is_none()));
}

/// A distance too small to make anything is the sweep's own refusal, not
/// the pose's.
#[test]
fn a_zero_distance_is_the_extrusions_own_refusal() {
    let mut doc = Document::new();
    let (inst, o) = placed(&mut doc, &pose([2.0, 1.0, 1.0], 0.0, 0.0, [0.0; 3]));
    let face = faces(&doc, o)[0];
    assert_eq!(
        doc.extrude_face_as_new_object_in_instance(inst, o, face, 0.0),
        Err(DocumentError::Extrude(ExtrudeError::DistanceTooSmall))
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn both_gestures_land_at_the_world_distance(
        scale in proptest::array::uniform3(0.25f64..4.0),
        mirror in proptest::array::uniform3(any::<bool>()),
        yaw in -3.2f64..3.2,
        tilt in -3.2f64..3.2,
        at in proptest::array::uniform3(-10.0f64..10.0),
        face in 0usize..7,
        distance in prop_oneof![0.01f64..2.0, -2.0f64..-0.01],
    ) {
        let scale = [0, 1, 2].map(|i| if mirror[i] { -scale[i] } else { scale[i] });
        let m = pose(scale, yaw, tilt, at);
        let mut doc = Document::new();
        let (inst, o) = placed(&mut doc, &m);
        let face = faces(&doc, o)[face];
        assert_new_object(&mut doc, inst, o, face, distance);
        check_region(&mut doc, inst, o, face, distance);
    }
}
