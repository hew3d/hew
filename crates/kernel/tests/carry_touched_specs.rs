//! `touched` (future-proof-files D21) narrowed by the change ring equals
//! the full re-fingerprint after every step of a long, mixed edit script:
//! edits, undo, redo, renames, locks, deletes, groups and group sessions,
//! transactions and compounds (committed and aborted), raw sketch edits,
//! queries between the children of an open compound, and a ring the cap
//! has pushed past the cursor. The full answer is the oracle; the narrowed
//! one is what `newer_data` returns.

use kernel::{CompoundMeta, Document, EntityRef, HistoryOrigin, NodeId, ObjectId, Point3};

use crate::common::future_file::{self as ff, Fixture};

fn load(fx: &Fixture) -> Document {
    Document::load(&fx.bytes).expect("loads")
}

fn obj(doc: &Document, fx: &Fixture, role: &str) -> ObjectId {
    ff::object_by_sid(doc, fx.sid(role))
}

fn meta(label: &str) -> CompoundMeta {
    CompoundMeta {
        label: label.to_string(),
        origin: HistoryOrigin::User,
        coalesce: None,
    }
}

/// The narrowed answer equals the full one; returns it.
#[track_caller]
fn agree(doc: &Document, step: &str) -> u32 {
    let narrowed = doc.newer_data().touched;
    let full = doc.carry_touched_full();
    assert_eq!(
        narrowed, full,
        "after {step}: narrowed {narrowed}, full {full}"
    );
    // Asked again with nothing in between: the memo answers alone.
    assert_eq!(doc.newer_data().touched, full, "after {step}, asked twice");
    full
}

#[test]
fn d21_narrowed_touched_equals_the_full_refingerprint_across_a_script() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let (b1, b2, b3) = (
        obj(&doc, &fx, "box_1"),
        obj(&doc, &fx, "box_2"),
        obj(&doc, &fx, "box_3"),
    );
    assert_eq!(agree(&doc, "load"), 0);

    doc.transform_object(b1, &ff::shift(0.5)).unwrap();
    assert_eq!(agree(&doc, "move box 1"), 1);
    doc.undo().unwrap();
    assert_eq!(agree(&doc, "undo"), 0);
    doc.redo().unwrap();
    assert_eq!(agree(&doc, "redo"), 1);

    doc.set_node_name(NodeId::Object(b2), Some("renamed".into()))
        .unwrap();
    assert_eq!(agree(&doc, "rename box 2"), 1);
    doc.set_nodes_locked(&[NodeId::Object(b2)], true).unwrap();
    agree(&doc, "lock box 2");
    doc.set_nodes_locked(&[NodeId::Object(b2)], false).unwrap();
    agree(&doc, "unlock box 2");

    let face = doc.object(b2).unwrap().faces().keys().next().unwrap();
    doc.push_pull_through(b2, face, 0.25).unwrap();
    assert_eq!(agree(&doc, "push/pull box 2"), 2);

    doc.delete_node(NodeId::Object(b3)).unwrap();
    assert_eq!(agree(&doc, "delete box 3"), 3);
    doc.undo().unwrap();
    assert_eq!(agree(&doc, "undo the delete"), 2);

    // A group, a session inside it, an edit in the session, the close.
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b3), NodeId::Object(b1)])
        .unwrap();
    agree(&doc, "group");
    doc.open_group_session(g).unwrap();
    agree(&doc, "open the group");
    doc.transform_object(b3, &ff::shift(0.5)).unwrap();
    agree(&doc, "move box 3 in the session");
    doc.close_group_session().unwrap();
    agree(&doc, "close the group");
    doc.ungroup(g).unwrap();
    agree(&doc, "ungroup");

    // A committed transaction, then an aborted one.
    let txn = doc.begin_transaction();
    doc.transform_object(b1, &ff::shift(-0.5)).unwrap();
    doc.commit_transaction(txn, meta("Nudge")).unwrap();
    agree(&doc, "committed transaction");
    let txn = doc.begin_transaction();
    doc.transform_object(b1, &ff::shift(1.0)).unwrap();
    doc.abort_transaction(txn);
    agree(&doc, "aborted transaction");

    // A compound queried between its children, then ended; another aborted.
    let token = doc.begin_compound(meta("Two moves"));
    doc.transform_object(b1, &ff::shift(0.1)).unwrap();
    agree(&doc, "first child of a compound");
    doc.transform_object(b3, &ff::shift(0.1)).unwrap();
    agree(&doc, "second child of a compound");
    doc.end_compound(token).unwrap();
    agree(&doc, "end the compound");
    doc.undo().unwrap();
    agree(&doc, "undo the compound");
    let token = doc.begin_compound(meta("Aborted"));
    doc.transform_object(b3, &ff::shift(3.0)).unwrap();
    agree(&doc, "child of an aborted compound");
    doc.abort_compound(token).unwrap();
    agree(&doc, "abort the compound");

    // Undo back to the loaded state, step by step.
    while doc.undo().is_ok() {
        agree(&doc, "undo to the start");
    }
    assert_eq!(agree(&doc, "the loaded state"), 0);
}

