// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Saving back over a `.skp` whose groups were copied in SketchUp without
//! Make Unique: every copy places one shared group definition. Editing,
//! deleting or renaming one copy in Hew changes that copy alone; the
//! untouched copies reopen where and as they were. Each source is opened
//! as the app opens one (`skp_import::import`, `ingest`, `forget_history`,
//! `SkpSource::after_open`).

use kernel::{Document, GroupId, NodeId, ObjectId, Point3, Transform, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

/// A named 1 m cube with its low corner at (x, 0, 0).
fn cube(doc: &mut Document, x: f64, name: &str) -> NodeId {
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    );
    let c = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    doc.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();
    let o = *doc.live_object_ids().last().unwrap();
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    NodeId::Object(o)
}

fn group(doc: &mut Document, members: &[NodeId], name: &str) -> NodeId {
    let (g, _) = doc.group_nodes(members).unwrap();
    doc.set_node_name(NodeId::Group(g), Some(name.into()))
        .unwrap();
    NodeId::Group(g)
}

/// Write `doc` fresh, then copy the placement of the group definition
/// named `copied` once more beside it, 400 in (10.16 m) along +y, as
/// SketchUp's Move+Copy of a group stores it: a second placement of the
/// same definition.
fn with_a_copy(doc: &Document, copied: &str) -> Vec<u8> {
    let bytes = skp_export::export(doc, Target::ByContent, env())
        .unwrap()
        .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    m.dictionaries.clear();
    let def = m
        .definitions
        .iter()
        .find(|d| d.name == copied)
        .unwrap()
        .map_index
        .unwrap() as u32;
    let ri = m
        .geometry
        .iter()
        .position(|r| r.placed.iter().any(|p| p.defref == def))
        .unwrap();
    let mut p = m.geometry[ri]
        .placed
        .iter()
        .find(|p| p.defref == def)
        .unwrap()
        .clone();
    p.pid = 90000;
    p.guid = String::new();
    p.transform[10] += 400.0;
    m.geometry[ri].placed.push(p);
    skpwright::Document::from_model_with(&m, env())
        .unwrap()
        .write()
        .unwrap()
}

/// G { A, B } placed twice at the top level.
fn flat() -> Vec<u8> {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0, "A");
    let b = cube(&mut d, 2.0, "B");
    group(&mut d, &[a, b], "G");
    with_a_copy(&d, "G")
}

/// G { H { A, B }, C } placed twice at the top level.
fn nested() -> Vec<u8> {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0, "A");
    let b = cube(&mut d, 2.0, "B");
    let c = cube(&mut d, 4.0, "C");
    let h = group(&mut d, &[a, b], "H");
    group(&mut d, &[h, c], "G");
    with_a_copy(&d, "G")
}

/// P { G, G', E }, G and G' sharing one definition G { H { A, B }, C }.
fn inside_a_parent() -> Vec<u8> {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0, "A");
    let b = cube(&mut d, 2.0, "B");
    let c = cube(&mut d, 4.0, "C");
    let e = cube(&mut d, 8.0, "E");
    let h = group(&mut d, &[a, b], "H");
    let g = group(&mut d, &[h, c], "G");
    group(&mut d, &[g, e], "P");
    with_a_copy(&d, "G")
}

/// (name, low corner in mm) of every Object below `n`.
fn leaves(doc: &Document, n: NodeId, out: &mut Vec<(String, [i64; 3])>) {
    match n {
        NodeId::Object(o) => {
            let mut lo = [f64::MAX; 3];
            for (_, v) in doc.object(o).unwrap().vertices().iter() {
                let p = [v.position.x, v.position.y, v.position.z];
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                }
            }
            out.push((
                doc.object_name(o).unwrap_or("").to_string(),
                lo.map(|x| (x * 1000.0).round() as i64),
            ));
        }
        NodeId::Group(g) => {
            for m in doc.group_members(g).unwrap() {
                leaves(doc, m, out);
            }
        }
        NodeId::Instance(_) => panic!("no instances in these fixtures"),
    }
}

