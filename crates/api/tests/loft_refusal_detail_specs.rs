//! `detail` on loft's `shape_degenerate` and `self_intersecting`: a
//! `reason` word per cause, the `profiles` it belongs to, and for a
//! self-intersection a point `near` it. One scripted case per cause a script
//! can reach. Loft is a preview feature, so this runs in preview builds.
#![cfg(hew_preview)]

#[path = "common/spec_session.rs"]
mod spec_session;

use kernel::trig;
use serde_json::{Value, json};
use spec_session::Session;

type Xyz = [f64; 3];

fn labeled(mut command: Value, label: &str) -> Value {
    command["as"] = json!(label);
    command
}

/// A rectangle on the plane z = `z`.
fn rect(label: &str, z: f64, a: [f64; 2], b: [f64; 2]) -> Value {
    json!({ "method": "hew.sketch.draw_rect", "as": label,
            "params": { "plane": { "origin": [0, 0, z], "normal": [0, 0, 1] },
                        "corner_a": [a[0], a[1], z], "corner_b": [b[0], b[1], z] } })
}

/// A square of half-width `h` centered on the z axis at height `z`.
fn square(label: &str, z: f64, h: f64) -> Value {
    rect(label, z, [-h, -h], [h, h])
}

fn circle(label: &str, z: f64, radius: f64) -> Value {
    json!({ "method": "hew.sketch.draw_circle", "as": label,
            "params": { "plane": { "origin": [0, 0, z], "normal": [0, 0, 1] },
                        "center": [0, 0, z], "radius": radius, "segments": 24 } })
}

fn loft(labels: &[&str], mut params: Value) -> Value {
    params["profiles"] = labels
        .iter()
        .map(|l| json!({ "$ref": format!("{l}#/region_id") }))
        .collect();
    json!({ "method": "hew.solid.loft", "params": params })
}

/// Runs `commands` as one transaction that must refuse at its last command,
/// the loft, with `code`. Returns `detail`.
fn loft_refusal(commands: Vec<Value>, code: &str) -> Value {
    let mut s = Session::new();
    let last = commands.len() - 1;
    let data = s.refused("hew.doc.transact", json!({ "commands": commands }));
    assert_eq!(data["refusal"], code, "{data}");
    assert_eq!(data["failed_index"], last as u64, "{data}");
    data["detail"].clone()
}

/// `shape_degenerate` with `reason`, and `profiles` exactly when given.
fn assert_degenerate(commands: Vec<Value>, reason: &str, profiles: Option<&[u64]>) {
    let detail = loft_refusal(commands, "shape_degenerate");
    let mut expected = json!({ "reason": reason });
    if let Some(p) = profiles {
        expected["profiles"] = json!(p);
    }
    assert_eq!(detail, expected);
}

// ---------------------------------------------------------- shape_degenerate

#[test]
fn apex_on_the_only_profiles_plane() {
    assert_degenerate(
        vec![
            square("a", 0.0, 1.0),
            loft(&["a"], json!({ "apex": [0.5, 0, 0] })),
        ],
        "apex_on_profile_plane",
        Some(&[0]),
    );
}

#[test]
fn apex_on_the_last_profiles_plane() {
    assert_degenerate(
        vec![
            square("a", 0.0, 1.0),
            square("b", 1.0, 0.5),
            loft(&["a", "b"], json!({ "apex": [0.25, 0, 1] })),
        ],
        "apex_on_profile_plane",
        Some(&[1]),
    );
}

#[test]
fn the_same_region_twice() {
    assert_degenerate(
        vec![square("a", 0.0, 1.0), loft(&["a", "a"], json!({}))],
        "coplanar_profiles",
        Some(&[0, 1]),
    );
}

#[test]
fn separate_profiles_on_one_plane() {
    assert_degenerate(
        vec![
            square("a", 0.0, 1.0),
            rect("b", 0.0, [2.0, -1.0], [4.0, 1.0]),
            loft(&["a", "b"], json!({})),
        ],
        "coplanar_profiles",
        Some(&[0, 1]),
    );
}

