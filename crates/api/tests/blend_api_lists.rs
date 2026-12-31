//! Remove and Push/Pull on a blend report the other blends they removed or
//! left plain, as Fillet, Chamfer and Resize do: the result carries
//! `removed_blends` and `converted_blends`, arrays of blend ids (empty
//! when none), equal to the kernel's lists for the same edit.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{BlendEffects, BlendId, Document, EntityRef, FaceId, ObjectId, Point3};
use serde_json::{Value, json};

mod common;
use common::*;

fn manifest_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
}

const MM: f64 = 1e-3;

fn ids(v: &[BlendId]) -> Vec<u64> {
    let mut v: Vec<u64> = v.iter().map(|b| u64::from(b.0)).collect();
    v.sort_unstable();
    v
}

fn listed(result: &Value, key: &str) -> Vec<u64> {
    let a = result
        .get(key)
        .unwrap_or_else(|| panic!("the result has `{key}`: {result}"))
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` is an array: {result}"));
    let mut v: Vec<u64> = a.iter().map(|x| x.as_u64().expect("an id")).collect();
    v.sort_unstable();
    v
}

fn ok(called: Called, what: &str) -> Value {
    match called {
        Called::Ok(v) => v,
        Called::Refused(code, detail) => panic!("{what}: refused {code} {detail}"),
        Called::Broken(why) => panic!("{what}: {why}"),
    }
}

fn public_of(doc: &Document, o: ObjectId) -> String {
    let entity = EntityRef::Object(o);
    let sid = doc.sid_of(&entity).expect("a live object has a stable id");
    api::ids::public_id(&entity, sid)
}

/// The middle of a face's outline.
fn middle(doc: &Document, o: ObjectId, f: FaceId) -> [f64; 3] {
    let obj = doc.object(o).unwrap();
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[f].outer_loop).collect();
    let n = ring.len() as f64;
    [
        ring.iter().map(|p| p.x).sum::<f64>() / n,
        ring.iter().map(|p| p.y).sum::<f64>() / n,
        ring.iter().map(|p| p.z).sum::<f64>() / n,
    ]
}

fn facet_of(doc: &Document, o: ObjectId, id: BlendId) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .find(|(_, f)| f.blend.is_some_and(|t| t.id == id))
        .map(|(f, _)| f)
        .expect("a facet of the blend")
}

/// A session over the saved file `name` of the blend histories.
fn session_over(name: &str) -> (Session, ObjectId, String) {
    let path = manifest_dir()
        .join("../kernel/tests/golden/blend_records_v33")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut s = Session::new();
    s.doc = Document::load(&bytes).expect("the fixture loads");
    let o = s.doc.visible_object_ids()[0];
    let public = public_of(&s.doc, o);
    (s, o, public)
}

#[test]
fn removing_a_blend_reports_the_neighbor_chamfer_it_removed() {
    let (mut s, o, public) = session_over("two_chamfers_and_a_round.hew");
    let target = BlendId(1);
    // The kernel's own answer, on a copy.
    let mut probe = s.doc.clone();
    let (effects, _) = probe.remove_blend_reported(o, target).unwrap();
    assert_eq!(ids(&effects.removed), vec![2], "the chamfer 2 goes with it");

    let at = middle(&s.doc, o, facet_of(&s.doc, o, target));
    let result = ok(
        s.call(
            "hew.solid.remove_blend",
            json!({"face": {"object": public, "at": at}}),
        ),
        "remove_blend",
    );
    assert_eq!(listed(&result, "removed_blends"), ids(&effects.removed));
    assert_eq!(listed(&result, "converted_blends"), ids(&effects.converted));
}

#[test]
fn removing_a_lone_blend_reports_empty_lists() {
    let path = manifest_dir().join("../../corpus/curves/square-boss.json");
    let model: Model = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut s = Session::build(&model, "square-boss");
    let o = s.doc.live_object_ids()[0];
    let public = public_of(&s.doc, o);
    ok(
        s.call(
            "hew.solid.fillet",
            json!({"edges": [{"object": public, "at": [0.0, -10.0 * MM, 4.0 * MM]}], "radius": MM}),
        ),
        "fillet",
    );
    let id = s.doc.blend_features(o).unwrap()[0].id;
    let at = middle(&s.doc, o, facet_of(&s.doc, o, id));
    let result = ok(
        s.call(
            "hew.solid.remove_blend",
            json!({"face": {"object": public, "at": at}}),
        ),
        "remove_blend",
    );
    assert_eq!(listed(&result, "removed_blends"), Vec::<u64>::new());
    assert_eq!(listed(&result, "converted_blends"), Vec::<u64>::new());
}

/// The kernel's lists for the push of the face holding `point`.
fn kernel_effects(doc: &Document, o: ObjectId, point: Point3, distance: f64) -> BlendEffects {
    let obj = doc.object(o).unwrap();
    let face = obj
        .faces()
        .iter()
        .find(|(f, _)| {
            let plane_z = obj
                .loop_positions(obj.faces()[*f].outer_loop)
                .all(|p| (p.z - point.z).abs() < 1e-9);
            let ring: Vec<Point3> = obj.loop_positions(obj.faces()[*f].outer_loop).collect();
            let (lo_x, hi_x) = ring
                .iter()
                .fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.x), a.1.max(p.x)));
            let (lo_y, hi_y) = ring
                .iter()
                .fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
            plane_z && lo_x <= point.x && point.x <= hi_x && lo_y <= point.y && point.y <= hi_y
        })
        .map(|(f, _)| f)
        .expect("the face under the point");
    let mut probe = doc.clone();
    probe
        .push_pull_near_blend_reported(kernel::PushSite::World, o, face, distance)
        .expect("the kernel builds the push")
        .1
}

#[test]
fn a_push_through_beside_blends_reports_the_blends_it_removed() {
    // The plate top pulled past the boss: the base round goes.
    let path = manifest_dir().join("../../corpus/curves/square-boss.json");
    let model: Model = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut s = Session::build(&model, "square-boss");
    let o = s.doc.live_object_ids()[0];
    let public = public_of(&s.doc, o);
    for at in [
        [0.0, -10.0 * MM, 4.0 * MM],
        [30.0 * MM, 30.0 * MM, 2.0 * MM],
    ] {
        ok(
            s.call(
                "hew.solid.fillet",
                json!({"edges": [{"object": public, "at": at}], "radius": MM}),
            ),
            "fillet",
        );
    }
    let point = Point3::new(25.0 * MM, 25.0 * MM, 4.0 * MM);
    let distance = 10.0 * MM;
    let want = kernel_effects(&s.doc, o, point, distance);
    assert!(
        !want.removed.is_empty(),
        "the kernel's push drops a blend: {want:?}"
    );
    let result = ok(
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": public, "at": [point.x, point.y, point.z]}, "distance": distance}),
        ),
        "push_pull",
    );
    assert!(
        result.get("object_ids").is_some(),
        "a through push: {result}"
    );
    assert_eq!(listed(&result, "removed_blends"), ids(&want.removed));
    assert_eq!(listed(&result, "converted_blends"), ids(&want.converted));
}

#[test]
fn a_push_on_a_blend_facet_reports_lists_even_when_empty() {
    let path = manifest_dir().join("../../corpus/curves/square-boss.json");
    let model: Model = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut s = Session::build(&model, "square-boss");
    let o = s.doc.live_object_ids()[0];
    let public = public_of(&s.doc, o);
    ok(
        s.call(
            "hew.solid.fillet",
            json!({"edges": [{"object": public, "at": [0.0, -10.0 * MM, 4.0 * MM]}], "radius": 2.0 * MM}),
        ),
        "fillet",
    );
    let id = s.doc.blend_features(o).unwrap()[0].id;
    let face = facet_of(&s.doc, o, id);
    let at = middle(&s.doc, o, face);
    let mut probe = s.doc.clone();
    let (effects, _) = probe
        .push_pull_blend_reported(o, face, 0.5 * MM)
        .expect("the kernel builds the push");
    let result = ok(
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": public, "at": at}, "distance": 0.5 * MM}),
        ),
        "push_pull",
    );
    assert_eq!(listed(&result, "removed_blends"), ids(&effects.removed));
    assert_eq!(listed(&result, "converted_blends"), ids(&effects.converted));
}