/// A ring the cap pushed past the cursor falls back on the full answer.
#[test]
fn d21_a_ring_past_the_cursor_falls_back_on_the_full_answer() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let b1 = obj(&doc, &fx, "box_1");
    let spare = ff::board(&mut doc, 20.0);
    assert_eq!(agree(&doc, "start"), 0);
    doc.transform_object(b1, &ff::shift(0.5)).unwrap();
    for n in 0..(kernel::CHANGE_RING_CAP + 8) {
        doc.set_node_name(NodeId::Object(spare), Some(format!("n{n}")))
            .unwrap();
    }
    assert_eq!(agree(&doc, "an edit the ring no longer holds"), 1);
}

/// `tied` data on a guide and a material, and edits that reach them, a
/// raw sketch edit included (it reaches no record).
#[test]
fn d21_other_owners_and_raw_sketch_edits_agree() {
    let fx = ff::others();
    let mut doc = load(&fx);
    agree(&doc, "load");
    let guide = match ff::entity_by_sid(&doc, fx.sid("guide")) {
        Some(EntityRef::Guide(g)) => g,
        other => panic!("{other:?}"),
    };
    let material = match ff::entity_by_sid(&doc, fx.sid("material")) {
        Some(EntityRef::Material(m)) => m,
        other => panic!("{other:?}"),
    };
    doc.transform_guide(guide, &ff::shift(1.0)).unwrap();
    assert_eq!(agree(&doc, "move the guide"), 1);
    doc.set_material_alpha(material, 90).unwrap();
    assert_eq!(agree(&doc, "the material's alpha"), 2);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(agree(&doc, "undo both"), 0);

    // A free sketch with `tied` data, edited in place through its handle.
    let mut plain = Document::new();
    let s = ff::free_sketch(&mut plain, 0.0);
    let kit = crate::common::future_file::Kit::from_saved(&plain.save());
    let sid = ff::sid(&plain, EntityRef::Sketch(s));
    let i = kit.index_of("sketches", sid);
    let bytes = kit
        .feature(ff::Feature::new(
            "future-tied-sketch",
            "tied",
            &["sketches.future_ts"],
        ))
        .entry_key("sketches", i, "future_ts", "1")
        .finish();
    let mut doc = Document::load(&bytes).unwrap();
    assert_eq!(agree(&doc, "load the sketch"), 0);
    let s = match ff::entity_by_sid(&doc, sid) {
        Some(EntityRef::Sketch(s)) => s,
        other => panic!("{other:?}"),
    };
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(7.0, 7.0, 0.0), Point3::new(8.0, 7.0, 0.0))
        .unwrap();
    assert_eq!(agree(&doc, "a raw sketch edit"), 1);
}

/// What `newer_data` cost since the last call: (manifest builds, texture
/// images hashed), on this thread.
fn cost(last: &mut (u64, u64)) -> (u64, u64) {
    let now = kernel::carry::carry_cost_counts();
    let spent = (now.0 - last.0, now.1 - last.1);
    *last = now;
    spent
}

/// D21's cost: the manifest is built for `touched` only when the document
/// has `tied` rows and the change ring names one of their owners (or names
/// everything, or no longer reaches the cursor). Asking right after load,
/// after an edit of an owner with no `tied` data, and twice in a row costs
/// nothing; a document that carries nothing, or carries only `keep` data,
/// never pays.
#[test]
fn d21_newer_data_builds_the_manifest_only_when_a_tied_owner_is_named() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let mut last = kernel::carry::carry_cost_counts();
    assert_eq!(doc.newer_data().touched, 0);
    assert_eq!(cost(&mut last).0, 0, "right after load");

    // A board drawn through `sketch_mut` (unrecorded) is read whole once.
    let spare = ff::board(&mut doc, 20.0);
    doc.newer_data();
    cost(&mut last);
    doc.transform_object(spare, &ff::shift(1.0)).unwrap();
    doc.set_node_name(NodeId::Object(spare), Some("spare".into()))
        .unwrap();
    assert_eq!(doc.newer_data().touched, 0);
    assert_eq!(cost(&mut last).0, 0, "edits of an owner with no tied data");

    let b1 = obj(&doc, &fx, "box_1");
    doc.transform_object(b1, &ff::shift(0.5)).unwrap();
    assert_eq!(doc.newer_data().touched, 1);
    assert_eq!(cost(&mut last).0, 1, "one build for the named owner");
    assert_eq!(doc.newer_data().touched, 1);
    assert_eq!(cost(&mut last).0, 0, "asked again");

    // A document with no carried data, and one with `keep` data only.
    for mut doc in [Document::new(), load(&ff::keep())] {
        let mut last = kernel::carry::carry_cost_counts();
        let b = ff::board(&mut doc, 30.0);
        doc.transform_object(b, &ff::shift(1.0)).unwrap();
        assert_eq!(doc.newer_data().touched, 0);
        assert_eq!(cost(&mut last), (0, 0), "nothing tied, nothing paid");
    }
}

