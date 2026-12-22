//! Sketch picks under a parallel projection take an optional world-space
//! radius: a screen-sized tolerance that does not grow with the distance
//! from the near-plane ray origin. Omitted, the fixed 0.02 rad cone applies
//! exactly as before.
//!
//! Camera model (app cameraRig + makeWorldRay): the eye stays at the
//! perspective framing distance `EYE_Z` whatever the zoom; the wheel only
//! changes the frustum, so one pixel is `world_per_pixel(zoom)` meters.

#![allow(clippy::disallowed_methods)] // test-only camera arithmetic

use wasm_api::Scene;

const EYE_Z: f64 = 7.5;
const VIEWPORT_PX: f64 = 800.0;
const AIM_PX: f64 = 8.0;

fn world_per_pixel(zoom: f64) -> f64 {
    2.0 * EYE_Z * (22.5f64).to_radians().tan() / zoom / VIEWPORT_PX
}

/// One ground line from (x, 0) to (x, 1).
fn scene_with_line(line_x: f64) -> Scene {
    let mut scene = Scene::new();
    let l = scene.begin_ground_sketch().unwrap();
    scene
        .sketch_add_segment(l, line_x, 0.0, 0.0, line_x, 1.0, 0.0)
        .unwrap();
    scene
}

#[test]
fn zoomed_in_a_line_over_100_px_away_is_picked_by_default_but_not_with_a_screen_radius() {
    let wpp = world_per_pixel(8.0);
    let scene = scene_with_line(1.05);
    let (x, y) = (0.93, 0.5);
    assert!((1.05 - x) / wpp > 100.0);
    // Today's default: the 0.02 rad cone is 0.15 m wide at the 7.5 m origin.
    assert!(
        scene
            .pick_sketch_edge(x, y, EYE_Z, 0.0, 0.0, -1.0, None)
            .is_some()
    );
    let r = Some(AIM_PX * wpp);
    assert!(
        scene
            .pick_sketch_edge(x, y, EYE_Z, 0.0, 0.0, -1.0, r)
            .is_none()
    );
    assert!(scene.pick_sketch(x, y, EYE_Z, 0.0, 0.0, -1.0, r).is_none());
}

#[test]
fn zoomed_in_a_vertex_over_100_px_away_is_picked_by_default_but_not_with_a_screen_radius() {
    let wpp = world_per_pixel(8.0);
    let scene = scene_with_line(1.05);
    // Cursor 0.12 m from the line's end vertex at (1.05, 0).
    let (x, y) = (0.93, 0.0);
    assert!((1.05 - x) / wpp > 100.0);
    assert!(
        scene
            .pick_sketch_vertex(x, y, EYE_Z, 0.0, 0.0, -1.0, None)
            .is_some()
    );
    let r = Some(AIM_PX * wpp);
    assert!(
        scene
            .pick_sketch_vertex(x, y, EYE_Z, 0.0, 0.0, -1.0, r)
            .is_none()
    );
}

#[test]
fn a_screen_radius_still_picks_what_is_under_the_cursor() {
    let wpp = world_per_pixel(8.0);
    let scene = scene_with_line(1.05);
    let r = Some(AIM_PX * wpp);
    let x = 1.05 - 3.0 * wpp;
    assert!(
        scene
            .pick_sketch_edge(x, 0.5, EYE_Z, 0.0, 0.0, -1.0, r)
            .is_some()
    );
    assert!(
        scene
            .pick_sketch(x, 0.5, EYE_Z, 0.0, 0.0, -1.0, r)
            .is_some()
    );
    assert!(
        scene
            .pick_sketch_vertex(x, 0.0, EYE_Z, 0.0, 0.0, -1.0, r)
            .is_some()
    );
}

#[test]
fn zoomed_out_a_screen_radius_reaches_a_line_the_cone_scale_would_also_reach() {
    // Zoomed far out the cone (0.15 m) is under 1 px; a screen radius is
    // the larger, so a 4 px miss is picked either way here.
    let wpp = world_per_pixel(0.1);
    let scene = scene_with_line(5.0);
    let x = 5.0 + 4.0 * wpp;
    let r = Some(AIM_PX * wpp);
    assert!(
        scene
            .pick_sketch_edge(x, 0.5, EYE_Z, 0.0, 0.0, -1.0, r)
            .is_some()
    );
}

#[test]
fn a_degenerate_radius_falls_back_to_the_default() {
    let scene = scene_with_line(1.05);
    for r in [Some(0.0), Some(-1.0), Some(f64::NAN)] {
        assert!(
            scene
                .pick_sketch_edge(0.93, 0.5, EYE_Z, 0.0, 0.0, -1.0, r)
                .is_some()
        );
    }
}