/// Every Object in the document, by name and low corner, sorted.
fn world(doc: &Document) -> Vec<(String, [i64; 3])> {
    let mut out = Vec::new();
    for n in doc.top_level_nodes() {
        leaves(doc, n, &mut out);
    }
    out.sort();
    out
}

fn grp(n: NodeId) -> GroupId {
    match n {
        NodeId::Group(g) => g,
        _ => panic!("not a group"),
    }
}

fn obj(n: NodeId) -> ObjectId {
    match n {
        NodeId::Object(o) => o,
        _ => panic!("not an object"),
    }
}

/// The member of `g` named `name`.
fn member(doc: &Document, g: GroupId, name: &str) -> NodeId {
    doc.group_members(g)
        .unwrap()
        .into_iter()
        .find(|&m| match m {
            NodeId::Group(x) => doc.group_name(x) == Some(name),
            NodeId::Object(o) => doc.object_name(o) == Some(name),
            NodeId::Instance(_) => false,
        })
        .unwrap_or_else(|| panic!("no member {name}"))
}

/// Saving back over `src` and reopening gives the document's geometry.
fn saves_back_as_it_is(label: &str, doc: &Document, src: &SkpSource) {
    let want = world(doc);
    let saved = save(doc, Target::ByContent, env(), Some(src)).unwrap();
    let (back, _) = open(&saved.export.bytes);
    assert_eq!(
        world(&back),
        want,
        "{label}: the reopened file differs from the document saved"
    );
}

fn lift(doc: &mut Document, o: ObjectId, dz: f64) {
    doc.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, dz)))
        .unwrap();
}

#[test]
fn an_unchanged_save_keeps_every_copy() {
    for (label, bytes) in [
        ("flat", flat()),
        ("nested", nested()),
        ("inside a parent", inside_a_parent()),
    ] {
        let (doc, src) = open(&bytes);
        saves_back_as_it_is(label, &doc, &src);
    }
}

#[test]
fn editing_one_top_level_copy_leaves_the_other_alone() {
    for which in 0..2 {
        let (mut doc, src) = open(&flat());
        let top = doc.top_level_nodes();
        assert_eq!(top.len(), 2);
        let a = obj(member(&doc, grp(top[which]), "A"));
        lift(&mut doc, a, 5.0);
        saves_back_as_it_is(&format!("A raised in copy {which}"), &doc, &src);
    }
}

#[test]
fn editing_a_group_inside_one_copy_leaves_the_other_alone() {
    for which in 0..2 {
        let (mut doc, src) = open(&inside_a_parent());
        let top = doc.top_level_nodes();
        assert_eq!(top.len(), 1);
        let copies: Vec<GroupId> = doc
            .group_members(grp(top[0]))
            .unwrap()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Group(g) => Some(g),
                _ => None,
            })
            .collect();
        assert_eq!(copies.len(), 2);
        let h = grp(member(&doc, copies[which], "H"));
        let a = obj(member(&doc, h, "A"));
        lift(&mut doc, a, 5.0);
        saves_back_as_it_is(&format!("A raised in H of copy {which}"), &doc, &src);
    }
}

#[test]
fn the_copy_left_after_deleting_another_keeps_its_place() {
    for kept in 0..2 {
        let (mut doc, src) = open(&nested());
        let top = doc.top_level_nodes();
        assert_eq!(top.len(), 2);
        doc.delete_node(top[1 - kept]).unwrap();
        doc.set_node_name(top[kept], Some("Renamed".into()))
            .unwrap();
        saves_back_as_it_is(&format!("copy {kept} kept and renamed"), &doc, &src);
    }
}

#[test]
fn each_copy_edited_differently_keeps_its_own_edit() {
    let (mut doc, src) = open(&nested());
    let top = doc.top_level_nodes();
    let h0 = grp(member(&doc, grp(top[0]), "H"));
    let a0 = obj(member(&doc, h0, "A"));
    lift(&mut doc, a0, 5.0);
    let c1 = obj(member(&doc, grp(top[1]), "C"));
    lift(&mut doc, c1, 3.0);
    saves_back_as_it_is("A raised in copy 0, C in copy 1", &doc, &src);
}

