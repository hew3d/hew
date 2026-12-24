// Test-only: transcendentals and disallowed methods build inputs here, never a
// document a user keeps.
#![allow(clippy::disallowed_methods)]

//! A line behind the joint of two abutting solids stays hidden.

mod common;

use common::*;
use hlr::{Camera, Item, Options, Projection};
use kernel::{Point3, Transform, Vec3};

// HLR-3: the shared vertices of the two panels differ in the last bits once
// posed, so neither side of the joint gets footprint slack.
// HLR-3 held: footprint-slack work is parked.
#[ignore]
#[test]
fn a_line_behind_the_joint_of_two_abutting_panels_is_not_drawn() {
    let (w, t, h) = (0.7, 0.05, 1.0);
    let mut panel_doc = kernel::Document::new();
    let (_, panel) = box_mesh(&mut panel_doc, 0.0, 0.0, 0.0, w, t, h);
    let mut rod_doc = kernel::Document::new();
    let (_, rod) = box_mesh(&mut rod_doc, 0.0, 0.0, 0.0, 0.05, 0.05, 0.6);

    // Two panels side by side, and a rod 1 m behind them with its left edge
    // exactly behind the joint; all turned 30 degrees together.
    let turn = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 30f64.to_radians()).unwrap();
    let pose = |x: f64, y: f64, z: f64| Transform::translation(Vec3::new(x, y, z)).then(&turn);
    let items = [
        Item {
            mesh: &panel,
            pose: pose(0.0, 0.0, 0.0),
            sid: 20,
        },
        Item {
            mesh: &panel,
            pose: pose(w, 0.0, 0.0),
            sid: 21,
        },
        Item {
            mesh: &rod,
            pose: pose(w, 1.0, 0.2),
            sid: 9,
        },
    ];
    // Parallel view square to the panels' front.
    let look = turn.apply_vector(Vec3::new(0.0, 1.0, 0.0));
    let target = Point3::new(0.0, 0.0, 0.5);
    let cam = Camera {
        eye: target - look * 20.0,
        target,
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::Parallel,
    };
    let d = hlr::line_drawing(&items, &cam, &Options::default()).unwrap();

    // Where the rod's edge behind the joint falls on the page (horizontal
    // position in view coordinates).
    let right = turn.apply_vector(Vec3::new(1.0, 0.0, 0.0));
    let joint = turn.apply_point(Point3::new(w, 0.0, 0.0)) - target;
    let at = joint.x * right.x + joint.y * right.y + joint.z * right.z;
    let leaked: f64 = d
        .segs
        .iter()
        .filter(|s| s.sid == 9 && (s.a[0] - at).abs() < 1e-4 && (s.b[0] - at).abs() < 1e-4)
        .map(|s| (s.b[0] - s.a[0]).hypot(s.b[1] - s.a[1]))
        .sum();
    assert!(
        leaked < 1e-3,
        "{leaked} m of the hidden edge behind the joint was drawn as visible"
    );
}
