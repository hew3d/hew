//! Oracle specs: visible ends of a finite guide snap as Endpoint; hidden
//! and infinite guides offer none; a guide end within 1e-7 of a model
//! vertex keeps the vertex identity (table 6).

use inference::{
    ApertureMode, ElementRef, InferenceScene, PickRay, SnapKind, SnapQuery, SnapWeights,
};
use kernel::{Guide, GuideId, GuideSpan, Object, ObjectId, Point3, Transform, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn query(origin: Point3, direction: Vec3, mode: ApertureMode, aperture: f64) -> SnapQuery {
    SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay { origin, direction },
        anchor: None,
        lock: None,
        aperture,
        aperture_mode: mode,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

fn down(x: f64, y: f64) -> SnapQuery {
    query(
        p(x, y, 10.0),
        Vec3::new(0.0, 0.0, -1.0),
        ApertureMode::Cylinder,
        0.08,
    )
}

fn scene(span: GuideSpan) -> InferenceScene {
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(2.0, 3.0, 0.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span,
        },
    );
    s
}

const SEG: GuideSpan = GuideSpan {
    from: Some(0.0),
    to: Some(1.0),
};

#[test]
fn ends_snap_from_beyond_and_inside() {
    let s = scene(SEG);
    for (x, end) in [(3.02, 3.0), (1.98, 2.0), (2.98, 3.0)] {
        let r = s.resolve(&down(x, 3.0)).expect("snap");
        assert_eq!(r.kind, SnapKind::Endpoint, "x={x}");
        assert!(r.position.approx_eq(p(end, 3.0, 0.0), 1e-9), "x={x}");
    }
}

#[test]
fn hidden_guide_offers_no_end_snap() {
    let mut s = scene(SEG);
    s.set_guides_enabled(false);
    assert!(s.resolve(&down(3.02, 3.0)).is_none());
}

#[test]
fn infinite_guide_has_no_ends() {
    let s = scene(GuideSpan {
        from: None,
        to: None,
    });
    let r = s.resolve(&down(3.02, 3.0)).expect("on guide");
    assert_eq!(r.kind, SnapKind::OnGuide);
}

#[test]
fn ray_has_only_its_start() {
    let s = scene(GuideSpan {
        from: Some(0.0),
        to: None,
    });
    let r = s.resolve(&down(1.98, 3.0)).expect("start");
    assert_eq!(r.kind, SnapKind::Endpoint);
    let r = s.resolve(&down(5.0, 3.0)).expect("on guide");
    assert_eq!(r.kind, SnapKind::OnGuide);
}

fn unit_cube() -> Object {
    Object::from_polygons(
        &[
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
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

/// Table 6: a guide end within 1e-7 of the cube's (1,1,1) vertex keeps the
/// vertex identity: Endpoint with an `ElementRef::Vertex` source.
#[test]
fn table6_guide_end_near_a_model_vertex_keeps_vertex_identity() {
    let eye = p(3.0, 2.5, 4.0);
    let dir = p(1.0, 1.0, 1.0) - eye;
    let mut lost = Vec::new();
    for off in [1e-12, 1e-10, 1e-7, -1e-12, -1e-10, -1e-7] {
        let mut s = InferenceScene::new();
        s.set_axes_enabled(false);
        s.add_object(ObjectId::default(), &unit_cube(), &Transform::IDENTITY);
        s.add_guide(
            GuideId::default(),
            &Guide::Line {
                origin: p(1.0 + off, 1.0, 1.0),
                direction: Vec3::new(1.0, 0.0, 0.0),
                span: GuideSpan {
                    from: Some(-1.0),
                    to: Some(0.0),
                },
            },
        );
        let r = s
            .resolve(&query(eye, dir, ApertureMode::Cone, 0.02))
            .expect("the vertex or guide end snaps");
        let keeps = r.kind == SnapKind::Endpoint
            && matches!(r.source.map(|x| x.element), Some(ElementRef::Vertex(_)));
        if !keeps {
            lost.push((off, r.kind, r.source.is_some()));
        }
    }
    assert!(
        lost.is_empty(),
        "vertex identity lost, (offset, kind, has source): {lost:?}"
    );
}
