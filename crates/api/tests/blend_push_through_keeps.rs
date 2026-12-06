//! Push/Pull beside blends cut or grown through the solid without them: a
//! blend whose edges all come through is made again where they are, one
//! whose edges the push took away is gone.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{EntityRef, ObjectId};
use serde_json::{Value, json};

mod common;
use common::*;

const MM: f64 = 1e-3;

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
    (s, api::ids::public_id(&entity, sid))
}

fn ok(called: Called, what: &str) -> Value {
    match called {
        Called::Ok(v) => v,
        Called::Refused(code, detail) => panic!("{what}: refused {code} {detail}"),
        Called::Broken(why) => panic!("{what}: {why}"),
    }
}

fn fillet(s: &mut Session, public: &str, at: [f64; 3]) {
    ok(
        s.call(
            "hew.solid.fillet",
            json!({"edges": [{"object": public, "at": at}], "radius": MM}),
        ),
        "fillet",
    );
}

/// A point on the plate's corner edge at x = y = 30 mm.
const PLATE_CORNER: [f64; 3] = [30.0 * MM, 30.0 * MM, 2.0 * MM];

#[test]
fn the_plate_top_pulled_past_the_boss_keeps_the_plate_corner_round_and_drops_the_base_round() {
    // The oracle: the sharp boss pulled through, then its corner edge
    // rounded as a fresh blend.
    let (mut sharp, sharp_id) = square_boss();
    let pull = |s: &mut Session, id: &str| {
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": id, "at": [25.0 * MM, 25.0 * MM, 4.0 * MM]}, "distance": 10.0 * MM}),
        )
    };
    let result = ok(pull(&mut sharp, &sharp_id), "the sharp pull");
    let grown = result["object_ids"][0]
        .as_str()
        .expect("a through result")
        .to_string();
    fillet(&mut sharp, &grown, PLATE_CORNER);

    let (mut s, public) = square_boss();
    fillet(&mut s, &public, [0.0, -10.0 * MM, 4.0 * MM]);
    fillet(&mut s, &public, PLATE_CORNER);
    let id = s.doc.live_object_ids()[0];
    assert_eq!(s.doc.blend_features(id).unwrap().len(), 2, "two blends");
    let before = s.doc.state_hash();
    let result = ok(pull(&mut s, &public), "the blended pull");
    assert!(
        result.get("object_ids").is_some(),
        "a through push: {result}"
    );

    let live: Vec<ObjectId> = s.doc.live_object_ids();
    assert_eq!(live.len(), 1, "one solid");
    let obj = s.doc.object(live[0]).unwrap();
    obj.validate().expect("a valid object");
    let blends = s.doc.blend_features(live[0]).unwrap();
    assert_eq!(blends.len(), 1, "the corner round alone: {blends:?}");
    assert!(blends[0].intact);
    let expected = sharp.doc.object(sharp.doc.live_object_ids()[0]).unwrap();
    assert!(
        kernel::same_geometry_for_test(obj, expected, kernel::tol::BLEND_VERIFY),
        "the sharp pull with the corner rounded fresh: volume {:?} vs {:?}",
        obj.volume().map(|v| v * 1e9),
        expected.volume().map(|v| v * 1e9)
    );

    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(s.doc.state_hash(), before, "one undo step takes it back");
}
