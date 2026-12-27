//! `detail` on `point_off_plane`, `point_not_on_face` and
//! `profile_crosses_axis`: which parameter holds the offending point and how
//! far off it is, or the profile points on each side of the axis. The detail
//! is worked out after the kernel refuses, so what is accepted is unchanged.

#[path = "common/spec_session.rs"]
mod spec_session;

use serde_json::{Value, json};
use spec_session::Session;

/// The distance every off-plane point here misses by, in meters.
const OFF: f64 = 0.002;

/// Asserts the refusal's `detail` is exactly `{param, distance}`, or
/// `{param, index, distance}` when `index` is given.
fn assert_point_detail(
    data: &Value,
    refusal: &str,
    param: &str,
    index: Option<u64>,
    context: &str,
) {
    assert_eq!(data["refusal"], refusal, "{context}: {data}");
    let detail = data["detail"].as_object().expect("detail is an object");
    let mut keys: Vec<&str> = detail.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let expected: &[&str] = match index {
        Some(_) => &["distance", "index", "param"],
        None => &["distance", "param"],
    };
    assert_eq!(keys, expected, "{context}: {data}");
    assert_eq!(detail["param"], param, "{context}");
    if let Some(i) = index {
        assert_eq!(detail["index"], i, "{context}");
    }
    let d = detail["distance"].as_f64().expect("a number");
    assert!((d - OFF).abs() < 1e-9, "{context}: distance {d}");
}

/// The ways a sketch draw can name the plane z = 0.
#[derive(Clone, Copy, Debug)]
enum Target {
    Ground,
    NewPlane,
    ExistingSketch,
    Detached,
}

const TARGETS: [Target; 4] = [
    Target::Ground,
    Target::NewPlane,
    Target::ExistingSketch,
    Target::Detached,
];

/// Merges the target's plane spec (and `detached`) into `params`.
fn on_target(s: &mut Session, target: Target, mut params: Value) -> Value {
    params["plane"] = match target {
        Target::Ground | Target::Detached => json!({ "ground": true }),
        Target::NewPlane => json!({ "origin": [0, 0, 0], "normal": [0, 0, 1] }),
        Target::ExistingSketch => {
            let r = s.ok(
                "hew.sketch.draw_line",
                json!({ "plane": { "ground": true }, "points": [[5, 5, 0], [6, 5, 0]] }),
            );
            json!({ "sketch": r["sketch"] })
        }
    };
    if matches!(target, Target::Detached) {
        params["detached"] = json!(true);
    }
    params
}

fn check_sketch_draw(method: &str, params: Value, param: &str, index: Option<u64>) {
    for target in TARGETS {
        let mut s = Session::new();
        let p = on_target(&mut s, target, params.clone());
        let data = s.refused(method, p);
        assert_point_detail(
            &data,
            "point_off_plane",
            param,
            index,
            &format!("{method} on {target:?}"),
        );
    }
}

#[test]
fn draw_line_names_the_point_by_its_index_in_points() {
    // The index counts the command's points from 0, not the ends of the one
    // segment the kernel refused.
    for bad in 0..4usize {
        let mut points = vec![
            json!([0, 0, 0]),
            json!([1, 0, 0]),
            json!([1, 1, 0]),
            json!([0, 1, 0]),
        ];
        points[bad][2] = json!(OFF);
        check_sketch_draw(
            "hew.sketch.draw_line",
            json!({ "points": points }),
            "points",
            Some(bad as u64),
        );
    }
}

#[test]
fn distance_is_absolute() {
    check_sketch_draw(
        "hew.sketch.draw_line",
        json!({ "points": [[0, 0, 0], [1, 0, 0], [1, 1, -OFF]] }),
        "points",
        Some(2),
    );
}

#[test]
fn draw_rect_names_the_corner() {
    check_sketch_draw(
        "hew.sketch.draw_rect",
        json!({ "corner_a": [0, 0, OFF], "corner_b": [1, 1, 0] }),
        "corner_a",
        None,
    );
    check_sketch_draw(
        "hew.sketch.draw_rect",
        json!({ "corner_a": [0, 0, 0], "corner_b": [1, 1, -OFF] }),
        "corner_b",
        None,
    );
}

#[test]
fn draw_circle_names_center() {
    check_sketch_draw(
        "hew.sketch.draw_circle",
        json!({ "center": [0, 0, OFF], "radius": 0.5 }),
        "center",
        None,
    );
}

#[test]
fn draw_arc_names_center() {
    for close in ["open", "pie", "segment"] {
        check_sketch_draw(
            "hew.sketch.draw_arc",
            json!({ "center": [0, 0, OFF], "radius": 0.5,
                    "start_angle": 0.0, "end_angle": 2.0, "close": close }),
            "center",
            None,
        );
    }
}

#[test]
fn draw_polygon_names_center() {
    check_sketch_draw(
        "hew.sketch.draw_polygon",
        json!({ "center": [0, 0, -OFF], "radius": 0.5, "sides": 6 }),
        "center",
        None,
    );
}

