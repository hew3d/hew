// Test-only: transcendentals and disallowed methods build inputs here, never a
// document a user keeps.
#![allow(clippy::disallowed_methods)]

//! An edge behind a face that projects onto the face's own outline is one
//! line on paper, however the camera's rounding falls.

mod common;

use common::*;
use hlr::{Item, Kind, LineDrawing, Options, Seg};
use kernel::{Point3, Transform, Vec3};
use tessellate::RenderMesh;

fn at(mesh: &RenderMesh, pose: Transform, sid: u64) -> Item<'_> {
    Item { mesh, pose, sid }
}

fn draw(items: &[Item<'_>], cam: &hlr::Camera) -> LineDrawing {
    hlr::line_drawing(items, cam, &Options::default()).unwrap()
}

fn length(s: &Seg) -> f64 {
    (s.b[0] - s.a[0]).hypot(s.b[1] - s.a[1])
}

/// The first two segments of one item or of any two that lie on one line and
/// overlap along it.
fn doubled(d: &LineDrawing) -> Option<(Seg, Seg)> {
    const TOL: f64 = 1e-4;
    for (i, s) in d.segs.iter().enumerate() {
        let len = length(s);
        let u = [(s.b[0] - s.a[0]) / len, (s.b[1] - s.a[1]) / len];
        let off = |p: [f64; 2]| ((p[0] - s.a[0]) * u[1] - (p[1] - s.a[1]) * u[0]).abs();
        let along = |p: [f64; 2]| (p[0] - s.a[0]) * u[0] + (p[1] - s.a[1]) * u[1];
        for t in &d.segs[i + 1..] {
            let (p, q) = (along(t.a), along(t.b));
            let shared = p.max(q).min(len) - p.min(q).max(0.0);
            if off(t.a) < TOL && off(t.b) < TOL && shared > TOL {
                return Some((*s, *t));
            }
        }
    }
    None
}

/// Rounding noise, both ways, at the sizes a camera worked out with sines and
/// cosines carries, and larger.
const NOISE: [f64; 7] = [0.0, 1e-16, -1e-16, 1e-15, -1e-15, 1e-9, -1e-9];

/// The six standard views, as the direction from the target to the eye, and
/// up.
const VIEWS: [([f64; 3], [f64; 3]); 6] = [
    ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
];

/// Every standard view of `center`, the eye and then the target knocked off
/// by each noise along each axis.
fn noisy_cameras(center: [f64; 3]) -> Vec<hlr::Camera> {
    let mut out = Vec::new();
    for (dir, up) in VIEWS {
        for axis in 0..3 {
            for noise in NOISE {
                let eye = std::array::from_fn(|k| center[k] + dir[k] * 5.0);
                let mut off: [f64; 3] = eye;
                off[axis] += noise;
                out.push(parallel(off, center, up));
                let mut target = center;
                target[axis] += noise;
                out.push(parallel(eye, target, up));
            }
        }
    }
    out
}

#[test]
fn a_box_seen_square_with_rounding_noise_draws_each_edge_once() {
    for origin in [[0.0, 0.0, 0.0], [3.7, -12.3, 0.9]] {
        let mut doc = kernel::Document::new();
        let (_, b) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        let pose = Transform::translation(Vec3::new(origin[0], origin[1], origin[2]));
        let items = [at(&b, pose, 1)];
        for cam in noisy_cameras(origin.map(|v| v + 0.5)) {
            let d = draw(&items, &cam);
            assert_eq!(d.segs.len(), 4, "{cam:?}: {:?}", d.segs);
            assert_eq!(doubled(&d), None, "{cam:?}");
        }
    }
}

#[test]
fn the_reported_front_camera_draws_four_edges() {
    let mut doc = kernel::Document::new();
    let (_, b) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let cam = parallel(
        [0.5, -4.330127018922193, 0.5000000000000009],
        [0.5000000000000001, 0.4999999999999999, 0.49999999999999994],
        [0.0, 0.0, 1.0],
    );
    let d = draw(&[at(&b, Transform::IDENTITY, 1)], &cam);
    assert_eq!(d.segs.len(), 4, "{:?}", d.segs);
}

/// A panel turned in the model and seen square: its far edges come out of the
/// pose beside its near ones by rounding, in the mesh's own `f32` terms.
#[test]
fn a_turned_panel_seen_square_draws_each_edge_once() {
    let mut doc = kernel::Document::new();
    let (_, panel) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 0.05, 1.0);
    for degrees in [30.0f64, -30.0, 17.0, 123.0, 211.0] {
        let turn = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), degrees.to_radians()).unwrap();
        let look = turn.apply_vector(Vec3::new(0.0, 1.0, 0.0));
        let target = turn.apply_point(Point3::new(0.5, 0.0, 0.5));
        let cam = hlr::Camera {
            eye: target - look * 20.0,
            target,
            up: Vec3::new(0.0, 0.0, 1.0),
            projection: hlr::Projection::Parallel,
        };
        let d = draw(&[at(&panel, turn, 1)], &cam);
        assert_eq!(d.segs.len(), 4, "{degrees}: {:?}", d.segs);
        assert_eq!(doubled(&d), None, "{degrees}");
    }
}

