// Test-only: transcendentals and disallowed methods build inputs here, never a
// document a user keeps.
#![allow(clippy::disallowed_methods)]

//! A line behind the joint of two abutting solids stays hidden.

mod common;

use common::*;
use hlr::{Camera, Item, Options, Projection};
use kernel::{Point3, Transform, Vec3};

// HLR-3: the shared vertices of the two panels differ in the last bits once
// posed, so the joint is found by the panels' common plane.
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

/// Boxes of width `w` at the given `(x, z, height)` in a row turned 30
/// degrees, a rod 1 m behind them whose left edge is at `rod_x`, seen square
/// from the front: the length of that edge drawn as visible.
fn rod_edge_drawn_behind(w: f64, boxes: &[(f64, f64, f64)], rod_x: f64) -> f64 {
    let mut doc = kernel::Document::new();
    let (_, rod) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 0.05, 0.05, 0.6);
    let meshes: Vec<_> = boxes
        .iter()
        .map(|&(_, _, h)| box_mesh(&mut doc, 0.0, 0.0, 0.0, w, 0.05, h).1)
        .collect();
    let turn = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 30f64.to_radians()).unwrap();
    let pose = |x: f64, y: f64, z: f64| Transform::translation(Vec3::new(x, y, z)).then(&turn);
    let mut items: Vec<Item> = boxes
        .iter()
        .zip(&meshes)
        .map(|(&(x, z, _), mesh)| Item {
            mesh,
            pose: pose(x, 0.0, z),
            sid: 1,
        })
        .collect();
    items.push(Item {
        mesh: &rod,
        pose: pose(rod_x, 1.0, 0.2),
        sid: 9,
    });
    let look = turn.apply_vector(Vec3::new(0.0, 1.0, 0.0));
    let target = Point3::new(0.0, 0.0, 0.5);
    let cam = Camera {
        eye: target - look * 20.0,
        target,
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::Parallel,
    };
    let d = hlr::line_drawing(&items, &cam, &Options::default()).unwrap();
    // The rod's front and back edges there fall on one line of the page.
    let mut runs: Vec<(f64, f64)> = d
        .segs
        .iter()
        .filter(|s| s.sid == 9 && (s.a[0] - rod_x).abs() < 1e-4 && (s.b[0] - rod_x).abs() < 1e-4)
        .map(|s| (s.a[1].min(s.b[1]), s.a[1].max(s.b[1])))
        .collect();
    runs.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut top = f64::NEG_INFINITY;
    let mut len = 0.0;
    for (lo, hi) in runs {
        len += (hi - lo.max(top)).max(0.0);
        top = top.max(hi);
    }
    len
}

/// No panel edge covers another's whole length: two on the left meet at
/// z = 0.5, two on the right at z = 0.35.
#[test]
fn a_joint_of_staggered_panels_hides_the_line_behind_it() {
    let boxes = [
        (0.0, 0.0, 0.5),
        (0.0, 0.5, 0.5),
        (0.7, 0.0, 0.35),
        (0.7, 0.35, 0.65),
    ];
    let drawn = rod_edge_drawn_behind(0.7, &boxes, 0.7);
    assert!(drawn < 1e-3, "{drawn} m drawn");
}

/// A gap a print can show is no joint: the edge behind it stays drawn.
#[test]
fn a_line_seen_through_a_gap_between_panels_is_still_drawn() {
    let boxes = [(0.0, 0.0, 1.0), (0.702, 0.0, 1.0)];
    let drawn = rod_edge_drawn_behind(0.7, &boxes, 0.701);
    assert!((drawn - 0.6).abs() < 1e-3, "{drawn} m drawn");
}

/// The slack ends with the neighbor: above a panel half as tall the line
/// stands clear of the taller one's side, within the tolerance of it, and is
/// drawn.
#[test]
fn a_joint_hides_a_line_only_as_far_as_the_neighbor_reaches() {
    let boxes = [(0.0, 0.0, 1.0), (0.7, 0.0, 0.5)];
    // Half the depth tolerance outside the taller panel's side.
    let drawn = rod_edge_drawn_behind(0.7, &boxes, 0.7 + 8e-6);
    assert!((drawn - 0.3).abs() < 1e-3, "{drawn} m drawn");
}
