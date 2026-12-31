//! Executable specs for the sides a saved blend record keeps: a profile
//! that is not its own mirror image records, for each of its edges, which
//! of the two faces takes the profile's first side, so that a reopened
//! document answers as the live one does.
//!
//! In the file this is `objects[].blend_sides`, the feature `blend-sides`:
//! an array in ascending record id of `{ "id", "a" }`, where `a` holds one
//! 0 or 1 per entry of that record's `spec.edges`; 1 when side A is the
//! face whose boundary runs the edge from the entry's first point to its
//! second, 0 when it is the other face.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! millimeters unless said otherwise.

use crate::blend_history_intact_specs::*;
use crate::common;

use common::format_scan::{self as raw, Scan, scan};
use kernel::carry::CarryRule;
use kernel::{
    BlendId, BlendKind, BlendProfile, BlendSpec, CornerStyle, Document, ObjectId, Point3,
    Transform, Vec3,
};
use serde_json::{Value, json};

const FEATURE: &str = "blend-sides";
const KEY: &str = "blend_sides";
const SINCE: &str = "1.6.0";

// ─────────────────────────────────────────────────────────────── the box

/// The middle of each of the box's twelve edges.
pub(crate) fn box_edges() -> [Point3; 12] {
    [
        // The top, then the bottom: front, right, back, left.
        mm(50.0, 0.0, 40.0),
        mm(100.0, 30.0, 40.0),
        mm(50.0, 60.0, 40.0),
        mm(0.0, 30.0, 40.0),
        mm(50.0, 0.0, 0.0),
        mm(100.0, 30.0, 0.0),
        mm(50.0, 60.0, 0.0),
        mm(0.0, 30.0, 0.0),
        // The uprights.
        mm(0.0, 0.0, 20.0),
        mm(100.0, 0.0, 20.0),
        mm(100.0, 60.0, 20.0),
        mm(0.0, 60.0, 20.0),
    ]
}

/// The outward normals of the two box faces beside the edge whose middle is
/// `at`.
pub(crate) fn faces_beside(at: Point3) -> [Vec3; 2] {
    let mut out = Vec::new();
    for (x, lo, hi, axis) in [
        (at.x, 0.0, 100.0 * MM, Vec3::new(1.0, 0.0, 0.0)),
        (at.y, 0.0, 60.0 * MM, Vec3::new(0.0, 1.0, 0.0)),
        (at.z, 0.0, 40.0 * MM, Vec3::new(0.0, 0.0, 1.0)),
    ] {
        if (x - lo).abs() < 1e-12 {
            out.push(axis * -1.0);
        } else if (x - hi).abs() < 1e-12 {
            out.push(axis);
        }
    }
    [out[0], out[1]]
}

/// The two ends of the box edge whose middle is `at`.
fn ends(at: Point3) -> [Point3; 2] {
    let (doc, o) = drawn_box();
    let obj = doc.object(o).unwrap();
    let (p, q) = obj.edge_endpoints(edge_through(obj, at)).unwrap();
    [p, q]
}

fn unconnected(a: Point3, b: Point3) -> bool {
    ends(a)
        .iter()
        .all(|p| ends(b).iter().all(|q| (*p - *q).length() > 1e-9))
}

