//! Push/Pull beside a blend, where the push of the solid without the blend
//! refuses as a plain push.
//!
//! The same command on the part without the blend is the oracle: where it
//! cuts or grows through, the command on the blended part makes the same
//! solid, the blend whose edges the push took away gone with them; where it
//! refuses, the blended part gets that refusal and nothing is pushed. Never
//! is the blended solid itself pushed after the sharp one has refused a
//! plain push: that leaves a slot as wide as the blend.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{EntityRef, ObjectId};
use serde_json::{Value, json};

mod common;
use common::*;

const MM: f64 = 1e-3;

/// The size of the blend on the boss's base edge.
const SIZE: f64 = MM;

/// A point on the plate top, clear of the boss.
const PLATE_TOP: [f64; 3] = [25.0 * MM, 25.0 * MM, 4.0 * MM];

/// A point on the boss wall that stands on the blended base edge.
const BOSS_WALL: [f64; 3] = [0.0, -10.0 * MM, 7.0 * MM];

#[derive(Debug, Clone, Copy)]
enum Blend {
    Round,
    Chamfer,
}

/// The square boss of the curves corpus, with the public id of the solid.
fn square_boss() -> (Session, String) {
    let path = corpus_dir().join("square-boss.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let s = Session::build(&model, "square-boss");
    let id = s.doc.live_object_ids()[0];
    let entity = EntityRef::Object(id);
    let sid = s
        .doc
        .sid_of(&entity)
        .expect("a live object has a stable id");
    let public = api::ids::public_id(&entity, sid);
    (s, public)
}

/// The square boss with the base edge under [`BOSS_WALL`] blended.
fn blended_boss(blend: Blend) -> (Session, String) {
    let (mut s, public) = square_boss();
    let edges = json!([{"object": public, "at": [0.0, -10.0 * MM, 4.0 * MM]}]);
    let (method, params) = match blend {
        Blend::Round => ("hew.solid.fillet", json!({"edges": edges, "radius": SIZE})),
        Blend::Chamfer => (
            "hew.solid.chamfer",
            json!({"edges": edges, "distance": SIZE}),
        ),
    };
    ok(s.call(method, params), method);
    let id = s.doc.live_object_ids()[0];
    assert_eq!(s.doc.blend_features(id).unwrap().len(), 1, "one blend");
    (s, public)
}

fn ok(called: Called, what: &str) -> Value {
    match called {
        Called::Ok(v) => v,
        Called::Refused(code, detail) => panic!("{what}: refused {code} {detail}"),
        Called::Broken(why) => panic!("{what}: {why}"),
    }
}

fn push(s: &mut Session, public: &str, at: [f64; 3], distance: f64) -> Called {
    s.call(
        "hew.solid.push_pull",
        json!({"face": {"object": public, "at": at}, "distance": distance}),
    )
}

/// The command on the blended boss makes what the same command makes on the
/// boss without the blend, as one undo step.
fn assert_pushes_as_sharp(blend: Blend, at: [f64; 3], distance: f64) {
    let (mut sharp, sharp_id) = square_boss();
    ok(push(&mut sharp, &sharp_id, at, distance), "the sharp push");

    let (mut s, public) = blended_boss(blend);
    let before = s.doc.state_hash();
    let result = ok(push(&mut s, &public, at, distance), "the blended push");

    let live: Vec<ObjectId> = s.doc.live_object_ids();
    let named: Vec<&Value> = match result.get("object_ids") {
        Some(ids) => ids.as_array().expect("a list of ids").iter().collect(),
        None => vec![&result["object_id"]],
    };
    for name in named {
        let id = s.object(name.as_str().expect("an id"));
        assert!(
            id.is_some_and(|id| live.contains(&id)),
            "the result names a live object: {name}"
        );
    }

    let mut unmatched = sharp.doc.live_object_ids();
    assert_eq!(live.len(), unmatched.len(), "as many objects as sharp");
    for id in live {
        let obj = s.doc.object(id).expect("a live object");
        obj.validate().expect("a valid object");
        assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
        assert!(
            s.doc.blend_features(id).unwrap().is_empty(),
            "the blend's edges are gone, and the blend with them"
        );
        assert!(
            obj.faces().keys().all(|f| obj.blend_of_face(f).is_none()),
            "no blend face is left"
        );
        let found = unmatched.iter().position(|&other| {
            let other = sharp.doc.object(other).expect("a live object");
            kernel::same_geometry_for_test(obj, other, kernel::tol::BLEND_VERIFY)
        });
        let Some(found) = found else {
            panic!(
                "no object of the sharp push matches: volume {:?} mm3, {} faces; sharp: {:?}",
                obj.volume().map(|v| v * 1e9),
                obj.faces().len(),
                unmatched
                    .iter()
                    .map(|&o| {
                        let o = sharp.doc.object(o).expect("a live object");
                        (o.volume().map(|v| v * 1e9), o.faces().len())
                    })
                    .collect::<Vec<_>>()
            );
        };
        unmatched.swap_remove(found);
    }

    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(s.doc.state_hash(), before, "one undo step takes it back");
}

/// Where the command refuses on the boss without the blend, it refuses the
/// same way on the blended boss and changes nothing.
fn assert_refuses_as_sharp(blend: Blend, at: [f64; 3], distance: f64) {
    let (mut sharp, sharp_id) = square_boss();
    let Called::Refused(code, detail) = push(&mut sharp, &sharp_id, at, distance) else {
        panic!("the sharp push is expected to refuse");
    };

    let (mut s, public) = blended_boss(blend);
    let (hash, depth) = (s.doc.state_hash(), s.doc.undo_depth());
    match push(&mut s, &public, at, distance) {
        Called::Refused(c, d) => assert_eq!((c, d), (code, detail), "the sharp refusal"),
        Called::Ok(v) => panic!("the blended push went through: {v}"),
        Called::Broken(why) => panic!("{why}"),
    }
    assert_eq!(s.doc.state_hash(), hash, "nothing changed");
    assert_eq!(s.doc.undo_depth(), depth, "no undo step");
}

// ------------------------------------------- the plate top, beside the blend

#[test]
fn the_plate_top_pulled_past_the_boss_top_beside_a_base_round_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Round, PLATE_TOP, 10.0 * MM);
}

