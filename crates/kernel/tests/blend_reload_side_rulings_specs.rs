//! Executable specs for which face takes a blend's first side after a
//! Resize or a put-back, and for what Resize, Remove and a save may report
//! and keep: a recorded side is honored on every edge, a run with neither a
//! side nor a named face reads the same live and reopened, no command
//! reports a blend it left plain or removed, a preview changes nothing, and
//! data set aside at load is written back until the object has data of its
//! own under the same key.
//!
//! The D post is a half disc of radius 0.5 m on x >= 0, 24 facets per turn,
//! extruded 1 m; lengths about it are meters. The box is 100 x 60 x 40 mm
//! with a corner at the origin; lengths about it are millimeters.

use crate::blend_history_intact_specs::*;
use crate::common;

use common::curves::*;
use common::format_scan::{self as raw, scan};
use kernel::{
    BlendId, BlendKind, BlendProfile, BlendSpec, CornerStyle, Document, FaceId, ImportNode,
    ImportScene, MeshRecipe, ObjectId, Plane, Point3, Transform, Vec3,
};
use serde_json::{Value, json};
use std::f64::consts::PI;

const FEATURE: &str = "blend-sides";
const KEY: &str = "blend_sides";

fn report(failures: Vec<String>) {
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

fn difference(a: &Document, b: &Document, o: ObjectId) -> Option<String> {
    if !same(a.object(o).unwrap(), b.object(o).unwrap()) {
        return Some(format!(
            "solids differ: {} mm^3 and {} mm^3",
            volume(a, o),
            volume(b, o)
        ));
    }
    (rows(a, o) != rows(b, o))
        .then(|| format!("rows differ: {:?} and {:?}", rows(a, o), rows(b, o)))
}

fn manifest(bytes: &[u8]) -> Value {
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

/// `bytes` as a file written without sides.
pub(crate) fn stripped(bytes: &[u8]) -> Vec<u8> {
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

// ───────────────────────────────────────────────────────────── the D post

pub(crate) const R: f64 = 0.5;

pub(crate) fn drawn_post() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc
        .add_sketch(Plane::from_point_normal(p3(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        add_arc(sk, p3(0.0, 0.0, 0.0), R, -PI / 2.0, PI, 12);
        sk.add_segment(p3(0.0, R, 0.0), p3(0.0, -R, 0.0)).unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 1.0).unwrap().0;
    (doc, o)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Side {
    Cylinder,
    Flat,
}

pub(crate) fn uneven(a: f64, b: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: a,
        setback_b: b,
    }
}

fn post_blend(
    doc: &mut Document,
    o: ObjectId,
    at: Point3,
    profile: BlendProfile,
    side: Option<Side>,
) -> Result<BlendId, kernel::DocumentError> {
    let obj = doc.object(o).unwrap();
    let e = edge_through(obj, at);
    let (f, g) = obj.edge_faces_for_test(e).unwrap();
    let pick = |claimed: bool| -> FaceId {
        [f, g]
            .into_iter()
            .find(|&f| obj.faces()[f].surface.is_some() == claimed)
            .expect("a flat face and a cylinder facet beside the edge")
    };
    let spec = BlendSpec {
        pick: None,
        edges: vec![e],
        profile,
        primary: side.map(|s| pick(matches!(s, Side::Cylinder))),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).map(|(r, _)| r.blends[0])
}

/// The upright at y = +R or -R.
pub(crate) fn upright(y: f64) -> Point3 {
    p3(0.0, y, 0.5)
}

pub(crate) fn chamfered_post(y: f64, side: Side) -> (Document, ObjectId, BlendId) {
    let (mut doc, o) = drawn_post();
    let id = post_blend(&mut doc, o, upright(y), uneven(0.05, 0.02), Some(side))
        .unwrap_or_else(|e| panic!("{side:?} at y = {y}: {e:?}"));
    assert_valid_solid(doc.object(o).unwrap());
    (doc, o, id)
}

/// The x = 0 face stops `want` short of the upright at `y`.
fn assert_flat_setback(doc: &Document, o: ObjectId, y: f64, want: f64, what: &str) {
    let obj = doc.object(o).unwrap();
    let at = p3(0.0, y - y.signum() * want, 0.0);
    assert!(
        obj.vertices()
            .values()
            .any(|v| v.position.approx_eq(at, 1e-9)),
        "{what}: no vertex at {at:?}"
    );
}

/// Resizing to the profile the chamfer already has changes nothing, live and
/// reopened, before and after another save.
fn identical_resize_fault(y: f64, doc: &Document, o: ObjectId, id: BlendId) -> Vec<String> {
    let mut failures = Vec::new();
    for (what, mut d) in [("live", doc.clone()), ("reopened", reopened(doc))] {
        if let Err(e) = d.resize_blend(o, id, &uneven(0.05, 0.02)) {
            failures.push(format!("y = {y}, {what}: {e:?}"));
            continue;
        }
        if let Some(f) = difference(doc, &d, o) {
            failures.push(format!("y = {y}, resized {what}: {f}"));
        }
        if let Some(f) = difference(&d, &reopened(&d), o) {
            failures.push(format!("y = {y}, resized {what}, then reopened: {f}"));
        }
    }
    failures
}

#[test]
fn an_uneven_chamfer_with_its_first_side_on_the_cylinder_resizes_to_itself() {
    let mut failures = Vec::new();
    for y in [R, -R] {
        let (doc, o, id) = chamfered_post(y, Side::Cylinder);
        // 0.02 on the flat face: the second setback.
        assert_flat_setback(&doc, o, y, 0.02, "as made");
        failures.extend(identical_resize_fault(y, &doc, o, id));
    }
    report(failures);
}

#[test]
fn an_uneven_chamfer_with_its_first_side_on_the_cylinder_resizes_as_asked_anew() {
    let mut failures = Vec::new();
    for y in [R, -R] {
        let (doc, o, id) = chamfered_post(y, Side::Cylinder);
        let (mut want, p) = drawn_post();
        post_blend(
            &mut want,
            p,
            upright(y),
            uneven(0.08, 0.03),
            Some(Side::Cylinder),
        )
        .unwrap();
        for (what, mut d) in [("live", doc.clone()), ("reopened", reopened(&doc))] {
            d.resize_blend(o, id, &uneven(0.08, 0.03))
                .unwrap_or_else(|e| panic!("y = {y}, {what}: {e:?}"));
            if !same(d.object(o).unwrap(), want.object(p).unwrap()) {
                failures.push(format!(
                    "y = {y}, {what}: {} mm^3, asked at once {} mm^3",
                    volume(&d, o),
                    volume(&want, p)
                ));
            }
        }
    }
    report(failures);
}

#[test]
fn reference_an_uneven_chamfer_with_its_first_side_on_the_flat_face_resizes_to_itself() {
    let mut failures = Vec::new();
    for y in [R, -R] {
        let (doc, o, id) = chamfered_post(y, Side::Flat);
        assert_flat_setback(&doc, o, y, 0.05, "as made");
        failures.extend(identical_resize_fault(y, &doc, o, id));
    }
    report(failures);
}

/// A file without sides still has the face the record names, and answers
/// from it.
#[test]
fn reference_a_post_file_without_sides_resizes_to_itself() {
    let mut failures = Vec::new();
    for side in [Side::Cylinder, Side::Flat] {
        for y in [R, -R] {
            let (doc, o, id) = chamfered_post(y, side);
            let old = Document::load(&stripped(&doc.save())).expect("loads without sides");
            let mut d = old.clone();
            if let Err(e) = d.resize_blend(o, id, &uneven(0.05, 0.02)) {
                failures.push(format!("{side:?}, y = {y}: {e:?}"));
                continue;
            }
            if let Some(f) = difference(&doc, &d, o) {
                failures.push(format!("{side:?}, y = {y}: {f}"));
            }
        }
    }
    report(failures);
}

/// The neighbors a put-back is tried beside, each made before the chamfer on
/// the upright at y = R.
pub(crate) fn neighbors() -> [(&'static str, Point3); 3] {
    [
        ("the top diameter edge", p3(0.0, 0.0, 1.0)),
        ("the bottom diameter edge", p3(0.0, 0.0, 0.0)),
        ("the other upright", upright(-R)),
    ]
}

pub(crate) fn post_with_neighbor(
    at: Point3,
    radius: Option<f64>,
    side: Side,
) -> Result<(Document, ObjectId, Vec<BlendId>), kernel::DocumentError> {
    let (mut doc, o) = drawn_post();
    let mut made = Vec::new();
    if let Some(radius) = radius {
        let p = BlendProfile::Round {
            radius,
            segments: 6,
        };
        made.push(post_blend(&mut doc, o, at, p, None)?);
    }
    made.push(post_blend(
        &mut doc,
        o,
        upright(R),
        uneven(0.05, 0.02),
        Some(side),
    )?);
    Ok((doc, o, made))
}

/// Removing (`to` is `None`) or resizing the neighbor puts the chamfer back
/// as it was asked, its first side where it was.
fn put_back_faults(side: Side, to: Option<f64>) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, at) in neighbors() {
        let (doc, o, made) = match post_with_neighbor(at, Some(0.01), side) {
            Ok(x) => x,
            Err(e) => {
                failures.push(format!("{name}: building: {e:?}"));
                continue;
            }
        };
        let (want, p, _) = post_with_neighbor(at, to, side).expect("the wanted history builds");
        for (what, mut d) in [("live", doc.clone()), ("reopened", reopened(&doc))] {
            let r = match to {
                None => d.remove_blend(o, made[0]).map(|_| ()),
                Some(radius) => d
                    .resize_blend(
                        o,
                        made[0],
                        &BlendProfile::Round {
                            radius,
                            segments: 6,
                        },
                    )
                    .map(|_| ()),
            };
            if let Err(e) = r {
                failures.push(format!("{name}, {what}: {e:?}"));
                continue;
            }
            if !same(d.object(o).unwrap(), want.object(p).unwrap()) {
                failures.push(format!(
                    "{name}, {what}: {} mm^3 {:?}, asked at once {} mm^3",
                    volume(&d, o),
                    rows(&d, o),
                    volume(&want, p)
                ));
            }
            if !all_intact(&d, o) || !ids(&d, o).contains(&made[1]) {
                failures.push(format!("{name}, {what}: {:?}", rows(&d, o)));
            }
            if let Some(f) = difference(&d, &reopened(&d), o) {
                failures.push(format!("{name}, {what}, then reopened: {f}"));
            }
        }
    }
    failures
}

#[test]
fn removing_a_neighbor_puts_the_cylinder_sided_chamfer_back_unmirrored() {
    report(put_back_faults(Side::Cylinder, None));
}

#[test]
fn resizing_a_neighbor_puts_the_cylinder_sided_chamfer_back_unmirrored() {
    report(put_back_faults(Side::Cylinder, Some(0.015)));
}

#[test]
fn reference_a_neighbor_removed_or_resized_puts_a_flat_sided_chamfer_back() {
    let mut failures = put_back_faults(Side::Flat, None);
    failures.extend(put_back_faults(Side::Flat, Some(0.015)));
    report(failures);
}

// ─────────────────────────────────────── no side and no named face

/// The box's corners in the order its vertices are numbered. A corner is
/// named by its bits: 1 for x = 100, 2 for y = 60, 4 for z = 40.
type Numbering = [usize; 8];

const IDENTITY: Numbering = [0, 1, 2, 3, 4, 5, 6, 7];

fn numbered_box(order: Numbering) -> (Document, ObjectId) {
    let corner = |c: usize| {
        let at = |bit: usize, size: f64| if c & bit == 0 { 0.0 } else { size };
        mm(at(1, 100.0), at(2, 60.0), at(4, 40.0))
    };
    let mut number = [0; 8];
    for (n, &c) in order.iter().enumerate() {
        number[c] = n;
    }
    let faces: Vec<Vec<usize>> = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .map(|f| f.iter().map(|&c| number[c]).collect())
    .collect();
    let mesh = MeshRecipe {
        name: "box".to_string(),
        positions: order.iter().map(|&c| corner(c)).collect(),
        faces,
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let mut scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    scene.extra.native = true;
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).expect("the box is taken in");
    let o = doc.visible_object_ids()[0];
    (doc, o)
}

/// The box as drawn, then as meshes: every corner reflected the same way,
/// and each edge's two ends renumbered one for the other.
fn stores() -> Vec<Option<Numbering>> {
    let mut out = vec![None];
    out.extend((0..8).map(|m| Some(IDENTITY.map(|c| c ^ m))));
    for c in 0..8 {
        for bit in [1, 2, 4] {
            if c & bit == 0 {
                let mut order = IDENTITY;
                order.swap(c, c | bit);
                out.push(Some(order));
            }
        }
    }
    out
}

/// Resizing the second blend of `cmds` to `to`: the live document and the
/// reopened one give the same refusal, or the same solid and rows, which a
/// further reopen keeps; a result that keeps the uneven chamfer saves its
/// sides. Checked for every way of storing the box.
fn resize_faults(cmds: &[Cmd; 2], to: BlendProfile) -> Vec<String> {
    let mut failures = Vec::new();
    for store in stores() {
        let (mut doc, o) = match store {
            None => drawn_box(),
            Some(n) => numbered_box(n),
        };
        if let Some(e) = cmds.iter().find_map(|c| try_blend(&mut doc, o, c).err()) {
            failures.push(format!("{store:?}: building: {e:?}"));
            continue;
        }
        let id = ids(&doc, o)[1];
        let mut live = doc.clone();
        let mut again = reopened(&doc);
        let a = live.resize_blend(o, id, &to).map(|_| ());
        let b = again.resize_blend(o, id, &to).map(|_| ());
        if format!("{a:?}") != format!("{b:?}") {
            failures.push(format!("{store:?}: live {a:?}, reopened {b:?}"));
            continue;
        }
        if let Some(f) = difference(&live, &again, o) {
            failures.push(format!("{store:?}: resized live and reopened: {f}"));
            continue;
        }
        if a.is_err() {
            continue;
        }
        assert_valid_solid(live.object(o).unwrap());
        if ids(&live, o).contains(&id) {
            let bytes = live.save();
            let s = scan(&bytes).unwrap();
            if s.container != 34
                || !s.feature_names().contains(&FEATURE)
                || manifest(&bytes)["objects"][0][KEY]
                    .as_array()
                    .is_none_or(|l| l.iter().all(|e| e["id"] != json!(id.0)))
            {
                failures.push(format!(
                    "{store:?}: container {}, {}",
                    s.container,
                    manifest(&bytes)["objects"][0][KEY]
                ));
            }
        }
        if let Some(f) = difference(&live, &reopened(&live), o) {
            failures.push(format!("{store:?}: resized, then reopened: {f}"));
        }
    }
    failures
}

#[test]
fn an_even_chamfer_beside_a_round_resized_uneven_answers_the_same_after_reopening() {
    let cmds = [
        one(mm(0.0, 60.0, 20.0), round(6.0)),
        one(mm(0.0, 30.0, 40.0), chamfer(4.0, 4.0)),
    ];
    report(resize_faults(&cmds, chamfer(2.0, 12.0)));
}

#[test]
fn an_even_chamfer_beside_an_uneven_one_resized_uneven_answers_the_same_after_reopening() {
    // The first chamfer names its face, so that it is the same chamfer
    // however the box is stored.
    let cmds = [
        facing(one(mm(0.0, 30.0, 40.0), chamfer(3.0, 9.0)), 0.0, 0.0, 1.0),
        one(mm(50.0, 0.0, 40.0), chamfer(4.0, 4.0)),
    ];
    let other = [
        facing(one(mm(0.0, 30.0, 40.0), chamfer(3.0, 9.0)), -1.0, 0.0, 0.0),
        cmds[1].clone(),
    ];
    let mut failures = resize_faults(&cmds, chamfer(12.0, 2.0));
    failures.extend(resize_faults(&other, chamfer(12.0, 2.0)));
    report(failures);
}

// ──────────────────────────────────── a Resize that leaves its blend plain

fn rows_of(obj: &kernel::Object) -> Vec<Row> {
    obj.blend_features()
        .iter()
        .map(|f| Row {
            id: f.id,
            kind: f.kind,
            size: f.size.map(|s| (s * 1e9).round() as i64),
            intact: f.intact,
        })
        .collect()
}

pub(crate) fn resized_blend_may_end_plain() -> (Document, ObjectId, BlendId, BlendProfile) {
    let (doc, o) = run(&[
        along(mm(50.0, 0.0, 40.0), chamfer(3.0, 9.0)),
        along(mm(0.0, 30.0, 40.0), round(2.0)),
        along(mm(0.0, 0.0, 20.0), chamfer(9.0, 3.0)),
    ]);
    assert_all_intact(&doc, o, 3, "built");
    let id = ids(&doc, o)[2];
    (doc, o, id, round(9.0))
}

#[test]
fn a_resize_that_leaves_its_blend_plain_reports_no_blend_that_is_gone() {
    let (doc, o, id, to) = resized_blend_may_end_plain();
    let mut failures = Vec::new();
    let mut results = Vec::new();
    for (what, mut d) in [("live", doc.clone()), ("reopened", reopened(&doc))] {
        let (r, _) = d
            .resize_blend(o, id, &to)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_valid_solid(d.object(o).unwrap());
        let listed = ids(&d, o);
        if r.blends.iter().any(|b| !listed.contains(b)) {
            failures.push(format!(
                "{what}: reports {:?}, lists {:?}",
                r.blends,
                rows(&d, o)
            ));
        }
        if !all_intact(&d, o) {
            failures.push(format!("{what}: {:?}", rows(&d, o)));
        }
        if let Some(f) = difference(&d, &reopened(&d), o) {
            failures.push(format!("{what}, then reopened: {f}"));
        }
        results.push((d.clone(), format!("{:?}", r.blends)));
        d.undo().expect("the resize is undone");
        assert_all_intact(&d, o, 3, "undone");
        if let Some(f) = difference(&doc, &d, o) {
            failures.push(format!("{what}, after Undo: {f}"));
        }
    }
    if let Some(f) = difference(&results[0].0, &results[1].0, o) {
        failures.push(format!("live and reopened: {f}"));
    }
    if results[0].1 != results[1].1 {
        failures.push(format!(
            "reports: live {}, reopened {}",
            results[0].1, results[1].1
        ));
    }
    report(failures);
}

#[test]
fn the_preview_of_a_resize_that_leaves_its_blend_plain_lists_what_the_commit_does() {
    let (doc, o, id, to) = resized_blend_may_end_plain();
    let mut failures = Vec::new();
    for (what, mut d) in [("live", doc.clone()), ("reopened", reopened(&doc))] {
        let preview = d
            .resize_blend_preview(o, id, &to)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(preview.clamped.is_none(), "{what}: {:?}", preview.clamped);
        d.resize_blend(o, id, &to)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let (shown, got) = (rows_of(&preview.after), rows(&d, o));
        if shown != got {
            failures.push(format!("{what}: preview {shown:?}, commit {got:?}"));
        } else if !same(&preview.after, d.object(o).unwrap()) {
            failures.push(format!(
                "{what}: the previewed solid is not the committed one"
            ));
        }
    }
    report(failures);
}

// ───────────────────────────────────────── a leftover and sides of its own

/// A round and two uneven chamfers loaded with a `blend_sides` that is set
/// aside, and the value set aside.
pub(crate) fn loaded_with_a_leftover() -> (Document, ObjectId, Vec<BlendId>, Value) {
    let (built, o) = run(&a_round_and_two_uneven_chamfers());
    let bytes = built.save();
    let chamfers: Vec<BlendId> = rows(&built, o)
        .iter()
        .filter(|r| r.kind == BlendKind::Chamfer)
        .map(|r| r.id)
        .collect();
    let mut bad = manifest(&bytes)["objects"][0][KEY].clone();
    bad[0]["a"][0] = json!(2);
    let bytes = with_manifest(&bytes, |m| m["objects"][0][KEY] = bad.clone());
    let (doc, loaded) = Document::load_with_report(&bytes).unwrap();
    assert_eq!(loaded.leftovers.len(), 1, "{loaded:?}");
    (doc, o, chamfers, bad)
}

#[test]
fn a_leftover_is_written_back_while_the_object_holds_no_sides_of_its_own() {
    let (mut doc, o, _, bad) = loaded_with_a_leftover();
    let check = |doc: &Document, what: &str| {
        let saved = doc.save();
        assert_eq!(manifest(&saved)["objects"][0][KEY], bad, "{what}");
        let s = scan(&saved).unwrap();
        assert_eq!(s.container, 34, "{what}");
        assert_eq!(s.feature_names(), [FEATURE], "{what}");
        let (again, report) = Document::load_with_report(&saved).unwrap();
        assert_eq!(report.leftovers.len(), 1, "{what}: {report:?}");
        assert_eq!(manifest(&again.save())["objects"][0][KEY], bad, "{what}");
    };
    check(&doc, "untouched");
    // An edit that rebuilds no record.
    doc.transform_object(o, &Transform::translation(Vec3::new(0.25, 0.0, 0.0)))
        .unwrap();
    check(&doc, "moved");
    assert_eq!(doc.newer_data().leftovers.len(), 1);
}

#[test]
fn sides_of_the_objects_own_are_saved_in_place_of_a_leftover() {
    let (mut doc, o, chamfers, bad) = loaded_with_a_leftover();
    doc.resize_blend(o, chamfers[0], &chamfer(1.5, 3.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        doc.newer_data().leftovers.len(),
        1,
        "listed until discarded"
    );
    let saved = doc.save();
    let own = manifest(&saved)["objects"][0][KEY].clone();
    assert!(
        own.as_array()
            .is_some_and(|l| l.iter().any(|e| e["id"] == json!(chamfers[0].0))),
        "{own}"
    );
    assert_ne!(own, bad);
    let s = scan(&saved).unwrap();
    assert_eq!(s.container, 34);
    assert_eq!(s.feature_names(), [FEATURE]);
    // Saving leaves the session's list as it was.
    assert_eq!(doc.newer_data().leftovers.len(), 1, "listed after a save");
    let (again, report) = Document::load_with_report(&saved).unwrap();
    assert!(report.leftovers.is_empty(), "{report:?}");
    assert_eq!(difference(&doc, &again, o), None);
    assert_eq!(manifest(&again.save())["objects"][0][KEY], own);

    assert_eq!(doc.discard_leftovers(), 1);
    assert!(doc.newer_data().leftovers.is_empty());
    assert_eq!(manifest(&doc.save())["objects"][0][KEY], own);
}

// ───────────────────────────────────────────── a removed blend's id

#[test]
fn a_removed_blends_id_is_not_listed_again() {
    let (doc, o) = run(&[
        one(mm(50.0, 0.0, 40.0), chamfer(4.0, 9.0)),
        one(mm(0.0, 30.0, 40.0), chamfer(4.0, 9.0)),
        one(mm(0.0, 60.0, 20.0), chamfer(5.0, 5.0)),
    ]);
    assert_all_intact(&doc, o, 3, "built");
    let id = ids(&doc, o)[2];
    let mut failures = Vec::new();
    for (what, mut d) in [("live", doc.clone()), ("reopened", reopened(&doc))] {
        d.remove_blend(o, id)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_valid_solid(d.object(o).unwrap());
        if ids(&d, o).contains(&id) {
            failures.push(format!("{what}: removed {id:?}, lists {:?}", rows(&d, o)));
        }
        if !all_intact(&d, o) {
            failures.push(format!("{what}: {:?}", rows(&d, o)));
        }
        if let Some(f) = difference(&d, &reopened(&d), o) {
            failures.push(format!("{what}, then reopened: {f}"));
        }
        d.undo().expect("the removal is undone");
        if let Some(f) = difference(&doc, &d, o) {
            failures.push(format!("{what}, after Undo: {f}"));
        }
    }
    report(failures);
}

// ───────────────────────────────── two uprights of a sector prism at once

/// A prism 1 m tall on a sector of radius `R`, `sweep` degrees from `start`
/// degrees, its arc in 6 facets; the two radii drawn before or after the arc.
pub(crate) fn sector(start: f64, sweep: f64, radii_first: bool) -> (Document, ObjectId) {
    let (a0, span) = (start.to_radians(), sweep.to_radians());
    let center = p3(0.0, 0.0, 0.0);
    let mut doc = Document::new();
    let s = doc.add_sketch(Plane::from_point_normal(center, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let ends = [rim(a0, 0.0), rim(a0 + span, 0.0)];
        if !radii_first {
            add_arc(sk, center, R, a0, span, 6);
        }
        sk.add_segment(center, ends[0]).unwrap();
        sk.add_segment(ends[1], center).unwrap();
        if radii_first {
            add_arc(sk, center, R, a0, span, 6);
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 1.0).unwrap().0;
    (doc, o)
}

pub(crate) fn rim(angle: f64, z: f64) -> Point3 {
    p3(
        R * kernel::trig::cos(angle),
        R * kernel::trig::sin(angle),
        z,
    )
}

/// The face beside the upright at `angle` radians: its cylinder facet or its
/// flat radius face.
fn beside_upright(obj: &kernel::Object, angle: f64, side: Side) -> FaceId {
    let (f, g) = obj
        .edge_faces_for_test(edge_through(obj, rim(angle, 0.5)))
        .unwrap();
    [f, g]
        .into_iter()
        .find(|&f| obj.faces()[f].surface.is_some() == matches!(side, Side::Cylinder))
        .expect("a flat face and a cylinder facet beside the upright")
}

/// One command on both uprights of a sector prism, `primary` naming a face
/// beside the first or none.
pub(crate) fn blend_both_uprights(
    doc: &mut Document,
    o: ObjectId,
    angles: [f64; 2],
    profile: BlendProfile,
    primary: Option<Side>,
) -> BlendId {
    let obj = doc.object(o).unwrap();
    let spec = BlendSpec {
        pick: None,
        edges: angles
            .iter()
            .map(|&a| edge_through(obj, rim(a, 0.5)))
            .collect(),
        profile,
        primary: primary.map(|s| beside_upright(obj, angles[0], s)),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    let (r, _) = doc
        .blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("both uprights: {e:?}"));
    assert_valid_solid(doc.object(o).unwrap());
    r.blends[0]
}

/// The flat radius face at `angle` stops `want` short of its upright.
fn radius_setback_fault(doc: &Document, o: ObjectId, angle: f64, want: f64) -> Option<String> {
    let e = rim(angle, 0.0);
    let k = (R - want) / R;
    let at = p3(e.x * k, e.y * k, 0.0);
    (!doc
        .object(o)
        .unwrap()
        .vertices()
        .values()
        .any(|v| v.position.approx_eq(at, 1e-9)))
    .then(|| {
        format!(
            "the radius face at {:.0} deg does not stop {want} short",
            angle.to_degrees()
        )
    })
}

fn sector_round_and_back_faults(sweep: f64, radii_first: bool) -> Vec<String> {
    let mut failures = Vec::new();
    for start in [0.0, 36.0, 90.0, 180.0, 270.0] {
        let angles = [f64::to_radians(start), f64::to_radians(start + sweep)];
        let what = format!("start {start}");
        let (mut doc, o) = sector(start, sweep, radii_first);
        let id = blend_both_uprights(&mut doc, o, angles, uneven(0.05, 0.02), None);
        for a in angles {
            if let Some(f) = radius_setback_fault(&doc, o, a, 0.05) {
                failures.push(format!("{what}, as made: {f}"));
            }
        }
        let mut rounded = doc.clone();
        let to = BlendProfile::Round {
            radius: 0.02,
            segments: 6,
        };
        if let Err(e) = rounded.resize_blend(o, id, &to) {
            failures.push(format!("{what}: to round: {e:?}"));
            continue;
        }
        for (how, mut d) in [("live", rounded.clone()), ("reopened", reopened(&rounded))] {
            if let Err(e) = d.resize_blend(o, id, &uneven(0.05, 0.02)) {
                failures.push(format!("{what}, {how}: back: {e:?}"));
                continue;
            }
            if let Some(f) = difference(&doc, &d, o) {
                failures.push(format!("{what}, {how}: not the original: {f}"));
            }
            if let Some(f) = difference(&d, &reopened(&d), o) {
                failures.push(format!("{what}, {how}, then reopened: {f}"));
            }
        }
    }
    failures
}

#[test]
fn a_quarter_disc_radii_first_chamfer_rounded_and_back_is_itself() {
    report(sector_round_and_back_faults(90.0, true));
}

#[test]
fn a_quarter_disc_arc_first_chamfer_rounded_and_back_is_itself() {
    report(sector_round_and_back_faults(90.0, false));
}

#[test]
fn a_108_degree_sector_radii_first_chamfer_rounded_and_back_is_itself() {
    report(sector_round_and_back_faults(108.0, true));
}

#[test]
fn a_108_degree_sector_arc_first_chamfer_rounded_and_back_is_itself() {
    report(sector_round_and_back_faults(108.0, false));
}

// ───────────────────────────────── a run the named face does not reach

/// A round or even chamfer on both uprights naming a face beside the first,
/// resized uneven: the named face is side A there, the flat face is side A on
/// the other upright, and live and reopened agree.
fn unreached_upright_faults(from: BlendProfile, named: Side) -> Vec<String> {
    let mut failures = Vec::new();
    for radii_first in [true, false] {
        for sweep in [90.0, 108.0] {
            for start in [0.0, 90.0, 180.0, 270.0] {
                let angles = [f64::to_radians(start), f64::to_radians(start + sweep)];
                let what = format!("start {start}, sweep {sweep}, radii first {radii_first}");
                let (mut doc, o) = sector(start, sweep, radii_first);
                let id = blend_both_uprights(&mut doc, o, angles, from.clone(), Some(named));
                let mut live = doc.clone();
                let mut again = reopened(&doc);
                let a = live.resize_blend(o, id, &uneven(0.08, 0.03)).map(|_| ());
                let b = again.resize_blend(o, id, &uneven(0.08, 0.03)).map(|_| ());
                if a.is_err() || b.is_err() {
                    failures.push(format!("{what}: live {a:?}, reopened {b:?}"));
                    continue;
                }
                if let Some(f) = difference(&live, &again, o) {
                    failures.push(format!("{what}: live and reopened: {f}"));
                }
                let first = match named {
                    Side::Flat => 0.08,
                    Side::Cylinder => 0.03,
                };
                for (how, d) in [("live", &live), ("reopened", &again)] {
                    for (angle, want) in [(angles[0], first), (angles[1], 0.08)] {
                        if let Some(f) = radius_setback_fault(d, o, angle, want) {
                            failures.push(format!("{what}, {how}: {f}"));
                        }
                    }
                    if let Some(f) = difference(d, &reopened(d), o) {
                        failures.push(format!("{what}, {how}, then reopened: {f}"));
                    }
                }
            }
        }
    }
    failures
}

#[test]
fn a_round_naming_one_cylinder_facet_leaves_the_other_upright_flat_first() {
    let from = BlendProfile::Round {
        radius: 0.02,
        segments: 6,
    };
    report(unreached_upright_faults(from, Side::Cylinder));
}

#[test]
fn a_round_naming_one_radius_face_leaves_the_other_upright_flat_first() {
    let from = BlendProfile::Round {
        radius: 0.02,
        segments: 6,
    };
    report(unreached_upright_faults(from, Side::Flat));
}

#[test]
fn an_even_chamfer_naming_one_cylinder_facet_leaves_the_other_upright_flat_first() {
    report(unreached_upright_faults(uneven(0.02, 0.02), Side::Cylinder));
}

/// One command on the top front and bottom back edges of the box, naming the
/// top face, which the bottom back run does not reach. `then` is resized to
/// live before the file is saved; the resize to 2 by 12 answers the same live
/// and reopened and, without `then`, puts 2 mm on the top.
fn unreached_box_run_faults(from: BlendProfile, then: Option<BlendProfile>) -> Vec<String> {
    let mut failures = Vec::new();
    for store in stores() {
        for flipped in [false, true] {
            let what = format!("{store:?}, bottom first {flipped}");
            let (mut doc, o) = match store {
                None => drawn_box(),
                Some(n) => numbered_box(n),
            };
            let obj = doc.object(o).unwrap();
            let top_front = edge_through(obj, mm(50.0, 0.0, 40.0));
            let bottom_back = edge_through(obj, mm(50.0, 60.0, 0.0));
            let (f, g) = obj.edge_faces_for_test(top_front).unwrap();
            let top_face = [f, g]
                .into_iter()
                .find(|&f| {
                    obj.faces()[f]
                        .plane
                        .normal()
                        .approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-9)
                })
                .unwrap();
            let mut edges = vec![top_front, bottom_back];
            if flipped {
                edges.reverse();
            }
            let spec = BlendSpec {
                pick: None,
                edges,
                profile: from.clone(),
                primary: Some(top_face),
                corners: CornerStyle::Default,
                stops: None,
                handles: Vec::new(),
            };
            let id = match doc.blend_edges(o, &spec) {
                Ok((r, _)) => r.blends[0],
                Err(e) => {
                    failures.push(format!("{what}: building: {e:?}"));
                    continue;
                }
            };
            if let Some(p) = &then
                && let Err(e) = doc.resize_blend(o, id, p)
            {
                failures.push(format!("{what}: first resize: {e:?}"));
                continue;
            }
            let mut live = doc.clone();
            let mut again = reopened(&doc);
            let a = live.resize_blend(o, id, &chamfer(2.0, 12.0)).map(|_| ());
            let b = again.resize_blend(o, id, &chamfer(2.0, 12.0)).map(|_| ());
            if a.is_err() || b.is_err() {
                failures.push(format!("{what}: live {a:?}, reopened {b:?}"));
                continue;
            }
            if let Some(f) = difference(&live, &again, o) {
                failures.push(format!("{what}: live and reopened: {f}"));
            }
            for (how, d) in [("live", &live), ("reopened", &again)] {
                let has = |at: Point3| {
                    d.object(o)
                        .unwrap()
                        .vertices()
                        .values()
                        .any(|v| v.position.approx_eq(at, 1e-9))
                };
                if then.is_none() && !(has(mm(0.0, 2.0, 40.0)) && has(mm(0.0, 0.0, 28.0))) {
                    failures.push(format!("{what}, {how}: 2 mm is not on the top"));
                }
                if let Some(f) = difference(d, &reopened(d), o) {
                    failures.push(format!("{what}, {how}, then reopened: {f}"));
                }
            }
        }
    }
    failures
}

#[test]
fn a_round_over_two_box_runs_naming_one_resizes_the_same_after_reopening() {
    report(unreached_box_run_faults(round(4.0), None));
}

#[test]
fn an_even_chamfer_over_two_box_runs_naming_one_resizes_the_same_after_reopening() {
    report(unreached_box_run_faults(chamfer(4.0, 4.0), None));
}

#[test]
fn an_uneven_chamfer_over_two_box_runs_rounded_resizes_the_same_after_reopening() {
    report(unreached_box_run_faults(
        chamfer(3.0, 9.0),
        Some(round(4.0)),
    ));
}

// ───────────────────────────────────────────── a preview changes nothing

/// A history, saved, so that each document opened from it has verified none
/// of its blends yet; and its blend ids.
fn saved(cmds: &[Cmd]) -> (Vec<u8>, ObjectId, Vec<BlendId>) {
    let (doc, o) = run(cmds);
    let bytes = doc.save();
    let listed = ids(&Document::load(&bytes).unwrap(), o);
    (bytes, o, listed)
}

pub(crate) fn four_chamfers() -> [Cmd; 4] {
    [
        along(mm(0.0, 0.0, 20.0), chamfer(5.0, 5.0)),
        along(mm(100.0, 30.0, 40.0), chamfer(5.0, 5.0)),
        along(mm(0.0, 30.0, 40.0), chamfer(9.0, 3.0)),
        one(mm(50.0, 60.0, 40.0), chamfer(9.0, 3.0)),
    ]
}

fn histories() -> [(&'static str, Vec<Cmd>); 2] {
    [
        ("four chamfers", four_chamfers().to_vec()),
        (
            "a chamfer and two rounds",
            chamfer_and_two_rounds(top()).to_vec(),
        ),
    ]
}

fn open(bytes: &[u8]) -> Document {
    Document::load(bytes).expect("the saved document opens")
}

type Command<'a> = &'a dyn Fn(&mut Document) -> Result<(), kernel::DocumentError>;

/// `command` on `previewed` answers as it does on `clean`, and Undo and Redo
/// give the same documents.
fn commit_faults(
    mut clean: Document,
    mut previewed: Document,
    o: ObjectId,
    command: Command,
) -> Vec<String> {
    let mut failures = Vec::new();
    let a = command(&mut clean);
    let b = command(&mut previewed);
    if format!("{a:?}") != format!("{b:?}") {
        return vec![format!("without preview {a:?}, after it {b:?}")];
    }
    if let Some(f) = difference(&clean, &previewed, o) {
        failures.push(format!("committed: {f}"));
    }
    if a.is_err() {
        return failures;
    }
    let committed = previewed.clone();
    let committed_rows = rows(&committed, o);
    previewed.undo().expect("undone");
    clean.undo().expect("undone");
    if let Some(f) = difference(&clean, &previewed, o) {
        failures.push(format!("undone: {f}"));
    }
    previewed.redo().expect("redone");
    if !same(previewed.object(o).unwrap(), committed.object(o).unwrap())
        || rows(&previewed, o) != committed_rows
    {
        failures.push(format!(
            "redone {:?}, committed {committed_rows:?}",
            rows(&previewed, o)
        ));
    }
    failures
}

#[test]
fn a_resize_preview_leaves_the_blends_listed_as_they_were() {
    let mut failures = Vec::new();
    for (name, cmds) in histories() {
        let (bytes, o, listed) = saved(&cmds);
        let want = rows(&open(&bytes), o);
        for &id in &listed {
            for to in [round(2.0), chamfer(2.0, 2.0)] {
                for asked_first in [None, Some(listed[0])] {
                    let doc = open(&bytes);
                    if let Some(one) = asked_first {
                        doc.blend_feature(o, one).unwrap();
                    }
                    let _ = doc.resize_blend_preview(o, id, &to);
                    let got = rows(&doc, o);
                    if got != want {
                        failures.push(format!(
                            "{name}, preview {id:?} to {to:?}, one asked first \
                             {asked_first:?}: {got:?}, was {want:?}"
                        ));
                    }
                }
            }
        }
    }
    report(failures);
}

#[test]
fn a_fillet_after_a_resize_preview_is_the_fillet_without_it() {
    let (bytes, o, listed) = saved(&four_chamfers());
    let fillet = along(mm(0.0, 60.0, 20.0), round(9.0));
    let mut failures = Vec::new();
    for &id in &listed {
        let previewed = open(&bytes);
        let _ = previewed.resize_blend_preview(o, id, &round(2.0));
        for f in commit_faults(open(&bytes), previewed, o, &|d| try_blend(d, o, &fillet)) {
            failures.push(format!("preview of {id:?}: {f}"));
        }
    }
    report(failures);
}

#[test]
fn a_resize_after_its_preview_is_the_resize_without_it() {
    let mut failures = Vec::new();
    for (name, cmds) in histories() {
        let (bytes, o, listed) = saved(&cmds);
        for &id in &listed {
            for to in [round(2.0), chamfer(2.0, 2.0)] {
                let previewed = open(&bytes);
                let _ = previewed.resize_blend_preview(o, id, &to);
                for f in commit_faults(open(&bytes), previewed, o, &|d| {
                    d.resize_blend(o, id, &to).map(|_| ())
                }) {
                    failures.push(format!("{name}, {id:?} to {to:?}: {f}"));
                }
            }
        }
    }
    report(failures);
}

#[test]
fn previews_of_other_settings_change_nothing_about_the_one_committed() {
    let mut failures = Vec::new();
    let settings = [round(2.0), chamfer(2.0, 2.0), round(9.0), chamfer(1.0, 3.0)];
    for (name, cmds) in histories() {
        let (bytes, o, listed) = saved(&cmds);
        for &id in &listed {
            for (i, first) in settings.iter().enumerate() {
                let to = &settings[(i + 1) % settings.len()];
                let what = format!("{name}, {id:?}, {first:?} then {to:?}");
                let previewed = open(&bytes);
                let _ = previewed.resize_blend_preview(o, id, first);
                let after = previewed.resize_blend_preview(o, id, to);
                let alone = open(&bytes).resize_blend_preview(o, id, to);
                match (&after, &alone) {
                    (Ok(a), Ok(b)) => {
                        if rows_of(&a.after) != rows_of(&b.after) || !same(&a.after, &b.after) {
                            failures.push(format!(
                                "{what}: second preview {:?}, alone {:?}",
                                rows_of(&a.after),
                                rows_of(&b.after)
                            ));
                        }
                    }
                    (Err(a), Err(b)) if format!("{a:?}") == format!("{b:?}") => {}
                    _ => failures.push(format!(
                        "{what}: second preview {:?}, alone {:?}",
                        after.as_ref().map(|_| ()),
                        alone.as_ref().map(|_| ())
                    )),
                }
                for f in commit_faults(open(&bytes), previewed, o, &|d| {
                    d.resize_blend(o, id, to).map(|_| ())
                }) {
                    failures.push(format!("{what}: {f}"));
                }
            }
        }
    }
    report(failures);
}

// ─────────────────────────────── a blend removed by Push/Pull on its facet

#[test]
fn a_blend_pushed_away_by_its_facet_is_not_listed_again() {
    let (doc, o) = run(&[
        one(mm(50.0, 0.0, 40.0), chamfer(4.0, 9.0)),
        one(mm(0.0, 30.0, 40.0), chamfer(4.0, 9.0)),
        one(mm(0.0, 60.0, 20.0), chamfer(5.0, 5.0)),
    ]);
    assert_all_intact(&doc, o, 3, "built");
    let id = ids(&doc, o)[2];
    let mut failures = Vec::new();
    for distance in [4.0, 10.0] {
        for (how, mut d) in [("live", doc.clone()), ("reopened", reopened(&doc))] {
            let what = format!("pushed {distance} mm, {how}");
            let facet = d
                .object(o)
                .unwrap()
                .faces()
                .iter()
                .find(|(_, f)| f.blend.is_some_and(|t| t.id == id))
                .map(|(f, _)| f)
                .expect("a facet of the third chamfer");
            d.push_pull_blend(o, facet, distance * MM)
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_valid_solid(d.object(o).unwrap());
            if ids(&d, o).contains(&id) {
                failures.push(format!("{what}: removed {id:?}, lists {:?}", rows(&d, o)));
            }
            if !all_intact(&d, o) {
                failures.push(format!("{what}: {:?}", rows(&d, o)));
            }
            if let Some(f) = difference(&d, &reopened(&d), o) {
                failures.push(format!("{what}, then reopened: {f}"));
            }
            let committed = rows(&d, o);
            d.undo().expect("undone");
            if let Some(f) = difference(&doc, &d, o) {
                failures.push(format!("{what}, after Undo: {f}"));
            }
            d.redo().expect("redone");
            if rows(&d, o) != committed {
                failures.push(format!("{what}, redone: {:?}", rows(&d, o)));
            }
        }
    }
    report(failures);
}
