//! Executable specs for the pick a saved blend record keeps: the edges a
//! person picked, written only when they differ from the edges the blend
//! was built on.
//!
//! In the file this is `objects[].blend_picks`, the feature `blend-picks`:
//! an array in ascending record id of `{ "id", "f", "x" }`, `f` the edges
//! picked with following on and `x` those picked exactly, each a segment
//! `[[x,y,z],[x,y,z]]`; an empty list is omitted and an entry has at least
//! one. A pick is redundant, and not written, when `x` is empty and `f` is
//! the same set of segments as the record's edges.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! millimeters unless said otherwise.

use std::collections::BTreeSet;

use crate::blend_history_intact_specs::*;
use crate::blend_reload_sides_specs::{
    manifest, mirrored_profiles_only, read_golden, record_edges,
};
use crate::common;

use common::format_scan::{self as raw, Scan, scan};
use kernel::carry::CarryRule;
use kernel::{
    BlendId, BlendPick, BlendSpec, CornerStyle, Document, DrawingInsert, InsertOptions, NodeId,
    ObjectId, Plane, Point3, Transform, Vec3,
};
use serde_json::{Value, json};

const FEATURE: &str = "blend-picks";
const KEY: &str = "blend_picks";
const SIDES: &str = "blend-sides";
const SINCE: &str = "1.6.0";

const PICKS_DIR: &str = "blend_records_picks";

// ─────────────────────────────────────────────────────────── the commands

/// How a command's edges are picked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    /// No pick: today's caller.
    Absent,
    /// Every edge of the command, following on.
    Follow,
    /// Every edge of the command, picked exactly.
    Exact,
}

