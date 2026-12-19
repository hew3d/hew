//! Pins for the detached-sketch tie rule in `InferenceScene::resolve`: a
//! detached sketch edge lying EXACTLY on an Object's edge wins the snap over
//! that edge (D12). These pass on the audited code and must keep passing;
//! the secondary-provenance specs that need a new `Snap` field live in
//! `twin_tie_specs.rs`.

use inference::{
    ApertureMode, ElementRef, InferenceScene, PickRay, Snap, SnapKind, SnapQuery, SnapWeights,
};
use kernel::{Object, ObjectId, Point3, SketchEdgeId, SketchId, Transform};
use slotmap::KeyData;

pub fn unit_cube() -> Object {
    Object::from_polygons(
        &[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
        ],
        &[
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
    )
    .unwrap()
}

pub fn sid(n: u64) -> SketchId {
    SketchId::from(KeyData::from_ffi((1 << 32) | n))
}

/// A cube plus detached sketch `n` holding the segments `(a, b)`.
pub fn scene_with_twins(twins: &[(u64, Point3, Point3)]) -> InferenceScene {
    let mut scene = InferenceScene::new();
    scene.add_object(ObjectId::default(), &unit_cube(), &Transform::IDENTITY);
    for &(n, a, b) in twins {
        scene.add_sketch(sid(n), &[(SketchEdgeId::default(), a, b)]);
        scene.set_sketch_detached(sid(n), true);
    }
    scene
}

pub fn snap_toward(scene: &InferenceScene, from: Point3, to: Point3) -> Snap {
    let q = SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay {
            origin: from,
            direction: to - from,
        },
        anchor: None,
        lock: None,
        aperture: 0.01,
        aperture_mode: ApertureMode::Cone,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    };
    scene.resolve(&q).expect("a snap")
}

/// The top front edge of the cube is `(0,0,1)-(1,0,1)`; this ray strikes it
/// at x = 0.3 from in front and above (the top edge is the only candidate in
/// reach).
pub fn ray_on_top_front_edge(scene: &InferenceScene) -> Snap {
    snap_toward(
        scene,
        Point3::new(0.3, -4.0, 5.0),
        Point3::new(0.3, 0.0, 1.0),
    )
}

#[test]
fn an_exact_tie_promotes_the_detached_sketch_edge() {
    let scene = scene_with_twins(&[(1, Point3::new(0.0, 0.0, 1.0), Point3::new(1.0, 0.0, 1.0))]);
    let snap = ray_on_top_front_edge(&scene);
    assert_eq!(snap.kind, SnapKind::OnEdge, "{snap:?}");
    assert!(
        snap.source.is_none(),
        "the Object edge must not win: {snap:?}"
    );
    assert_eq!(snap.sketch_source.map(|s| s.0), Some(sid(1)), "{snap:?}");
}

#[test]
fn a_one_micron_offset_does_not_tie() {
    // Offset away from the eye, so the Object edge also wins on depth: the
    // twin takes the snap only by the tie rule.
    let scene = scene_with_twins(&[(
        1,
        Point3::new(0.0, 0.000_001, 1.0),
        Point3::new(1.0, 0.000_001, 1.0),
    )]);
    let snap = ray_on_top_front_edge(&scene);
    assert!(
        snap.sketch_source.is_none(),
        "an offset twin must not take the tie: {snap:?}"
    );
    assert!(
        matches!(snap.source.map(|s| s.element), Some(ElementRef::Edge(_))),
        "the Object edge keeps the pick: {snap:?}"
    );
}

#[test]
fn vertex_and_face_candidates_are_untouched_by_a_twin() {
    let scene = scene_with_twins(&[(1, Point3::new(0.0, 0.0, 1.0), Point3::new(1.0, 0.0, 1.0))]);
    // The corner (0,0,1): the Object's vertex keeps the Endpoint snap.
    let corner = snap_toward(
        &scene,
        Point3::new(-1.0, -4.0, 5.0),
        Point3::new(0.0, 0.0, 1.0),
    );
    assert_eq!(corner.kind, SnapKind::Endpoint, "{corner:?}");
    assert!(
        matches!(
            corner.source.map(|s| s.element),
            Some(ElementRef::Vertex(_))
        ),
        "the Object's vertex keeps the corner: {corner:?}"
    );
    // The middle of the top face, far from the twin: the face.
    let face = snap_toward(
        &scene,
        Point3::new(0.5, 0.5, 5.0),
        Point3::new(0.5, 0.5, 1.0),
    );
    assert_eq!(face.kind, SnapKind::OnFace, "{face:?}");
    assert!(
        matches!(face.source.map(|s| s.element), Some(ElementRef::Face(_))),
        "{face:?}"
    );
}