// ── Saving again over the source a save returned ───────────────────────────
//
// Each save hands on the source the next one builds on. A copy edited
// once and saved, then edited and saved again, still changes that copy
// alone, whether the source is kept in memory or goes through the
// recovery blob (`to_blob` / `from_blob`) between the saves.

/// Saves `doc` over `src` and reopens it; a reopened file unlike the
/// document is noted in `wrong`. Returns the source the save hands on,
/// through the recovery blob when `via_blob`.
fn save_again(
    label: &str,
    doc: &Document,
    src: &SkpSource,
    via_blob: bool,
    wrong: &mut Vec<String>,
) -> SkpSource {
    let want = world(doc);
    let saved = save(doc, Target::ByContent, env(), Some(src)).unwrap();
    let (back, _) = open(&saved.export.bytes);
    let got = world(&back);
    if got != want {
        wrong.push(format!("{label}:\n    want {want:?}\n    got  {got:?}"));
    }
    if via_blob {
        SkpSource::from_blob(&saved.source.to_blob()).expect("the blob reads back")
    } else {
        saved.source
    }
}

fn none_wrong(wrong: Vec<String>) {
    assert!(
        wrong.is_empty(),
        "reopened files differ from the documents saved:\n  {}",
        wrong.join("\n  ")
    );
}