#[test]
fn profiles_counts_the_command_list_not_the_stations() {
    for params in [json!({}), json!({ "stations": 4 })] {
        assert_degenerate(
            vec![
                square("a", 0.0, 1.0),
                square("b", 1.0, 0.5),
                loft(&["a", "b", "b"], params),
            ],
            "coplanar_profiles",
            Some(&[1, 2]),
        );
    }
}

/// Two squares at right angles with one side in common.
#[test]
fn consecutive_profiles_sharing_a_side() {
    let upright = json!({ "method": "hew.sketch.draw_rect", "as": "b",
        "params": { "plane": { "origin": [0, 0, 0], "normal": [1, 0, 0] },
                    "corner_a": [0, 0, 0], "corner_b": [0, 1, 1] } });
    assert_degenerate(
        vec![
            rect("a", 0.0, [0.0, 0.0], [1.0, 1.0]),
            upright,
            loft(&["a", "b"], json!({})),
        ],
        "profiles_share_edge",
        Some(&[0, 1]),
    );
}

#[test]
fn a_twist_that_shrinks_a_middle_station_to_a_point() {
    assert_degenerate(
        vec![
            square("a", 0.0, 1.0),
            square("b", 1.0, 1.0),
            loft(
                &["a", "b"],
                json!({ "start_offsets": [0, 2], "stations": 8 }),
            ),
        ],
        "columns_collapse",
        None,
    );
}

/// An arc on a vertical plane through `origin`, facing the (1, -1, 0) way.
fn upright_arc(label: &str, origin: Xyz, radius: f64, mid: f64, half: f64, segments: u32) -> Value {
    json!({ "method": "hew.sketch.draw_arc", "as": label,
            "params": { "plane": { "origin": origin, "normal": [1, -1, 0] },
                        "center": [origin[0], origin[1], 0.5], "radius": radius,
                        "start_angle": mid - half, "end_angle": mid + half,
                        "segments": segments } })
}

fn rail(label: &str) -> Value {
    json!({ "curve": { "$ref": format!("{label}#/curve_id") } })
}

#[test]
fn both_rails_on_one_column() {
    // One chord from (1, 1, 0) to (1, 1, 1).
    let c = -0.5 * std::f64::consts::FRAC_1_SQRT_2;
    let half = trig::atan2(0.5, 0.5);
    let r = json!({ "method": "hew.sketch.draw_arc", "as": "r",
        "params": { "plane": { "origin": [1, 1, 0], "normal": [1, -1, 0] },
                    "center": [1.0 + c, 1.0 + c, 0.5], "radius": trig::hypot(0.5, 0.5),
                    "start_angle": -half, "end_angle": half, "segments": 1 } });
    assert_degenerate(
        vec![
            square("a", 0.0, 1.0),
            square("b", 1.0, 1.0),
            r,
            loft(&["a", "b"], json!({ "rails": [rail("r"), rail("r")] })),
        ],
        "rails_share_column",
        None,
    );
}

#[test]
fn two_rails_that_cross_between_profiles() {
    let half = trig::atan2(0.5, -0.618_718_433_5);
    let radius = 0.795_495_128_834_866;
    let r = upright_arc(
        "r",
        [0.5625, 0.5625, 0.0],
        radius,
        std::f64::consts::PI,
        half,
        2,
    );
    let q = upright_arc("q", [-0.5625, -0.5625, 0.0], radius, 0.0, half, 2);
    assert_degenerate(
        vec![
            square("a", 0.0, 1.0),
            square("b", 1.0, 1.0),
            r,
            q,
            loft(&["a", "b"], json!({ "rails": [rail("r"), rail("q")] })),
        ],
        "rails_meet",
        None,
    );
}

/// The unit square on the ground, a second profile standing on the plane
/// x = 0 along its side from (0, 0, 0), and the loft between them.
fn standing_on_a_side(upright: Value) -> Vec<Value> {
    vec![
        rect("a", 0.0, [0.0, 0.0], [1.0, 1.0]),
        upright,
        loft(&["a", "b"], json!({})),
    ]
}

