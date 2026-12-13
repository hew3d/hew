//! A blend whose result is a valid solid builds, even where an earlier blend
//! it cuts into can no longer be taken back: that blend's faces and record
//! become ordinary geometry. The cases are a 1 mm chamfer along a straight
//! slot rim edge followed by a 0.5 mm chamfer on the first facet edge of
//! the round slot end beside it, both without propagation.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{
    BlendId, BlendProfile, BlendSpec, CornerStyle, EdgeId, EntityRef, Object, ObjectId, Point3,
    WatertightState,
};
use serde_json::{Value, json};

mod common;
use common::*;

const MM: f64 = 1e-3;

fn mm(p: [f64; 3]) -> Point3 {
    Point3::new(p[0] * MM, p[1] * MM, p[2] * MM)
}

fn slotted_box() -> (Session, ObjectId) {
    let text = std::fs::read_to_string(corpus_dir().join("slotted-box.json")).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let s = Session::build(&model, "slotted-box");
    let id = s.doc.live_object_ids()[0];
    (s, id)
}

/// The sharp edge whose ends are `a` and `b`, given to a tenth of a
/// micrometer.
fn edge_between(obj: &Object, a: Point3, b: Point3) -> EdgeId {
    let near = |p: Point3, q: Point3| (p - q).length() < 1e-7;
    obj.sharp_edges()
        .into_iter()
        .find(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            (near(p, a) && near(q, b)) || (near(p, b) && near(q, a))
        })
        .unwrap_or_else(|| panic!("no sharp edge from {a:?} to {b:?}"))
}

fn edge_through(obj: &Object, at: Point3) -> EdgeId {
    obj.sharp_edges()
        .into_iter()
        .find(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let t = (at - p).dot(d) / d.dot(d);
            (0.0..=1.0).contains(&t) && (p + d * t - at).length() < 1e-7
        })
        .unwrap_or_else(|| panic!("no sharp edge through {at:?}"))
}

fn chamfer(s: &mut Session, id: ObjectId, mut locator: Value, distance: f64) -> Result<(), String> {
    let entity = EntityRef::Object(id);
    let sid = s.doc.sid_of(&entity).unwrap();
    locator["object"] = json!(api::ids::public_id(&entity, sid));
    let params = json!({ "edges": [locator], "propagate": "none", "distance": distance });
    match s.call("hew.solid.chamfer", params) {
        Called::Ok(_) => Ok(()),
        Called::Refused(code, detail) => Err(format!("refused {code} {detail}")),
        Called::Broken(why) => Err(why),
    }
}

/// Every blend a face is tagged with, as (id, intact).
fn features(s: &Session, id: ObjectId) -> Vec<(BlendId, bool)> {
    s.doc
        .blend_features(id)
        .unwrap()
        .iter()
        .map(|f| (f.id, f.intact))
        .collect()
}

