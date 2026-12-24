//! Line drawings of geometry that runs past the eye, edges lying in the
//! section plane, and camera up vectors of any length.
#![allow(clippy::disallowed_methods)]

mod common;

use common::*;
use hlr::{Camera, Item, Kind, LineDrawing, Options, Projection, Section};
use kernel::{Point3, Transform, Vec3};
use tessellate::RenderMesh;

fn items(meshes: &[RenderMesh]) -> Vec<Item<'_>> {
    meshes
        .iter()
        .zip(1..)
        .map(|(mesh, sid)| Item {
            mesh,
            pose: Transform::IDENTITY,
            sid,
        })
        .collect()
}

/// Does a visible hard line pass within `tol` of `p`?
fn drawn_at(d: &LineDrawing, p: [f64; 2], tol: f64) -> bool {
    d.segs.iter().filter(|s| s.kind == Kind::Hard).any(|s| {
        let (ex, ey) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
        let t = ((p[0] - s.a[0]) * ex + (p[1] - s.a[1]) * ey) / (ex * ex + ey * ey);
        let t = t.clamp(0.0, 1.0);
        (s.a[0] + ex * t - p[0]).hypot(s.a[1] + ey * t - p[1]) <= tol
    })
}

/// Floor, ceiling and two side walls around the eye, 10 m behind it to 5 m
/// ahead. The receding corners run from the far end to the window's border.
#[test]
fn a_room_seen_from_inside_draws_its_corners_to_the_border() {
    let mut doc = kernel::Document::new();
    let room = [
        box_mesh(&mut doc, -2.0, -10.0, -1.6, 2.0, 5.0, -1.5).1,
        box_mesh(&mut doc, -2.0, -10.0, 1.5, 2.0, 5.0, 1.6).1,
        box_mesh(&mut doc, -2.1, -10.0, -1.5, -2.0, 5.0, 1.5).1,
        box_mesh(&mut doc, 2.0, -10.0, -1.5, 2.1, 5.0, 1.5).1,
    ];
    let (eye, target) = ([0.0, 0.0, 0.0], [0.0, 3.0, 0.0]);
    let cam = perspective(eye, target, [0.0, 0.0, 1.0]);
    let window = hlr::lens_window(cam.eye, cam.target, 60.0, 1.0);
    let whole = hlr::line_drawing(&items(&room), &cam, &Options::default()).unwrap();
    let framed =
        hlr::line_drawing_in_window(&items(&room), &cam, &Options::default(), window).unwrap();
    // The corner through (2, y, 1.5) projects along the ray (4, 3); it meets
    // the 1.732 border at (1.732, 1.299).
    for (name, d) in [("whole", &whole), ("framed", &framed)] {
        for f in [0.7, 0.8, 0.9, 0.99] {
            let (x, y) = (1.732 * f, 1.299 * f);
            for p in [[x, y], [-x, y], [x, -y], [-x, -y]] {
                assert!(drawn_at(d, p, 1e-3), "{name}: no corner line at {p:?}");
            }
        }
    }
    let (mn, mx) = framed.bounds.unwrap();
    for k in 0..2 {
        assert!(mn[k] >= window.0[k] - 1e-9 && mx[k] <= window.1[k] + 1e-9);
    }
}

/// What a line past the eye draws does not depend on unrelated geometry.
#[test]
fn an_unrelated_part_does_not_change_an_edge_running_past_the_eye() {
    let mut doc = kernel::Document::new();
    let bar = box_mesh(&mut doc, -0.1, -30.0, -0.5, 0.1, 30.0, -0.4).1;
    let part = box_mesh(&mut doc, 1.0, 3.0, 1.0, 1.01, 3.01, 1.01).1;
    let cam = perspective([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]);
    let window = hlr::lens_window(cam.eye, cam.target, 60.0, 1.0);
    let draw = |meshes: &[RenderMesh]| {
        let mut d =
            hlr::line_drawing_in_window(&items(meshes), &cam, &Options::default(), window).unwrap();
        d.segs.retain(|s| s.sid == 1);
        d.segs
    };
    let alone = draw(std::slice::from_ref(&bar));
    assert!(alone.len() > 1, "{alone:?}");
    assert_eq!(alone, draw(&[bar, part]));
}

fn elevation(up: [f64; 3], projection: Projection) -> LineDrawing {
    let mut doc = kernel::Document::new();
    let part = [box_mesh(&mut doc, -0.2, -0.1, -0.3, 0.4, 0.1, 0.5).1];
    let cam = Camera {
        eye: Point3::new(0.0, -10.0, 0.0),
        target: Point3::new(0.0, 0.0, 0.0),
        up: Vec3::new(up[0], up[1], up[2]),
        projection,
    };
    hlr::line_drawing(&items(&part), &cam, &Options::default()).unwrap()
}