/// A triangle and a square with one whole side in common.
#[test]
fn a_triangle_and_a_square_sharing_a_whole_side() {
    let triangle = json!({ "method": "hew.sketch.draw_line", "as": "b",
        "params": { "plane": { "origin": [0, 0, 0], "normal": [1, 0, 0] },
                    "points": [[0, 0, 0], [0, 1, 0], [0, 0.5, 1], [0, 0, 0]] } });
    assert_degenerate(
        standing_on_a_side(triangle),
        "profiles_share_edge",
        Some(&[0, 1]),
    );
}

/// The upright rectangle's side lies along half of the square's.
#[test]
fn consecutive_profiles_sharing_part_of_a_side() {
    let upright = json!({ "method": "hew.sketch.draw_rect", "as": "b",
        "params": { "plane": { "origin": [0, 0, 0], "normal": [1, 0, 0] },
                    "corner_a": [0, 0, 0], "corner_b": [0, 0.5, 1] } });
    assert_degenerate(
        standing_on_a_side(upright),
        "profiles_share_edge",
        Some(&[0, 1]),
    );
}

/// An arc on the vertical plane x = y. Points are `[s, z]`, `s` measured
/// from the z axis toward (1, 1, 0). The arc starts at `from` and its
/// first segment ends at `next`.
fn diagonal_arc(label: &str, center: [f64; 2], from: [f64; 2], next: [f64; 2], n: u32) -> Value {
    let angle = |p: [f64; 2]| trig::atan2(p[1] - center[1], p[0] - center[0]);
    let start = angle(from);
    let mut step = angle(next) - start;
    if step > std::f64::consts::PI {
        step -= std::f64::consts::TAU;
    } else if step < -std::f64::consts::PI {
        step += std::f64::consts::TAU;
    }
    let c = center[0] * std::f64::consts::FRAC_1_SQRT_2;
    json!({ "method": "hew.sketch.draw_arc", "as": label,
            "params": { "plane": { "origin": [0, 0, 0], "normal": [1, -1, 0] },
                        "center": [c, c, center[1]],
                        "radius": trig::hypot(from[0] - center[0], from[1] - center[1]),
                        "start_angle": start, "end_angle": start + step * f64::from(n),
                        "segments": n } })
}

/// Two squares, one above the other, lofted along the rails `r` and `q`.
fn railed_squares(r: Value, q: Value, mut params: Value) -> Vec<Value> {
    params["rails"] = json!([rail("r"), rail("q")]);
    vec![
        square("a", 0.0, 1.0),
        square("b", 1.0, 1.0),
        r,
        q,
        loft(&["a", "b"], params),
    ]
}

/// Straight rails from each of two opposite corners to the other one above:
/// they cross at (0, 0, 0.5).
#[test]
fn straight_rails_that_cross_at_the_center() {
    let corner = std::f64::consts::SQRT_2;
    // One chord from (s, 0) to (-s, 1), on a circle centered off it.
    let chord = |label: &str, s: f64| {
        diagonal_arc(
            label,
            [s / corner * 0.5, 0.5 + corner],
            [s, 0.0],
            [-s, 1.0],
            1,
        )
    };
    assert_degenerate(
        railed_squares(chord("r", corner), chord("q", -corner), json!({})),
        "rails_meet",
        None,
    );
}

/// Halfway up, both rails are over the center, but one is near the bottom
/// and the other near the top: they never touch, so no listed cause applies.
#[test]
fn rails_that_pass_one_above_the_other() {
    let corner = std::f64::consts::SQRT_2;
    // The rail through (corner, 0) and (corner, 1) has two equal segments
    // meeting at (bend, 0), placed so that the point halfway along the rail
    // between those two is on the z axis.
    let mut bend = 0.0;
    for _ in 0..60 {
        let d0 = corner - bend;
        let d1 = trig::hypot(d0, 1.0);
        let k = (d1 - d0) / (2.0 * d1);
        bend = -corner * k / (1.0 - k);
    }
    let length = 2.0;
    let d1 = trig::hypot(corner - bend, 1.0);
    let first = [bend + length, 0.0];
    let last = [bend + length * (corner - bend) / d1, length / d1];
    // The circle through `first`, the bend and `last`: its center is on
    // the bisector of the two segments.
    let sum = [first[0] + last[0] - 2.0 * bend, last[1]];
    let norm = trig::hypot(sum[0], sum[1]);
    let bisector = [sum[0] / norm, sum[1] / norm];
    let t = length / (2.0 * bisector[0]);
    let center = [bend + t * bisector[0], t * bisector[1]];
    let r = diagonal_arc("r", center, first, [bend, 0.0], 2);
    // The other rail is the same one turned half a turn about (0, 0, 0.5).
    let turned = |p: [f64; 2]| [-p[0], 1.0 - p[1]];
    let q = diagonal_arc("q", turned(center), turned(first), turned([bend, 0.0]), 2);
    let detail = loft_refusal(
        railed_squares(r, q, json!({ "stations": 2 })),
        "shape_degenerate",
    );
    assert_eq!(detail, json!({}), "no listed cause applies");
}

