//! Executable specs for Push/Pull next to blends: the removal threshold,
//! the neighbor push's error, the one routing entry
//! ([`Document::push_pull_near_blend`]), blends in a component's members,
//! the gates, sketches riding a pushed face, and Make Unique.
//!
//! Direction: on a convex blend a positive distance moves the blend
//! surface toward the solid and so shrinks the blend; a negative one grows
//! it. Lengths are in the object's own units.

use crate::common;
use kernel::trig;

use common::curves::*;
use kernel::{
    BlendProfile, BlendPush, BlendSpec, ChangeRecord, ComponentId, CornerStyle, DocChange,
    Document, DocumentError, EdgeId, EntityRef, FaceId, InstanceId, KernelOp, KernelOpError,
    NodeId, ObjectId, Plane, Point3, PushPullError, PushSite, Transform, Vec3,
};

const KEEP_MIN: f64 = 1e-6;

/// The Push/Pull refusal for a distance that is not a real move.
fn too_small() -> DocumentError {
    DocumentError::Op(KernelOpError::PushPull(PushPullError::DistanceTooSmall))
}

fn gap() -> f64 {
    1.0 / trig::sin(std::f64::consts::FRAC_PI_4) - 1.0
}

// ------------------------------------------------------------ fixtures

/// A cube of side `side` at the origin, drawn and extruded.
fn build_box(doc: &mut Document, side: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, side).unwrap().0
}

fn front_top(doc: &Document, o: ObjectId, side: f64) -> EdgeId {
    edge_between(
        doc.object(o).unwrap(),
        p3(0.0, 0.0, side),
        p3(side, 0.0, side),
    )
}

fn top_rim(doc: &Document, o: ObjectId, side: f64) -> Vec<EdgeId> {
    let obj = doc.object(o).unwrap();
    let c = [
        p3(0.0, 0.0, side),
        p3(side, 0.0, side),
        p3(side, side, side),
        p3(0.0, side, side),
    ];
    (0..4)
        .map(|i| edge_between(obj, c[i], c[(i + 1) % 4]))
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Round,
    Cove,
    Chamfer,
    Custom,
}

const KINDS: [Kind; 4] = [Kind::Round, Kind::Cove, Kind::Chamfer, Kind::Custom];