/// A 1 x 1 x 0.5 box; returns the face plane spec of its top (z = 0.5).
fn box_top(s: &mut Session) -> Value {
    let rect = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [0, 0, 0], "corner_b": [1, 1, 0] }),
    );
    let solid = s.ok(
        "hew.solid.extrude",
        json!({ "region": rect["region_id"], "distance": 0.5 }),
    );
    json!({ "face": { "object": solid["object_id"], "at": [0.5, 0.5, 0.5] } })
}

#[test]
fn face_draws_give_the_same_detail_on_point_not_on_face() {
    let up = 0.5 + OFF;
    let down = 0.5 - OFF;
    let cases: [(&str, Value, &str, Option<u64>); 6] = [
        (
            "hew.sketch.draw_line",
            json!({ "points": [[0.1, 0.1, 0.5], [0.9, 0.1, 0.5], [0.9, 0.9, up]] }),
            "points",
            Some(2),
        ),
        (
            "hew.sketch.draw_rect",
            json!({ "corner_a": [0.2, 0.2, down], "corner_b": [0.6, 0.6, 0.5] }),
            "corner_a",
            None,
        ),
        (
            "hew.sketch.draw_rect",
            json!({ "corner_a": [0.2, 0.2, 0.5], "corner_b": [0.6, 0.6, up] }),
            "corner_b",
            None,
        ),
        (
            "hew.sketch.draw_circle",
            json!({ "center": [0.5, 0.5, up], "radius": 0.2 }),
            "center",
            None,
        ),
        (
            "hew.sketch.draw_arc",
            json!({ "center": [0.5, 0.5, down], "radius": 0.2,
                    "start_angle": 0.0, "end_angle": 2.0, "close": "pie" }),
            "center",
            None,
        ),
        (
            "hew.sketch.draw_polygon",
            json!({ "center": [0.5, 0.5, up], "radius": 0.2, "sides": 6 }),
            "center",
            None,
        ),
    ];
    for detached in [false, true] {
        for (method, params, param, index) in &cases {
            let mut s = Session::new();
            let mut p = params.clone();
            p["plane"] = box_top(&mut s);
            if detached {
                p["detached"] = json!(true);
            }
            let data = s.refused(method, p);
            assert_point_detail(
                &data,
                "point_not_on_face",
                param,
                *index,
                &format!("{method} detached={detached}"),
            );
        }
    }
}

/// Guard: a point within the kernel's merge distance of an existing vertex
/// is accepted however the draw is made. Working out the detail must not add
/// a check that runs first.
#[test]
fn a_point_the_kernel_accepts_at_an_existing_vertex_is_still_accepted() {
    for detached in [false, true] {
        let mut s = Session::new();
        let first = s.ok(
            "hew.sketch.draw_line",
            json!({ "plane": { "ground": true }, "points": [[0, 0, 0], [1, 0, 0]],
                    "detached": detached }),
        );
        s.ok(
            "hew.sketch.draw_line",
            json!({ "plane": { "sketch": first["sketch"] },
                    "points": [[1, 0, 5e-10], [1, 1, 0]] }),
        );
    }
}

/// `hew.sketch.move` and `copy` take no points: `distance` alone, or nothing.
#[test]
fn unit_edits_name_no_parameter() {
    for method in ["hew.sketch.move", "hew.sketch.copy"] {
        let mut s = Session::new();
        s.ok(
            "hew.sketch.draw_line",
            json!({ "plane": { "ground": true }, "points": [[0, 0, 0], [1, 0, 0]] }),
        );
        let units = s.ok("hew.sketch.units", json!({ "plane": { "ground": true } }));
        let key = units["units"][0]["key"]
            .as_str()
            .unwrap_or_else(|| panic!("a unit: {units}"))
            .to_string();
        let data = s.refused(
            method,
            json!({ "plane": { "ground": true }, "units": [key], "offset": [0, 0, OFF] }),
        );
        assert_eq!(data["refusal"], "point_off_plane", "{method}: {data}");
        let detail = data["detail"].as_object().expect("an object");
        assert!(
            detail.keys().all(|k| k == "distance"),
            "{method}: no param or index, got {data}"
        );
        if let Some(d) = detail.get("distance") {
            assert!((d.as_f64().expect("a number") - OFF).abs() < 1e-9);
        }
    }
}

// ------------------------------------------------------ profile_crosses_axis

/// Draws a closed outline and returns its region id.
fn closed_outline(s: &mut Session, plane: Value, mut points: Vec<Value>) -> Value {
    points.push(points[0].clone());
    let r = s.ok(
        "hew.sketch.draw_line",
        json!({ "plane": plane, "points": points }),
    );
    assert!(r["region_id"].is_string(), "one region: {r}");
    r["region_id"].clone()
}

