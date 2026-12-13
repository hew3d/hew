//! The `blend-picks` writer and reader, driven by records whose pick is set
//! directly (no blend command fills a pick in this crate's own tests): what
//! a save writes for each kind of pick, and that a load puts it back into
//! the record bit for bit.

use super::*;
use crate::blend::{BlendProfile, BlendSpec, CornerStyle, StoredPick};
use crate::topo::BlendId;
use serde_json::Value;

type Seg = (Point3, Point3);

/// The unit box, extruded from a ground-sketch rectangle.
fn unit_box(doc: &mut Document) -> ObjectId {
    let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("ground plane");
    let s = doc.add_sketch(plane);
    {
        let sk = doc.sketch_mut(s).expect("sketch is live");
        let p = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        for k in 0..4 {
            sk.add_segment(p[k], p[(k + 1) % 4]).expect("segment adds");
        }
    }
    let region = doc
        .sketch(s)
        .expect("sketch is live")
        .regions()
        .keys()
        .next()
        .expect("one region");
    doc.extrude_region(s, region, 1.0).expect("box extrudes").0
}

/// The edge of `o` through `at`.
fn edge_at(doc: &Document, o: ObjectId, at: Point3) -> crate::ids::EdgeId {
    let obj = doc.object(o).unwrap();
    obj.edges()
        .keys()
        .find(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let t = ((at - p).dot(d) / d.dot(d)).clamp(0.0, 1.0);
            (p + d * t - at).length() < 1e-9
        })
        .expect("an edge through the point")
}

fn blend(doc: &mut Document, o: ObjectId, at: Point3, profile: BlendProfile) {
    let e = edge_at(doc, o, at);
    let spec = BlendSpec {
        pick: None,
        edges: vec![e],
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).expect("the blend builds");
}

fn round() -> BlendProfile {
    BlendProfile::Round {
        radius: 0.1,
        segments: 4,
    }
}

/// The front top edge, (0,0,1) to (1,0,1).
fn front_top() -> Point3 {
    Point3::new(0.5, 0.0, 1.0)
}

/// The back left upright, (0,1,0) to (0,1,1).
fn back_left() -> Point3 {
    Point3::new(0.0, 1.0, 0.5)
}

/// A box with a round on the front top edge and one on the back left
/// upright, apart, neither with a pick.
fn two_rounds() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    blend(&mut doc, o, front_top(), round());
    blend(&mut doc, o, back_left(), round());
    (doc, o)
}

fn ids(doc: &Document, o: ObjectId) -> Vec<BlendId> {
    doc.object(o)
        .unwrap()
        .blend_records()
        .keys()
        .copied()
        .collect()
}

fn edges_of(doc: &Document, o: ObjectId, id: BlendId) -> Vec<Seg> {
    doc.object(o).unwrap().blend_records()[&id]
        .spec
        .edges
        .clone()
}

fn pick_of(doc: &Document, o: ObjectId, id: BlendId) -> Option<StoredPick> {
    doc.object(o).unwrap().blend_records()[&id]
        .spec
        .pick
        .clone()
}

/// Sets record `id`'s pick, as a blend command will.
fn set_pick(doc: &mut Document, o: ObjectId, id: BlendId, pick: Option<StoredPick>) {
    let rec = doc.objects.get_mut(o).unwrap();
    let mut records = rec.object.blend_records().clone();
    records.get_mut(&id).unwrap().spec.pick = pick;
    rec.object.set_blend_records(records);
}