/// The spec of `c` on `doc`'s object as it stands, picked as `pick`.
fn spec_of(doc: &Document, o: ObjectId, c: &Cmd, pick: Pick) -> BlendSpec {
    let obj = doc.object(o).unwrap();
    let clicked = edge_through(obj, c.at);
    let primary = c.primary.map(|n| {
        let (f, g) = obj.edge_faces_for_test(clicked).unwrap();
        [f, g]
            .into_iter()
            .find(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
            .expect("a face beside the edge facing that way")
    });
    let edges = obj.picked_edge(clicked, c.propagate);
    let pick = match pick {
        Pick::Absent => None,
        Pick::Follow => Some(BlendPick {
            follow: edges.clone(),
            exact: Vec::new(),
        }),
        Pick::Exact => Some(BlendPick {
            follow: Vec::new(),
            exact: edges.clone(),
        }),
    };
    BlendSpec {
        pick,
        edges,
        profile: c.profile.clone(),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn apply(doc: &mut Document, o: ObjectId, c: &Cmd, pick: Pick) {
    let spec = spec_of(doc, o, c, pick);
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("{:?} at {:?} ({pick:?}): {e:?}", c.profile, c.at));
}

fn run_picked(cmds: &[(Cmd, Pick)]) -> (Document, ObjectId) {
    let (mut doc, o) = drawn_box();
    for (c, pick) in cmds {
        apply(&mut doc, o, c, *pick);
    }
    (doc, o)
}

fn all_picked(cmds: &[Cmd], pick: Pick) -> (Document, ObjectId) {
    let cmds: Vec<(Cmd, Pick)> = cmds.iter().map(|c| (c.clone(), pick)).collect();
    run_picked(&cmds)
}

fn top_front() -> Point3 {
    mm(50.0, 0.0, 40.0)
}

fn top_right() -> Point3 {
    mm(100.0, 30.0, 40.0)
}

fn back_top() -> Point3 {
    mm(50.0, 60.0, 40.0)
}

fn back_left_upright() -> Point3 {
    mm(0.0, 60.0, 20.0)
}

/// The record id of the only blend of `o`.
fn only_id(doc: &Document, o: ObjectId) -> BlendId {
    let got = ids(doc, o);
    assert_eq!(got.len(), 1, "{got:?}");
    got[0]
}

// ─────────────────────────────────────────────────────────── the manifest

fn with_manifest(bytes: &[u8], patch: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut zip = raw::read_zip(bytes).unwrap();
    let entry = zip.iter_mut().find(|(n, _)| n == "manifest.json").unwrap();
    let mut m: Value = serde_json::from_slice(&entry.1).unwrap();
    patch(&mut m);
    entry.1 = serde_json::to_vec_pretty(&m).unwrap();
    raw::write_zip(&zip)
}

/// The zip entries, with the writing release's version and the document's
/// own id blanked.
fn comparable(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    raw::read_zip(bytes)
        .unwrap()
        .into_iter()
        .map(|(name, data)| {
            if name != "manifest.json" {
                return (name, data);
            }
            let mut text = String::from_utf8(data).unwrap();
            for key in ["\"app_version\": \"", "\"document_id\": \""] {
                if let Some(at) = text.find(key) {
                    let at = at + key.len();
                    let end = at + text[at..].find('"').unwrap();
                    text.replace_range(at..end, "");
                }
            }
            (name, text.into_bytes())
        })
        .collect()
}

fn declared_container(bytes: &[u8]) -> u64 {
    scan(bytes).unwrap().container
}

fn assert_no_picks(s: &Scan, what: &str) {
    assert!(
        s.entries
            .iter()
            .all(|e| e.post_keys.iter().all(|k| k != KEY)),
        "{what}: {:?}",
        s.entries
    );
    assert!(
        !s.feature_names().contains(&FEATURE),
        "{what}: {:?}",
        s.features
    );
}

/// `bytes` declares what a file with picks declares; `features` are the
/// file's features in the order written.
fn assert_declares_picks(bytes: &[u8], features: &[&str]) {
    let s = scan(bytes).unwrap();
    assert_eq!(s.container, 34, "container");
    assert_eq!(s.needs_hew.as_deref(), Some("1.5.1"));
    assert_eq!(s.feature_names(), features);
    let at = features.iter().position(|&f| f == FEATURE).unwrap();
    let decl: Value = serde_json::from_str(&s.features[at].1).unwrap();
    assert_eq!(decl["since"], SINCE, "{decl}");
    assert_eq!(decl["rule"], "tied", "{decl}");
    assert_eq!(decl["claims"], json!(["objects.blend_picks"]), "{decl}");
    assert!(
        decl.get("approx").is_none_or(|a| a == &json!(false)),
        "{decl}"
    );
}

/// The `blend_picks` of the object entry that has one.
fn picks(bytes: &[u8]) -> Vec<Value> {
    let m = manifest(bytes);
    let found: Vec<&Value> = m["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|o| o.get(KEY))
        .collect();
    assert_eq!(found.len(), 1, "one object with {KEY}: {}", m["objects"]);
    found[0].as_array().unwrap().clone()
}

/// The keys of one entry, sorted.
fn keys(entry: &Value) -> Vec<String> {
    let mut k: Vec<String> = entry.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

fn segment(v: &Value) -> [Point3; 2] {
    let point = |v: &Value| {
        assert_eq!(v.as_array().unwrap().len(), 3, "{v}");
        Point3::new(
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        )
    };
    assert_eq!(v.as_array().unwrap().len(), 2, "{v}");
    [point(&v[0]), point(&v[1])]
}

/// Whether `a` and `b` are the same segment, either end order.
fn same_segment(a: [Point3; 2], b: [Point3; 2]) -> bool {
    let close = |p: Point3, q: Point3| (p - q).length() < 1e-9;
    close(a[0], b[0]) && close(a[1], b[1]) || close(a[0], b[1]) && close(a[1], b[0])
}

fn json_segment(s: [Point3; 2]) -> Value {
    json!([[s[0].x, s[0].y, s[0].z], [s[1].x, s[1].y, s[1].z]])
}

// ──────────────────────────────────────────────────────── a redundant pick

/// Each picked record was built on exactly the edges its command picked, so
/// a following pick says nothing the record does not: the file is the one
/// the writer without picks made, byte for byte, pinned by the fixture that
/// writer made. The chamfer on the back top edge is left without a pick: the
/// upright round makes it wrap, so it holds more edges than it was picked on.
#[test]
fn a_redundant_pick_saves_the_bytes_it_always_did() {
    let cmds: Vec<(Cmd, Pick)> = mirrored_profiles_only()
        .into_iter()
        .map(|c| {
            let pick = if (c.at - back_top()).length() < 1e-9 {
                Pick::Absent
            } else {
                Pick::Follow
            };
            (c, pick)
        })
        .collect();
    let (plain, _) = all_picked(&mirrored_profiles_only(), Pick::Absent);
    let (doc, _) = run_picked(&cmds);
    let bytes = doc.save();
    let s = scan(&bytes).unwrap();
    assert_no_picks(&s, "redundant");
    assert_eq!(s.container, 33);
    assert_eq!(s.needs_hew, None);
    assert!(s.features.is_empty());
    assert_eq!(comparable(&bytes), comparable(&plain.save()));
    let fixture = read_golden("blend_records_plain_v33", "rounds_and_even_chamfers.hew");
    assert_eq!(comparable(&bytes), comparable(&fixture));
}

#[test]
fn a_redundant_pick_on_one_blend_saves_at_33() {
    for c in [
        one(top_front(), round(3.0)),
        one(back_top(), chamfer(2.0, 2.0)),
        one(back_left_upright(), round(2.0)),
    ] {
        let (plain, _) = run(std::slice::from_ref(&c));
        let (doc, _) = run_picked(&[(c, Pick::Follow)]);
        let bytes = doc.save();
        assert_no_picks(&scan(&bytes).unwrap(), "redundant");
        assert_eq!(declared_container(&bytes), 33);
        assert_eq!(comparable(&bytes), comparable(&plain.save()));
    }
}

/// An uneven chamfer keeps its sides key and gains nothing.
#[test]
fn a_redundant_pick_beside_sides_writes_the_sides_alone() {
    let c = facing(one(back_top(), chamfer(1.0, 2.0)), 0.0, 0.0, 1.0);
    let (plain, _) = run(std::slice::from_ref(&c));
    let (doc, _) = run_picked(&[(c, Pick::Follow)]);
    let bytes = doc.save();
    let s = scan(&bytes).unwrap();
    assert_no_picks(&s, "redundant");
    assert_eq!(s.container, 34);
    assert_eq!(s.feature_names(), [SIDES]);
    assert_eq!(comparable(&bytes), comparable(&plain.save()));
}

/// Duplicates do not make a following pick differ from the edge list.
#[test]
fn a_following_pick_that_repeats_an_edge_is_redundant() {
    let (mut doc, o) = drawn_box();
    let c = one(top_front(), round(3.0));
    let mut spec = spec_of(&doc, o, &c, Pick::Follow);
    let e = spec.edges[0];
    spec.pick.as_mut().unwrap().follow = vec![e, e];
    doc.blend_edges(o, &spec).unwrap();
    let bytes = doc.save();
    assert_no_picks(&scan(&bytes).unwrap(), "repeated");
    assert_eq!(declared_container(&bytes), 33);
}

// ──────────────────────────────────────────────────── a non-redundant pick

#[test]
fn an_exact_pick_on_one_edge_is_written() {
    let (doc, o) = run_picked(&[(one(top_front(), round(3.0)), Pick::Exact)]);
    let id = u64::from(only_id(&doc, o).0);
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let got = picks(&bytes);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["id"].as_u64(), Some(id));
    assert_eq!(keys(&got[0]), ["id", "x"], "an empty list is omitted");
    let x = got[0]["x"].as_array().unwrap();
    assert_eq!(x.len(), 1);
    let record = record_edges(&bytes, id);
    assert!(
        same_segment(segment(&x[0]), record[0]),
        "{x:?} against {record:?}"
    );
}

/// A following pick on one of two separate edges of one blend: the pick is
/// less than the edge list.
#[test]
fn a_following_pick_of_some_of_the_edges_is_written() {
    let (mut doc, o) = drawn_box();
    let obj = doc.object(o).unwrap();
    let a = edge_through(obj, top_front());
    let b = edge_through(obj, back_top());
    let mut spec = spec_of(&doc, o, &one(top_front(), round(3.0)), Pick::Absent);
    spec.edges = vec![a, b];
    spec.pick = Some(BlendPick {
        follow: vec![a],
        exact: Vec::new(),
    });
    doc.blend_edges(o, &spec).unwrap();
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let got = picks(&bytes);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(keys(&got[0]), ["f", "id"]);
    let f = got[0]["f"].as_array().unwrap();
    assert_eq!(f.len(), 1);
    let front = [mm(0.0, 0.0, 40.0), mm(100.0, 0.0, 40.0)];
    assert!(same_segment(segment(&f[0]), front), "{f:?}");
}

/// A chamfer picked on one edge that wraps a neighbor holds more edges than
/// were picked; the file says which one was picked, as it was picked.
#[test]
fn a_following_pick_that_the_record_outgrew_is_written() {
    let (doc, o) = run_picked(&[
        (one(back_top(), chamfer(2.0, 2.0)), Pick::Follow),
        (one(top_right(), round(3.0)), Pick::Follow),
    ]);
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let kind_of_chamfer = kernel::BlendKind::Chamfer;
    let chamfer_id = rows(&doc, o)
        .iter()
        .find(|r| r.kind == kind_of_chamfer)
        .map(|r| u64::from(r.id.0))
        .unwrap();
    assert!(
        record_edges(&bytes, chamfer_id).len() > 1,
        "the chamfer wraps the round"
    );
    let got = picks(&bytes);
    let entry = got
        .iter()
        .find(|e| e["id"].as_u64() == Some(chamfer_id))
        .unwrap_or_else(|| panic!("no entry for the chamfer: {got:?}"));
    assert_eq!(keys(entry), ["f", "id"]);
    let f = entry["f"].as_array().unwrap();
    assert_eq!(f.len(), 1);
    let full = [mm(0.0, 60.0, 40.0), mm(100.0, 60.0, 40.0)];
    assert!(same_segment(segment(&f[0]), full), "{f:?}");
}

/// Two exact picks and no sides: one entry each, ids ascending.
#[test]
fn entries_are_in_ascending_id() {
    let (doc, o) = two_exact_rounds();
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let got: Vec<u64> = picks(&bytes)
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    let mut want: Vec<u64> = ids(&doc, o).iter().map(|i| u64::from(i.0)).collect();
    want.sort_unstable();
    assert_eq!(got, want);
}

#[test]
fn an_exact_pick_on_an_uneven_chamfer_writes_both_features() {
    let c = facing(one(back_top(), chamfer(1.0, 2.0)), 0.0, 0.0, 1.0);
    let (doc, _) = run_picked(&[(c, Pick::Exact)]);
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE, SIDES]);
}

// ────────────────────────────────────────────────────────────── round trip

/// A round on the top front edge and one on the back left upright, apart,
/// both picked exactly.
fn two_exact_rounds() -> (Document, ObjectId) {
    run_picked(&[
        (one(top_front(), round(3.0)), Pick::Exact),
        (one(back_left_upright(), round(2.0)), Pick::Exact),
    ])
}

/// Loaded, the picks are the records' own: the same bytes and state come
/// back, an edit keeps them (carried data would be dropped), and they go
/// and come back with their records.
#[test]
fn a_saved_pick_loads_into_its_record() {
    let (doc, o) = two_exact_rounds();
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    assert_eq!(bytes, doc.save(), "saving is deterministic");
    let (mut loaded, report) = Document::load_with_report(&bytes).unwrap();
    assert!(
        report.features.is_empty() && report.leftovers.is_empty(),
        "{report:?}"
    );
    assert_eq!(loaded.state_hash(), doc.state_hash());
    assert_eq!(loaded.save(), bytes, "a loaded file saves the same bytes");
    assert_eq!(rows(&loaded, o), rows(&doc, o));

    let id = ids(&loaded, o)[0];
    loaded.remove_blend(o, id).unwrap();
    let after = loaded.save();
    let left: Vec<u64> = picks(&after)
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_ne!(left[0], u64::from(id.0));
    loaded.undo().unwrap();
    assert_eq!(loaded.save(), bytes);
}

/// Moving and turning an object moves its pick with its edges.
#[test]
fn a_moved_object_saves_its_pick_where_the_edges_are() {
    let (doc, o) = run_picked(&[(one(top_front(), round(3.0)), Pick::Exact)]);
    let mut doc = Document::load(&doc.save()).unwrap();
    let t = Transform::rotation(Vec3::new(1.0, 1.0, 1.0), 2.0)
        .unwrap()
        .then(&Transform::translation(Vec3::new(0.3, -0.2, 0.1)));
    doc.transform_object(o, &t).unwrap();
    let id = u64::from(only_id(&doc, o).0);
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let got = picks(&bytes);
    let x = got[0]["x"].as_array().unwrap();
    let record = record_edges(&bytes, id);
    assert!(
        same_segment(segment(&x[0]), record[0]),
        "{x:?} against {record:?}"
    );
}

/// A blend command with a pick, undone and redone, saves what it saved.
#[test]
fn redo_brings_the_pick_back() {
    let (mut doc, _) = run_picked(&[(one(top_front(), round(3.0)), Pick::Exact)]);
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    doc.undo().unwrap();
    assert_no_picks(&scan(&doc.save()).unwrap(), "undone");
    doc.redo().unwrap();
    assert_eq!(doc.save(), bytes);
}

/// Save to Library: the item is written and read by the same writer, and an
/// insert carries the pick into the document.
#[test]
fn a_library_item_keeps_its_pick() {
    let (doc, o) = run_picked(&[(one(top_front(), round(3.0)), Pick::Exact)]);
    let item = doc.extract_item(&[NodeId::Object(o)], true).unwrap();
    let bytes = item.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let got = picks(&bytes);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(keys(&got[0]), ["id", "x"]);
    let (loaded, report) = Document::load_with_report(&bytes).unwrap();
    assert!(
        report.features.is_empty() && report.leftovers.is_empty(),
        "{report:?}"
    );
    assert_eq!(comparable(&loaded.save()), comparable(&bytes));

    let mut into = Document::new();
    into.insert_document(
        &loaded,
        &InsertOptions {
            pose: Transform::IDENTITY,
            provenance: None,
            origin: None,
            drawing: DrawingInsert::Skip,
            hidden_objects: BTreeSet::new(),
        },
    )
    .unwrap();
    let inserted = into.save();
    assert_declares_picks(&inserted, &[FEATURE]);
    assert_eq!(picks(&inserted)[0]["x"], got[0]["x"]);
}

// ───────────────────────────────────────────────────────────── the registry

#[test]
fn the_registry_has_blend_picks() {
    let d = kernel::carry::known_feature(FEATURE).expect("blend-picks is registered");
    assert_eq!(d.since, SINCE);
    let sides = kernel::carry::known_feature(SIDES).expect("blend-sides is registered");
    assert_eq!(d.since, sides.since);
    assert_eq!(d.rule, CarryRule::Tied);
    assert!(!d.approx);
    assert_eq!(d.claims, ["objects.blend_picks"]);
    assert!(d.validate.is_some(), "the items are checked at load");
    assert_eq!(d.label_key, FEATURE);
}

/// Read as a build without the feature reads it: carried untouched, and
/// dropped once the object is edited.
#[test]
fn a_build_without_blend_picks_writes_it_back_until_the_object_changes() {
    let (doc, o) = two_exact_rounds();
    let bytes = doc.save();
    assert_declares_picks(&bytes, &[FEATURE]);
    let mut masked = Document::load_masked(&bytes, &[FEATURE]).expect("loads masked");
    let report = masked.newer_data();
    assert_eq!(report.features.len(), 1, "{report:?}");
    assert_eq!(report.features[0].name.as_deref(), Some(FEATURE));
    assert_eq!(report.features[0].since.as_deref(), Some(SINCE));
    assert!(report.leftovers.is_empty(), "{report:?}");
    assert_eq!(masked.save(), bytes, "untouched");
    masked
        .transform_object(o, &Transform::translation(Vec3::new(0.25, 0.0, 0.0)))
        .unwrap();
    let edited = masked.save();
    assert_no_picks(&scan(&edited).unwrap(), "edited");
    Document::load(&edited).expect("the edited file loads");
}

// ──────────────────────────────────────────────────────────── older files

#[test]
fn reference_files_without_picks_read_as_before() {
    for (dir, name) in [
        ("blend_records_plain_v33", "rounds_and_even_chamfers.hew"),
        ("blend_records_v33", "chamfer_and_two_rounds.hew"),
        ("blend_records_v33", "three_chamfers.hew"),
        ("blend_records_v33", "turned_chamfer_and_two_rounds.hew"),
        ("blend_records_v33", "two_chamfers_and_a_round.hew"),
        ("blend_records_sides", "chamfer_and_two_rounds.hew"),
        ("blend_records_sides", "two_chamfers_and_a_round.hew"),
    ] {
        let bytes = read_golden(dir, name);
        let (doc, report) = Document::load_with_report(&bytes).unwrap();
        assert!(
            report.features.is_empty() && report.leftovers.is_empty(),
            "{dir}/{name}: {report:?}"
        );
        let saved = doc.save();
        assert_no_picks(&scan(&saved).unwrap(), name);
        assert_eq!(comparable(&saved), comparable(&bytes), "{dir}/{name}");
    }
}

// ───────────────────────────────────────────────────────────── bad items

/// Two rounds apart, saved with no picks, and a well formed item for them
/// made from the records' own edges.
struct Base {
    o: ObjectId,
    bytes: Vec<u8>,
    good: Value,
}

fn base() -> Base {
    let (doc, o) = run(&[
        one(top_front(), round(3.0)),
        one(back_left_upright(), round(2.0)),
    ]);
    let bytes = doc.save();
    assert_eq!(declared_container(&bytes), 33);
    let mut record_ids: Vec<u64> = ids(&doc, o).iter().map(|i| u64::from(i.0)).collect();
    record_ids.sort_unstable();
    let good = Value::Array(
        record_ids
            .iter()
            .map(|&id| {
                let seg = json_segment(record_edges(&bytes, id)[0]);
                json!({ "id": id, "x": [seg] })
            })
            .collect(),
    );
    Base { o, bytes, good }
}

/// `bytes` with `objects[0].blend_picks` set to `value`.
fn with_picks(bytes: &[u8], value: Value) -> Vec<u8> {
    with_manifest(bytes, |m| {
        m["objects"][0][KEY] = value;
        m["format_version"] = json!(34);
        m["needs_hew"] = json!("1.5.1");
        m["features"] = json!({
            FEATURE: { "since": SINCE, "rule": "tied", "claims": ["objects.blend_picks"] }
        });
    })
}

/// The file with `value` loads, lists a leftover, keeps the item, behaves as
/// the file without the key, and no record took a pick from it.
fn assert_is_a_leftover(what: &str, base: &Base, value: Value) {
    let Base { o, bytes, .. } = base;
    let o = *o;
    let bad = with_picks(bytes, value.clone());
    let (mut loaded, report) =
        Document::load_with_report(&bad).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(report.leftovers.len(), 1, "{what}: {report:?}");
    assert_eq!(report.leftovers[0].feature, FEATURE, "{what}");
    let sid = loaded.sid_of(&kernel::EntityRef::Object(o)).unwrap();
    assert_eq!(report.leftovers[0].owner_sid, Some(sid), "{what}");
    assert!(report.features.is_empty(), "{what}: {report:?}");
    assert_eq!(
        manifest(&loaded.save())["objects"][0][KEY],
        value,
        "{what}: kept until cleaned up"
    );
    let without = Document::load(bytes).unwrap();
    assert!(
        same(without.object(o).unwrap(), loaded.object(o).unwrap()),
        "{what}"
    );
    assert_eq!(rows(&without, o), rows(&loaded, o), "{what}");
    for id in ids(&without, o) {
        let (mut a, mut b) = (without.clone(), loaded.clone());
        a.remove_blend(o, id).unwrap();
        b.remove_blend(o, id).unwrap();
        assert!(
            same(a.object(o).unwrap(), b.object(o).unwrap()),
            "{what}: removing {id:?}"
        );
    }
    assert_eq!(loaded.discard_leftovers(), 1, "{what}");
    let cleaned = loaded.save();
    assert_no_picks(&scan(&cleaned).unwrap(), what);
    assert_eq!(comparable(&cleaned), comparable(bytes), "{what}");
}

/// The good item is not a leftover, and is the records' from then on.
#[test]
fn a_well_formed_item_is_not_a_leftover() {
    let base = base();
    let file = with_picks(&base.bytes, base.good.clone());
    let (mut loaded, report) = Document::load_with_report(&file).unwrap();
    assert!(
        report.features.is_empty() && report.leftovers.is_empty(),
        "{report:?}"
    );
    loaded
        .transform_object(base.o, &Transform::translation(Vec3::new(0.25, 0.0, 0.0)))
        .unwrap();
    let edited = loaded.save();
    assert_declares_picks(&edited, &[FEATURE]);
    assert_eq!(picks(&edited).len(), 2);
}

/// End order carries no meaning, and both lists may be present.
#[test]
fn an_item_with_reversed_ends_and_both_lists_is_accepted() {
    let base = base();
    let mut v = base.good.clone();
    let seg = v[0]["x"][0].clone();
    let reversed = json!([seg[1], seg[0]]);
    v[0]["f"] = json!([reversed]);
    let (mut loaded, report) = Document::load_with_report(&with_picks(&base.bytes, v)).unwrap();
    assert!(
        report.features.is_empty() && report.leftovers.is_empty(),
        "{report:?}"
    );
    loaded
        .transform_object(base.o, &Transform::translation(Vec3::new(0.25, 0.0, 0.0)))
        .unwrap();
    let edited = loaded.save();
    assert_declares_picks(&edited, &[FEATURE]);
    assert_eq!(keys(&picks(&edited)[0]), ["f", "id", "x"]);
}

/// Runs every case and reports all that fail.
fn assert_leftovers(cases: Vec<(&str, Value)>, base: &Base) {
    let failed: Vec<&str> = cases
        .into_iter()
        .filter(|(what, value)| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert_is_a_leftover(what, base, value.clone())
            }))
            .is_err()
        })
        .map(|(what, _)| what)
        .collect();
    assert!(failed.is_empty(), "not leftovers: {failed:?}");
}