#[test]
fn the_length_of_the_up_vector_does_not_change_the_drawing() {
    for projection in [Projection::Parallel, Projection::Perspective] {
        let unit = elevation([0.0, 0.0, 1.0], projection);
        assert!(!unit.segs.is_empty());
        for l in [1e3, 1e154, 1e200, 1e308, f64::MAX] {
            assert_eq!(unit, elevation([0.0, 0.0, l], projection), "up {l:e}");
        }
        // Along the view direction there is no up to use, at any length.
        let along = elevation([0.0, 1.0, 0.0], projection);
        assert!(!along.segs.is_empty());
        assert_eq!(along, elevation([0.0, 1e308, 0.0], projection));
        for bad in [f64::INFINITY, f64::NAN] {
            assert_eq!(along, elevation([0.0, 0.0, bad], projection), "up {bad}");
        }
    }
}

/// Two items sharing an edge in the plane each keep their own cut line.
#[test]
fn a_cut_edge_shared_by_two_items_is_drawn_for_each() {
    let tri = |apex_y: f32| RenderMesh {
        positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5, apex_y, 1.0],
        indices: vec![0, 1, 2],
        groups: vec![tessellate::MaterialGroup {
            material: None,
            back: false,
            start: 0,
            count: 3,
        }],
        ..Default::default()
    };
    let meshes = [tri(1.0), tri(-1.0)];
    let cam = parallel([0.0, 0.0, 10.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let opts = Options {
        section: Some(Section {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        }),
        ..Default::default()
    };
    let d = hlr::line_drawing(&items(&meshes), &cam, &opts).unwrap();
    let mut sids: Vec<u64> = d
        .segs
        .iter()
        .filter(|s| s.kind == Kind::Section)
        .map(|s| s.sid)
        .collect();
    sids.sort_unstable();
    assert_eq!(sids, [1, 2]);
}

/// A small part just beside the eye must not coarsen the drawing of what the
/// camera looks at, however close it is to the near plane and on whichever
/// side of it. No window: only the geometry sets the extent.
#[test]
fn a_part_beside_the_eye_does_not_coarsen_a_drawing_without_a_window() {
    let mut doc = kernel::Document::new();
    // An 8 mm block at the target, and a chip 1 mm behind it, out of sight.
    let block = box_mesh(&mut doc, -0.004, 1.0, -0.004, 0.004, 1.008, 0.004).1;
    let chip = box_mesh(&mut doc, -0.002, 1.009, -0.002, 0.002, 1.010, 0.002).1;
    let cam = perspective([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let draw = |meshes: &[RenderMesh]| {
        let mut segs = hlr::line_drawing(&items(meshes), &cam, &Options::default())
            .unwrap()
            .segs;
        segs.retain(|s| s.sid != 3);
        segs
    };
    let alone = draw(&[block.clone(), chip.clone()]);
    assert_eq!(alone.len(), 4, "the block's front outline: {alone:?}");
    // The near plane is 1 mm from the eye.
    for y in [0.0005, 0.0011, 0.002, 0.005, 0.01, 0.02] {
        let beside = box_mesh(&mut doc, 0.5, y, 0.0, 0.51, y + 0.03, 0.01).1;
        let with = draw(&[block.clone(), chip.clone(), beside]);
        assert_eq!(alone, with, "part {y} m in front of the eye");
    }
}

/// Without a window, everything a normal distance ahead still counts, however
/// far to the side it is.
#[test]
fn a_part_far_to_the_side_is_drawn_whole_without_a_window() {
    let mut doc = kernel::Document::new();
    let part = [box_mesh(&mut doc, 40.0, 1.0, 0.0, 41.0, 2.0, 1.0).1];
    let cam = perspective([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let d = hlr::line_drawing(&items(&part), &cam, &Options::default()).unwrap();
    let (mn, mx) = d.bounds.unwrap();
    assert!((mn[0] - 20.0).abs() < 1e-3, "{mn:?}");
    assert!((mx[0] - 41.0).abs() < 1e-3, "{mx:?}");
}

#[test]
fn a_short_up_vector_still_names_a_direction() {
    for projection in [Projection::Parallel, Projection::Perspective] {
        for dir in [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let unit = elevation(dir, projection);
            // 5e-324 is the smallest number above zero.
            for l in [0.5, 1e-10, 1e-200, 1e-300, 5e-324] {
                let up = dir.map(|c| c * l);
                assert_eq!(unit, elevation(up, projection), "up {up:?}");
            }
        }
        // A zero up names none: the straight-along-up fallback.
        assert_eq!(
            elevation([0.0; 3], projection),
            elevation([0.0, 1.0, 0.0], projection)
        );
    }
}