fn manifest(bytes: &[u8]) -> Value {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("manifest.json").unwrap(), &mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn picks_key(bytes: &[u8]) -> Option<Value> {
    manifest(bytes)["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|o| o.get("blend_picks").cloned())
}

fn exact(segs: Vec<Seg>) -> StoredPick {
    StoredPick {
        follow: Vec::new(),
        exact: segs,
    }
}

fn follow(segs: Vec<Seg>) -> StoredPick {
    StoredPick {
        follow: segs,
        exact: Vec::new(),
    }
}

fn seg_json(s: &Seg) -> Value {
    serde_json::json!([[s.0.x, s.0.y, s.0.z], [s.1.x, s.1.y, s.1.z]])
}

/// The file says what a file with picks says, and nothing else is new.
fn assert_declares(bytes: &[u8], features: &[&str]) {
    let m = manifest(bytes);
    assert_eq!(m["format_version"], 34);
    assert_eq!(m["needs_hew"], "1.5.1");
    let names: Vec<&str> = m["features"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(names, features);
    assert_eq!(
        m["features"]["blend-picks"],
        serde_json::json!({ "since": "1.6.0", "rule": "tied", "claims": ["objects.blend_picks"] })
    );
}

#[test]
fn no_pick_writes_nothing_new() {
    let (doc, _) = two_rounds();
    let bytes = doc.save();
    assert_eq!(manifest(&bytes)["format_version"], 33);
    assert_eq!(picks_key(&bytes), None);
}

#[test]
fn an_exact_pick_is_written_and_read_back_bit_for_bit() {
    let (mut doc, o) = two_rounds();
    let id = ids(&doc, o)[0];
    // Ends that are not short decimals, reversed, to see they round-trip.
    let e = edges_of(&doc, o, id)[0];
    let odd = (
        e.1 + Vec3::new(1.0 / 3.0e7, 0.0, 0.0),
        e.0 + Vec3::new(0.0, -2.0 / 7.0e8, 0.0),
    );
    let pick = exact(vec![odd]);
    set_pick(&mut doc, o, id, Some(pick.clone()));
    let bytes = doc.save();
    assert_declares(&bytes, &["blend-picks"]);
    assert_eq!(
        picks_key(&bytes).unwrap(),
        serde_json::json!([{ "id": id.0, "x": [seg_json(&odd)] }])
    );

    let (loaded, report) = Document::load_with_report(&bytes).unwrap();
    assert!(
        report.features.is_empty() && report.leftovers.is_empty(),
        "{report:?}"
    );
    assert!(loaded.carry().is_empty(), "the records own the picks");
    assert_eq!(pick_of(&loaded, o, id), Some(pick));
    for other in ids(&loaded, o).into_iter().filter(|&i| i != id) {
        assert_eq!(pick_of(&loaded, o, other), None);
    }
    assert_eq!(loaded.save(), bytes, "a loaded file saves the same bytes");
}

#[test]
fn a_redundant_pick_is_not_written() {
    let (plain, o) = two_rounds();
    let plain_bytes = plain.save();
    let (mut doc, _) = two_rounds();
    for id in ids(&doc, o) {
        let e = edges_of(&doc, o, id);
        // Reversed ends, a repeat and a nudge inside the point tolerance.
        let mut segs: Vec<Seg> = e.iter().map(|s| (s.1, s.0)).collect();
        segs.push(e[0]);
        segs[0].0 = segs[0].0 + Vec3::new(crate::tol::POINT_MERGE * 0.5, 0.0, 0.0);
        set_pick(&mut doc, o, id, Some(follow(segs)));
    }
    let bytes = doc.save();
    assert_eq!(picks_key(&bytes), None);
    assert_eq!(manifest(&bytes)["format_version"], 33);
    let blank = |b: &[u8]| {
        let mut m = manifest(b);
        m["app_version"] = Value::Null;
        m["document_id"] = Value::Null;
        m
    };
    assert_eq!(blank(&bytes), blank(&plain_bytes));
}

#[test]
fn a_following_pick_that_differs_from_the_edges_is_written() {
    let (mut doc, o) = two_rounds();
    let id = ids(&doc, o)[0];
    let e = edges_of(&doc, o, id)[0];
    let shorter = (e.0, e.0 + (e.1 - e.0) * 0.5);
    set_pick(&mut doc, o, id, Some(follow(vec![shorter])));
    let bytes = doc.save();
    assert_declares(&bytes, &["blend-picks"]);
    assert_eq!(
        picks_key(&bytes).unwrap(),
        serde_json::json!([{ "id": id.0, "f": [seg_json(&shorter)] }])
    );
    let loaded = Document::load(&bytes).unwrap();
    assert_eq!(pick_of(&loaded, o, id), Some(follow(vec![shorter])));
}

#[test]
fn both_lists_and_two_records_are_written_in_ascending_id() {
    let (mut doc, o) = two_rounds();
    let all = ids(&doc, o);
    let mut picks = Vec::new();
    for &id in all.iter().rev() {
        let e = edges_of(&doc, o, id)[0];
        let p = StoredPick {
            follow: vec![e],
            exact: vec![(e.1, e.0)],
        };
        set_pick(&mut doc, o, id, Some(p.clone()));
        picks.push((id, p));
    }
    let bytes = doc.save();
    assert_declares(&bytes, &["blend-picks"]);
    let got = picks_key(&bytes).unwrap();
    let got_ids: Vec<u64> = got
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    let want: Vec<u64> = all.iter().map(|i| u64::from(i.0)).collect();
    assert_eq!(got_ids, want);
    for e in got.as_array().unwrap() {
        let keys: Vec<&String> = e.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["f", "id", "x"]);
    }
    let loaded = Document::load(&bytes).unwrap();
    for (id, p) in picks {
        assert_eq!(pick_of(&loaded, o, id), Some(p));
    }
}

#[test]
fn a_pick_with_no_segment_or_a_non_finite_point_is_not_written() {
    let (mut doc, o) = two_rounds();
    let all = ids(&doc, o);
    set_pick(&mut doc, o, all[0], Some(follow(Vec::new())));
    let e = edges_of(&doc, o, all[1])[0];
    set_pick(
        &mut doc,
        o,
        all[1],
        Some(exact(vec![(e.0, Point3::new(f64::NAN, 0.0, 0.0))])),
    );
    let bytes = doc.save();
    assert_eq!(picks_key(&bytes), None);
    assert_eq!(manifest(&bytes)["format_version"], 33);
}

/// The record of a blend no face carries is not written, and neither is
/// its pick.
#[test]
fn only_a_record_a_face_carries_writes_its_pick() {
    let (mut doc, o) = two_rounds();
    let id = ids(&doc, o)[0];
    let e = edges_of(&doc, o, id)[0];
    set_pick(&mut doc, o, id, Some(exact(vec![e])));
    {
        let rec = doc.objects.get_mut(o).unwrap();
        let mut records = rec.object.blend_records().clone();
        let r = records[&id].clone();
        records.insert(BlendId(999), r);
        rec.object.set_blend_records(records);
    }
    let got = picks_key(&doc.save()).unwrap();
    assert_eq!(got.as_array().unwrap().len(), 1, "{got}");
    assert_eq!(got[0]["id"].as_u64(), Some(u64::from(id.0)));
}

/// Beside an uneven chamfer's sides, both features, in ascending name
/// order, and both keys after the baseline keys in ascending order.
#[test]
fn picks_beside_sides_write_both_features() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    blend(
        &mut doc,
        o,
        front_top(),
        BlendProfile::Chamfer {
            setback_a: 0.05,
            setback_b: 0.1,
        },
    );
    let id = ids(&doc, o)[0];
    let e = edges_of(&doc, o, id)[0];
    set_pick(&mut doc, o, id, Some(exact(vec![e])));
    let bytes = doc.save();
    assert_declares(&bytes, &["blend-picks", "blend-sides"]);
    let text = {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes[..])).unwrap();
        let mut t = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("manifest.json").unwrap(), &mut t).unwrap();
        t
    };
    let (p, s) = (
        text.find("\"blend_picks\"").unwrap(),
        text.find("\"blend_sides\"").unwrap(),
    );
    assert!(p < s);
    let loaded = Document::load(&bytes).unwrap();
    assert_eq!(pick_of(&loaded, o, id), Some(exact(vec![e])));
    assert!(
        loaded.object(o).unwrap().blend_records()[&id]
            .spec
            .sides
            .is_some()
    );
    assert_eq!(loaded.save(), bytes);
}