/// The good item with `edit` applied.
fn edited(base: &Base, edit: impl FnOnce(&mut Value)) -> Value {
    let mut v = base.good.clone();
    edit(&mut v);
    v
}

#[test]
fn a_blend_picks_value_of_the_wrong_shape_is_a_leftover() {
    let base = base();
    let cases = vec![
        ("an object", json!({ "id": 1 })),
        ("a number", json!(7)),
        ("a string", json!("x")),
        ("null", Value::Null),
        ("an entry that is an array", json!([[1]])),
        ("an entry that is a number", json!([1])),
        (
            "an entry with no id",
            edited(&base, |v| {
                v[0].as_object_mut().unwrap().remove("id");
            }),
        ),
        (
            "an entry with an unknown key",
            edited(&base, |v| v[0]["q"] = json!(1)),
        ),
        (
            "an entry with neither list",
            edited(&base, |v| {
                v[0].as_object_mut().unwrap().remove("x");
            }),
        ),
        ("an empty x", edited(&base, |v| v[0]["x"] = json!([]))),
        (
            "an empty f beside x",
            edited(&base, |v| v[0]["f"] = json!([])),
        ),
        (
            "x that is not an array",
            edited(&base, |v| v[0]["x"] = json!(1)),
        ),
        ("f that is null", edited(&base, |v| v[0]["f"] = Value::Null)),
    ];
    assert_leftovers(cases, &base);
}