/// A one-chord arc of the unit circle on the ground.
fn flat_arc(a0: f64, a1: f64) -> Value {
    json!({ "method": "hew.sketch.draw_arc",
            "params": { "plane": { "ground": true }, "center": [0, 0, 0], "radius": 1,
                        "start_angle": a0.to_radians(), "end_angle": a1.to_radians(),
                        "segments": 1 } })
}

/// The same drawing command continuing the sketch labeled `k`.
fn in_k(mut command: Value) -> Value {
    command["params"]["plane"] = json!({ "sketch": { "$ref": "k#/sketch" } });
    command
}

fn ground_line(points: &[[f64; 2]]) -> Value {
    let points: Vec<Value> = points.iter().map(|p| json!([p[0], p[1], 0])).collect();
    json!({ "method": "hew.sketch.draw_line",
            "params": { "plane": { "ground": true }, "points": points } })
}

/// Lofts the outline labeled `l` with the profile `b`, in both orders: the
/// index follows the outline.
fn assert_arc_ambiguous(outline: Vec<Value>, b: Value) {
    for (labels, index) in [(["b", "l"], 1), (["l", "b"], 0)] {
        let mut commands = outline.clone();
        commands.push(b.clone());
        commands.push(loft(&labels, json!({})));
        assert_degenerate(commands, "arc_direction_ambiguous", Some(&[index]));
    }
}

/// A one-chord arc between two tangent lines that ask opposite directions.
#[test]
fn a_lone_chord_between_opposed_tangents() {
    let outline = vec![
        labeled(flat_arc(0.0, 90.0), "k"),
        in_k(ground_line(&[[1.0, -1.0], [1.0, 0.0]])),
        labeled(
            in_k(ground_line(&[
                [0.0, 1.0],
                [2.0, 1.0],
                [2.0, -1.0],
                [1.0, -1.0],
            ])),
            "l",
        ),
    ];
    assert_arc_ambiguous(outline, rect("b", 1.0, [0.0, -1.0], [2.0, 1.0]));
}

/// Consecutive chords of one circle that zigzag.
#[test]
fn chords_of_one_circle_that_zigzag() {
    let corner = [trig::cos(150f64.to_radians()), 0.5];
    let outline = vec![
        labeled(flat_arc(0.0, 180.0), "k"),
        in_k(flat_arc(30.0, 180.0)),
        in_k(flat_arc(30.0, 150.0)),
        labeled(
            in_k(ground_line(&[
                corner,
                [-2.0, 2.0],
                [-2.0, -1.0],
                [1.0, -1.0],
                [1.0, 0.0],
            ])),
            "l",
        ),
    ];
    assert_arc_ambiguous(outline, rect("b", 1.0, [-2.0, -1.0], [1.0, 1.0]));
}

// --------------------------------------------------------- self_intersecting

/// The corners of `rect`'s rectangle.
fn corners(z: f64, a: [f64; 2], b: [f64; 2]) -> [Xyz; 4] {
    [
        [a[0], a[1], z],
        [b[0], a[1], z],
        [b[0], b[1], z],
        [a[0], b[1], z],
    ]
}

/// `detail` carries `near` (and at most `limit` beside it).
fn near_of(commands: Vec<Value>) -> Xyz {
    let detail = loft_refusal(commands, "self_intersecting");
    let object = detail.as_object().expect("an object");
    assert!(
        object.keys().all(|k| k == "near" || k == "limit"),
        "{detail}"
    );
    serde_json::from_value(detail["near"].clone())
        .unwrap_or_else(|e| panic!("near is [x, y, z]: {detail} ({e})"))
}