/// A pick on an object inside a component definition is written and read
/// like one at the top level.
#[test]
fn a_pick_inside_a_component_round_trips() {
    let (mut doc, o) = two_rounds();
    let id = ids(&doc, o)[0];
    let e = edges_of(&doc, o, id)[0];
    set_pick(&mut doc, o, id, Some(exact(vec![e])));
    doc.make_component(&[NodeId::Object(o)]).unwrap();
    let bytes = doc.save();
    assert_declares(&bytes, &["blend-picks"]);
    let loaded = Document::load(&bytes).unwrap();
    let found: Vec<StoredPick> = loaded
        .objects
        .iter()
        .flat_map(|(_, r)| r.object.blend_records().values())
        .filter_map(|r| r.spec.pick.clone())
        .collect();
    assert_eq!(found, [exact(vec![e])]);
    assert_eq!(loaded.save(), bytes);
}

/// `bytes` with `objects[0].blend_picks` set to `value` and the feature
/// declared.
fn with_picks(bytes: &[u8], value: Value) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut data).unwrap();
        if name == "manifest.json" {
            let mut m: Value = serde_json::from_slice(&data).unwrap();
            m["objects"][0]["blend_picks"] = value.clone();
            m["format_version"] = serde_json::json!(34);
            m["needs_hew"] = serde_json::json!("1.5.1");
            m["features"] = serde_json::json!({ "blend-picks": {
                "since": "1.6.0", "rule": "tied", "claims": ["objects.blend_picks"] } });
            data = serde_json::to_vec_pretty(&m).unwrap();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut out, &data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// Every malformed shape is a leftover, and no record takes a pick from
/// it; the well formed item beside them is adopted.
#[test]
fn a_malformed_item_is_a_leftover_and_no_record_takes_it() {
    let (doc, o) = two_rounds();
    let bytes = doc.save();
    let all = ids(&doc, o);
    let seg = seg_json(&edges_of(&doc, o, all[0])[0]);
    let good = serde_json::json!([{ "id": all[0].0, "x": [seg.clone()] }]);
    let loaded = Document::load(&with_picks(&bytes, good)).unwrap();
    assert!(loaded.newer_data().leftovers.is_empty());
    assert!(pick_of(&loaded, o, all[0]).is_some());

    let p = serde_json::json!([0.0, 0.0, 0.0]);
    for (what, bad) in [
        ("not an array", serde_json::json!({ "id": 1 })),
        ("no id", serde_json::json!([{ "x": [seg.clone()] }])),
        ("neither list", serde_json::json!([{ "id": all[0].0 }])),
        (
            "an unknown key",
            serde_json::json!([{ "id": all[0].0, "x": [seg.clone()], "q": 1 }]),
        ),
        (
            "an empty x",
            serde_json::json!([{ "id": all[0].0, "x": [] }]),
        ),
        (
            "an empty f beside x",
            serde_json::json!([{ "id": all[0].0, "f": [], "x": [seg.clone()] }]),
        ),
        (
            "a short segment",
            serde_json::json!([{ "id": all[0].0, "x": [[p.clone()]] }]),
        ),
        (
            "a short point",
            serde_json::json!([{ "id": all[0].0, "x": [[p.clone(), [0.0, 0.0]]] }]),
        ),
        (
            "a string coordinate",
            serde_json::json!([{ "id": all[0].0, "x": [[p.clone(), ["0", 0, 0]]] }]),
        ),
        (
            "an unknown record",
            serde_json::json!([{ "id": 999, "x": [seg.clone()] }]),
        ),
        (
            "descending ids",
            serde_json::json!([
                { "id": all[1].0, "x": [seg.clone()] },
                { "id": all[0].0, "x": [seg.clone()] }
            ]),
        ),
        (
            "a repeated id",
            serde_json::json!([
                { "id": all[0].0, "x": [seg.clone()] },
                { "id": all[0].0, "x": [seg.clone()] }
            ]),
        ),
        (
            "a negative id",
            serde_json::json!([{ "id": -1, "x": [seg.clone()] }]),
        ),
    ] {
        let file = with_picks(&bytes, bad.clone());
        let (loaded, report) =
            Document::load_with_report(&file).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(report.leftovers.len(), 1, "{what}: {report:?}");
        assert_eq!(report.leftovers[0].feature, "blend-picks", "{what}");
        for id in &all {
            assert_eq!(pick_of(&loaded, o, *id), None, "{what}");
        }
        assert_eq!(
            picks_key(&loaded.save()),
            Some(bad),
            "{what}: kept until discarded"
        );
    }
}

/// A leftover gives way to the picks this build holds for the same object.
#[test]
fn own_picks_replace_a_leftover() {
    let (doc, o) = two_rounds();
    let all = ids(&doc, o);
    let bad = serde_json::json!([{ "id": 999, "x": [] }]);
    let mut loaded = Document::load(&with_picks(&doc.save(), bad)).unwrap();
    assert_eq!(loaded.newer_data().leftovers.len(), 1);
    let e = edges_of(&loaded, o, all[1])[0];
    set_pick(&mut loaded, o, all[1], Some(exact(vec![e])));
    let saved = loaded.save();
    assert_eq!(
        picks_key(&saved).unwrap(),
        serde_json::json!([{ "id": all[1].0, "x": [seg_json(&e)] }])
    );
    assert_declares(&saved, &["blend-picks"]);
}

/// A load that reads the feature as unknown carries the key untouched and
/// gives no record a pick.
#[cfg(feature = "format-probe")]
#[test]
fn a_masked_load_carries_the_key() {
    let (mut doc, o) = two_rounds();
    let id = ids(&doc, o)[0];
    let e = edges_of(&doc, o, id)[0];
    set_pick(&mut doc, o, id, Some(exact(vec![e])));
    let bytes = doc.save();
    let masked = Document::load_masked(&bytes, &["blend-picks"]).unwrap();
    assert_eq!(pick_of(&masked, o, id), None);
    assert_eq!(masked.newer_data().features.len(), 1);
    assert_eq!(masked.save(), bytes);
}