#[test]
fn a_bad_record_id_is_a_leftover() {
    let base = base();
    let cases = vec![
        (
            "an id that is a string",
            edited(&base, |v| v[0]["id"] = json!("1")),
        ),
        ("a negative id", edited(&base, |v| v[0]["id"] = json!(-1))),
        (
            "a fractional id",
            edited(&base, |v| v[0]["id"] = json!(1.5)),
        ),
        (
            "an id past 32 bits",
            edited(&base, |v| v[1]["id"] = json!(u64::from(u32::MAX) + 1)),
        ),
        (
            "an id that names no record",
            edited(&base, |v| v[1]["id"] = json!(99)),
        ),
        (
            "descending ids",
            edited(&base, |v| v.as_array_mut().unwrap().reverse()),
        ),
        (
            "a repeated id",
            edited(&base, |v| {
                let first = v[0].clone();
                v.as_array_mut().unwrap().insert(0, first);
            }),
        ),
    ];
    assert_leftovers(cases, &base);
}

#[test]
fn a_bad_segment_is_a_leftover() {
    let base = base();
    let p = json!([0.0, 0.0, 0.0]);
    let q = json!([0.1, 0.0, 0.0]);
    let seg = |s: Value| edited(&base, |v| v[0]["x"] = json!([s]));
    let cases = vec![
        ("a segment that is a number", seg(json!(1))),
        ("a segment of one point", seg(json!([p]))),
        ("a segment of three points", seg(json!([p, q, p]))),
        ("a point of two numbers", seg(json!([p, [0.1, 0.0]]))),
        (
            "a point of four numbers",
            seg(json!([p, [0.1, 0.0, 0.0, 0.0]])),
        ),
        (
            "a coordinate that is a string",
            seg(json!([p, ["0", 0, 0]])),
        ),
        ("a coordinate that is null", seg(json!([p, [null, 0, 0]]))),
        (
            "a bad segment after a good one",
            edited(&base, |v| {
                let good = v[0]["x"][0].clone();
                v[0]["x"] = json!([good, [p]]);
            }),
        ),
        (
            "a bad f beside a good x",
            edited(&base, |v| v[0]["f"] = json!([[p]])),
        ),
    ];
    assert_leftovers(cases, &base);
}

