//! Audit reproductions for Preview commands: replies that answer ok while
//! acting on something other than what was asked.
#![cfg(hew_preview)]

mod common;

use common::*;
use kernel::{EntityRef, Point3};
use serde_json::{Value, json};

fn ok(s: &mut Session, method: &str, params: Value) -> Value {
    let r = s.dispatch(method, params);
    assert!(r.error.is_none(), "{method}: {:?}", r.error);
    let result = r.result.unwrap_or(Value::Null);
    match result.get("results") {
        Some(inner) => inner[0].clone(),
        None => result,
    }
}

fn draw_square(s: &mut Session) -> Value {
    ok(
        s,
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] }),
    )
}

/// Blends the origin corner of a unit square sketch; `None` if the command
/// errored, else the sketch's vertex positions, sorted.
fn corner_result(method: &str, extra: Value) -> Option<Vec<[i64; 2]>> {
    let mut s = Session::new();
    let drawn = draw_square(&mut s);
    let mut params = extra;
    params["corner"] = json!({ "sketch": drawn["sketch"], "at": [0.0, 0.0, 0.0] });
    let r = s.dispatch(method, params);
    r.error.is_none().then_some(())?;
    let id = drawn["sketch"].as_str().unwrap();
    let Some(EntityRef::Sketch(sk)) = api::IdResolver::new(&s.doc).resolve(id) else {
        panic!("the sketch resolves")
    };
    let mut pts: Vec<[i64; 2]> = s
        .doc
        .sketch(sk)
        .unwrap()
        .vertices()
        .values()
        .map(|v| {
            [
                (v.position.x * 1e7).round() as i64,
                (v.position.y * 1e7).round() as i64,
            ]
        })
        .collect();
    pts.sort();
    Some(pts)
}

/// Finding C-08: `angle` on a 2D corner chamfer is honored or rejected.
#[test]
fn a_corner_chamfer_does_not_silently_ignore_its_angle() {
    let plain = corner_result("hew.solid.chamfer", json!({ "distance": 0.2 })).expect("plain");
    let angled = corner_result(
        "hew.solid.chamfer",
        json!({ "distance": 0.2, "angle": std::f64::consts::PI / 6.0 }),
    );
    assert_ne!(
        angled,
        Some(plain),
        "a 30 degree chamfer answered ok with the symmetric 45 degree one"
    );
}

/// Finding C-09: `profile` on a 2D corner fillet is honored or rejected.
#[test]
fn a_corner_fillet_does_not_silently_ignore_its_profile() {
    let round = corner_result("hew.solid.fillet", json!({ "radius": 0.2 })).expect("round");
    let cove = corner_result(
        "hew.solid.fillet",
        json!({ "radius": 0.2, "profile": "cove" }),
    );
    assert_ne!(
        cove,
        Some(round),
        "a cove answered ok with a plain round corner"
    );
}

/// Finding C-14: `radius` beside `distance` is not silently thrown away.
#[test]
fn resizing_a_blend_does_not_silently_discard_the_radius() {
    let mut s = Session::new();
    let drawn = draw_square(&mut s);
    ok(
        &mut s,
        "hew.solid.extrude",
        json!({ "region": drawn["region_id"], "distance": 1.0 }),
    );
    let scene = ok(&mut s, "hew.query.scene", json!({}));
    let object = scene["tree"][0]["id"].clone();
    ok(
        &mut s,
        "hew.solid.fillet",
        json!({ "edges": [{ "object": object, "at": [0.5, 0.0, 1.0] }], "radius": 0.1 }),
    );
    let Some(EntityRef::Object(o)) = api::IdResolver::new(&s.doc).resolve(object.as_str().unwrap())
    else {
        panic!("an object")
    };
    let on_blend = {
        let obj = s.doc.object(o).unwrap();
        let (fid, _) = obj
            .faces()
            .iter()
            .find(|(_, f)| f.blend.is_some())
            .expect("a blend face");
        let pts: Vec<Point3> = obj.loop_positions(obj.faces()[fid].outer_loop).collect();
        let n = pts.len() as f64;
        [
            pts.iter().map(|p| p.x).sum::<f64>() / n,
            pts.iter().map(|p| p.y).sum::<f64>() / n,
            pts.iter().map(|p| p.z).sum::<f64>() / n,
        ]
    };
    let r = s.dispatch(
        "hew.solid.resize_blend",
        json!({ "face": { "object": object, "at": on_blend }, "radius": 0.2, "distance": 0.05 }),
    );
    assert!(
        r.error.is_some() || format!("{:?}", r.result).contains("radius"),
        "resize_blend answered ok and dropped radius 0.2 without a word: {:?}",
        r.result
    );
}

/// The normal and offset of a face's plane.
fn plane_of(doc: &kernel::Document, o: kernel::ObjectId, f: kernel::FaceId) -> [f64; 4] {
    let obj = doc.object(o).unwrap();
    let face = &obj.faces()[f];
    let n = face.plane.normal();
    let p = obj.loop_positions(face.outer_loop).next().unwrap();
    [n.x, n.y, n.z, n.x * p.x + n.y * p.y + n.z * p.z]
}

