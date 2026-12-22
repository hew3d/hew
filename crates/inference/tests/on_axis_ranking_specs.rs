//! Executable specs: two `OnAxis` candidates, a soft axis through the
//! anchor and a drawing axis, rank by how near each is to the cursor on
//! one scale (DEVELOPMENT.md rule 3).
//!
//! Under a parallel projection the screen picture is the world scaled by
//! the world size of a pixel, and the query aperture scales with it. The
//! same picture at two zoom levels must therefore pick the same line.

use inference::{ApertureMode, InferenceScene, PickRay, Snap, SnapKind, SnapQuery, SnapWeights};
use kernel::{Point3, Vec3};

/// Parallel Top view at `w` world units per pixel: anchor 20 px right of
/// and 5 px above the drawing origin, cursor 100 px further right and 4 px
/// above the red axis. The soft X axis through the anchor is 1 px from the
/// cursor; the red drawing axis is 4 px from it. Aperture 8 px.
fn resolve_at_zoom(w: f64) -> Snap {
    let anchor = Point3::new(20.0 * w, 5.0 * w, 0.0);
    InferenceScene::new()
        .resolve(&SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay {
                origin: Point3::new(anchor.x + 100.0 * w, 4.0 * w, 10.0),
                direction: Vec3::new(0.0, 0.0, -1.0),
            },
            anchor: Some(anchor),
            lock: None,
            aperture: 8.0 * w,
            aperture_mode: ApertureMode::Cylinder,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        })
        .expect("both axes are within the aperture")
}

#[test]
fn soft_axis_and_drawing_axis_rank_the_same_at_every_zoom() {
    for w in [0.01f64, 0.0001, 1.0e-6] {
        let s = resolve_at_zoom(w);
        assert_eq!(s.kind, SnapKind::OnAxis, "w={w}: {s:?}");
        let y_px = s.position.y / w;
        assert!(
            (y_px - 5.0).abs() < 1e-6,
            "w={w}: the soft axis 1 px away must beat the red axis 4 px away; got y = {y_px} px"
        );
    }
}
