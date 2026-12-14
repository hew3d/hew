//! Oracle specs for the app's tilted "parallel" views (the Top view is
//! tilted 0.001 rad, near-parallel to the blue axis).
//!
//! Table 1: a tilted Top view with the lock end-on and the cursor on a
//! collinear axis or guide candidate gives the ANCHOR; the end-on guard
//! applies to every candidate.

#![allow(clippy::disallowed_methods)] // test-only trig; never reaches the document

use inference::{
    ApertureMode, Axis, InferenceScene, PickRay, Snap, SnapLock, SnapQuery, SnapWeights,
};
use kernel::{Guide, GuideId, GuideSpan, Point3, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn resolve(
    scene: &InferenceScene,
    origin: Point3,
    direction: Vec3,
    anchor: Point3,
    lock: SnapLock,
) -> Snap {
    scene
        .resolve(&SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay { origin, direction },
            anchor: Some(anchor),
            lock: Some(lock),
            aperture: 0.08,
            aperture_mode: ApertureMode::Cylinder,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        })
        .expect("an anchored lock always resolves")
}

fn locked(origin: Point3, direction: Vec3, anchor: Point3, lock: SnapLock) -> Snap {
    resolve(&InferenceScene::new(), origin, direction, anchor, lock)
}

#[test]
fn end_on_lock_in_a_tilted_top_view_stays_at_the_anchor() {
    let anchor = p(1.0, 1.0, 0.0);
    for tilt in [0.001f64, -0.001] {
        for (cursor, eye_z) in [((1.5, 2.0), 10.0), ((0.0, 0.0), 10.0), ((1.5, 2.0), 50.0)] {
            let dir = Vec3::new(0.0, tilt.sin(), -tilt.cos());
            let s = locked(
                p(cursor.0, cursor.1, eye_z),
                dir,
                anchor,
                SnapLock::Axis(Axis::Z),
            );
            assert!(
                s.position.approx_eq(anchor, 1e-9),
                "tilt {tilt}, cursor {cursor:?}, z={eye_z}: got {:?}",
                s.position
            );
        }
    }
}

#[test]
fn end_on_lock_in_a_tilted_front_view_stays_at_the_anchor() {
    let anchor = p(1.0, 0.0, 1.0);
    let tilt = 0.001f64;
    let dir = Vec3::new(0.0, tilt.cos(), tilt.sin());
    let s = locked(p(1.5, -9.99, 2.0), dir, anchor, SnapLock::Axis(Axis::Y));
    assert!(s.position.approx_eq(anchor, 1e-9), "got {:?}", s.position);
}

/// Table 1, collinear axis: anchor at the origin, blue lock, the scene's
/// own blue axis is a collinear candidate under the cursor.
#[test]
fn table1_tilted_top_view_cursor_on_the_collinear_axis_gives_the_anchor() {
    let scene = InferenceScene::new();
    for tilt in [0.001f64, -0.001] {
        for cursor in [(0.0, 0.0), (0.0, 0.02), (0.02, 0.0)] {
            let dir = Vec3::new(0.0, tilt.sin(), -tilt.cos());
            let s = resolve(
                &scene,
                p(cursor.0, cursor.1, 10.0),
                dir,
                Point3::ORIGIN,
                SnapLock::Axis(Axis::Z),
            );
            assert!(
                s.position.approx_eq(Point3::ORIGIN, 1e-9),
                "tilt {tilt}, cursor {cursor:?}: got {:?} ({:?})",
                s.position,
                s.kind
            );
        }
    }
}

/// Table 1, collinear guide: an infinite vertical guide through the anchor
/// is a candidate under the cursor; the end-on guard still gives the anchor.
#[test]
fn table1_tilted_top_view_cursor_on_a_collinear_guide_gives_the_anchor() {
    let mut scene = InferenceScene::new();
    scene.set_axes_enabled(false);
    scene.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(1.0, 1.0, 0.0),
            direction: Vec3::new(0.0, 0.0, 1.0),
            span: GuideSpan {
                from: None,
                to: None,
            },
        },
    );
    let anchor = p(1.0, 1.0, 0.0);
    for tilt in [0.001f64, -0.001] {
        for cursor in [(1.0, 1.0), (1.0, 1.02), (1.02, 1.0)] {
            let dir = Vec3::new(0.0, tilt.sin(), -tilt.cos());
            let s = resolve(
                &scene,
                p(cursor.0, cursor.1, 10.0),
                dir,
                anchor,
                SnapLock::Axis(Axis::Z),
            );
            assert!(
                s.position.approx_eq(anchor, 1e-9),
                "tilt {tilt}, cursor {cursor:?}: got {:?} ({:?})",
                s.position,
                s.kind
            );
        }
    }
}
