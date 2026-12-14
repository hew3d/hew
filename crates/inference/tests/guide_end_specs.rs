//! Executable specs: a finite guide's visible end snaps from just beyond it,
//! the way a sketch segment's end does.

use inference::{ApertureMode, InferenceScene, PickRay, SnapQuery, SnapWeights};
use kernel::{Guide, GuideId, GuideSpan, Point3, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn down(x: f64, y: f64, ap: f64) -> SnapQuery {
    SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay {
            origin: p(x, y, 10.0),
            direction: Vec3::new(0.0, 0.0, -1.0),
        },
        anchor: None,
        lock: None,
        aperture: ap,
        aperture_mode: ApertureMode::Cylinder,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

#[test]
fn guide_segment_end_snaps_from_just_beyond_either_end() {
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(2.0, 3.0, 0.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span: GuideSpan {
                from: Some(0.0),
                to: Some(1.0),
            },
        },
    );
    for (x, end) in [(3.02, 3.0), (2.98, 3.0), (1.98, 2.0), (2.02, 2.0)] {
        let r = s
            .resolve(&down(x, 3.0, 0.08))
            .unwrap_or_else(|| panic!("x={x}: a visible guide end 2 cm away should snap"));
        assert!(
            r.position.approx_eq(p(end, 3.0, 0.0), 1e-9),
            "x={x}: got {:?}",
            r.position
        );
    }
    assert!(
        s.resolve(&down(3.5, 3.0, 0.08)).is_none(),
        "far beyond the end is not a snap"
    );
}