/// Finding C-04: a face token used after a later command rebuilt the object
/// must not land on a different face.
#[test]
fn a_face_token_never_paints_a_different_face_after_a_cut() {
    let mut wrong = Vec::new();
    // The cut's diagonal sits `off` from the box's, at several depths.
    let variants = [(0.2, 2.0), (0.2, 1.0), (0.0, 2.0), (-0.3, 1.5)];
    for (off, depth, key) in variants.iter().flat_map(|&(off, depth)| {
        ["top", "base", "side.1", "side.2", "side.3", "side.4"].map(|k| (off, depth, k))
    }) {
        // Not strict: `material.paint` does not declare `face_token_stale`,
        // and that answer is an acceptable one here.
        let mut s = Session::new();
        s.conn = api::Connection::new(api::Grant::core(), "audit");
        ok(&mut s, "hew.meta.hello", json!({ "protocol": 1 }));
        ok(&mut s, "hew.doc.attach", json!({}));
        let oak = ok(
            &mut s,
            "hew.material.create",
            json!({ "name": "Oak", "color": [180, 140, 90] }),
        );
        let square = draw_square(&mut s);
        // A triangle over one diagonal half of the box, on a plane above it.
        let tri = ok(
            &mut s,
            "hew.sketch.draw_line",
            json!({ "plane": { "origin": [0.0, 0.0, 2.0], "normal": [0.0, 0.0, 1.0] },
                    "points": [[-0.5, -0.5 + off, 2.0], [1.5, -0.5 + off, 2.0], [1.5, 1.5 + off, 2.0], [-0.5, -0.5 + off, 2.0]] }),
        );
        // The face `key` names, found by painting it straight after the extrude.
        let original = {
            let mut probe = Session::new();
            let oak = ok(
                &mut probe,
                "hew.material.create",
                json!({ "name": "Oak", "color": [180, 140, 90] }),
            );
            let sq = draw_square(&mut probe);
            let r = probe.dispatch(
                "hew.doc.transact",
                json!({ "commands": [
                    { "method": "hew.solid.extrude", "as": "box", "params": { "region": sq["region_id"], "distance": 1.0 } },
                    { "method": "hew.material.paint", "params": { "face": { "$face": format!("box#{key}") }, "material": oak["material"], "logical": false } }
                ] }),
            );
            if r.error.is_some() {
                continue;
            }
            let o = probe.doc.visible_object_ids()[0];
            let f = probe
                .doc
                .object(o)
                .unwrap()
                .faces()
                .iter()
                .find(|(_, f)| f.material.is_some())
                .unwrap()
                .0;
            plane_of(&probe.doc, o, f)
        };
        let r = s.dispatch(
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.solid.extrude", "as": "box", "params": { "region": square["region_id"], "distance": 1.0 } },
                { "method": "hew.solid.project", "params": { "object": { "$ref": "box#/object_id" }, "sketch": tri["sketch"], "depth": depth } },
                { "method": "hew.material.paint", "params": { "face": { "$face": format!("box#{key}") }, "material": oak["material"], "logical": false } }
            ] }),
        );
        if let Some(e) = r.error {
            eprintln!(
                "off {off} depth {depth} {key}: {} {:?}",
                e.message,
                e.data.map(|d| d["refusal"].clone())
            );
            continue;
        }
        let o = s.doc.visible_object_ids()[0];
        eprintln!(
            "off {off} depth {depth} {key}: ok, {} faces, painted {}",
            s.doc.object(o).unwrap().faces().len(),
            s.doc
                .object(o)
                .unwrap()
                .faces()
                .values()
                .filter(|f| f.material.is_some())
                .count()
        );
        for (f, face) in s.doc.object(o).unwrap().faces().iter() {
            if face.material.is_some() {
                let got = plane_of(&s.doc, o, f);
                if got.iter().zip(original).any(|(a, b)| (a - b).abs() > 1e-6) {
                    wrong.push(format!(
                        "off {off} depth {depth} {key}: named {original:?}, painted {got:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "tokens aliased other faces: {wrong:#?}");
}

/// Every option a 2D corner cannot take is rejected by name; the ones it can
/// (`segments`, a `profile` of `"round"`, `distances`) still work.
#[test]
fn a_corner_rejects_the_options_it_cannot_take() {
    let face = json!({ "object": "obj_1", "at": [0.0, 0.0, 0.0] });
    let cases = [
        ("hew.solid.fillet", "profile", json!("cove")),
        ("hew.solid.fillet", "width", json!(0.1)),
        ("hew.solid.fillet", "propagate", json!("none")),
        ("hew.solid.fillet", "stops", json!({ "start": 0.1 })),
        (
            "hew.solid.fillet",
            "handles",
            json!([{ "at": 0.0, "radius": 0.1 }]),
        ),
        ("hew.solid.fillet", "corners", json!("rolled")),
        ("hew.solid.chamfer", "angle", json!(0.5)),
        ("hew.solid.chamfer", "primary", face),
        ("hew.solid.chamfer", "propagate", json!("none")),
        ("hew.solid.chamfer", "stops", json!({ "start": 0.1 })),
        ("hew.solid.chamfer", "corners", json!("flat")),
    ];
    for (method, key, value) in cases {
        let mut s = Session::new();
        let drawn = draw_square(&mut s);
        let size = if method == "hew.solid.fillet" {
            "radius"
        } else {
            "distance"
        };
        let mut params = json!({
            "corner": { "sketch": drawn["sketch"], "at": [0.0, 0.0, 0.0] },
        });
        params[size] = json!(0.2);
        params[key] = value;
        let e = s
            .dispatch(method, params)
            .error
            .unwrap_or_else(|| panic!("{method} took {key} on a corner"));
        assert_eq!(e.code, -32602, "{method} {key}");
        assert!(e.message.contains(key), "{}", e.message);
    }
    let plain = corner_result("hew.solid.fillet", json!({ "radius": 0.2 }));
    assert!(plain.is_some());
    assert_eq!(
        corner_result(
            "hew.solid.fillet",
            json!({ "radius": 0.2, "profile": "round" })
        ),
        plain
    );
    assert!(corner_result("hew.solid.fillet", json!({ "radius": 0.2, "segments": 3 })).is_some());
    assert!(corner_result("hew.solid.chamfer", json!({ "distances": [0.1, 0.2] })).is_some());
}