/// Each id names a record of its own object: one that only another object
/// has is not enough.
#[test]
fn an_id_of_another_objects_record_is_a_leftover() {
    let (mut doc, a) = run(&[one(top_front(), round(3.0))]);
    let sketch = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(sketch).unwrap();
    {
        let sk = doc.sketch_mut(sketch).unwrap();
        let c = [(200.0, 0.0), (300.0, 0.0), (300.0, 60.0), (200.0, 60.0)];
        for i in 0..4 {
            let (p, q) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(p.0, p.1, 0.0), mm(q.0, q.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(sketch).unwrap();
    let region = doc.extrudable_regions(sketch).unwrap()[0];
    let b = doc.extrude_region(sketch, region, 40.0 * MM).unwrap().0;
    apply(
        &mut doc,
        b,
        &one(mm(250.0, 0.0, 40.0), round(3.0)),
        Pick::Absent,
    );
    apply(
        &mut doc,
        b,
        &one(mm(200.0, 60.0, 20.0), round(2.0)),
        Pick::Absent,
    );
    let (mine, theirs) = (ids(&doc, a), ids(&doc, b));
    let other = *theirs
        .iter()
        .find(|id| !mine.contains(id))
        .expect("premise: a record id only the second object has");
    let bytes = doc.save();
    assert_eq!(declared_container(&bytes), 33);
    let m = manifest(&bytes);
    let first = &m["objects"][0]["blends"];
    assert_eq!(
        first.as_array().unwrap().len(),
        1,
        "premise: the first entry is the first object: {first}"
    );
    let seg = first[0]["spec"]["edges"][0].clone();
    let bad = with_picks(&bytes, json!([{ "id": other.0, "x": [seg] }]));
    let (loaded, report) = Document::load_with_report(&bad).expect("the file loads");
    assert_eq!(report.leftovers.len(), 1, "{report:?}");
    assert_eq!(report.leftovers[0].feature, FEATURE);
    assert_eq!(
        report.leftovers[0].owner_sid,
        loaded.sid_of(&kernel::EntityRef::Object(a))
    );
}

// ──────────────────────────────────────────────────────── the pinned files

fn pinned() -> [(&'static str, Vec<(Cmd, Pick)>); 2] {
    let c = facing(one(back_top(), chamfer(1.0, 2.0)), 0.0, 0.0, 1.0);
    [
        (
            "chamfer_and_two_rounds.hew",
            vec![
                (c.clone(), Pick::Follow),
                (one(top_right(), round(3.0)), Pick::Follow),
                (one(back_left_upright(), round(2.0)), Pick::Follow),
            ],
        ),
        ("exact_chamfer.hew", vec![(c, Pick::Exact)]),
    ]
}

/// Writes the files [`pinned_files_with_picks_read_as_the_live_history_does`]
/// reads. Run it once, by name with `--ignored`, in the change that adds
/// the key; it refuses to replace a file.
#[test]
#[ignore = "writes the pinned fixtures, once"]
fn write_the_pinned_files_with_picks() {
    for (name, cmds) in pinned() {
        let dir = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/golden")
        .join(PICKS_DIR);
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        let (doc, _) = run_picked(&cmds);
        let bytes = doc.save();
        assert_declares_picks(&bytes, &[FEATURE, SIDES]);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
}

/// The fixtures are written once and never regenerated.
#[test]
fn pinned_files_with_picks_read_as_the_live_history_does() {
    for (name, cmds) in pinned() {
        let bytes = read_golden(PICKS_DIR, name);
        assert_declares_picks(&bytes, &[FEATURE, SIDES]);
        let (live, o) = run_picked(&cmds);
        let (loaded, report) = Document::load_with_report(&bytes).unwrap();
        assert!(
            report.features.is_empty() && report.leftovers.is_empty(),
            "{name}: {report:?}"
        );
        assert!(
            same(live.object(o).unwrap(), loaded.object(o).unwrap()),
            "{name}"
        );
        assert_eq!(rows(&live, o), rows(&loaded, o), "{name}");
        assert_eq!(comparable(&loaded.save()), comparable(&bytes), "{name}");
        for id in ids(&live, o) {
            let (mut a, mut b) = (live.clone(), loaded.clone());
            a.remove_blend(o, id)
                .unwrap_or_else(|e| panic!("{name}, removing {id:?} live: {e:?}"));
            b.remove_blend(o, id)
                .unwrap_or_else(|e| panic!("{name}, removing {id:?}: {e:?}"));
            assert!(
                same(a.object(o).unwrap(), b.object(o).unwrap()),
                "{name}, removing {id:?}"
            );
        }
    }
}