/// `detail` is exactly `{points}`: the two expected world points, either order.
fn assert_crossing_points(data: &Value, expected: [[f64; 3]; 2]) {
    assert_eq!(data["refusal"], "profile_crosses_axis", "{data}");
    let detail = data["detail"].as_object().expect("an object");
    assert_eq!(detail.keys().collect::<Vec<_>>(), ["points"], "{data}");
    let points: Vec<[f64; 3]> =
        serde_json::from_value(detail["points"].clone()).expect("a list of [x, y, z]");
    assert_eq!(points.len(), 2, "{data}");
    for e in expected {
        assert!(
            points
                .iter()
                .any(|p| (0..3).all(|i| (p[i] - e[i]).abs() < 1e-9)),
            "missing {e:?} in {points:?}"
        );
    }
}

#[test]
#[cfg(hew_preview)]
fn revolve_gives_the_farthest_profile_point_on_each_side_of_the_axis() {
    let mut s = Session::new();
    // A profile in the plane y = 2 around a vertical axis at x = 1, with one
    // farthest point per side and nearer points on both sides.
    let region = closed_outline(
        &mut s,
        json!({ "origin": [0, 2, 0], "normal": [0, -1, 0] }),
        vec![
            json!([0.8, 2, 0.3]),
            json!([0.9, 2, 0.0]),
            json!([1.5, 2, 0.2]),
            json!([1.3, 2, 1.0]),
        ],
    );
    let data = s.refused(
        "hew.solid.revolve",
        json!({ "profile": region, "axis": { "from": [1, 2, 0], "to": [1, 2, 1] } }),
    );
    assert_crossing_points(&data, [[0.8, 2.0, 0.3], [1.5, 2.0, 0.2]]);
}

#[test]
fn follow_me_around_a_circle_gives_the_same_points() {
    let mut s = Session::new();
    let path = s.ok(
        "hew.sketch.draw_circle",
        json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.1 }),
    );
    let region = closed_outline(
        &mut s,
        json!({ "origin": [0.1, 0, 0], "normal": [0, 1, 0] }),
        vec![
            json!([-0.02, 0, 0.0]),
            json!([0.05, 0, -0.02]),
            json!([0.12, 0, 0.005]),
            json!([0.05, 0, 0.03]),
        ],
    );
    let data = s.refused(
        "hew.solid.follow_me",
        json!({ "profile": region, "path": { "curve": path["curve_id"] } }),
    );
    assert_crossing_points(&data, [[-0.02, 0.0, 0.0], [0.12, 0.0, 0.005]]);
}

/// Sweeps `drawn` around a circle of radius 0.1 on the ground and expects the
/// refusal to name its first and third vertices: a profile not square to the
/// path is turned onto it before the sweep, and the points named are still the
/// ones drawn, not those of the turned copy. Each profile here has one
/// farthest vertex per side, neither on the line it turns about.
fn check_turned_profile(plane: Value, drawn: [[f64; 3]; 4]) {
    let mut s = Session::new();
    let path = s.ok(
        "hew.sketch.draw_circle",
        json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.1 }),
    );
    let region = closed_outline(&mut s, plane, drawn.iter().map(|p| json!(p)).collect());
    let data = s.refused(
        "hew.solid.follow_me",
        json!({ "profile": region, "path": { "curve": path["curve_id"] } }),
    );
    assert_crossing_points(&data, [drawn[0], drawn[2]]);
}

#[test]
fn follow_me_names_drawn_points_of_a_profile_flat_over_the_path() {
    check_turned_profile(
        json!({ "origin": [0, 0, 0.05], "normal": [0, 0, 1] }),
        [
            [-0.02, 0.004, 0.05],
            [0.05, -0.02, 0.05],
            [0.12, 0.012, 0.05],
            [0.05, 0.03, 0.05],
        ],
    );
}

#[test]
fn follow_me_names_drawn_points_of_an_upright_profile_off_center() {
    check_turned_profile(
        json!({ "origin": [0, 0.01, 0], "normal": [0, 1, 0] }),
        [
            [-0.02, 0.01, 0.0],
            [0.05, 0.01, -0.02],
            [0.12, 0.01, 0.005],
            [0.05, 0.01, 0.03],
        ],
    );
}

// ------------------------------------------- points given relative to the target

/// A `bbox` locator on the sketch being drawn on means the box it had when
/// the command ran, not the one it has after the earlier segments are added.
#[test]
fn a_bbox_point_on_the_drawn_sketch_does_not_move_the_blame() {
    for anchor in ["min", "max"] {
        let mut s = Session::new();
        // A sketch in the plane x + z = 0.
        let first = s.ok(
            "hew.sketch.draw_line",
            json!({ "plane": { "origin": [0, 0, 0], "normal": [1, 0, 1] },
                    "points": [[0, 0, 0], [0, 1, 0]] }),
        );
        let sketch = first["sketch"].clone();
        let data = s.refused(
            "hew.sketch.draw_line",
            json!({ "plane": { "sketch": sketch },
                    "points": [
                        { "point": "bbox", "of": sketch, "anchor": anchor },
                        [3, 0, -3],
                        [3, 1, -3.0 + OFF * std::f64::consts::SQRT_2],
                    ] }),
        );
        assert_point_detail(&data, "point_off_plane", "points", Some(2), anchor);
    }
}