/// `long` is the straight rim edge, `facet` the slot end's edge next to it;
/// `want` is the volume of both chamfers' solid in cubic millimeters.
fn both_chamfers_build(long: [[f64; 3]; 2], facet: [[f64; 3]; 2], want: f64) {
    let (mut s, id) = slotted_box();
    let built = s.doc.object(id).unwrap();
    // The facet edge is clicked where its middle was before the first
    // chamfer shortened it.
    let e = edge_between(built, mm(facet[0]), mm(facet[1]));
    let (p, q) = built.edge_endpoints(e).unwrap();
    let mid = p + (q - p) * 0.5;
    let from = json!([long[0][0] * MM, long[0][1] * MM, long[0][2] * MM]);
    let to = json!([long[1][0] * MM, long[1][1] * MM, long[1][2] * MM]);
    chamfer(&mut s, id, json!({ "from": from, "to": to }), MM).expect("the first chamfer");
    let first = features(&s, id);
    assert!(matches!(first[..], [(_, true)]), "{first:?}");
    let first = first[0].0;
    let before = s.doc.object(id).unwrap().clone();

    // The same second chamfer on the object alone, which holds no other
    // blend to account.
    let spec = BlendSpec {
        pick: None,
        edges: before.picked_edge(edge_through(&before, mid), false),
        profile: BlendProfile::Chamfer {
            setback_a: 0.5 * MM,
            setback_b: 0.5 * MM,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    let (plain, _) = before.blend_edges(&spec).expect("the solid exists");

    chamfer(&mut s, id, json!({ "at": [mid.x, mid.y, mid.z] }), 0.5 * MM)
        .expect("the second chamfer");
    let after = s.doc.object(id).unwrap();
    after.validate().expect("a valid solid");
    assert_eq!(after.watertight(), WatertightState::Watertight);
    assert!(
        kernel::same_geometry_for_test(after, &plain, kernel::tol::BLEND_VERIFY),
        "the geometry is the second chamfer's own"
    );
    let got = after.volume().unwrap() / (MM * MM * MM);
    assert!((got - want).abs() < 1e-3, "{got} mm^3, wants {want}");

    // The new blend reads intact, and no face keeps the tag of a blend that
    // does not; a blend that lost its tags lost its record too.
    let left = features(&s, id);
    assert!(left.iter().all(|f| f.1), "{left:?}");
    assert!(
        left.iter().any(|f| f.0 != first),
        "the new blend is listed: {left:?}"
    );
    for (_, face) in after.faces() {
        if let Some(tag) = face.blend {
            assert!(left.iter().any(|f| f.0 == tag.id), "{tag:?} of {left:?}");
        }
    }
    if !left.iter().any(|f| f.0 == first) {
        assert!(!after.has_blend_record(first), "the record is left behind");
    }

    let again = kernel::Document::load(&s.doc.save()).expect("the saved document opens");
    let reopened_ids = again.live_object_ids();
    assert_eq!(reopened_ids.len(), 1, "the document has one object");
    let reread: Vec<(BlendId, bool)> = again
        .blend_features(reopened_ids[0])
        .unwrap()
        .iter()
        .map(|f| (f.id, f.intact))
        .collect();
    assert_eq!(reread, left, "after reopening");

    s.doc.undo().unwrap();
    assert!(kernel::same_geometry_for_test(
        s.doc.object(id).unwrap(),
        &before,
        kernel::tol::BLEND_VERIFY
    ));
    assert_eq!(features(&s, id), [(first, true)], "undo brings it back");
}

const FRONT: [[f64; 3]; 2] = [[38.0, 32.0, 30.0], [82.0, 32.0, 30.0]];
const BACK: [[f64; 3]; 2] = [[38.0, 48.0, 30.0], [82.0, 48.0, 30.0]];

#[test]
fn a_chamfer_beside_the_front_rims_left_end_builds() {
    let facet = [[36.9558, 32.0684, 30.0], [38.0, 32.0, 30.0]];
    both_chamfers_build(FRONT, facet, 277_127.979_516);
}

#[test]
fn a_chamfer_beside_the_front_rims_right_end_builds() {
    let facet = [[82.0, 32.0, 30.0], [83.0442, 32.0684, 30.0]];
    both_chamfers_build(FRONT, facet, 277_127.979_516);
}

#[test]
fn a_chamfer_beside_the_back_rims_left_end_builds() {
    let facet = [[36.9558, 47.9316, 30.0], [38.0, 48.0, 30.0]];
    both_chamfers_build(BACK, facet, 277_127.979_516);
}

#[test]
fn a_chamfer_beside_the_back_rims_right_end_builds() {
    let facet = [[82.0, 48.0, 30.0], [83.0442, 47.9316, 30.0]];
    both_chamfers_build(BACK, facet, 277_127.979_516);
}

/// The blends listed with their flag, and the per-blend records.
type BlendState = (Vec<(BlendId, bool)>, Vec<(BlendId, usize, bool)>);

/// The blends listed, the faces tagged for each blend id and the ids that
/// have a record.
fn blend_state(doc: &kernel::Document, id: ObjectId) -> BlendState {
    let obj = doc.object(id).unwrap();
    let listed = doc
        .blend_features(id)
        .unwrap()
        .iter()
        .map(|f| (f.id, f.intact))
        .collect();
    let held = (0..8)
        .map(BlendId)
        .map(|b| {
            let tagged = obj
                .faces()
                .values()
                .filter(|f| f.blend.is_some_and(|t| t.id == b))
                .count();
            (b, tagged, obj.has_blend_record(b))
        })
        .filter(|&(_, tagged, record)| tagged > 0 || record)
        .collect();
    (listed, held)
}

#[test]
fn redo_of_a_chamfer_that_converted_an_earlier_one_gives_the_committed_state() {
    let (mut s, id) = slotted_box();
    let built = s.doc.object(id).unwrap();
    let facet = edge_between(built, mm([36.9558, 32.0684, 30.0]), mm([38.0, 32.0, 30.0]));
    let (p, q) = built.edge_endpoints(facet).unwrap();
    let mid = p + (q - p) * 0.5;
    let long = json!({
        "from": FRONT[0].map(|v| v * MM),
        "to": FRONT[1].map(|v| v * MM),
    });
    chamfer(&mut s, id, long, MM).expect("the first chamfer");
    chamfer(&mut s, id, json!({ "at": [mid.x, mid.y, mid.z] }), 0.5 * MM)
        .expect("the second chamfer");
    let hash = s.doc.state_hash();
    let committed = blend_state(&s.doc, id);
    assert_eq!(
        committed.0.len(),
        1,
        "the first was converted: {committed:?}"
    );

    for round in 1..=2 {
        s.doc.undo().unwrap();
        s.doc.redo().unwrap();
        assert_eq!(blend_state(&s.doc, id), committed, "redo {round}");
        assert_eq!(s.doc.state_hash(), hash, "redo {round}");
    }

    let again = kernel::Document::load(&s.doc.save()).expect("the saved document opens");
    let reopened = again.live_object_ids()[0];
    assert_eq!(blend_state(&again, reopened), committed, "after reopening");
}

// ------------------------------------------------- resizing, the same rule

/// A 1 mm chamfer along the front rim edge and a 0.02 mm chamfer on the
/// facet edge at its left end, both intact, and the facet chamfer's id.
/// Growing the second cuts into the first as asking for that size at once
/// does.
fn small_chamfer_beside_the_rims() -> (Session, ObjectId, BlendId, BlendId) {
    let (mut s, id) = slotted_box();
    let built = s.doc.object(id).unwrap();
    let facet = edge_between(built, mm([36.9558, 32.0684, 30.0]), mm([38.0, 32.0, 30.0]));
    let (p, q) = built.edge_endpoints(facet).unwrap();
    let mid = p + (q - p) * 0.5;
    let long = json!({
        "from": FRONT[0].map(|v| v * MM),
        "to": FRONT[1].map(|v| v * MM),
    });
    chamfer(&mut s, id, long, MM).expect("the first chamfer");
    let first = features(&s, id)[0].0;
    chamfer(
        &mut s,
        id,
        json!({ "at": [mid.x, mid.y, mid.z] }),
        0.02 * MM,
    )
    .expect("the second chamfer");
    let both = features(&s, id);
    assert!(
        both.len() == 2 && both.iter().all(|f| f.1),
        "both intact: {both:?}"
    );
    let second = both.iter().find(|f| f.0 != first).unwrap().0;
    (s, id, first, second)
}

fn resizing_the_small_chamfer_converts_the_rims(size: f64) {
    let (mut s, id, first, second) = small_chamfer_beside_the_rims();
    let before = s.doc.object(id).unwrap().clone();
    let held = blend_state(&s.doc, id);
    let profile = BlendProfile::Chamfer {
        setback_a: size * MM,
        setback_b: size * MM,
    };
    // The same resize on the object alone, which holds no other blend to
    // account.
    let (plain, _) = before
        .resize_blend_for_test(second, &profile)
        .expect("the solid exists");

    s.doc
        .resize_blend(id, second, &profile)
        .unwrap_or_else(|e| panic!("resizing to {size} mm: {e:?}"));
    let after = s.doc.object(id).unwrap();
    after.validate().expect("a valid solid");
    assert_eq!(after.watertight(), WatertightState::Watertight);
    assert!(
        kernel::same_geometry_for_test(after, &plain, kernel::tol::BLEND_VERIFY),
        "the geometry is the resize's own"
    );
    assert!(!after.has_blend_record(first), "the record is left behind");
    assert!(
        after
            .faces()
            .values()
            .all(|f| f.blend.is_none_or(|t| t.id != first)),
        "tags are left behind"
    );
    let left = features(&s, id);
    assert!(left.len() == 1 && left[0].1, "{left:?}");
    let committed = blend_state(&s.doc, id);
    let hash = s.doc.state_hash();

    let again = kernel::Document::load(&s.doc.save()).expect("the saved document opens");
    assert_eq!(blend_state(&again, again.live_object_ids()[0]), committed);

    s.doc.undo().unwrap();
    assert!(kernel::same_geometry_for_test(
        s.doc.object(id).unwrap(),
        &before,
        kernel::tol::BLEND_VERIFY
    ));
    assert_eq!(blend_state(&s.doc, id), held, "undo brings it back");
    s.doc.redo().unwrap();
    assert_eq!(blend_state(&s.doc, id), committed, "redo");
    assert_eq!(s.doc.state_hash(), hash, "redo");
}

#[test]
fn growing_a_small_chamfer_into_the_rims_converts_it() {
    resizing_the_small_chamfer_converts_the_rims(0.5);
}

#[test]
fn growing_a_small_chamfer_a_little_into_the_rims_converts_it() {
    resizing_the_small_chamfer_converts_the_rims(0.1);
}

/// The preview of that resize shows the solid the commit gives.
#[test]
fn the_preview_of_a_resize_that_converts_shows_the_commits_solid() {
    let (mut s, id, _, second) = small_chamfer_beside_the_rims();
    let profile = BlendProfile::Chamfer {
        setback_a: 0.5 * MM,
        setback_b: 0.5 * MM,
    };
    let preview = s
        .doc
        .resize_blend_preview(id, second, &profile)
        .unwrap_or_else(|e| panic!("{e:?}"));
    s.doc.resize_blend(id, second, &profile).unwrap();
    assert!(kernel::same_geometry_for_test(
        &preview.after,
        s.doc.object(id).unwrap(),
        kernel::tol::BLEND_VERIFY
    ));
}