fn profile(kind: Kind, size: f64) -> BlendProfile {
    match kind {
        Kind::Round => BlendProfile::Round {
            radius: size,
            segments: 6,
        },
        Kind::Cove => BlendProfile::Cove {
            radius: size,
            segments: 6,
        },
        Kind::Chamfer => BlendProfile::Chamfer {
            setback_a: size,
            setback_b: size,
        },
        Kind::Custom => BlendProfile::Custom {
            shape: (kernel::bundled_profiles()[0].2)(),
            width: size,
            arc_segments: 4,
        },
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

/// A box with one blend on its front-top edge.
struct Edge {
    doc: Document,
    o: ObjectId,
    facet: FaceId,
    side: f64,
    size: f64,
}

fn edge_fixture(kind: Kind, side: f64) -> Edge {
    let mut doc = Document::new();
    let o = build_box(&mut doc, side);
    let size = 0.1 * side;
    let s = spec(vec![front_top(&doc, o, side)], profile(kind, size));
    let (report, _) = doc.blend_edges(o, &s).unwrap();
    let facet = report.new_faces[report.new_faces.len() / 2];
    Edge {
        doc,
        o,
        facet,
        side,
        size,
    }
}

/// The distance that leaves the blend at `target` size (positive shrinks).
fn distance_for(kind: Kind, fx: &Edge, target: f64) -> f64 {
    let start = fx.size;
    match kind {
        Kind::Round => (start - target) * gap(),
        Kind::Cove => start - target,
        Kind::Chamfer => (start - target) / std::f64::consts::SQRT_2,
        Kind::Custom => {
            // The profile's reach is read from the kernel's own response to
            // a small shrink: the size is linear in the distance.
            let d0 = 1e-3 * fx.side;
            let mut probe = fx.doc.clone();
            probe.push_pull_blend(fx.o, fx.facet, d0).unwrap();
            let w1 = size_of(&probe, fx.o).unwrap();
            d0 * (start - target) / (start - w1)
        }
    }
}

fn size_of(doc: &Document, o: ObjectId) -> Option<f64> {
    doc.blend_features(o).unwrap().first().and_then(|f| f.size)
}

/// No blend is left and the solid is the plain cube of `side`.
fn assert_unblended(doc: &Document, o: ObjectId, side: f64) {
    assert!(
        doc.blend_features(o).unwrap().is_empty(),
        "a blend is left: {:?}",
        doc.blend_features(o).unwrap()
    );
    let obj = doc.object(o).unwrap();
    assert!(
        obj.faces().values().all(|f| f.blend.is_none()),
        "a blend-tagged face is left"
    );
    assert_eq!(obj.faces().len(), 6);
    assert!(kernel::same_geometry_for_test(
        obj,
        &box_xyz(side, side, side),
        side * 1e-9
    ));
    assert_valid_solid(obj);
}

/// One blend, intact, of about `size`.
fn assert_resized(doc: &Document, o: ObjectId, size: f64) {
    let feats = doc.blend_features(o).unwrap();
    assert_eq!(feats.len(), 1, "{feats:?}");
    assert!(feats[0].intact, "the blend is not intact: {:?}", feats[0]);
    let got = feats[0].size.expect("a size");
    assert!(
        (got - size).abs() <= 1e-3 * size,
        "size {got} is not about {size}"
    );
    assert_valid_solid(doc.object(o).unwrap());
}

// --------------------------------------------- 1. the removal threshold

fn threshold(kind: Kind, side: f64, removed: bool) {
    let target = if removed {
        0.9 * KEEP_MIN
    } else {
        1.1 * KEEP_MIN
    };
    let mut fx = edge_fixture(kind, side);
    let d = distance_for(kind, &fx, target);
    fx.doc
        .push_pull_blend(fx.o, fx.facet, d)
        .unwrap_or_else(|e| panic!("{kind:?} at {side} leaving {target}: {e:?}"));
    if removed {
        assert_unblended(&fx.doc, fx.o, side);
    } else {
        assert_resized(&fx.doc, fx.o, target);
    }
}

macro_rules! threshold_specs {
    ($($name:ident: $kind:expr, $side:expr;)*) => {$(
        mod $name {
            use super::*;

            #[test]
            fn below_the_threshold_the_blend_is_removed() {
                threshold($kind, $side, true);
            }

            #[test]
            fn above_the_threshold_the_blend_is_resized_and_intact() {
                threshold($kind, $side, false);
            }
        }
    )*};
}

threshold_specs! {
    threshold_round_1m: Kind::Round, 1.0;
    threshold_round_25mm: Kind::Round, 0.0254;
    threshold_cove_1m: Kind::Cove, 1.0;
    threshold_cove_25mm: Kind::Cove, 0.0254;
    threshold_chamfer_1m: Kind::Chamfer, 1.0;
    threshold_chamfer_25mm: Kind::Chamfer, 0.0254;
    threshold_custom_1m: Kind::Custom, 1.0;
    threshold_custom_25mm: Kind::Custom, 0.0254;
}

#[test]
fn the_threshold_constant_is_a_micron() {
    assert_eq!(kernel::tol::BLEND_KEEP_MIN, 1e-6);
}

// ------------------------------------------------- 2. the probe facts

#[test]
fn a_chamfer_pulled_to_a_nanometer_is_removed_not_refused_with_a_zero_limit() {
    // Today this is `RadiusTooLarge { max: 0.0, .. }`: the size left is
    // 1e-9, far under the threshold.
    let mut fx = edge_fixture(Kind::Chamfer, 1.0);
    assert_eq!(fx.size, 0.1);
    fx.doc
        .push_pull_blend(fx.o, fx.facet, 7.071067741154798e-2)
        .expect("not refused");
    assert_unblended(&fx.doc, fx.o, 1.0);
}

#[test]
fn a_round_left_at_a_few_nanometers_is_removed_not_refused_as_degenerate() {
    // Today the radius range 2.5e-9 to 3.2e-9 is `BlendDegenerate`.
    for target in [2.5e-9, 2.8e-9, 3.0e-9, 3.2e-9] {
        let mut fx = edge_fixture(Kind::Round, 1.0);
        let d = distance_for(Kind::Round, &fx, target);
        fx.doc
            .push_pull_blend(fx.o, fx.facet, d)
            .unwrap_or_else(|e| panic!("radius {target}: {e:?}"));
        assert_unblended(&fx.doc, fx.o, 1.0);
    }
}

#[test]
fn a_round_or_chamfer_left_between_a_micron_and_ten_reblends_and_reads_intact() {
    for kind in [Kind::Round, Kind::Chamfer] {
        for side in [1.0, 0.0254] {
            for target in [1.1e-6, 5e-6, 9e-6] {
                let mut fx = edge_fixture(kind, side);
                let d = distance_for(kind, &fx, target);
                fx.doc
                    .push_pull_blend(fx.o, fx.facet, d)
                    .unwrap_or_else(|e| panic!("{kind:?} {side} {target}: {e:?}"));
                assert_resized(&fx.doc, fx.o, target);
            }
        }
    }
}

#[test]
fn every_profile_removes_a_blend_born_under_the_threshold_on_any_pull() {
    // A blend smaller than 1e-6 that came from the API is removed by the
    // next Push/Pull on its facet, whatever the distance.
    for kind in KINDS {
        let mut doc = Document::new();
        let o = build_box(&mut doc, 1.0);
        let s = spec(vec![front_top(&doc, o, 1.0)], profile(kind, 5e-7));
        let (report, _) = doc.blend_edges(o, &s).unwrap();
        let facet = report.new_faces[report.new_faces.len() / 2];
        doc.push_pull_blend(o, facet, 1e-9 * 4.0)
            .unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
        assert_unblended(&doc, o, 1.0);
    }
}

// ------------------------------------- 3. the neighbor push's own error

fn rim_fixture(side: f64) -> (Document, ObjectId, FaceId) {
    rim_fixture_of(Kind::Round, side)
}

fn rim_fixture_of(kind: Kind, side: f64) -> (Document, ObjectId, FaceId) {
    let mut doc = Document::new();
    let o = build_box(&mut doc, side);
    let s = spec(top_rim(&doc, o, side), profile(kind, 0.1 * side));
    doc.blend_edges(o, &s).unwrap();
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    (doc, o, top)
}

#[test]
fn a_neighbor_push_that_the_plain_push_refuses_names_the_push_refusal() {
    // A move of 1e-12 passes the blend restoration and is refused by the
    // push itself: the cause is the push's, not "the fillet was changed".
    let (mut doc, o, top) = rim_fixture(1.0);
    let before = doc.state_hash();
    assert_eq!(
        doc.push_pull_with_blends(o, top, 1e-12).unwrap_err(),
        too_small()
    );
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_neighbor_push_that_would_remove_all_material_names_the_push_refusal() {
    let (mut doc, o, top) = rim_fixture(1.0);
    let before = doc.state_hash();
    let err = doc.push_pull_with_blends(o, top, -1.0).unwrap_err();
    assert!(
        matches!(err, DocumentError::Op(KernelOpError::PushPull(_))),
        "{err:?}"
    );
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn blend_failures_of_the_neighbor_push_stay_blend_errors() {
    // No blend beside the face: the lookup's own error.
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(
        doc.push_pull_with_blends(o, top, 0.1).unwrap_err(),
        DocumentError::Blend(kernel::BlendError::UnknownBlend)
    );
}

#[test]
fn a_stale_face_is_a_typed_error_not_a_panic() {
    let mut fx = edge_fixture(Kind::Round, 1.0);
    // Remove the blend: its facet ids are stale now.
    fx.doc.push_pull_blend(fx.o, fx.facet, 1.0).unwrap();
    assert_unblended(&fx.doc, fx.o, 1.0);
    let before = fx.doc.state_hash();
    assert!(fx.doc.push_pull_with_blends(fx.o, fx.facet, 0.1).is_err());
    assert!(fx.doc.push_pull_blend(fx.o, fx.facet, 0.1).is_err());
    assert_eq!(fx.doc.state_hash(), before);
}

// ---------------------------------- 4. every outcome of the one entry

fn ok_change(p: BlendPush) -> (DocChange, bool) {
    match p {
        BlendPush::Edited(c) => (c, true),
        BlendPush::Carried(c) => (c, false),
        other => panic!("expected a success, got {other:?}"),
    }
}

#[test]
fn a_blend_facet_is_edited() {
    let mut fx = edge_fixture(Kind::Round, 1.0);
    let d = 0.01;
    let out = fx
        .doc
        .push_pull_near_blend(PushSite::World, fx.o, fx.facet, d)
        .unwrap();
    let (change, edited) = ok_change(out);
    assert!(edited);
    assert!(change.objects_touched.contains(&fx.o));
    assert_resized(&fx.doc, fx.o, 0.1 - d / gap());
}

#[test]
fn a_blend_facet_pulled_past_the_depth_is_removed_by_the_entry() {
    let mut fx = edge_fixture(Kind::Chamfer, 1.0);
    let out = fx
        .doc
        .push_pull_near_blend(PushSite::World, fx.o, fx.facet, 1.0)
        .unwrap();
    assert!(matches!(out, BlendPush::Edited(_)), "{out:?}");
    assert_unblended(&fx.doc, fx.o, 1.0);
}

#[test]
fn a_blend_facet_grown_past_what_fits_is_an_error_with_nothing_changed() {
    // A facet has no fallback: a plain push of it would be a lump.
    let mut fx = edge_fixture(Kind::Round, 1.0);
    let before = fx.doc.state_hash();
    let err = fx
        .doc
        .push_pull_near_blend(PushSite::World, fx.o, fx.facet, -5.0)
        .unwrap_err();
    assert!(matches!(err, DocumentError::Blend(_)), "{err:?}");
    assert_eq!(fx.doc.state_hash(), before);
}

#[test]
fn a_neighbor_face_is_carried() {
    let (mut doc, o, top) = rim_fixture(1.0);
    let out = doc
        .push_pull_near_blend(PushSite::World, o, top, 0.1)
        .unwrap();
    let (change, edited) = ok_change(out);
    assert!(!edited);
    assert!(change.objects_touched.contains(&o));
    assert_eq!(doc.blend_features(o).unwrap().len(), 1);
    assert!(doc.blend_features(o).unwrap()[0].intact);
    assert!(kernel::same_geometry_for_test(
        doc.object(o).unwrap(),
        &tall_with_rim(1.1, 0.1),
        1e-9
    ));
}

/// A cube-footprint box `h` tall with a round of `r` on its top rim.
fn tall_with_rim(h: f64, r: f64) -> kernel::Object {
    tall_with_rim_of(Kind::Round, h, r)
}

/// [`tall_with_rim`] with the blend of `kind`.
fn tall_with_rim_of(kind: Kind, h: f64, r: f64) -> kernel::Object {
    let tall = box_xyz(1.0, 1.0, h);
    let c = [
        p3(0.0, 0.0, h),
        p3(1.0, 0.0, h),
        p3(1.0, 1.0, h),
        p3(0.0, 1.0, h),
    ];
    let rim: Vec<EdgeId> = (0..4)
        .map(|i| edge_between(&tall, c[i], c[(i + 1) % 4]))
        .collect();
    tall.blend_edges(&spec(rim, profile(kind, r))).unwrap().0
}

#[test]
fn a_neighbor_push_that_fails_is_a_fallback_with_the_cause_and_nothing_changed() {
    let (mut doc, o, top) = rim_fixture(1.0);
    let before = doc.state_hash();
    let out = doc
        .push_pull_near_blend(PushSite::World, o, top, -1.0)
        .unwrap();
    match out {
        BlendPush::Fallback(DocumentError::Op(KernelOpError::PushPull(_))) => {}
        other => panic!("expected a fallback naming the push, got {other:?}"),
    }
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_neighbor_push_beside_a_blend_a_plain_push_went_through_falls_back() {
    // The front face pushed out by the plain tool moves the round's rail
    // with it: the blend reads not intact and cannot be taken off.
    let mut fx = edge_fixture(Kind::Round, 1.0);
    let front = face_with_normal(fx.doc.object(fx.o).unwrap(), Vec3::new(0.0, -1.0, 0.0));
    fx.doc
        .apply_object_op(
            fx.o,
            KernelOp::PushPull {
                face: front,
                distance: 0.1,
            },
        )
        .unwrap();
    assert!(!fx.doc.blend_features(fx.o).unwrap()[0].intact);
    // The push split the top into two coplanar faces; the far one is the
    // original top, beside the round.
    let obj = fx.doc.object(fx.o).unwrap();
    let top = obj
        .faces()
        .iter()
        .filter(|(_, f)| f.plane.normal().approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-9))
        .find(|(_, f)| {
            obj.loop_positions(f.outer_loop)
                .any(|p| (p.y - 1.0).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .expect("the original top");
    let before = fx.doc.state_hash();
    let out = fx
        .doc
        .push_pull_near_blend(PushSite::World, fx.o, top, 0.1)
        .unwrap();
    assert_eq!(
        out,
        BlendPush::Fallback(DocumentError::Blend(kernel::BlendError::BlendModified))
    );
    assert_eq!(fx.doc.state_hash(), before);
}

#[test]
fn a_face_with_no_blend_beside_it_is_no_blend() {
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let before = doc.state_hash();
    assert_eq!(
        doc.push_pull_near_blend(PushSite::World, o, top, 0.1)
            .unwrap(),
        BlendPush::NoBlend
    );
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_blend_elsewhere_on_the_object_leaves_a_far_face_no_blend() {
    let mut fx = edge_fixture(Kind::Round, 1.0);
    let back = face_with_normal(fx.doc.object(fx.o).unwrap(), Vec3::new(0.0, 1.0, 0.0));
    let before = fx.doc.state_hash();
    assert_eq!(
        fx.doc
            .push_pull_near_blend(PushSite::World, fx.o, back, 0.1)
            .unwrap(),
        BlendPush::NoBlend
    );
    assert_eq!(fx.doc.state_hash(), before);
}

#[test]
fn a_stale_face_is_no_blend_and_never_a_panic() {
    let mut fx = edge_fixture(Kind::Round, 1.0);
    fx.doc.push_pull_blend(fx.o, fx.facet, 1.0).unwrap();
    let before = fx.doc.state_hash();
    assert_eq!(
        fx.doc
            .push_pull_near_blend(PushSite::World, fx.o, fx.facet, 0.1)
            .unwrap(),
        BlendPush::NoBlend
    );
    assert_eq!(fx.doc.state_hash(), before);
}

#[test]
fn a_distance_that_is_not_a_move_is_refused_at_a_blend_and_no_blend_elsewhere() {
    let bad = [
        0.0,
        -0.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        5e-10,
        -5e-10,
        9.99e-10,
    ];
    // A blend facet and a neighbor face are refused; a face with no blend
    // is the plain push's, which answers with its own refusal.
    let fx = edge_fixture(Kind::Round, 1.0);
    let back = face_with_normal(fx.doc.object(fx.o).unwrap(), Vec3::new(0.0, 1.0, 0.0));
    let (rim_doc, rim_o, top) = rim_fixture(1.0);
    for d in bad {
        for (doc, o, face, want) in [
            (&fx.doc, fx.o, fx.facet, Err(too_small())),
            (&fx.doc, fx.o, back, Ok(BlendPush::NoBlend)),
            (&rim_doc, rim_o, top, Err(too_small())),
        ] {
            let mut doc = doc.clone();
            let before = doc.state_hash();
            assert_eq!(
                doc.push_pull_near_blend(PushSite::World, o, face, d),
                want,
                "distance {d}"
            );
            assert_eq!(doc.state_hash(), before);
        }
    }
}

#[test]
fn a_stale_face_is_no_blend_before_the_distance_check() {
    let mut fx = edge_fixture(Kind::Round, 1.0);
    fx.doc.push_pull_blend(fx.o, fx.facet, 1.0).unwrap();
    let before = fx.doc.state_hash();
    for d in [0.0, f64::NAN, 5e-10] {
        assert_eq!(
            fx.doc
                .push_pull_near_blend(PushSite::World, fx.o, fx.facet, d),
            Ok(BlendPush::NoBlend),
            "distance {d}"
        );
    }
    assert_eq!(fx.doc.state_hash(), before);
}

#[test]
fn an_open_shell_with_a_tiny_distance_is_no_blend_and_the_plain_push_answers() {
    let (a, b) = (Point3::ORIGIN, Point3::new(1.0, 1.0, 1.0));
    // A box without its top: an open shell, no blend anywhere.
    let mesh = kernel::MeshRecipe {
        name: "open".to_string(),
        positions: vec![
            Point3::new(a.x, a.y, a.z),
            Point3::new(b.x, a.y, a.z),
            Point3::new(b.x, b.y, a.z),
            Point3::new(a.x, b.y, a.z),
            Point3::new(a.x, a.y, b.z),
            Point3::new(b.x, a.y, b.z),
            Point3::new(b.x, b.y, b.z),
            Point3::new(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![kernel::NO_MATERIAL; 5],
        face_uv_frames: vec![None; 5],
        face_holes: vec![Vec::new(); 5],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let scene = kernel::ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![kernel::ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).unwrap();
    let o = doc.visible_object_ids()[0];
    let bottom = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, -1.0));
    let before = doc.state_hash();
    for d in [0.0, 5e-10, f64::NAN] {
        assert_eq!(
            doc.push_pull_near_blend(PushSite::World, o, bottom, d),
            Ok(BlendPush::NoBlend),
            "distance {d}"
        );
        assert_eq!(doc.state_hash(), before);
        assert_eq!(
            doc.clone()
                .apply_object_op(
                    o,
                    KernelOp::PushPull {
                        face: bottom,
                        distance: d,
                    },
                )
                .map(|_| ()),
            Err(DocumentError::Op(KernelOpError::PushPull(
                PushPullError::ObjectNotSolid
            ))),
            "distance {d}"
        );
    }
}

#[test]
fn an_unknown_object_is_refused_by_the_gate() {
    let mut fx = edge_fixture(Kind::Round, 1.0);
    fx.doc.delete_node(NodeId::Object(fx.o)).unwrap();
    let before = fx.doc.state_hash();
    assert_eq!(
        fx.doc
            .push_pull_near_blend(PushSite::World, fx.o, fx.facet, 0.01),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(fx.doc.state_hash(), before);
}

// ------------------------------- 5. definition members (PushSite::Definition)

struct Comp {
    doc: Document,
    o: ObjectId,
    def: ComponentId,
    inst: InstanceId,
    facet: FaceId,
    top: FaceId,
}

fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

/// A cube component holding `kind` on its front-top edge, placed twice.
fn comp_edge(kind: Kind) -> (Comp, InstanceId) {
    comp_edge_with(kind, false)
}

/// [`comp_edge`], with a second member beside the blended one when
/// `spare` (so the first can be deleted: a definition keeps one).
fn comp_edge_with(kind: Kind, spare: bool) -> (Comp, InstanceId) {
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let extra = spare.then(|| build_box(&mut doc, 0.5));
    let s = spec(vec![front_top(&doc, o, 1.0)], profile(kind, 0.1));
    let (report, _) = doc.blend_edges(o, &s).unwrap();
    let facet = report.new_faces[report.new_faces.len() / 2];
    let mut members = vec![NodeId::Object(o)];
    members.extend(extra.map(NodeId::Object));
    let (def, inst, _) = doc.make_component(&members).unwrap();
    let (second, _) = doc.place_instance(def, shift(3.0)).unwrap();
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    (
        Comp {
            doc,
            o,
            def,
            inst,
            facet,
            top,
        },
        second,
    )
}

/// A cube component holding `kind` on its whole top rim, placed twice.
fn comp_rim_of(kind: Kind) -> (Comp, InstanceId) {
    let (mut doc, o, top) = rim_fixture_of(kind, 1.0);
    let (def, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (second, _) = doc.place_instance(def, shift(3.0)).unwrap();
    let facet = doc
        .object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_some())
        .map(|(id, _)| id)
        .unwrap();
    (
        Comp {
            doc,
            o,
            def,
            inst,
            facet,
            top,
        },
        second,
    )
}

fn site(c: &Comp) -> PushSite {
    PushSite::Definition { component: c.def }
}

#[test]
fn a_blend_facet_in_a_component_resizes_the_blend_for_round_and_chamfer() {
    for kind in [Kind::Round, Kind::Chamfer] {
        let (mut c, second) = comp_edge(kind);
        let before = c.doc.state_hash();
        let d = 0.02
            * if matches!(kind, Kind::Round) {
                gap()
            } else {
                std::f64::consts::FRAC_1_SQRT_2
            };
        let out = c
            .doc
            .push_pull_near_blend(site(&c), c.o, c.facet, d)
            .unwrap();
        let (change, edited) = ok_change(out);
        assert!(edited, "{kind:?}");
        assert_resized(&c.doc, c.o, 0.08);
        // Every instance refreshes.
        assert!(change.components_touched.contains(&c.def), "{kind:?}");
        assert!(change.instances_touched.contains(&c.inst), "{kind:?}");
        assert!(change.instances_touched.contains(&second), "{kind:?}");
        // One undo step and one redo step, exactly.
        let after = c.doc.state_hash();
        c.doc.undo().unwrap();
        assert_eq!(c.doc.state_hash(), before, "{kind:?}");
        c.doc.redo().unwrap();
        assert_eq!(c.doc.state_hash(), after, "{kind:?}");
    }
}

#[test]
fn pulling_past_the_depth_in_a_component_restores_the_solid_before_the_blend() {
    for kind in [Kind::Round, Kind::Chamfer] {
        let (mut c, _) = comp_edge(kind);
        let before = c.doc.state_hash();
        let out = c
            .doc
            .push_pull_near_blend(site(&c), c.o, c.facet, 1.0)
            .unwrap();
        assert!(matches!(out, BlendPush::Edited(_)), "{kind:?}");
        assert_unblended(&c.doc, c.o, 1.0);
        let after = c.doc.state_hash();
        c.doc.undo().unwrap();
        assert_eq!(c.doc.state_hash(), before);
        assert_eq!(c.doc.blend_features(c.o).unwrap().len(), 1);
        c.doc.redo().unwrap();
        assert_eq!(c.doc.state_hash(), after);
        assert_unblended(&c.doc, c.o, 1.0);
    }
}

#[test]
fn a_neighbor_face_in_a_component_carries_the_blend_for_round_and_chamfer() {
    for kind in [Kind::Round, Kind::Chamfer] {
        let (mut c, second) = comp_rim_of(kind);
        let before = c.doc.state_hash();
        let out = c
            .doc
            .push_pull_near_blend(site(&c), c.o, c.top, 0.1)
            .unwrap();
        let (change, edited) = ok_change(out);
        assert!(!edited, "{kind:?}");
        assert!(change.components_touched.contains(&c.def), "{kind:?}");
        assert!(change.instances_touched.contains(&c.inst), "{kind:?}");
        assert!(change.instances_touched.contains(&second), "{kind:?}");
        assert!(
            kernel::same_geometry_for_test(
                c.doc.object(c.o).unwrap(),
                &tall_with_rim_of(kind, 1.1, 0.1),
                1e-9
            ),
            "{kind:?}"
        );
        assert_resized(&c.doc, c.o, 0.1);
        let after = c.doc.state_hash();
        c.doc.undo().unwrap();
        assert_eq!(c.doc.state_hash(), before, "{kind:?}");
        c.doc.redo().unwrap();
        assert_eq!(c.doc.state_hash(), after, "{kind:?}");
    }
}

#[test]
fn a_chamfered_neighbor_in_a_component_moves_the_solid_with_the_chamfer() {
    // A distance that is not the round one: the geometry, not just the
    // outcome, must be the taller chamfered box.
    let (mut c, _) = comp_rim_of(Kind::Chamfer);
    let out = c
        .doc
        .push_pull_near_blend(site(&c), c.o, c.top, 0.25)
        .unwrap();
    assert!(matches!(out, BlendPush::Carried(_)), "{out:?}");
    let max_z = c
        .doc
        .object(c.o)
        .unwrap()
        .faces()
        .values()
        .flat_map(|f| c.doc.object(c.o).unwrap().loop_positions(f.outer_loop))
        .map(|p| p.z)
        .fold(f64::MIN, f64::max);
    assert!((max_z - 1.25).abs() < 1e-9, "{max_z}");
    assert!(kernel::same_geometry_for_test(
        c.doc.object(c.o).unwrap(),
        &tall_with_rim_of(Kind::Chamfer, 1.25, 0.1),
        1e-9
    ));
}

#[test]
fn the_world_scale_of_a_mirrored_pose_is_positive() {
    // The kernel takes the distance in definition units, so a pose does not
    // change a push here; the app maps a world distance by the pose's
    // similarity scale first. That a mirrored pose gives a positive scale
    // is checked here. The instance mapping itself (scaled, mirrored and
    // non-uniform instances) is covered at the wasm-api boundary.
    for pose in [
        Transform::scale(Vec3::new(-2.0, 2.0, 2.0)),
        Transform::scale(Vec3::new(2.0, 2.0, -2.0)),
    ] {
        let scale = pose.similarity_scale().expect("a similarity");
        assert!((scale - 2.0).abs() < 1e-12, "{scale}");
        assert!((0.04 / scale - 0.02).abs() < 1e-12);
    }
}

#[test]
fn a_reshaped_definition_member_names_the_definition_in_the_change_set() {
    // Today the change set of `Reshaped` lists only the object.
    for kind in [Kind::Round, Kind::Chamfer] {
        let (mut c, _) = comp_edge(kind);
        c.doc.push_pull_blend(c.o, c.facet, 0.01).unwrap();
        let rec: ChangeRecord = c
            .doc
            .change_records_since_epoch(0)
            .unwrap()
            .last()
            .unwrap()
            .clone();
        let modified: Vec<EntityRef> = rec
            .changes
            .modified
            .iter()
            .map(|r| r.entity.clone())
            .collect();
        assert!(modified.contains(&EntityRef::Object(c.o)), "{modified:?}");
        assert!(
            modified.contains(&EntityRef::Component(c.def)),
            "the definition is not named: {modified:?}"
        );
    }
}

#[test]
fn the_entry_records_a_change_set_naming_the_definition() {
    for kind in [Kind::Round, Kind::Chamfer] {
        let (mut c, _) = comp_edge(kind);
        c.doc
            .push_pull_near_blend(site(&c), c.o, c.facet, 0.01)
            .unwrap();
        let rec = c
            .doc
            .change_records_since_epoch(0)
            .unwrap()
            .last()
            .unwrap()
            .clone();
        let modified: Vec<EntityRef> = rec
            .changes
            .modified
            .iter()
            .map(|r| r.entity.clone())
            .collect();
        assert!(
            modified.contains(&EntityRef::Component(c.def)),
            "{kind:?}: {modified:?}"
        );
    }
}

// ------------------------------------------------------------ 6. gates

fn expect_plain(c: &Comp, face: FaceId, d: f64) -> DocumentError {
    c.doc
        .clone()
        .apply_def_op(c.def, c.o, KernelOp::PushPull { face, distance: d })
        .expect_err("the plain push refuses")
}

fn gate_unchanged(mut c: Comp, expected: DocumentError) {
    for (face, d) in [(c.facet, 0.01), (c.top, 0.1)] {
        let before = c.doc.state_hash();
        assert_eq!(
            c.doc.push_pull_near_blend(site(&c), c.o, face, d),
            Err(expected)
        );
        assert_eq!(c.doc.state_hash(), before);
    }
}

#[test]
fn an_object_that_is_not_a_member_of_the_component_is_unknown() {
    let (mut c, _) = comp_edge(Kind::Round);
    // A second definition: its member is foreign to the first.
    let other_obj = build_box(&mut c.doc, 1.0);
    let (other_def, _, _) = c.doc.make_component(&[NodeId::Object(other_obj)]).unwrap();
    let other_face = face_with_normal(c.doc.object(other_obj).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let before = c.doc.state_hash();
    // The foreign member, named with this component.
    assert_eq!(
        c.doc
            .push_pull_near_blend(site(&c), other_obj, other_face, 0.1),
        Err(DocumentError::UnknownObject)
    );
    // This member, named with the other component.
    assert_eq!(
        c.doc.push_pull_near_blend(
            PushSite::Definition {
                component: other_def
            },
            c.o,
            c.facet,
            0.01
        ),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(c.doc.state_hash(), before);
}

#[test]
fn a_world_object_named_with_a_definition_is_unknown() {
    let (mut c, _) = comp_edge(Kind::Round);
    // Put a blended world object in the same document.
    let w = build_box(&mut c.doc, 1.0);
    let s = spec(vec![front_top(&c.doc, w, 1.0)], profile(Kind::Round, 0.1));
    let (report, _) = c.doc.blend_edges(w, &s).unwrap();
    let facet = report.new_faces[0];
    let before = c.doc.state_hash();
    assert_eq!(
        c.doc.push_pull_near_blend(site(&c), w, facet, 0.01),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(c.doc.state_hash(), before);
}

#[test]
fn a_definition_on_loan_refuses_as_the_plain_push_does() {
    let (mut c, _) = comp_edge(Kind::Round);
    c.doc.open_explode_session(c.inst).unwrap();
    assert_eq!(
        expect_plain(&c, c.top, 0.1),
        DocumentError::ExplodeSessionOpen
    );
    let before = c.doc.state_hash();
    for (face, d) in [(c.facet, 0.01), (c.top, 0.1)] {
        assert_eq!(
            c.doc.push_pull_near_blend(site(&c), c.o, face, d),
            Err(DocumentError::ExplodeSessionOpen)
        );
        assert_eq!(c.doc.state_hash(), before);
    }
}

#[test]
fn a_deleted_member_refuses_as_the_plain_push_does() {
    let (mut c, _) = comp_edge_with(Kind::Round, true);
    let top = c.top;
    c.doc.delete_def_member(c.def, c.o).unwrap();
    let expected = c
        .doc
        .clone()
        .apply_def_op(
            c.def,
            c.o,
            KernelOp::PushPull {
                face: top,
                distance: 0.1,
            },
        )
        .unwrap_err();
    gate_unchanged(c, expected);
}

#[test]
fn a_locked_placement_refuses_as_the_plain_push_does() {
    let (mut c, _) = comp_edge(Kind::Round);
    c.doc
        .set_nodes_locked(&[NodeId::Instance(c.inst)], true)
        .unwrap();
    let expected = expect_plain(&c, c.top, 0.1);
    assert!(
        matches!(expected, DocumentError::LockedNode { .. }),
        "{expected:?}"
    );
    gate_unchanged(c, expected);
}

#[test]
fn a_frozen_shape_refuses_as_the_plain_push_does() {
    // The shape sits inside a locked group; its member is frozen with it.
    let (mut c, _) = comp_edge(Kind::Round);
    let (g, _) = c.doc.group_nodes(&[NodeId::Instance(c.inst)]).unwrap();
    c.doc.set_nodes_locked(&[NodeId::Group(g)], true).unwrap();
    let expected = expect_plain(&c, c.top, 0.1);
    assert!(
        matches!(expected, DocumentError::LockedNode { .. }),
        "{expected:?}"
    );
    gate_unchanged(c, expected);
}

#[test]
fn a_neighbor_push_outside_the_open_group_session_is_refused() {
    // The world object `a` carries the round; the open session is on `b`'s
    // group, so `a` is out of scope. Neighbor and facet alike.
    let (mut doc, a, top) = rim_fixture(1.0);
    let facet = doc
        .object(a)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_some())
        .map(|(id, _)| id)
        .unwrap();
    let b = build_box(&mut doc, 1.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
    doc.open_group_session(g).unwrap();
    let before = doc.state_hash();
    assert_eq!(
        doc.push_pull_near_blend(PushSite::World, a, top, 0.1),
        Err(DocumentError::ExplodeSessionScope)
    );
    assert_eq!(
        doc.push_pull_near_blend(PushSite::World, a, facet, 0.01),
        Err(DocumentError::ExplodeSessionScope)
    );
    assert_eq!(doc.state_hash(), before);
}

// ------------------------------------------------- 7. sketches riding

/// A short segment drawn on the plane `z = z0`, inside the footprint.
fn drawn_at_z(doc: &mut Document, z0: f64) -> kernel::SketchId {
    let plane = Plane::from_point_normal(p3(0.0, 0.0, z0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(p3(0.4, 0.4, z0), p3(0.6, 0.5, z0))
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    s
}

fn sketch_points(doc: &Document, s: kernel::SketchId) -> Vec<Point3> {
    doc.sketch(s)
        .unwrap()
        .vertices()
        .values()
        .map(|v| v.position)
        .collect()
}

#[test]
fn a_sketch_on_a_carried_neighbor_face_rides_with_it() {
    let (mut doc, o, top) = rim_fixture(1.0);
    let s = drawn_at_z(&mut doc, 1.0);
    doc.set_sketch_object_owner(s, Some(o)).unwrap();
    let before = doc.state_hash();
    let out = doc
        .push_pull_near_blend(PushSite::World, o, top, 0.5)
        .unwrap();
    assert!(matches!(out, BlendPush::Carried(_)), "{out:?}");
    assert!(
        sketch_points(&doc, s)
            .iter()
            .all(|p| (p.z - 1.5).abs() < 1e-9),
        "{:?}",
        sketch_points(&doc, s)
    );
    assert_eq!(doc.sketch_owner_object(s), Some(o), "the owner is kept");
    let pushed = doc.state_hash();
    // One undo restores the plane, the vertices and the owner.
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert!(
        sketch_points(&doc, s)
            .iter()
            .all(|p| (p.z - 1.0).abs() < 1e-9)
    );
    assert_eq!(doc.sketch_owner_object(s), Some(o));
    // Redo brings the whole push back, the drawing included.
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), pushed);
    assert!(
        sketch_points(&doc, s)
            .iter()
            .all(|p| (p.z - 1.5).abs() < 1e-9)
    );
    assert_eq!(doc.sketch_owner_object(s), Some(o));
}

#[test]
fn a_sketch_partly_on_a_carried_face_splits_and_undoes_and_redoes() {
    let (mut doc, o, top) = rim_fixture(1.0);
    let s = drawn_at_z(&mut doc, 1.0);
    // A second segment on the same plane, out over the round (off the top).
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(p3(0.93, 0.93, 1.0), p3(0.97, 0.95, 1.0))
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    doc.set_sketch_object_owner(s, Some(o)).unwrap();
    let before = doc.state_hash();
    let out = doc
        .push_pull_near_blend(PushSite::World, o, top, 0.5)
        .unwrap();
    assert!(matches!(out, BlendPush::Carried(_)), "{out:?}");
    let pushed = doc.state_hash();
    assert_ne!(pushed, before);
    // The part on the face rides; the part off it stays at its height.
    let mut heights: Vec<f64> = doc
        .sketch_ids()
        .into_iter()
        .flat_map(|id| sketch_points(&doc, id))
        .map(|p| (p.z * 1e6).round() / 1e6)
        .collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup();
    assert_eq!(heights, vec![1.0, 1.5], "one part rides, one stays");
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert!(
        sketch_points(&doc, s)
            .iter()
            .all(|p| (p.z - 1.0).abs() < 1e-9)
    );
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), pushed);
}

#[test]
fn a_sketch_on_a_carried_face_in_a_component_rides_with_it() {
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let s = spec(top_rim(&doc, o, 1.0), profile(Kind::Round, 0.1));
    doc.blend_edges(o, &s).unwrap();
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let sk = drawn_at_z(&mut doc, 1.0);
    doc.set_sketch_object_owner(sk, Some(o)).unwrap();
    let (def, _, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let before = doc.state_hash();
    let out = doc
        .push_pull_near_blend(PushSite::Definition { component: def }, o, top, 0.5)
        .unwrap();
    assert!(matches!(out, BlendPush::Carried(_)), "{out:?}");
    assert!(
        sketch_points(&doc, sk)
            .iter()
            .all(|p| (p.z - 1.5).abs() < 1e-9),
        "{:?}",
        sketch_points(&doc, sk)
    );
    assert_eq!(doc.sketch_owner_object(sk), Some(o));
    let pushed = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_eq!(doc.sketch_owner_object(sk), Some(o));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), pushed);
    assert!(
        sketch_points(&doc, sk)
            .iter()
            .all(|p| (p.z - 1.5).abs() < 1e-9)
    );
}

#[test]
fn a_sketch_riding_in_a_two_instance_component_undoes_and_redoes() {
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let s = spec(top_rim(&doc, o, 1.0), profile(Kind::Round, 0.1));
    doc.blend_edges(o, &s).unwrap();
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let sk = drawn_at_z(&mut doc, 1.0);
    doc.set_sketch_object_owner(sk, Some(o)).unwrap();
    let (def, _, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.place_instance(def, shift(3.0)).unwrap();
    let before = doc.state_hash();
    let out = doc
        .push_pull_near_blend(PushSite::Definition { component: def }, o, top, 0.5)
        .unwrap();
    assert!(matches!(out, BlendPush::Carried(_)), "{out:?}");
    let pushed = doc.state_hash();
    assert!(
        sketch_points(&doc, sk)
            .iter()
            .all(|p| (p.z - 1.5).abs() < 1e-9)
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), pushed);
    assert_eq!(doc.sketch_owner_object(sk), Some(o));
}

/// A sketch lying on the chamfer facet of a front-top chamfer of 0.1.
fn sketch_on_chamfer(doc: &mut Document, o: ObjectId) -> kernel::SketchId {
    let n = Vec3::new(0.0, -1.0, 1.0).normalized().unwrap();
    let plane = Plane::from_point_normal(p3(0.5, 0.05, 0.95), n).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(p3(0.4, 0.04, 0.94), p3(0.6, 0.06, 0.96))
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    doc.set_sketch_object_owner(s, Some(o)).unwrap();
    s
}

#[test]
fn pins_todays_behavior_for_a_sketch_on_a_resized_blend_facet() {
    // Not a statement of intent: this records what happens now so a change
    // is seen. The drawing stays on its old plane and loses its owner (the
    // facet it was on is replaced); one undo gives the owner back.
    let mut fx = edge_fixture(Kind::Chamfer, 1.0);
    let s = sketch_on_chamfer(&mut fx.doc, fx.o);
    let points = sketch_points(&fx.doc, s);
    let plane = fx.doc.sketch(s).unwrap().plane();
    let before = fx.doc.state_hash();
    fx.doc
        .push_pull_blend(fx.o, fx.facet, 0.02)
        .expect("resizes");
    assert_eq!(sketch_points(&fx.doc, s), points, "the drawing stays");
    assert_eq!(fx.doc.sketch(s).unwrap().plane(), plane);
    assert_eq!(fx.doc.sketch_owner_object(s), None, "the owner is lost");
    fx.doc.undo().unwrap();
    assert_eq!(fx.doc.state_hash(), before);
    assert_eq!(fx.doc.sketch_owner_object(s), Some(fx.o));
}

#[test]
fn pins_todays_behavior_for_a_sketch_on_a_removed_blend_facet() {
    let mut fx = edge_fixture(Kind::Chamfer, 1.0);
    let s = sketch_on_chamfer(&mut fx.doc, fx.o);
    let points = sketch_points(&fx.doc, s);
    let before = fx.doc.state_hash();
    fx.doc
        .push_pull_blend(fx.o, fx.facet, 1.0)
        .expect("removes");
    assert_eq!(sketch_points(&fx.doc, s), points, "the drawing stays");
    assert_eq!(fx.doc.sketch_owner_object(s), None, "the owner is lost");
    fx.doc.undo().unwrap();
    assert_eq!(fx.doc.state_hash(), before);
    assert_eq!(fx.doc.sketch_owner_object(s), Some(fx.o));
}

// ------------------------------------------------------ 8. Make Unique

#[test]
fn make_unique_after_a_blend_push_keeps_valid_blends_and_undoes_in_two_steps() {
    let (mut c, second) = comp_edge(Kind::Round);
    let start = c.doc.state_hash();
    c.doc
        .push_pull_near_blend(site(&c), c.o, c.facet, 0.01)
        .unwrap();
    let pushed = c.doc.state_hash();
    let (copy_def, _) = c.doc.make_unique(second).unwrap();
    let copy = c.doc.def_members(copy_def).unwrap()[0];
    let want = 0.1 - 0.01 / gap();
    // The copy's blend tags and records are valid: it reads intact and the
    // Fillet tool's size read is the same.
    assert_resized(&c.doc, copy, want);
    assert_resized(&c.doc, c.o, want);
    assert!(kernel::same_geometry_for_test(
        c.doc.object(copy).unwrap(),
        c.doc.object(c.o).unwrap(),
        1e-12
    ));
    // Undo past Make Unique, then past the push.
    c.doc.undo().unwrap();
    assert_eq!(c.doc.state_hash(), pushed);
    c.doc.undo().unwrap();
    assert_eq!(c.doc.state_hash(), start);
    assert_resized(&c.doc, c.o, 0.1);
}

#[test]
fn a_push_on_the_copy_after_make_unique_edits_only_the_copy() {
    let (mut c, second) = comp_edge(Kind::Round);
    let (copy_def, _) = c.doc.make_unique(second).unwrap();
    let copy = c.doc.def_members(copy_def).unwrap()[0];
    let facet = c
        .doc
        .object(copy)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_some())
        .map(|(id, _)| id)
        .unwrap();
    let original = c.doc.object(c.o).unwrap().clone();
    let out = c
        .doc
        .push_pull_near_blend(
            PushSite::Definition {
                component: copy_def,
            },
            copy,
            facet,
            0.01,
        )
        .unwrap();
    assert!(matches!(out, BlendPush::Edited(_)), "{out:?}");
    assert_resized(&c.doc, copy, 0.1 - 0.01 / gap());
    assert_resized(&c.doc, c.o, 0.1);
    assert!(kernel::same_geometry_for_test(
        c.doc.object(c.o).unwrap(),
        &original,
        1e-15
    ));
}

// ------------------------------------------------ added after the audit

/// A cube with a chamfer of setbacks (0.1, 0.05) scaled by `side`.
fn asymmetric_chamfer(side: f64) -> (Document, ObjectId, FaceId) {
    let mut doc = Document::new();
    let o = build_box(&mut doc, side);
    let s = spec(
        vec![front_top(&doc, o, side)],
        BlendProfile::Chamfer {
            setback_a: 0.1 * side,
            setback_b: 0.05 * side,
        },
    );
    let (report, _) = doc.blend_edges(o, &s).unwrap();
    (doc, o, report.new_faces[0])
}

/// The distance that leaves the shorter setback (the size) at `target`.
fn asymmetric_distance(doc: &Document, o: ObjectId, facet: FaceId, side: f64, target: f64) -> f64 {
    // Size is linear in the distance: read it from a small shrink.
    let d0 = 1e-3 * side;
    let mut probe = doc.clone();
    probe.push_pull_blend(o, facet, d0).unwrap();
    let a1 = size_of(&probe, o).unwrap();
    let a0 = 0.1 * side;
    // `size` reads setback_a; the shorter setback is half of it.
    d0 * (a0 - 2.0 * target) / (a0 - a1)
}

#[test]
fn an_asymmetric_chamfer_above_the_threshold_is_resized_and_intact_at_both_scales() {
    // k * min(a, b) decides, not k * a: with the shorter setback left at
    // 1.1e-6 it stays (the removal half is the next spec).
    let target = 1.1e-6;
    for side in [1.0, 0.0254] {
        let (mut doc, o, facet) = asymmetric_chamfer(side);
        let d = asymmetric_distance(&doc, o, facet, side, target);
        doc.push_pull_blend(o, facet, d)
            .unwrap_or_else(|e| panic!("{side}: {e:?}"));
        let feats = doc.blend_features(o).unwrap();
        assert_eq!(feats.len(), 1);
        assert!(feats[0].intact);
        assert!((feats[0].size.unwrap() - 2.0 * target).abs() < 0.05 * target);
    }
}

#[test]
fn an_asymmetric_chamfer_below_the_threshold_is_removed_at_both_scales() {
    for side in [1.0, 0.0254] {
        let (mut doc, o, facet) = asymmetric_chamfer(side);
        let d = asymmetric_distance(&doc, o, facet, side, 0.9e-6);
        doc.push_pull_blend(o, facet, d)
            .unwrap_or_else(|e| panic!("{side}: {e:?}"));
        assert_unblended(&doc, o, side);
    }
}

#[test]
fn a_neighbor_push_that_leaves_no_room_for_the_round_removes_it() {
    // Pushing the top down to 0.05 above the floor leaves less than the
    // 0.1 round needs against the walls it meets. The plain push of the
    // rounded cube would sink the top inside a standing rim; the push is the
    // sharp cube's, a 0.05 slab, and the round is removed.
    let (mut doc, o, top) = rim_fixture(1.0);
    let mut sharp = Document::new();
    let s = build_box(&mut sharp, 1.0);
    let sharp_top = face_with_normal(sharp.object(s).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    sharp
        .apply_object_op(
            s,
            KernelOp::PushPull {
                face: sharp_top,
                distance: -0.95,
            },
        )
        .unwrap();
    let before = doc.state_hash();
    let depth = doc.undo_depth();
    let out = doc
        .push_pull_near_blend(PushSite::World, o, top, -0.95)
        .unwrap();
    assert!(matches!(out, BlendPush::Carried(_)), "{out:?}");
    assert_eq!(doc.visible_object_ids().len(), 1);
    let obj = doc.object(o).unwrap();
    obj.validate().unwrap();
    let volume = obj.volume().unwrap();
    assert!((volume - 0.05).abs() < 1e-9, "volume {volume}");
    assert!(kernel::same_geometry_for_test(
        obj,
        sharp.object(s).unwrap(),
        1e-9
    ));
    assert!(obj.faces().values().all(|f| f.blend.is_none()));
    assert!(doc.blend_features(o).unwrap().is_empty());
    assert_eq!(doc.undo_depth(), depth + 1);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_plain_push_and_a_blend_push_undo_and_redo_as_separate_steps_in_either_order() {
    for plain_first in [true, false] {
        let (mut c, _) = comp_edge(Kind::Round);
        let back = face_with_normal(c.doc.object(c.o).unwrap(), Vec3::new(0.0, 1.0, 0.0));
        let h0 = c.doc.state_hash();
        let plain = |c: &mut Comp| {
            c.doc
                .apply_def_op(
                    c.def,
                    c.o,
                    KernelOp::PushPull {
                        face: back,
                        distance: 0.1,
                    },
                )
                .unwrap();
        };
        let blend = |c: &mut Comp| {
            let out = c
                .doc
                .push_pull_near_blend(site(c), c.o, c.facet, 0.01)
                .unwrap();
            assert!(matches!(out, BlendPush::Edited(_)), "{out:?}");
        };
        if plain_first {
            plain(&mut c);
        } else {
            blend(&mut c);
        }
        let h1 = c.doc.state_hash();
        if plain_first {
            blend(&mut c);
        } else {
            plain(&mut c);
        }
        let h2 = c.doc.state_hash();
        assert_ne!(h0, h1);
        assert_ne!(h1, h2);
        assert_resized(&c.doc, c.o, 0.1 - 0.01 / gap());
        c.doc.undo().unwrap();
        assert_eq!(c.doc.state_hash(), h1, "plain_first={plain_first}");
        c.doc.undo().unwrap();
        assert_eq!(c.doc.state_hash(), h0, "plain_first={plain_first}");
        c.doc.redo().unwrap();
        assert_eq!(c.doc.state_hash(), h1, "plain_first={plain_first}");
        c.doc.redo().unwrap();
        assert_eq!(c.doc.state_hash(), h2, "plain_first={plain_first}");
    }
}

#[test]
fn a_gate_refusal_comes_before_the_distance_check() {
    let bad = [0.0, f64::NAN, f64::INFINITY];
    // Unknown object.
    let mut fx = edge_fixture(Kind::Round, 1.0);
    fx.doc.delete_node(NodeId::Object(fx.o)).unwrap();
    for d in bad {
        assert_eq!(
            fx.doc
                .push_pull_near_blend(PushSite::World, fx.o, fx.facet, d),
            Err(DocumentError::UnknownObject)
        );
    }
    // Locked placement.
    let (mut c, _) = comp_edge(Kind::Round);
    c.doc
        .set_nodes_locked(&[NodeId::Instance(c.inst)], true)
        .unwrap();
    let locked = expect_plain(&c, c.top, 0.1);
    for d in bad {
        assert_eq!(
            c.doc.push_pull_near_blend(site(&c), c.o, c.facet, d),
            Err(locked)
        );
    }
    // On loan.
    let (mut c, _) = comp_edge(Kind::Round);
    c.doc.open_explode_session(c.inst).unwrap();
    for d in bad {
        assert_eq!(
            c.doc.push_pull_near_blend(site(&c), c.o, c.facet, d),
            Err(DocumentError::ExplodeSessionOpen)
        );
    }
}

#[test]
fn a_distance_just_above_the_merge_tolerance_is_accepted_by_the_entry() {
    let d = 2e-9;
    let mut fx = edge_fixture(Kind::Round, 1.0);
    let out = fx
        .doc
        .push_pull_near_blend(PushSite::World, fx.o, fx.facet, d)
        .expect("not DistanceTooSmall");
    assert!(matches!(out, BlendPush::Edited(_)), "{out:?}");
    let mut plain = Document::new();
    let o = build_box(&mut plain, 1.0);
    let top = face_with_normal(plain.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(
        plain
            .push_pull_near_blend(PushSite::World, o, top, d)
            .unwrap(),
        BlendPush::NoBlend
    );
}

#[test]
fn a_locked_world_object_refuses_a_neighbor_push_with_an_error_not_a_fallback() {
    for freeze_by_group in [false, true] {
        let (mut doc, o, top) = rim_fixture(1.0);
        if freeze_by_group {
            let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
            doc.set_nodes_locked(&[NodeId::Group(g)], true).unwrap();
        } else {
            doc.set_nodes_locked(&[NodeId::Object(o)], true).unwrap();
        }
        let expected = doc
            .clone()
            .apply_object_op(
                o,
                KernelOp::PushPull {
                    face: top,
                    distance: 0.1,
                },
            )
            .unwrap_err();
        assert!(matches!(expected, DocumentError::LockedNode { .. }));
        let before = doc.state_hash();
        assert_eq!(
            doc.push_pull_near_blend(PushSite::World, o, top, 0.1),
            Err(expected)
        );
        assert_eq!(doc.state_hash(), before);
    }
}

#[test]
fn a_member_of_a_group_inside_the_definition_is_not_a_direct_member() {
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let s = spec(top_rim(&doc, o, 1.0), profile(Kind::Round, 0.1));
    let (report, _) = doc.blend_edges(o, &s).unwrap();
    let top = face_with_normal(doc.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let (def, _, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    let before = doc.state_hash();
    let site = PushSite::Definition { component: def };
    assert_eq!(
        doc.push_pull_near_blend(site, o, report.new_faces[0], 0.01),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.push_pull_near_blend(site, o, top, 0.1),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_bullnose_facet_is_an_unsupported_edge_error_not_a_fallback() {
    // A board whose narrow front face is turned into a half round.
    let mut doc = Document::new();
    let sk = doc.add_sketch(ground());
    doc.begin_sketch_gesture(sk).unwrap();
    {
        let k = doc.sketch_mut(sk).unwrap();
        let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 0.1), (0.0, 0.1)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            k.add_segment(p3(a.0, a.1, 0.0), p3(b.0, b.1, 0.0)).unwrap();
        }
    }
    doc.end_sketch_gesture(sk).unwrap();
    let r = doc.extrudable_regions(sk).unwrap()[0];
    let o = doc.extrude_region(sk, r, 0.02).unwrap().0;
    let edges = {
        let obj = doc.object(o).unwrap();
        vec![
            edge_between(obj, p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0)),
            edge_between(obj, p3(0.0, 0.0, 0.02), p3(1.0, 0.0, 0.02)),
        ]
    };
    let (report, _) = doc
        .blend_edges(o, &spec(edges, BlendProfile::Bullnose { segments: 8 }))
        .unwrap();
    let facet = report.new_faces[report.new_faces.len() / 2];
    let before = doc.state_hash();
    assert_eq!(
        doc.push_pull_near_blend(PushSite::World, o, facet, 0.001),
        Err(DocumentError::Blend(kernel::BlendError::UnsupportedEdge))
    );
    assert_eq!(doc.state_hash(), before);
}

// ------------------------------- 7. a blend born under the threshold

/// A box with a blend of `size` (under the threshold, from the API) on its
/// front-top edge.
fn tiny_fixture(kind: Kind, size: f64) -> Edge {
    let mut doc = Document::new();
    let o = build_box(&mut doc, 1.0);
    let s = spec(vec![front_top(&doc, o, 1.0)], profile(kind, size));
    let (report, _) = doc.blend_edges(o, &s).unwrap();
    let facet = report.new_faces[report.new_faces.len() / 2];
    Edge {
        doc,
        o,
        facet,
        side: 1.0,
        size,
    }
}

#[test]
fn a_blend_born_under_the_threshold_is_judged_by_the_size_after_the_pull() {
    // The Custom profile's size is k * width and its distance rate is read
    // from a normal-sized fixture (the rate is the same at any scale).
    let custom_rate = {
        let fx = edge_fixture(Kind::Custom, 1.0);
        let s0 = size_of(&fx.doc, fx.o).unwrap();
        let d0 = 1e-3;
        let mut probe = fx.doc.clone();
        probe.push_pull_blend(fx.o, fx.facet, d0).unwrap();
        (s0 - size_of(&probe, fx.o).unwrap()) / d0
    };
    assert!(custom_rate > 0.0);
    let distance = |kind: Kind, fx: &Edge, target: f64| match kind {
        Kind::Custom => (size_of(&fx.doc, fx.o).unwrap() - target) / custom_rate,
        _ => distance_for(kind, fx, target),
    };
    for kind in KINDS {
        let start = 5e-7;
        // A shrinking pull leaves less: removed.
        let mut fx = tiny_fixture(kind, start);
        let d = distance(kind, &fx, 2e-7);
        assert!(d > 0.0);
        fx.doc.push_pull_blend(fx.o, fx.facet, d).unwrap();
        assert_unblended(&fx.doc, fx.o, 1.0);
        // A growing pull that reaches the threshold keeps the blend, intact.
        let mut fx = tiny_fixture(kind, start);
        let d = distance(kind, &fx, 2e-6);
        assert!(d < 0.0);
        fx.doc.push_pull_blend(fx.o, fx.facet, d).unwrap();
        assert_resized(&fx.doc, fx.o, 2e-6);
        // A growing pull that still ends under the threshold removes it.
        let mut fx = tiny_fixture(kind, start);
        let d = distance(kind, &fx, 8e-7);
        assert!(d < 0.0);
        fx.doc.push_pull_blend(fx.o, fx.facet, d).unwrap();
        assert_unblended(&fx.doc, fx.o, 1.0);
    }
}

// ------------------------- 8. the sites name what is stale, hidden or foreign

#[test]
fn a_definition_site_names_a_stale_component_or_a_foreign_object() {
    let (mut c, _) = comp_edge(Kind::Round);
    // A second definition that does not hold the object: live, so the
    // object is the unknown one.
    let other_obj = build_box(&mut c.doc, 1.0);
    let (other_def, _, _) = c.doc.make_component(&[NodeId::Object(other_obj)]).unwrap();
    let before_other = c.doc.state_hash();
    assert_eq!(
        c.doc.push_pull_near_blend(
            PushSite::Definition {
                component: other_def
            },
            c.o,
            c.facet,
            0.01
        ),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(c.doc.state_hash(), before_other);
    // Undoing the make_component that created `other_def` hides the
    // definition: a stale component id.
    c.doc.undo().unwrap();
    let before_stale = c.doc.state_hash();
    assert_eq!(
        c.doc.push_pull_near_blend(
            PushSite::Definition {
                component: other_def
            },
            c.o,
            c.facet,
            0.01
        ),
        Err(DocumentError::UnknownComponent)
    );
    assert_eq!(c.doc.state_hash(), before_stale);
}

#[test]
fn a_definition_member_named_with_the_world_site_is_unknown() {
    let (mut c, _) = comp_edge(Kind::Round);
    let before = c.doc.state_hash();
    for (face, d) in [(c.facet, 0.01), (c.top, 0.1)] {
        assert_eq!(
            c.doc.push_pull_near_blend(PushSite::World, c.o, face, d),
            Err(DocumentError::UnknownObject)
        );
        assert_eq!(c.doc.state_hash(), before);
    }
}

#[test]
fn a_hidden_definition_member_is_unknown_at_the_definition_site() {
    // The definition keeps a second member so the blended one can go.
    let (mut c, _) = comp_edge_with(Kind::Round, true);
    c.doc.delete_def_member(c.def, c.o).unwrap();
    let before = c.doc.state_hash();
    for (face, d) in [(c.facet, 0.01), (c.top, 0.1)] {
        let out = c.doc.push_pull_near_blend(site(&c), c.o, face, d);
        assert!(
            matches!(out, Err(DocumentError::UnknownObject)),
            "a hidden member is refused, got {out:?}"
        );
        assert_eq!(c.doc.state_hash(), before);
    }
}

// ------------------ 9. the session scope binds only a push near a blend

#[test]
fn a_push_with_no_blend_outside_the_open_group_session_is_left_to_the_plain_push() {
    // The world object `a` carries a round on its top rim; the open session
    // is on `b`'s group, so `a` is out of scope. Its bottom face has no
    // blend at or beside it: the entry has nothing to say, and the plain
    // push, which never checks the session scope, runs as before.
    let (mut doc, a, top) = rim_fixture(1.0);
    let bottom = face_with_normal(doc.object(a).unwrap(), Vec3::new(0.0, 0.0, -1.0));
    let facet = doc
        .object(a)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_some())
        .map(|(id, _)| id)
        .unwrap();
    // A plain world object with no blend anywhere.
    let plain = build_box(&mut doc, 1.0);
    let plain_top = face_with_normal(doc.object(plain).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let b = build_box(&mut doc, 1.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
    doc.open_group_session(g).unwrap();
    let before = doc.state_hash();
    for (o, face) in [(a, bottom), (plain, plain_top)] {
        assert_eq!(
            doc.push_pull_near_blend(PushSite::World, o, face, 0.1),
            Ok(BlendPush::NoBlend)
        );
        assert_eq!(doc.state_hash(), before);
    }
    // Beside or on the blend, the scope binds: an error, nothing changed.
    assert_eq!(
        doc.push_pull_near_blend(PushSite::World, a, top, 0.1),
        Err(DocumentError::ExplodeSessionScope)
    );
    assert_eq!(
        doc.push_pull_near_blend(PushSite::World, a, facet, 0.01),
        Err(DocumentError::ExplodeSessionScope)
    );
    assert_eq!(doc.state_hash(), before);
    // The callers' normal path for a NoBlend: the plain push still works.
    for (o, face) in [(a, bottom), (plain, plain_top)] {
        doc.apply_object_op(
            o,
            KernelOp::PushPull {
                face,
                distance: 0.1,
            },
        )
        .expect("the plain push runs outside the session scope");
    }
}

#[test]
fn the_entry_takes_exactly_the_merge_tolerance_as_the_plain_push_does() {
    let pm = kernel::tol::POINT_MERGE;
    let under = pm * 0.999;
    // The plain push: refuses just under the tolerance, takes it exactly.
    let mut plain = Document::new();
    let o = build_box(&mut plain, 1.0);
    let top = face_with_normal(plain.object(o).unwrap(), Vec3::new(0.0, 0.0, 1.0));
    let plain_push = |d: f64| {
        plain
            .clone()
            .apply_object_op(
                o,
                KernelOp::PushPull {
                    face: top,
                    distance: d,
                },
            )
            .map(|_| ())
    };
    assert_eq!(plain_push(under), Err(too_small()));
    assert_ne!(plain_push(pm), Err(too_small()));
    // The entry draws the same line on a face at or beside a blend; a
    // face with no blend is the plain push's, which draws it itself.
    let fx = edge_fixture(Kind::Round, 1.0);
    let back = face_with_normal(fx.doc.object(fx.o).unwrap(), Vec3::new(0.0, 1.0, 0.0));
    let (rim_doc, rim_o, rim_top) = rim_fixture(1.0);
    for (doc, o, face, blended) in [
        (&plain, o, top, false),
        (&fx.doc, fx.o, fx.facet, true),
        (&fx.doc, fx.o, back, false),
        (&rim_doc, rim_o, rim_top, true),
    ] {
        for d in [under, -under] {
            let want = if blended {
                Err(too_small())
            } else {
                Ok(BlendPush::NoBlend)
            };
            assert_eq!(
                doc.clone()
                    .push_pull_near_blend(PushSite::World, o, face, d),
                want,
                "distance {d}"
            );
        }
        for d in [pm, -pm] {
            assert_ne!(
                doc.clone()
                    .push_pull_near_blend(PushSite::World, o, face, d),
                Err(too_small()),
                "distance {d}"
            );
        }
    }
}

/// The one rule both callers follow after a `Fallback` whose plain push
/// refused too: the blend's cause replaces the plain refusal only when it
/// names what stood in the way of this move. Every blend refusal is placed
/// here, with no wildcard, so a new one does not compile until it is.
#[test]
fn a_fallback_cause_replaces_the_plain_refusal_only_when_it_names_the_obstacle() {
    use kernel::{BlendError, LimitFeature, SketchError};
    let at = p3(0.0, 0.0, 0.0);
    let all = [
        BlendError::UnknownEdge,
        BlendError::EmptySpec,
        BlendError::BlendNeedsSolid,
        BlendError::EdgeIsSmooth,
        BlendError::UnsupportedEdge,
        BlendError::UnsupportedVertex { at },
        BlendError::BlendFacesFlush { at },
        BlendError::RadiusTooLarge {
            max: 0.0,
            limited_by: LimitFeature::Unknown,
        },
        BlendError::ProfileTooWide {
            needed: 1.0,
            available: 0.5,
        },
        BlendError::ProfileNeedsConvexEdge,
        BlendError::BullnoseNeedsParallelSides,
        BlendError::InvalidProfile,
        BlendError::StopOutOfRange,
        BlendError::Obstructed { at },
        BlendError::SegmentsOutOfRange { segments: 0 },
        BlendError::NonUniformInstance,
        BlendError::BlendModified,
        BlendError::DependentBlend,
        BlendError::UnknownBlend,
        BlendError::BlendDegenerate,
    ];
    for e in all {
        let replaces = match e {
            BlendError::RadiusTooLarge { .. }
            | BlendError::ProfileTooWide { .. }
            | BlendError::Obstructed { .. }
            | BlendError::UnsupportedVertex { .. }
            | BlendError::BlendFacesFlush { .. }
            | BlendError::DependentBlend
            | BlendError::StopOutOfRange
            | BlendError::ProfileNeedsConvexEdge
            | BlendError::EdgeIsSmooth => true,
            BlendError::UnknownEdge
            | BlendError::EmptySpec
            | BlendError::BlendNeedsSolid
            | BlendError::UnsupportedEdge
            | BlendError::BullnoseNeedsParallelSides
            | BlendError::InvalidProfile
            | BlendError::SegmentsOutOfRange { .. }
            | BlendError::NonUniformInstance
            | BlendError::BlendModified
            | BlendError::UnknownBlend
            | BlendError::BlendDegenerate => false,
        };
        assert_eq!(
            DocumentError::Blend(e).replaces_plain_push_refusal(),
            replaces,
            "{e:?}"
        );
    }
    // Twenty variants, each listed once.
    assert_eq!(all.len(), 20);
    for e in [
        too_small(),
        DocumentError::Sketch(SketchError::DegenerateSegment),
        DocumentError::UnknownObject,
    ] {
        assert!(!e.replaces_plain_push_refusal(), "{e:?}");
    }
}