#[test]
fn a_copy_edited_again_after_a_save_still_changes_alone() {
    let mut wrong = Vec::new();
    for which in 0..2 {
        for via_blob in [false, true] {
            let tag = format!("copy {which}, blob {via_blob}");

            // Renamed, saved, renamed again, saved.
            let (mut doc, src) = open(&flat());
            let g = doc.top_level_nodes()[which];
            doc.set_node_name(g, Some("One".into())).unwrap();
            let s1 = save_again(&format!("{tag}: renamed"), &doc, &src, via_blob, &mut wrong);
            doc.set_node_name(g, Some("Two".into())).unwrap();
            save_again(
                &format!("{tag}: renamed again"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );

            // A raised and saved, then B raised and saved.
            let (mut doc, src) = open(&flat());
            let g = grp(doc.top_level_nodes()[which]);
            let a = obj(member(&doc, g, "A"));
            let b = obj(member(&doc, g, "B"));
            lift(&mut doc, a, 5.0);
            let s1 = save_again(
                &format!("{tag}: A raised"),
                &doc,
                &src,
                via_blob,
                &mut wrong,
            );
            lift(&mut doc, b, 2.0);
            save_again(
                &format!("{tag}: then B raised"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );

            // Nested: A raised in H, saved, raised again, saved.
            let (mut doc, src) = open(&nested());
            let g = grp(doc.top_level_nodes()[which]);
            let a = obj(member(&doc, grp(member(&doc, g, "H")), "A"));
            lift(&mut doc, a, 5.0);
            let s1 = save_again(
                &format!("{tag}: nested A raised"),
                &doc,
                &src,
                via_blob,
                &mut wrong,
            );
            lift(&mut doc, a, 1.0);
            save_again(
                &format!("{tag}: nested A raised again"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );
        }
    }
    none_wrong(wrong);
}

#[test]
fn renaming_a_member_of_one_copy_leaves_the_other_named() {
    let mut wrong = Vec::new();
    for which in 0..2 {
        for via_blob in [false, true] {
            let tag = format!("copy {which}, blob {via_blob}");
            let (mut doc, src) = open(&flat());
            let a = member(&doc, grp(doc.top_level_nodes()[which]), "A");
            doc.set_node_name(a, Some("Xray".into())).unwrap();
            let s1 = save_again(
                &format!("{tag}: A renamed"),
                &doc,
                &src,
                via_blob,
                &mut wrong,
            );
            doc.set_node_name(a, Some("Yoke".into())).unwrap();
            save_again(
                &format!("{tag}: A renamed again"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );
        }
    }
    none_wrong(wrong);
}

#[test]
fn unchanged_members_of_an_edited_copy_keep_its_place_on_the_next_save() {
    let mut wrong = Vec::new();
    for which in 0..2 {
        for via_blob in [false, true] {
            let tag = format!("copy {which}, blob {via_blob}");

            // A raised twice, B never touched.
            let (mut doc, src) = open(&flat());
            let a = obj(member(&doc, grp(doc.top_level_nodes()[which]), "A"));
            lift(&mut doc, a, 5.0);
            let s1 = save_again(
                &format!("{tag}: A raised"),
                &doc,
                &src,
                via_blob,
                &mut wrong,
            );
            lift(&mut doc, a, 1.0);
            save_again(
                &format!("{tag}: A raised again"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );

            // Nested: C raised twice, H and its members never touched.
            let (mut doc, src) = open(&nested());
            let c = obj(member(&doc, grp(doc.top_level_nodes()[which]), "C"));
            lift(&mut doc, c, 3.0);
            let s1 = save_again(
                &format!("{tag}: C raised"),
                &doc,
                &src,
                via_blob,
                &mut wrong,
            );
            lift(&mut doc, c, 1.0);
            save_again(
                &format!("{tag}: C raised again"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );

            // Nested: H ungrouped in the copy, saved, then C raised.
            let (mut doc, src) = open(&nested());
            let g = grp(doc.top_level_nodes()[which]);
            let h = grp(member(&doc, g, "H"));
            doc.ungroup(h).unwrap();
            let s1 = save_again(
                &format!("{tag}: H ungrouped"),
                &doc,
                &src,
                via_blob,
                &mut wrong,
            );
            let c = obj(member(&doc, g, "C"));
            lift(&mut doc, c, 3.0);
            save_again(
                &format!("{tag}: H ungrouped, then C raised"),
                &doc,
                &s1,
                via_blob,
                &mut wrong,
            );
        }
    }
    none_wrong(wrong);
}

#[test]
fn a_member_dragged_into_another_copy_stays_where_it_is() {
    let mut wrong = Vec::new();
    for from in 0..2 {
        let tag = format!("copy {from} to copy {}", 1 - from);

        // The receiving copy's own A deleted first.
        let (mut doc, src) = open(&flat());
        let top = doc.top_level_nodes();
        let (g_from, g_to) = (grp(top[from]), grp(top[1 - from]));
        let a = member(&doc, g_from, "A");
        doc.delete_node(member(&doc, g_to, "A")).unwrap();
        doc.reparent_nodes(&[a], Some(g_to)).unwrap();
        let s1 = save_again(&format!("{tag}: A dragged"), &doc, &src, false, &mut wrong);
        save_again(
            &format!("{tag}: A dragged, saved again"),
            &doc,
            &s1,
            true,
            &mut wrong,
        );

        // The receiving copy's own A moved out to the top level first.
        let (mut doc, src) = open(&flat());
        let top = doc.top_level_nodes();
        let (g_from, g_to) = (grp(top[from]), grp(top[1 - from]));
        let a = member(&doc, g_from, "A");
        doc.reparent_nodes(&[member(&doc, g_to, "A")], None)
            .unwrap();
        doc.reparent_nodes(&[a], Some(g_to)).unwrap();
        save_again(
            &format!("{tag}: A dragged, the other A moved out"),
            &doc,
            &src,
            false,
            &mut wrong,
        );

        // Nested: the group H dragged, the receiving copy's H deleted.
        let (mut doc, src) = open(&nested());
        let top = doc.top_level_nodes();
        let (g_from, g_to) = (grp(top[from]), grp(top[1 - from]));
        let h = member(&doc, g_from, "H");
        doc.delete_node(member(&doc, g_to, "H")).unwrap();
        doc.reparent_nodes(&[h], Some(g_to)).unwrap();
        save_again(&format!("{tag}: H dragged"), &doc, &src, false, &mut wrong);
    }
    none_wrong(wrong);
}