/// A textured material in a document with `tied` data: `fingerprint`
/// hashes the texture's image only when a `tied` material that uses it is
/// fingerprinted, not for an object's fingerprint, and not at load when no
/// `tied` material uses it.
#[test]
fn d13_texture_bytes_are_hashed_only_for_a_tied_material_that_uses_them() {
    let textured = |name: &str, byte: u8| {
        kernel::Material::textured(
            name,
            kernel::Rgba8::rgb(180, 120, 60),
            kernel::Texture {
                image: vec![0x89, 0x50, 0x4e, 0x47, byte, 2, 3, 4],
                format: kernel::ImageFormat::Png,
                world_size: [0.5, 1.5],
            },
        )
    };
    let mut plain = Document::new();
    let b = ff::board(&mut plain, 0.0);
    let wood = plain.add_material(textured("Wood", 1));
    let oak = plain.add_material(textured("Oak", 2));
    let face = plain.object(b).unwrap().faces().keys().next().unwrap();
    plain.paint_face(b, face, Some(wood)).unwrap();
    // A frame of its own, so the file needs no feature of this build.
    let frame = plain.face_default_uv_frame(b, face, [0.5, 1.5]);
    plain.set_face_uv_frame(b, face, frame).unwrap();
    let b_sid = ff::sid(&plain, EntityRef::Object(b));
    let oak_sid = ff::sid(&plain, EntityRef::Material(oak));
    let kit = crate::common::future_file::Kit::from_saved(&plain.save());
    let o = kit.index_of("objects", b_sid);
    let bytes = kit
        .feature(ff::Feature::new(
            "future-tied",
            "tied",
            &["objects.future_t"],
        ))
        .entry_key("objects", o, "future_t", "1")
        .finish();

    // Only an object is tied: no image is hashed, at load or after.
    let mut last = kernel::carry::carry_cost_counts();
    let mut doc = Document::load(&bytes).unwrap();
    assert_eq!(cost(&mut last).1, 0, "load hashes no image");
    let b = ff::object_by_sid(&doc, b_sid);
    doc.transform_object(b, &ff::shift(1.0)).unwrap();
    assert_eq!(doc.newer_data().touched, 1);
    assert_eq!(
        cost(&mut last).1,
        0,
        "an object's fingerprint hashes no image"
    );

    // A tied material: its own image only, not the other's.
    let kit = crate::common::future_file::Kit::from_saved(&plain.save());
    let m = kit.index_of("materials", oak_sid);
    let bytes = kit
        .feature(ff::Feature::new(
            "future-tied-mat",
            "tied",
            &["materials.future_m"],
        ))
        .entry_key("materials", m, "future_m", "1")
        .finish();
    let mut last = kernel::carry::carry_cost_counts();
    let mut doc = Document::load(&bytes).unwrap();
    assert_eq!(cost(&mut last).1, 1, "the tied material's one image");
    let oak = match ff::entity_by_sid(&doc, oak_sid) {
        Some(EntityRef::Material(m)) => m,
        other => panic!("{other:?}"),
    };
    doc.set_material_alpha(oak, 90).unwrap();
    assert_eq!(doc.newer_data().touched, 1);
    assert_eq!(cost(&mut last).1, 1, "again, for the edit");
}

/// D21. `touched` counts what a save to disk would drop, and a save closes
/// any open editing session first (`Document::session_closed`): entering
/// a posed placement of a definition whose member, definition and
/// placement hold `tied` data touches nothing, an edit inside the session
/// touches its owner, and undoing it touches nothing again.
#[test]
fn d21_an_open_session_counts_what_a_save_writes() {
    let mut plain = Document::new();
    let b = ff::board(&mut plain, 0.0);
    let (c, _, _) = plain.make_component(&[NodeId::Object(b)]).unwrap();
    let (i2, _) = plain.place_instance(c, ff::shift(3.0)).unwrap();
    let member = ff::sid(&plain, EntityRef::Object(b));
    let def = ff::sid(&plain, EntityRef::Component(c));
    let placed = ff::sid(&plain, EntityRef::Instance(i2));
    let kit = crate::common::future_file::Kit::from_saved(&plain.save());
    let (o, d, p) = (
        kit.index_of("objects", member),
        kit.index_of("components", def),
        kit.index_of("instances", placed),
    );
    let bytes = kit
        .feature(ff::Feature::new(
            "future-tied",
            "tied",
            &[
                "objects.future_t",
                "components.future_t",
                "instances.future_t",
            ],
        ))
        .entry_key("objects", o, "future_t", "1")
        .entry_key("components", d, "future_t", "1")
        .entry_key("instances", p, "future_t", "1")
        .finish();
    let mut doc = Document::load(&bytes).unwrap();
    assert_eq!(agree(&doc, "load"), 0);
    let Some(EntityRef::Instance(i)) = ff::entity_by_sid(&doc, placed) else {
        panic!("the placement");
    };
    doc.open_explode_session(i).unwrap();
    assert_eq!(agree(&doc, "enter the placement"), 0);
    let surfaced = ff::object_by_sid(&doc, member);
    doc.transform_object(surfaced, &ff::shift(0.5)).unwrap();
    assert!(agree(&doc, "move the member in the session") > 0);
    doc.undo().unwrap();
    assert_eq!(agree(&doc, "undo the move"), 0);
}
