// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Perspective line drawing in the camera's view window: geometry just in
//! front of the eye, nowhere near the subject on the page, does not change
//! which of the subject's lines are drawn (the tolerances must not scale
//! with how far off-page a vertex beside the eye projects).

mod common;

use common::*;
use hlr::{Item, Options, Seg};
use kernel::Transform;

fn item(m: &tessellate::RenderMesh, sid: u64) -> Item<'_> {
    Item {
        mesh: m,
        pose: Transform::IDENTITY,
        sid,
    }
}

/// The view window of a 60 degree square lens 3 m from its target.
fn window() -> hlr::Window {
    let half = 3.0 * 30f64.to_radians().tan();
    ([-half, -half], [half, half])
}

fn subject_segs(items: &[Item<'_>], cam: &hlr::Camera) -> Vec<Seg> {
    let d = hlr::line_drawing_in_window(items, cam, &Options::default(), window()).unwrap();
    d.segs.iter().filter(|s| s.sid == 1).copied().collect()
}

#[test]
fn geometry_beside_the_eye_does_not_erase_distant_detail() {
    let mut doc = kernel::Document::new();
    // A 2 cm part 3 m ahead, left of the view axis.
    let (_, part) = box_mesh(&mut doc, -0.1, 3.0, -0.1, -0.08, 3.02, -0.08);
    // A 10 cm rail on the right, starting 1 cm ahead of the eye plane: it
    // projects entirely to x > 0, so it cannot occlude the part.
    let (_, rail) = box_mesh(&mut doc, 0.5, 0.01, 0.0, 0.6, 3.0, 0.1);
    let cam = perspective([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]);
    let alone = subject_segs(&[item(&part, 1)], &cam);
    let with = subject_segs(&[item(&part, 1), item(&rail, 2)], &cam);
    let missing: Vec<f64> = alone
        .iter()
        .filter(|s| !with.contains(s))
        .map(|s| (s.b[0] - s.a[0]).hypot(s.b[1] - s.a[1]))
        .collect();
    assert_eq!(
        with.len(),
        alone.len(),
        "the part's lines vanished next to the rail (alone {}, with rail {}; \
         lengths of lines lost {missing:?})",
        alone.len(),
        with.len()
    );
}

#[test]
fn a_window_around_everything_changes_nothing() {
    let mut doc = kernel::Document::new();
    let (_, a) = box_mesh(&mut doc, -0.3, 2.8, -0.2, -0.1, 3.0, 0.0);
    let (_, b) = box_mesh(&mut doc, 0.1, 3.0, 0.0, 0.3, 3.3, 0.2);
    let items = [item(&a, 1), item(&b, 2)];
    for cam in [
        perspective([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]),
        parallel([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]),
    ] {
        let whole = hlr::line_drawing(&items, &cam, &Options::default()).unwrap();
        let framed =
            hlr::line_drawing_in_window(&items, &cam, &Options::default(), window()).unwrap();
        assert_eq!(whole, framed, "{:?}", cam.projection);
    }
}

#[test]
fn a_window_leaves_out_what_lies_outside_it() {
    let mut doc = kernel::Document::new();
    let (_, inside) = box_mesh(&mut doc, -0.1, 2.9, -0.1, 0.1, 3.1, 0.1);
    // 1.5 m to 2.5 m right of the axis: half inside the parallel window.
    let (_, across) = box_mesh(&mut doc, 1.5, 2.9, -0.1, 2.5, 3.1, 0.1);
    let items = [item(&inside, 1), item(&across, 2)];
    let (lo, hi) = window();
    for cam in [
        perspective([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]),
        parallel([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]),
    ] {
        let d = hlr::line_drawing_in_window(&items, &cam, &Options::default(), (hi, lo)).unwrap();
        let (mn, mx) = d.bounds.unwrap();
        for k in 0..2 {
            assert!(
                mn[k] >= lo[k] - 1e-9 && mx[k] <= hi[k] + 1e-9,
                "{:?}: bounds {mn:?}..{mx:?} run past the window {lo:?}..{hi:?}",
                cam.projection
            );
        }
        assert!(d.segs.iter().any(|s| s.sid == 1), "{:?}", cam.projection);
    }
}