#[test]
fn the_plate_top_pulled_past_the_boss_top_beside_a_base_chamfer_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Chamfer, PLATE_TOP, 10.0 * MM);
}

#[test]
fn the_plate_top_pulled_to_the_boss_top_beside_a_base_round_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Round, PLATE_TOP, 5.0 * MM);
}

#[test]
fn the_plate_top_pulled_to_the_boss_top_beside_a_base_chamfer_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Chamfer, PLATE_TOP, 5.0 * MM);
}

#[test]
fn the_plate_top_pushed_through_the_plate_beside_a_base_round_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Round, PLATE_TOP, -10.0 * MM);
}

#[test]
fn the_plate_top_pushed_through_the_plate_beside_a_base_chamfer_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Chamfer, PLATE_TOP, -10.0 * MM);
}

// ------------------------------------------- the boss wall, beside the blend

#[test]
fn a_boss_wall_pulled_out_over_the_plate_beside_a_base_round_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Round, BOSS_WALL, 20.0 * MM);
}

#[test]
fn a_boss_wall_pulled_out_over_the_plate_beside_a_base_chamfer_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Chamfer, BOSS_WALL, 20.0 * MM);
}

#[test]
fn a_boss_wall_pushed_through_the_boss_beside_a_base_round_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Round, BOSS_WALL, -20.0 * MM);
}

#[test]
fn a_boss_wall_pushed_through_the_boss_beside_a_base_chamfer_is_the_sharp_push() {
    assert_pushes_as_sharp(Blend::Chamfer, BOSS_WALL, -20.0 * MM);
}

// ------------------------------------------------- the sharp solid refuses

/// A nanometer short of the plate's thickness: the plain push refuses
/// because the plate would vanish, the through push because what is left
/// would not be manifold.
const ALL_BUT_THE_PLATE: f64 = -3.999_999 * MM;

#[test]
fn a_push_the_sharp_boss_refuses_is_refused_the_same_way_beside_a_base_round() {
    assert_refuses_as_sharp(Blend::Round, PLATE_TOP, ALL_BUT_THE_PLATE);
}

#[test]
fn a_push_the_sharp_boss_refuses_is_refused_the_same_way_beside_a_base_chamfer() {
    assert_refuses_as_sharp(Blend::Chamfer, PLATE_TOP, ALL_BUT_THE_PLATE);
}