/// `near` is a vertex of one intersecting face, so here a profile corner.
fn assert_near_is_one_of(commands: Vec<Value>, vertices: &[Xyz]) {
    let near = near_of(commands);
    assert!(
        vertices
            .iter()
            .any(|v| (0..3).all(|i| (near[i] - v[i]).abs() < 1e-9)),
        "{near:?} is not among {vertices:?}"
    );
}

/// A twisted ruled loft placed away from the origin, so that `near` must be
/// in world coordinates.
#[test]
fn a_twisted_ruled_loft() {
    let (a, b) = ([9.0, 19.0], [11.0, 21.0]);
    let vertices = [corners(30.0, a, b), corners(31.0, a, b)].concat();
    assert_near_is_one_of(
        vec![
            rect("a", 30.0, a, b),
            rect("b", 31.0, a, b),
            loft(&["a", "b"], json!({ "start_offsets": [0, 2] })),
        ],
        &vertices,
    );
}

#[test]
fn coplanar_profiles_that_overlap() {
    let vertices = [
        corners(0.0, [-1.0, -1.0], [1.0, 1.0]),
        corners(0.0, [0.0, 0.0], [2.0, 2.0]),
    ]
    .concat();
    assert_near_is_one_of(
        vec![
            square("a", 0.0, 1.0),
            rect("b", 0.0, [0.0, 0.0], [2.0, 2.0]),
            loft(&["a", "b"], json!({})),
        ],
        &vertices,
    );
}

/// Lofts through three profiles may add intermediate stations, so `near` may
/// be a vertex of one: only its bounds are pinned.
fn assert_near_within(commands: Vec<Value>, low: Xyz, high: Xyz) {
    let near = near_of(commands);
    assert!(
        (0..3).all(|i| near[i] >= low[i] && near[i] <= high[i]),
        "{near:?} is outside {low:?}..{high:?}"
    );
}

#[test]
fn a_loft_that_runs_through_itself() {
    assert_near_within(
        vec![
            square("a", 0.0, 1.0),
            rect("b", 1.0, [3.0, -1.0], [5.0, 1.0]),
            square("c", 0.5, 0.5),
            loft(&["a", "b", "c"], json!({})),
        ],
        [-3.0, -3.0, -1.0],
        [7.0, 3.0, 2.0],
    );
}

#[test]
fn a_loft_that_returns_to_its_first_profile() {
    assert_near_within(
        vec![
            square("a", 0.0, 1.0),
            square("b", 1.0, 0.5),
            loft(&["a", "b", "a"], json!({})),
        ],
        [-2.0, -2.0, -1.0],
        [2.0, 2.0, 2.0],
    );
}

#[test]
fn nested_coplanar_circles() {
    assert_near_within(
        vec![
            circle("a", 0.0, 2.0),
            circle("b", 1.0, 1.0),
            circle("c", 0.0, 2.0),
            loft(&["a", "b", "c"], json!({})),
        ],
        [-3.0, -3.0, -1.0],
        [3.0, 3.0, 2.0],
    );
}

// ------------------------------------------------------------- other raisers

/// `near` is loft's alone: a bend that refuses keeps only its `limit`.
#[test]
fn a_deform_that_self_intersects_gets_no_near() {
    let mut s = Session::new();
    let drawn = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [0, 0, 0], "corner_b": [1, 1, 0] }),
    );
    let solid = s.ok(
        "hew.solid.extrude",
        json!({ "region": drawn["region_id"], "distance": 0.5 }),
    );
    let data = s.refused(
        "hew.solid.deform",
        json!({ "object": solid["object_id"], "mode": "bend",
                "end": "+x", "toward": "+z", "angle": 6.0 }),
    );
    assert_eq!(data["refusal"], "self_intersecting", "{data}");
    let detail = data["detail"].as_object().expect("an object");
    assert_eq!(detail.keys().collect::<Vec<_>>(), ["limit"], "{data}");
}