/// The same with the turn baked into the mesh, so the far edges differ from
/// the near ones by `f32` rounding.
#[test]
fn a_panel_with_baked_turned_geometry_draws_each_edge_once() {
    for degrees in [30.0f32, -30.0, 17.0, 123.0, 211.0] {
        let mut doc = kernel::Document::new();
        let (_, mut panel) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 0.05, 1.0);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turn = |values: &mut [f32]| {
            for p in values.as_chunks_mut::<3>().0 {
                *p = [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos, p[2]];
            }
        };
        turn(&mut panel.positions);
        turn(&mut panel.edge_positions);
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let look = Vec3::new(-sin, cos, 0.0);
        let target = Point3::new(0.5 * cos, 0.5 * sin, 0.5);
        let cam = hlr::Camera {
            eye: target - look * 20.0,
            target,
            up: Vec3::new(0.0, 0.0, 1.0),
            projection: hlr::Projection::Parallel,
        };
        let d = draw(&[at(&panel, Transform::IDENTITY, 1)], &cam);
        assert_eq!(d.segs.len(), 4, "{degrees}: {:?}", d.segs);
        assert_eq!(doubled(&d), None, "{degrees}");
    }
}

/// A part behind the box whose top is a millimeter above the box's, or whose
/// side is a millimeter outside it, has a line of its own there.
#[test]
fn an_edge_a_millimeter_past_the_outline_is_still_drawn() {
    let mut doc = kernel::Document::new();
    let (_, front) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let (_, behind) = box_mesh(&mut doc, -0.001, 2.0, 0.0, 1.001, 3.0, 1.001);
    let items = [
        at(&front, Transform::IDENTITY, 1),
        at(&behind, Transform::IDENTITY, 2),
    ];
    for noise in NOISE {
        let cam = parallel([0.5, -5.0, 0.5 + noise], [0.5, 0.5, 0.5], [0.0, 0.0, 1.0]);
        let d = draw(&items, &cam);
        let drawn: f64 = d
            .segs
            .iter()
            .filter(|s| s.sid == 2 && s.kind == Kind::Hard)
            .map(length)
            .sum();
        // Its top and two sides, 1.002 + 2 × 1.001, and the two millimeters
        // of its bottom that stick out past the front box.
        assert!(
            (drawn - 3.006).abs() < 1e-4,
            "{noise}: {drawn} {:?}",
            d.segs
        );
    }
}

/// Two boxes whose outlines coincide, one behind the other: the near one's
/// outline is drawn, and neither hides the other away.
#[test]
fn outlines_that_coincide_are_drawn_once_by_the_near_part() {
    let mut doc = kernel::Document::new();
    let (_, near) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let (_, far) = box_mesh(&mut doc, 0.0, 2.0, 0.0, 1.0, 3.0, 1.0);
    let items = [
        at(&near, Transform::IDENTITY, 1),
        at(&far, Transform::IDENTITY, 2),
    ];
    for cam in noisy_cameras([0.5, 0.5, 0.5]) {
        // Front and back only: the other views see them side by side.
        if (cam.eye.y - cam.target.y).abs() < 1.0 {
            continue;
        }
        let d = draw(&items, &cam);
        assert_eq!(d.segs.len(), 4, "{cam:?}: {:?}", d.segs);
        let want = if cam.eye.y < cam.target.y { 1 } else { 2 };
        assert!(
            d.segs.iter().all(|s| s.sid == want),
            "{cam:?}: {:?}",
            d.segs
        );
    }
}

/// Close perspective magnifies rounding by the target distance over the depth:
/// an eye in the plane of a side face, with the target ten times as far as the
/// near corner, still sees that face's two upright edges as one line.
#[test]
fn a_close_perspective_along_a_baked_turned_side_draws_each_edge_once() {
    for degrees in [320.1f32, 339.6] {
        for side in [0.0f64, 1.0] {
            let mut doc = kernel::Document::new();
            let (_, mut b) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
            let (sin, cos) = degrees.to_radians().sin_cos();
            let turn = |values: &mut [f32]| {
                for p in values.as_chunks_mut::<3>().0 {
                    *p = [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos, p[2]];
                }
            };
            turn(&mut b.positions);
            turn(&mut b.edge_positions);
            let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
            let world = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos, 0.5];
            let cam = perspective(world(side, -1.0), world(side, 9.0), [0.0, 0.0, 1.0]);
            let d = draw(&[at(&b, Transform::IDENTITY, 1)], &cam);
            // Only the four edges of the near face have any length. The depth
            // tolerance also leaves a stub a few thousandths long where a
            // receding edge leaves a corner, which is not a doubled line.
            let long = d.segs.iter().filter(|s| length(s) > 0.01).count();
            assert_eq!(long, 4, "{degrees} {side}: {:?}", d.segs);
            assert_eq!(doubled(&d), None, "{degrees} {side}");
        }
    }
}

/// In the same close view, a part behind that reaches three millimeters past
/// the outline on every side has its own outline drawn.
#[test]
fn an_edge_past_the_outline_in_close_perspective_is_still_drawn() {
    let mut doc = kernel::Document::new();
    let (_, front) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    // Three times as far as the front face, so three times its half width
    // lines up with the outline.
    let (lo, hi) = (0.5 - 1.503, 0.5 + 1.503);
    let (_, behind) = box_mesh(&mut doc, lo, 2.0, lo, hi, 3.0, hi);
    let items = [
        at(&front, Transform::IDENTITY, 1),
        at(&behind, Transform::IDENTITY, 2),
    ];
    let cam = perspective([0.5, -1.0, 0.5], [0.5, 9.0, 0.5], [0.0, 0.0, 1.0]);
    let d = draw(&items, &cam);
    let drawn: f64 = d.segs.iter().filter(|s| s.sid == 2).map(length).sum();
    let want = 4.0 * (hi - lo) * 10.0 / 3.0;
    assert!((drawn - want).abs() < 1e-3, "{drawn} {want} {:?}", d.segs);
}
