//! `$face` tokens after a later command of the same transaction
//! (docs/agents/HEW_API.md §5.2): one that still names its face works, and
//! one whose face was split or whose solid was rebuilt answers
//! `face_token_stale`.

mod common;

use common::*;
use serde_json::{Value, json};

/// A 1 m box `box` with an Oak paint of `$face: token` as the last command,
/// `between` run between the two. Answers the refusal's name, or the plane
/// of the one painted face as `[normal, offset]`.
fn paint_after(between: &[Value], token: &str) -> Result<[f64; 4], String> {
    let mut s = Session::new();
    let ok = |s: &mut Session, method: &str, params: Value| {
        let r = s.dispatch(method, params);
        assert!(r.error.is_none(), "{method}: {:?}", r.error);
        r.result.unwrap()["results"][0].clone()
    };
    let oak = ok(
        &mut s,
        "hew.material.create",
        json!({ "name": "Oak", "color": [180, 140, 90] }),
    );
    let square = ok(
        &mut s,
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] }),
    );
    let mut commands = vec![json!({
        "method": "hew.solid.extrude", "as": "box",
        "params": { "region": square["region_id"], "distance": 1.0 }
    })];
    commands.extend_from_slice(between);
    commands.push(json!({
        "method": "hew.material.paint",
        "params": { "face": { "$face": token }, "material": oak["material"], "logical": false }
    }));
    let r = s.dispatch("hew.doc.transact", json!({ "commands": commands }));
    if let Some(e) = r.error {
        return Err(e.data.unwrap()["refusal"].as_str().unwrap().to_string());
    }
    let painted: Vec<[f64; 4]> = s
        .doc
        .visible_object_ids()
        .into_iter()
        .flat_map(|o| {
            let obj = s.doc.object(o).unwrap();
            obj.faces()
                .values()
                .filter(|f| f.material.is_some())
                .map(|f| {
                    let n = f.plane.normal();
                    let p = obj.loop_positions(f.outer_loop).next().unwrap();
                    let q = [n.x, n.y, n.z, n.x * p.x + n.y * p.y + n.z * p.z];
                    q.map(|v| (v * 1e6).round() / 1e6 + 0.0)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(painted.len(), 1, "one face painted: {painted:?}");
    Ok(painted[0])
}

fn push(token: &str, distance: f64) -> Value {
    json!({ "method": "hew.solid.push_pull",
            "params": { "face": { "$face": token }, "distance": distance } })
}

const SIDES: [&str; 4] = ["box#side.1", "box#side.2", "box#side.3", "box#side.4"];

#[test]
fn a_pushed_face_and_the_faces_beside_it_keep_their_names() {
    for d in [0.5, -0.5] {
        let between = [push("box#top", d)];
        assert_eq!(
            paint_after(&between, "box#top"),
            Ok([0.0, 0.0, 1.0, 1.0 + d])
        );
        assert_eq!(paint_after(&between, "box#base"), Ok([0.0, 0.0, -1.0, 0.0]));
        for side in SIDES {
            assert_eq!(
                paint_after(&between, side),
                paint_after(&[], side),
                "{side} {d}"
            );
        }
    }
    let twice = [
        push("box#top", 0.5),
        push("box#top", -0.25),
        push("box#side.1", 0.5),
    ];
    assert_eq!(paint_after(&twice, "box#top"), Ok([0.0, 0.0, 1.0, 1.25]));
}

#[test]
fn a_moved_turned_or_painted_solid_keeps_its_face_names() {
    let box_id = json!([{ "$ref": "box#/object_id" }]);
    let moved = json!({ "method": "hew.entity.move",
                        "params": { "ids": box_id, "translation": [0.0, 0.0, 1.0] } });
    // A quarter turn about the box's own center: every face lands exactly
    // where another one was.
    let turned = json!({ "method": "hew.entity.rotate",
                         "params": { "ids": box_id, "pivot": [0.5, 0.5, 0.5],
                                     "axis": [1.0, 0.0, 0.0], "angle": std::f64::consts::FRAC_PI_2 } });
    let painted = json!({ "method": "hew.material.paint",
                          "params": { "face": { "$face": "box#base" }, "material": null, "logical": false } });
    assert_eq!(paint_after(&[moved], "box#top"), Ok([0.0, 0.0, 1.0, 2.0]));
    let up = paint_after(&[turned], "box#top").unwrap();
    assert!(up[1].abs() == 1.0 && up[2] == 0.0, "{up:?}");
    assert_eq!(paint_after(&[painted], "box#top"), Ok([0.0, 0.0, 1.0, 1.0]));
}

#[test]
fn a_split_face_is_forgotten_and_its_neighbors_are_not() {
    let circle = json!({ "method": "hew.sketch.draw_circle", "as": "hole",
        "params": { "plane": { "face": { "$face": "box#top" } }, "center": [0.5, 0.5, 1.0], "radius": 0.2 } });
    let between = [circle];
    assert_eq!(
        paint_after(&between, "box#top"),
        Err("face_token_stale".to_string())
    );
    // The command that split it names both parts.
    for part in ["hole#face", "hole#parent"] {
        assert_eq!(
            paint_after(&between, part),
            Ok([0.0, 0.0, 1.0, 1.0]),
            "{part}"
        );
    }
    let cut = json!({ "method": "hew.sketch.draw_line", "as": "cut",
        "params": { "plane": { "face": { "$face": "box#top" } }, "points": [[0.5, 0.0, 1.0], [0.5, 1.0, 1.0]] } });
    let between = [cut];
    assert_eq!(
        paint_after(&between, "box#top"),
        Err("face_token_stale".to_string())
    );
    for side in SIDES {
        assert_eq!(
            paint_after(&between, side),
            paint_after(&[], side),
            "{side}"
        );
    }
}

fn circle_on_top(label: &str, center: [f64; 2], radius: f64, on: &str) -> Value {
    json!({ "method": "hew.sketch.draw_circle", "as": label,
        "params": { "plane": { "face": { "$face": on } },
                    "center": [center[0], center[1], 1.0], "radius": radius } })
}

/// A drawn shape that moves within its face, or changes size there, leaves
/// the face around it the same face.
#[test]
fn the_face_around_a_moved_or_resized_shape_keeps_its_name() {
    let edits = [
        json!({ "method": "hew.solid.move_imprint", "params": {
            "imprint": { "$face": "hole#face" }, "offset": [0.5, 0.0, 0.0] } }),
        json!({ "method": "hew.solid.move_imprint", "params": {
            "imprint": { "$face": "hole#face" }, "offset": [0.05, 0.0, 0.0] } }),
        json!({ "method": "hew.solid.scale_imprint", "params": {
            "imprint": { "$face": "hole#face" }, "about": [0.25, 0.5, 1.0], "factor": 1.5 } }),
    ];
    for edit in edits {
        let between = [circle_on_top("hole", [0.25, 0.5], 0.1, "box#top"), edit];
        assert_eq!(
            paint_after(&between, "hole#parent"),
            Ok([0.0, 0.0, 1.0, 1.0]),
            "{}",
            between[1]
        );
    }
}

/// A ring drawn around a shape splits the surrounding face, although the
/// face keeps its outline and its one hole.
#[test]
fn a_ring_drawn_around_a_shape_still_ends_the_name() {
    let between = [
        circle_on_top("hole", [0.5, 0.5], 0.1, "box#top"),
        circle_on_top("ring", [0.5, 0.5], 0.3, "hole#parent"),
    ];
    assert_eq!(
        paint_after(&between, "hole#parent"),
        Err("face_token_stale".to_string())
    );
}

/// A Push/Pull that names its face through a placement moves the face as
/// one that names it directly does, so the face keeps its name.
#[test]
fn a_face_pushed_through_a_placement_keeps_its_name() {
    let between = [
        json!({ "method": "hew.component.create", "as": "part",
                "params": { "members": [{ "$ref": "box#/object_id" }] } }),
        json!({ "method": "hew.solid.push_pull", "params": {
            "face": { "object": { "path": [{ "$ref": "part#/instance" }, { "$ref": "box#/object_id" }] },
                      "at": [0.5, 0.5, 1.0] },
            "distance": 0.5 } }),
    ];
    let mut s = Session::new();
    let square = s.dispatch(
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] }),
    );
    let square = square.result.unwrap()["results"][0].clone();
    let mut commands = vec![json!({ "method": "hew.solid.extrude", "as": "box",
        "params": { "region": square["region_id"], "distance": 1.0 } })];
    commands.extend(between);
    commands.push(push("box#top", 0.25));
    let r = s.dispatch("hew.doc.transact", json!({ "commands": commands }));
    assert!(r.error.is_none(), "{:?}", r.error);
}