/// One Fillet command on the edges whose middles are `at`, side A on the
/// face facing `primary` beside the first.
pub(crate) fn blend_edges_at(
    doc: &mut Document,
    o: ObjectId,
    at: &[Point3],
    propagate: bool,
    profile: BlendProfile,
    primary: Vec3,
) -> Result<BlendId, kernel::DocumentError> {
    let obj = doc.object(o).unwrap();
    let first = edge_through(obj, at[0]);
    let (f, g) = obj.edge_faces_for_test(first).unwrap();
    let primary = [f, g]
        .into_iter()
        .find(|&f| obj.faces()[f].plane.normal().approx_eq(primary, 1e-9))
        .expect("a face beside the first edge facing that way");
    let mut edges = Vec::new();
    for &p in at {
        for e in obj.picked_edge(edge_through(obj, p), propagate) {
            if !edges.contains(&e) {
                edges.push(e);
            }
        }
    }
    let spec = BlendSpec {
        pick: None,
        edges,
        profile,
        primary: Some(primary),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    let (report, _) = doc.blend_edges(o, &spec)?;
    // A command that re-solves a corner reports the blends it made again
    // too: the chamfer's own id is the one wanted.
    let listed = rows(doc, o);
    Ok(report
        .blends
        .into_iter()
        .find(|&id| {
            listed
                .iter()
                .any(|r| r.id == id && r.kind == BlendKind::Chamfer)
        })
        .expect("the command reports its chamfer"))
}

fn single_uneven(at: Point3, primary: Vec3) -> (Document, ObjectId, BlendId) {
    let (mut doc, o) = drawn_box();
    let id = blend_edges_at(&mut doc, o, &[at], false, chamfer(1.0, 2.0), primary)
        .unwrap_or_else(|e| panic!("{at:?}: {e:?}"));
    (doc, o, id)
}

// ─────────────────────────────────────────────────────────── the manifest

pub(crate) fn manifest(bytes: &[u8]) -> Value {
    let zip = raw::read_zip(bytes).unwrap();
    let (_, text) = zip.iter().find(|(n, _)| n == "manifest.json").unwrap();
    serde_json::from_slice(text).unwrap()
}

fn with_manifest(bytes: &[u8], patch: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut zip = raw::read_zip(bytes).unwrap();
    let entry = zip.iter_mut().find(|(n, _)| n == "manifest.json").unwrap();
    let mut m: Value = serde_json::from_slice(&entry.1).unwrap();
    patch(&mut m);
    entry.1 = serde_json::to_vec_pretty(&m).unwrap();
    raw::write_zip(&zip)
}

/// `objects[0].blend_sides` as (id, sides).
fn sides(bytes: &[u8]) -> Vec<(u64, Vec<u64>)> {
    let m = manifest(bytes);
    let items = m["objects"][0][KEY]
        .as_array()
        .unwrap_or_else(|| panic!("no objects[0].{KEY}: {}", m["objects"][0]));
    items
        .iter()
        .map(|i| {
            (
                i["id"].as_u64().unwrap(),
                i["a"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_u64().unwrap())
                    .collect(),
            )
        })
        .collect()
}

/// The segments of record `id` of `objects[0]`, in the file's order.
pub(crate) fn record_edges(bytes: &[u8], id: u64) -> Vec<[Point3; 2]> {
    let m = manifest(bytes);
    let rec = m["objects"][0]["blends"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_u64() == Some(id))
        .unwrap_or_else(|| panic!("no record {id}"));
    let point = |v: &Value| {
        Point3::new(
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        )
    };
    rec["spec"]["edges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| [point(&s[0]), point(&s[1])])
        .collect()
}

fn assert_no_sides(s: &Scan) {
    assert!(
        s.entries
            .iter()
            .all(|e| e.post_keys.iter().all(|k| k != KEY)),
        "{:?}",
        s.entries
    );
    assert!(!s.feature_names().contains(&FEATURE), "{:?}", s.features);
}

/// `bytes` declares what a file with sides declares.
fn assert_declares_sides(bytes: &[u8]) {
    let s = scan(bytes).unwrap();
    assert_eq!(s.container, 34, "container");
    assert_eq!(s.needs_hew.as_deref(), Some("1.5.1"));
    assert_eq!(s.feature_names(), [FEATURE]);
    let decl: Value = serde_json::from_str(&s.features[0].1).unwrap();
    assert_eq!(decl["since"], SINCE, "{decl}");
    assert_eq!(decl["rule"], "tied", "{decl}");
    assert_eq!(decl["claims"], json!(["objects.blend_sides"]), "{decl}");
    assert!(
        decl.get("approx").is_none_or(|a| a == &json!(false)),
        "{decl}"
    );
    assert_eq!(s.geometry_version, Some(11), "geometry");
    assert!(
        s.entries
            .iter()
            .any(|e| e.array == "objects" && e.post_keys == [KEY]),
        "{:?}",
        s.entries
    );
}

/// The zip entries, with the writing release's version and the document's
/// own id blanked: what two writers of one history agree on.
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

fn golden(dir: &str, name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests/golden")
    .join(dir)
    .join(name)
}

pub(crate) fn read_golden(dir: &str, name: &str) -> Vec<u8> {
    let path = golden(dir, name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// What differs between `a` and `b` as solids and blend lists.
fn difference(a: &Document, b: &Document, o: ObjectId) -> Option<String> {
    if !same(a.object(o).unwrap(), b.object(o).unwrap()) {
        return Some(format!(
            "solids differ: {} mm^3 and {} mm^3",
            volume(a, o),
            volume(b, o)
        ));
    }
    if rows(a, o) != rows(b, o) {
        return Some(format!(
            "rows differ: {:?} and {:?}",
            rows(a, o),
            rows(b, o)
        ));
    }
    None
}

// ──────────────────────────────────────────────── two edges in one command

const RESIZED: (f64, f64) = (1.5, 3.0);

/// An uneven chamfer on the two unconnected edges `at`, one command: the
/// same solid and rows live, reopened, and after a resize in each. The
/// resize gives what asking for the new size at once gives.
fn two_edges_fault(at: [Point3; 2], primary: Vec3) -> Option<String> {
    let build = |a: f64, b: f64| {
        let (mut doc, o) = drawn_box();
        blend_edges_at(&mut doc, o, &at, false, chamfer(a, b), primary).map(|id| (doc, o, id))
    };
    let (doc, o, id) = match build(1.0, 2.0) {
        Ok(x) => x,
        Err(e) => return Some(format!("building: {e:?}")),
    };
    let listed = rows(&doc, o);
    if listed.len() != 1 || !listed[0].intact {
        return Some(format!("built: {listed:?}"));
    }
    let again = reopened(&doc);
    if let Some(d) = difference(&doc, &again, o) {
        return Some(format!("reopened: {d}"));
    }
    let (asked, p, _) = build(RESIZED.0, RESIZED.1).expect("the resized size builds at once");
    let mut resized = Vec::new();
    for (what, mut d) in [("live", doc), ("reopened", again)] {
        if let Err(e) = d.resize_blend(o, id, &chamfer(RESIZED.0, RESIZED.1)) {
            return Some(format!("resizing {what}: {e:?}"));
        }
        if !all_intact(&d, o) {
            return Some(format!("resized {what}: {:?}", rows(&d, o)));
        }
        if !same(d.object(o).unwrap(), asked.object(p).unwrap()) {
            return Some(format!(
                "resized {what}: {} mm^3, asked at once {} mm^3",
                volume(&d, o),
                volume(&asked, p)
            ));
        }
        if let Some(f) = difference(&d, &reopened(&d), o) {
            return Some(format!("resized {what}, then reopened: {f}"));
        }
        resized.push(d);
    }
    difference(&resized[0], &resized[1], o).map(|d| format!("resized live and reopened: {d}"))
}

fn assert_two_edges(a: Point3, b: Point3) {
    assert!(unconnected(a, b));
    let mut failures = Vec::new();
    for primary in faces_beside(a) {
        if let Some(f) = two_edges_fault([a, b], primary) {
            failures.push(format!("side A facing {primary:?}: {f}"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn an_uneven_chamfer_on_two_top_edges_apart_reads_the_same_after_reopening() {
    assert_two_edges(mm(50.0, 0.0, 40.0), mm(50.0, 60.0, 40.0));
}

#[test]
fn an_uneven_chamfer_on_a_top_edge_and_an_upright_apart_reads_the_same_after_reopening() {
    assert_two_edges(mm(50.0, 0.0, 40.0), mm(100.0, 60.0, 20.0));
}

#[test]
fn an_uneven_chamfer_on_any_two_unconnected_edges_reads_the_same_after_reopening() {
    let edges = box_edges();
    let mut failures = Vec::new();
    let mut run = 0;
    for (i, &a) in edges.iter().enumerate() {
        for &b in &edges[i + 1..] {
            if !unconnected(a, b) {
                continue;
            }
            for primary in faces_beside(a) {
                run += 1;
                if let Some(f) = two_edges_fault([a, b], primary) {
                    failures.push(format!("{a:?} and {b:?}, side A facing {primary:?}: {f}"));
                }
            }
        }
    }
    assert_eq!(run, 84);
    assert!(
        failures.is_empty(),
        "{} of {run}:\n{}",
        failures.len(),
        failures[..failures.len().min(12)].join("\n")
    );
}

// ─────────────────────────────────────────────────────── what is written

/// Rounds and even chamfers only.
pub(crate) fn mirrored_profiles_only() -> [Cmd; 4] {
    [
        one(mm(100.0, 30.0, 40.0), round(3.0)),
        one(mm(50.0, 60.0, 40.0), chamfer(2.0, 2.0)),
        one(mm(0.0, 60.0, 20.0), round(2.0)),
        along(mm(50.0, 0.0, 0.0), chamfer(5.0, 5.0)),
    ]
}

const PLAIN_DIR: &str = "blend_records_plain_v33";
const PLAIN: &str = "rounds_and_even_chamfers.hew";

/// The fixture was written by the last build before sides were recorded and
/// is never regenerated: only the release version and the document id may
/// differ.
#[test]
fn reference_rounds_and_even_chamfers_save_the_bytes_they_always_did() {
    let (doc, _) = run(&mirrored_profiles_only());
    let bytes = doc.save();
    let s = scan(&bytes).unwrap();
    assert_eq!(s.container, 33);
    assert_eq!(s.needs_hew, None);
    assert!(s.features.is_empty() && s.entries.is_empty() && s.top_post_keys.is_empty());
    let fixture = read_golden(PLAIN_DIR, PLAIN);
    assert_eq!(comparable(&bytes), comparable(&fixture));
    let loaded = Document::load(&fixture).unwrap();
    assert_eq!(comparable(&loaded.save()), comparable(&fixture));
}

#[test]
fn reference_an_older_file_saved_untouched_keeps_its_bytes() {
    for name in [
        "chamfer_and_two_rounds.hew",
        "three_chamfers.hew",
        "turned_chamfer_and_two_rounds.hew",
        "two_chamfers_and_a_round.hew",
    ] {
        let bytes = fixture(name);
        let saved = Document::load(&bytes).unwrap().save();
        assert_no_sides(&scan(&saved).unwrap());
        assert_eq!(declared_version(&saved), 33, "{name}");
        assert_eq!(comparable(&saved), comparable(&bytes), "{name}");
    }
}

#[test]
fn an_older_record_gains_sides_when_it_is_captured_again() {
    let mut doc = Document::load(&fixture("three_chamfers.hew")).unwrap();
    let o = doc.visible_object_ids()[0];
    // The second command's 8 by 16 chamfer.
    let id = ids(&doc, o)[1];
    doc.resize_blend(o, id, &chamfer(6.0, 12.0)).unwrap();
    let bytes = doc.save();
    assert_declares_sides(&bytes);
    assert!(
        sides(&bytes).iter().any(|(i, _)| *i == u64::from(id.0)),
        "{:?}",
        sides(&bytes)
    );
    assert_eq!(rows(&reopened(&doc), o), rows(&doc, o));
}

#[test]
fn an_uneven_chamfer_saves_at_34_and_loads_back_the_same_state() {
    let (doc, o, _) = single_uneven(mm(50.0, 60.0, 40.0), top());
    let bytes = doc.save();
    assert_declares_sides(&bytes);
    assert_eq!(bytes, doc.save(), "saving is deterministic");
    let (mut loaded, report) = Document::load_with_report(&bytes).unwrap();
    assert!(
        report.features.is_empty() && report.leftovers.is_empty(),
        "{report:?}"
    );
    assert_eq!(loaded.state_hash(), doc.state_hash());
    assert_eq!(loaded.save(), bytes, "a loaded file saves the same bytes");
    assert_eq!(rows(&loaded, o), rows(&doc, o));
    // Removed, the sides go with the record; undone, they are back.
    let id = ids(&loaded, o)[0];
    loaded.remove_blend(o, id).unwrap();
    let gone = loaded.save();
    assert_no_sides(&scan(&gone).unwrap());
    assert_eq!(declared_version(&gone), 33);
    loaded.undo().unwrap();
    assert_eq!(loaded.save(), bytes);
}

/// Side A for each of the twelve edges and each face beside it, as the file
/// says it: 1 when that face's boundary runs the recorded segment from its
/// first point to its second. A face's boundary runs counterclockwise seen
/// from outside, so the face lies to the left of its own direction.
#[test]
fn each_recorded_side_names_the_face_by_its_winding() {
    let center = mm(50.0, 30.0, 20.0);
    let half = [50.0 * MM, 30.0 * MM, 20.0 * MM];
    let mut failures = Vec::new();
    for at in box_edges() {
        for n in faces_beside(at) {
            let (doc, _, id) = single_uneven(at, n);
            let bytes = doc.save();
            let segments = record_edges(&bytes, u64::from(id.0));
            assert_eq!(segments.len(), 1);
            let [p, q] = segments[0];
            let middle = center + Vec3::new(n.x * half[0], n.y * half[1], n.z * half[2]);
            let runs_it = n.cross(q - p).dot(middle - p) > 0.0;
            let want = vec![(u64::from(id.0), vec![u64::from(runs_it)])];
            if scan(&bytes).unwrap().container != 34 {
                failures.push(format!("{at:?} {n:?}: not saved with sides"));
            } else if sides(&bytes) != want {
                failures.push(format!("{at:?} {n:?}: {:?}, wants {want:?}", sides(&bytes)));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// Two uneven chamfers and a round: an entry for each chamfer in ascending
/// id, one side per recorded edge, and none for the round.
#[test]
fn only_records_with_two_distinct_sides_are_listed_in_ascending_id() {
    let (doc, o) = run(&a_round_and_two_uneven_chamfers());
    assert_all_intact(&doc, o, 3, "built");
    let bytes = doc.save();
    assert_declares_sides(&bytes);
    let got = sides(&bytes);
    let want: Vec<u64> = rows(&doc, o)
        .iter()
        .filter(|r| r.kind == BlendKind::Chamfer)
        .map(|r| u64::from(r.id.0))
        .collect();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), want, "{got:?}");
    assert_eq!(want.len(), 2);
    assert!(want.windows(2).all(|w| w[0] < w[1]));
    for (id, a) in &got {
        assert_eq!(a.len(), record_edges(&bytes, *id).len(), "record {id}");
        assert!(a.iter().all(|&v| v <= 1), "record {id}: {a:?}");
    }
}

/// Turning and moving an object keeps each side on its face.
#[test]
fn a_turned_object_keeps_its_sides_through_a_reload() {
    for cmds in [
        chamfer_and_two_rounds(top()),
        chamfer_and_two_rounds(Vec3::new(0.0, 1.0, 0.0)),
        a_round_and_two_uneven_chamfers(),
    ] {
        let (mut doc, o) = run(&cmds);
        let t = Transform::rotation(Vec3::new(1.0, 1.0, 1.0), 2.0)
            .unwrap()
            .then(&Transform::translation(Vec3::new(0.3, -0.2, 0.1)));
        doc.transform_object(o, &t).unwrap();
        assert_all_intact(&doc, o, 3, "turned");
        let bytes = doc.save();
        assert_declares_sides(&bytes);
        let again = Document::load(&bytes).unwrap();
        assert_eq!(difference(&doc, &again, o), None);
        for id in ids(&doc, o) {
            let (mut a, mut b) = (doc.clone(), again.clone());
            let x = a
                .remove_blend(o, id)
                .map(|_| ())
                .map_err(|e| format!("{e:?}"));
            let y = b
                .remove_blend(o, id)
                .map(|_| ())
                .map_err(|e| format!("{e:?}"));
            assert_eq!(x, y, "removing {id:?}");
            assert_eq!(difference(&a, &b, o), None, "removing {id:?}");
        }
    }
}

// ───────────────────────────────────────────────────────────── the registry

#[test]
fn the_registry_has_blend_sides() {
    let d = kernel::carry::known_feature(FEATURE).expect("blend-sides is registered");
    assert_eq!(d.since, SINCE);
    assert_eq!(d.rule, CarryRule::Tied);
    assert!(!d.approx);
    assert_eq!(d.claims, ["objects.blend_sides"]);
    assert!(d.validate.is_some(), "the items are checked at load");
    assert!(!d.label_key.is_empty());
}

/// Read as a build without the feature reads it: carried untouched, and
/// dropped once the object is edited.
#[test]
fn a_build_without_blend_sides_writes_it_back_until_the_object_changes() {
    let (doc, o) = run(&chamfer_and_two_rounds(top()));
    let bytes = doc.save();
    assert_declares_sides(&bytes);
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
    assert_no_sides(&scan(&edited).unwrap());
    Document::load(&edited).expect("the edited file loads");
}

// ───────────────────────────────────────────────────────────── bad items

/// A round and two uneven chamfers, with their record ids.
fn bad_item_base() -> (Document, ObjectId, Vec<u8>, u64, [u64; 2]) {
    let (doc, o) = run(&a_round_and_two_uneven_chamfers());
    assert_all_intact(&doc, o, 3, "built");
    let listed = rows(&doc, o);
    let of = |kind| {
        listed
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| u64::from(r.id.0))
            .collect::<Vec<_>>()
    };
    let round = of(BlendKind::Fillet)[0];
    let c = of(BlendKind::Chamfer);
    let bytes = doc.save();
    (doc, o, bytes, round, [c[0], c[1]])
}

/// `bytes` as a file written without sides.
fn stripped(bytes: &[u8]) -> Vec<u8> {
    with_manifest(bytes, |m| {
        for o in m["objects"].as_array_mut().unwrap() {
            o.as_object_mut().unwrap().remove(KEY);
        }
        let top = m.as_object_mut().unwrap();
        top.remove("features");
        top.remove("needs_hew");
        top.insert("format_version".into(), json!(33));
    })
}

/// `bytes` with `objects[0].blend_sides` set to `value`.
pub(crate) fn with_sides(bytes: &[u8], value: Value) -> Vec<u8> {
    with_manifest(&stripped(bytes), |m| {
        m["objects"][0][KEY] = value;
        m["format_version"] = json!(34);
        m["needs_hew"] = json!("1.5.1");
        m["features"] = json!({
            FEATURE: { "since": SINCE, "rule": "tied", "claims": ["objects.blend_sides"] }
        });
    })
}

/// A valid item of the base file: an entry for each chamfer, as saved.
pub(crate) fn good_item(bytes: &[u8]) -> Value {
    manifest(bytes)["objects"][0][KEY].clone()
}

/// The file with `value` loads, lists a leftover, keeps the item, and reads
/// as the same file without the key.
fn assert_is_a_leftover(what: &str, bytes: &[u8], o: ObjectId, value: Value) {
    let bad = with_sides(bytes, value.clone());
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
    let without = Document::load(&stripped(bytes)).unwrap();
    assert_eq!(difference(&without, &loaded, o), None, "{what}");
    for id in ids(&without, o) {
        let (mut a, mut b) = (without.clone(), loaded.clone());
        let x = a
            .remove_blend(o, id)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"));
        let y = b
            .remove_blend(o, id)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"));
        assert_eq!(x, y, "{what}: removing {id:?}");
        assert_eq!(difference(&a, &b, o), None, "{what}: removing {id:?}");
    }
    assert_eq!(loaded.discard_leftovers(), 1, "{what}");
    let cleaned = loaded.save();
    assert_no_sides(&scan(&cleaned).unwrap());
    Document::load(&cleaned).unwrap();
}

#[test]
fn the_saved_item_is_not_a_leftover() {
    let (doc, o, bytes, ..) = bad_item_base();
    assert_declares_sides(&bytes);
    let (loaded, report) =
        Document::load_with_report(&with_sides(&bytes, good_item(&bytes))).unwrap();
    assert!(report.leftovers.is_empty(), "{report:?}");
    assert!(report.features.is_empty(), "{report:?}");
    assert_eq!(difference(&doc, &loaded, o), None);
}

#[test]
fn a_side_other_than_0_or_1_is_a_leftover() {
    let (_, o, bytes, ..) = bad_item_base();
    let mut v = good_item(&bytes);
    v[0]["a"][0] = json!(2);
    assert_is_a_leftover("a side of 2", &bytes, o, v);
}

#[test]
fn a_side_list_of_the_wrong_length_is_a_leftover() {
    let (_, o, bytes, ..) = bad_item_base();
    let mut long = good_item(&bytes);
    long[0]["a"].as_array_mut().unwrap().push(json!(0));
    assert_is_a_leftover("one side too many", &bytes, o, long);
    let mut short = good_item(&bytes);
    short[0]["a"].as_array_mut().unwrap().pop();
    assert_is_a_leftover("one side too few", &bytes, o, short);
}

#[test]
fn an_id_that_names_no_record_is_a_leftover() {
    let (_, o, bytes, ..) = bad_item_base();
    let mut v = good_item(&bytes);
    let last = v.as_array().unwrap().len() - 1;
    v[last]["id"] = json!(99);
    assert_is_a_leftover("an unknown id", &bytes, o, v);
}

#[test]
fn an_id_that_names_a_record_without_sides_is_a_leftover() {
    let (_, o, bytes, round, _) = bad_item_base();
    let mut v = good_item(&bytes);
    let n = record_edges(&bytes, round).len();
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": round, "a": vec![1; n] }));
    v.as_array_mut()
        .unwrap()
        .sort_by_key(|e| e["id"].as_u64().unwrap());
    assert_is_a_leftover("a round's id", &bytes, o, v);
}

#[test]
fn ids_that_do_not_ascend_are_a_leftover() {
    let (_, o, bytes, _, chamfers) = bad_item_base();
    let good = good_item(&bytes);
    assert_eq!(good.as_array().unwrap().len(), chamfers.len());
    let reversed = json!([good[1], good[0]]);
    assert_is_a_leftover("descending ids", &bytes, o, reversed);
    let repeated = json!([good[0], good[0], good[1]]);
    assert_is_a_leftover("a repeated id", &bytes, o, repeated);
}

/// A chamfer run along the top front edge, round a rounded upright and down
/// the top edge at x = 100: one chain. Its recorded sides turned over on
/// one straight edge disagree, so the record does not fit and the sides are
/// not used: the blend is read from the geometry, Remove gives the solid
/// before it, and no answer is a mirrored solid.
#[test]
fn sides_that_disagree_within_a_chain_make_the_record_not_fit() {
    let (mut doc, o) = run(&[one(mm(100.0, 0.0, 20.0), round(10.0))]);
    let id = blend_edges_at(
        &mut doc,
        o,
        &[mm(50.0, 0.0, 40.0)],
        true,
        chamfer(1.0, 2.0),
        top(),
    )
    .unwrap();
    assert_all_intact(&doc, o, 2, "built");
    let bytes = doc.save();
    assert_declares_sides(&bytes);
    let segments = record_edges(&bytes, u64::from(id.0));
    let side = mm(100.0, 30.0, 40.0);
    let along_x100 = segments
        .iter()
        .position(|&[p, q]| {
            (p.x - side.x).abs() < 1e-9
                && (q.x - side.x).abs() < 1e-9
                && (p.z - side.z).abs() < 1e-9
                && (q.z - side.z).abs() < 1e-9
        })
        .unwrap_or_else(|| panic!("the chain reaches the edge at x = 100: {segments:?}"));
    let mut v = good_item(&bytes);
    let at = v
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["id"].as_u64() == Some(u64::from(id.0)))
        .unwrap();
    let was = v[at]["a"][along_x100].as_u64().unwrap();
    v[at]["a"][along_x100] = json!(1 - was);
    let (loaded, report) = Document::load_with_report(&with_sides(&bytes, v)).unwrap();
    assert!(report.leftovers.is_empty(), "{report:?}");
    assert!(same(doc.object(o).unwrap(), loaded.object(o).unwrap()));

    let mut removed = loaded.clone();
    removed
        .remove_blend(o, id)
        .unwrap_or_else(|e| panic!("removing the chamfer: {e:?}"));
    let (before, b) = run(&[one(mm(100.0, 0.0, 20.0), round(10.0))]);
    assert!(
        same(before.object(b).unwrap(), removed.object(o).unwrap()),
        "{} mm^3, before the blend {}",
        volume(&removed, o),
        volume(&before, b)
    );
    assert_eq!(rows(&removed, o), rows(&before, b));

    // A resize may be refused; one that succeeds is the untouched file's.
    for profile in [chamfer(1.0, 2.0), chamfer(0.75, 1.5)] {
        let (mut got, mut want) = (loaded.clone(), doc.clone());
        want.resize_blend(o, id, &profile)
            .unwrap_or_else(|e| panic!("{profile:?} on the untouched file: {e:?}"));
        if got.resize_blend(o, id, &profile).is_ok() {
            assert!(
                same(want.object(o).unwrap(), got.object(o).unwrap()),
                "resized to {profile:?}: {} mm^3, untouched {}",
                volume(&got, o),
                volume(&want, o)
            );
        }
    }
}

// ──────────────────────────────────────────────────────── the pinned files

const SIDES_DIR: &str = "blend_records_sides";

pub(crate) fn pinned() -> [(&'static str, [Cmd; 3]); 2] {
    [
        ("chamfer_and_two_rounds.hew", chamfer_and_two_rounds(top())),
        ("two_chamfers_and_a_round.hew", two_chamfers_and_a_round()),
    ]
}

/// Writes the files [`pinned_files_with_sides_read_as_the_live_history_does`]
/// reads. Run it once, by name with `--ignored`, in the change that adds
/// the key; it refuses to replace a file.
#[test]
#[ignore = "writes the pinned fixtures, once"]
fn write_the_pinned_files_with_sides() {
    for (name, cmds) in pinned() {
        let path = golden(SIDES_DIR, name);
        if path.exists() {
            continue;
        }
        let (doc, _) = run(&cmds);
        let bytes = doc.save();
        assert_declares_sides(&bytes);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
}

/// The fixtures are written once and never regenerated.
#[test]
fn pinned_files_with_sides_read_as_the_live_history_does() {
    for (name, cmds) in pinned() {
        let bytes = read_golden(SIDES_DIR, name);
        assert_declares_sides(&bytes);
        let (live, o) = run(&cmds);
        let (loaded, report) = Document::load_with_report(&bytes).unwrap();
        assert!(
            report.features.is_empty() && report.leftovers.is_empty(),
            "{name}: {report:?}"
        );
        assert_eq!(difference(&live, &loaded, o), None, "{name}");
        assert_eq!(comparable(&loaded.save()), comparable(&bytes), "{name}");
        for id in ids(&live, o) {
            let (mut a, mut b) = (live.clone(), loaded.clone());
            a.remove_blend(o, id)
                .unwrap_or_else(|e| panic!("{name}, removing {id:?} live: {e:?}"));
            b.remove_blend(o, id)
                .unwrap_or_else(|e| panic!("{name}, removing {id:?}: {e:?}"));
            assert_eq!(difference(&a, &b, o), None, "{name}, removing {id:?}");
        }
    }
}
