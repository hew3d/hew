//! Executable specs for Update from Library (OW-2) meeting data from a
//! newer Hew (D18, D19) through the last-copy rule, beyond the direct case
//! in `library_update_newer_specs`:
//! - a nested definition whose replacement in place would retire the
//!   last other copy of a newer set is copied in fresh and kept instead,
//!   and the update goes through;
//! - a chain of bakes (baking a plain lone copy leaves a newer set with
//!   one copy in turn) skips the part, names it with `NewerNode`, and the
//!   predictor reports it;
//! - for the last-copy rule the status (`library_update_lock`) is a
//!   prediction and the update decides: a part the status reports can be
//!   taken (its new contents keep a copy), and a set placed twice, split
//!   between a definition and one nested in it, can be offered and still
//!   skipped;
//! - the copy a `NewerNode` refusal names is live in the document as it
//!   stands, also when the copy the rule met exists only part-way through
//!   a chain of bakes;
//! - a part the last-copy rule refuses is tried once more after the rest
//!   of the batch: a part refused on its own is taken when another part
//!   places the set again, asked before it or after.

use kernel::{
    ComponentId, Document, DocumentError, EntityRef, InsertOptions, InstanceId, LibraryProvenance,
    LibraryUpdate, NodeId, ObjectId, Plane, Point3, Transform, Vec3,
};

use crate::common::future_file::{self as ff, Feature, Kit};

fn digest(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for lane in 0..4u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ lane.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let at = lane as usize * 8;
        out[at..at + 8].copy_from_slice(&h.to_le_bytes());
    }
    out
}

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

fn boxed(doc: &mut Document, x: f64, h: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let c = [
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 1.0, 0.0, 0.0),
        Point3::new(x + 1.0, 1.0, 0.0),
        Point3::new(x, 1.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, h).expect("extrude").0
}

fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

fn prov(id: &str, hash: &str, item: &Document) -> LibraryProvenance {
    LibraryProvenance {
        source_id: id.to_string(),
        content_hash: hash.to_string(),
        prints: item.content_prints_by_sid(digest),
    }
}

fn insert(doc: &mut Document, item: &Document, p: LibraryProvenance, at: f64) {
    doc.insert_document(
        item,
        &InsertOptions {
            pose: shift(at),
            provenance: Some(p),
            origin: None,
            drawing: kernel::DrawingInsert::Skip,
            hidden_objects: Default::default(),
        },
    )
    .expect("insert");
}

fn update<'a>(def: ComponentId, item: &'a Document, p: LibraryProvenance) -> LibraryUpdate<'a> {
    LibraryUpdate {
        definition: def,
        item,
        provenance: p,
    }
}

fn is_newer(e: &DocumentError) -> bool {
    matches!(e, DocumentError::NewerNode { .. })
}

/// Where the newer set's `readonly` data sits.
#[derive(Clone, Copy, Debug)]
enum Newer {
    Definition,
    Member,
}

/// `doc` saved, the linked set `set` given a `readonly` feature where `at`
/// says, and reloaded. Returns the reloaded document and the sids of the
/// components named in `keep`, resolved again in it.
fn with_newer(
    doc: &Document,
    set: ComponentId,
    at: Newer,
    keep: &[ComponentId],
) -> (Document, Vec<ComponentId>) {
    let set_sid = ff::sid(doc, EntityRef::Component(set));
    let member_sid = ff::sid(
        doc,
        EntityRef::Object(doc.def_members(set).expect("live")[0]),
    );
    let sids: Vec<u64> = keep
        .iter()
        .map(|&c| ff::sid(doc, EntityRef::Component(c)))
        .collect();
    let kit = Kit::from_saved(&doc.save());
    let kit = match at {
        Newer::Definition => {
            let c = kit.index_of("components", set_sid);
            kit.feature(Feature::new(
                "future-ro",
                "readonly",
                &["components.future_ro"],
            ))
            .entry_key("components", c, "future_ro", "1")
        }
        Newer::Member => {
            let m = kit.index_of("objects", member_sid);
            kit.feature(Feature::new(
                "future-ro",
                "readonly",
                &["objects.future_ro"],
            ))
            .entry_key("objects", m, "future_ro", "1")
        }
    };
    let re = Document::load(&kit.finish()).expect("loads");
    let comps = sids
        .iter()
        .map(|&sid| match ff::entity_by_sid(&re, sid) {
            Some(EntityRef::Component(c)) => c,
            other => panic!("sid {sid}: {other:?}"),
        })
        .collect();
    (re, comps)
}

/// The world placement of `def` in `doc`.
fn world_copy(doc: &Document, def: ComponentId) -> InstanceId {
    doc.instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(def) && doc.instance_is_world(i))
        .expect("a world copy")
}

// ------------------------------------------------------ nested replacement

/// "Table" items whose definition places a nested "drawer" (a plain
/// component) holding a box and one copy of a linked set. v2 changes only
/// the drawer: the set's copy inside it is exploded into a plain box.
fn nested_items() -> (Document, Document) {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, 1.0);
    let (_, copy, _) = src.wrap_linked(NodeId::Object(o)).unwrap();
    let plain = boxed(&mut src, 3.0, 0.5);
    let (_, drawer_i, _) = src
        .make_component(&[NodeId::Instance(copy), NodeId::Object(plain)])
        .unwrap();
    let (_, table_i, _) = src.make_component(&[NodeId::Instance(drawer_i)]).unwrap();
    let v1 = src
        .extract_item(&[NodeId::Instance(table_i)], true)
        .unwrap();
    let v1 = Document::load(&v1.save()).unwrap();
    let mut v2 = v1.clone();
    let placed = v2
        .instance_ids()
        .into_iter()
        .find(|&i| v2.owner_definition(NodeId::Instance(i)).is_none())
        .expect("the item's placement");
    v2.open_explode_session(placed).unwrap();
    let drawer = v2
        .instance_ids()
        .into_iter()
        .find(|&i| {
            i != placed
                && v2.instance_is_world(i)
                && v2.instance_def(i).is_some_and(|d| !v2.is_linked_set(d))
        })
        .expect("the drawer, surfaced");
    v2.open_explode_session(drawer).unwrap();
    let inner = v2
        .instance_ids()
        .into_iter()
        .find(|&i| {
            v2.instance_is_world(i) && v2.instance_def(i).is_some_and(|d| v2.is_linked_set(d))
        })
        .expect("the set's copy, surfaced");
    v2.explode_instance(inner).unwrap();
    v2.close_explode_session().unwrap();
    v2.close_explode_session().unwrap();
    let v2 = Document::load(&v2.save()).unwrap();
    (v1, v2)
}

/// Updating the table would replace the nested drawer in place, retiring
/// the set's copy inside it and leaving the newer set with its one world
/// copy. The drawer is copied in fresh instead and kept as it was; the
/// table updates; the set and its world copy are untouched.
#[test]
fn a_nested_definition_whose_replacement_would_bake_a_newer_last_copy_is_kept() {
    for at in [Newer::Definition, Newer::Member] {
        let (v1, v2) = nested_items();
        let mut doc = Document::new();
        insert(&mut doc, &v1, prov("table", "t1", &v1), 0.0);
        let set = doc
            .component_ids()
            .into_iter()
            .find(|&c| doc.is_linked_set(c))
            .expect("the linked set");
        let table = doc
            .component_ids()
            .into_iter()
            .find(|&c| {
                !doc.is_linked_set(c)
                    && doc
                        .instance_ids()
                        .into_iter()
                        .any(|i| doc.instance_def(i) == Some(c) && doc.instance_is_world(i))
            })
            .expect("the table");
        let drawer = doc
            .component_ids()
            .into_iter()
            .find(|&c| c != set && c != table)
            .expect("the drawer");
        doc.place_instance(set, shift(8.0)).unwrap();
        let (mut doc, ids) = with_newer(&doc, set, at, &[set, table, drawer]);
        let (set, table, drawer) = (ids[0], ids[1], ids[2]);
        let lone = world_copy(&doc, set);
        let drawer_print = doc.content_print(drawer, digest).unwrap();
        let before = doc.state_hash();

        let (report, _) = doc
            .update_definitions_from_items(&[update(table, &v2, prov("table", "t2", &v2))], digest)
            .unwrap_or_else(|e| panic!("{at:?}: the update refused whole: {e:?}"));
        assert_eq!(report.updated, vec![table], "{at:?}: {report:?}");
        assert!(report.skipped.is_empty(), "{at:?}: {report:?}");
        assert!(report.kept.contains(&drawer), "{at:?}: {report:?}");
        assert!(!report.also_updated.contains(&drawer), "{at:?}: {report:?}");
        assert_eq!(
            doc.content_print(drawer, digest).unwrap(),
            drawer_print,
            "{at:?}: the drawer kept as it was"
        );
        assert!(doc.is_linked_set(set), "{at:?}: the set stays a set");
        assert_eq!(doc.instance_def(lone), Some(set), "{at:?}: not baked");
        assert!(
            doc.def_frozen(set).is_some()
                || doc
                    .node_frozen(NodeId::Object(doc.def_members(set).unwrap()[0]))
                    .is_some(),
            "{at:?}: data kept"
        );

        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), before, "{at:?}: undo restores");
    }
}

// ------------------------------------------------------- chain of bakes

/// "Table" items whose definition places one copy of linked set A; A's
/// contents are a group holding a box and the one copy of linked set B.
/// v2 explodes the copy of A and then the copy of B it held, so updating
/// to it retires the copy of A and places no B.
fn chain_items() -> (Document, Document) {
    let mut src = Document::new();
    let ob = boxed(&mut src, 0.0, 1.0);
    let (_, b_in, _) = src.wrap_linked(NodeId::Object(ob)).unwrap();
    let oa = boxed(&mut src, 3.0, 0.5);
    let (g, _) = src
        .group_nodes(&[NodeId::Object(oa), NodeId::Instance(b_in)])
        .unwrap();
    let (_, a_in, _) = src.wrap_linked(NodeId::Group(g)).unwrap();
    let (_, table_i, _) = src.make_component(&[NodeId::Instance(a_in)]).unwrap();
    let v1 = src
        .extract_item(&[NodeId::Instance(table_i)], true)
        .unwrap();
    let v1 = Document::load(&v1.save()).unwrap();
    let mut v2 = v1.clone();
    let placed = v2
        .instance_ids()
        .into_iter()
        .find(|&i| v2.owner_definition(NodeId::Instance(i)).is_none())
        .expect("the item's placement");
    v2.open_explode_session(placed).unwrap();
    let a = v2
        .instance_ids()
        .into_iter()
        .find(|&i| {
            i != placed
                && v2.instance_is_world(i)
                && v2.instance_def(i).is_some_and(|d| v2.is_linked_set(d))
        })
        .expect("A's copy, surfaced");
    v2.explode_instance(a).unwrap();
    // B's copy, copied out of A, goes too: the new table places no B.
    let b = v2
        .instance_ids()
        .into_iter()
        .find(|&i| {
            i != placed
                && v2.owner_definition(NodeId::Instance(i)).is_none()
                && v2.instance_def(i).is_some_and(|d| v2.is_linked_set(d))
        })
        .expect("B's copy, copied out");
    v2.explode_instance(b).unwrap();
    v2.close_explode_session().unwrap();
    let v2 = Document::load(&v2.save()).unwrap();
    (v1, v2)
}

/// Updating the table retires its copy of A, leaving A's world copy lone;
/// baking it copies B's one placement out into the world, leaving B (which
/// holds newer data) with one world copy, which may not be baked. The part
/// is skipped with `NewerNode` and nothing changes; the predictor says so.
#[test]
fn a_chain_of_bakes_that_meets_newer_data_skips_the_part() {
    for at in [Newer::Definition, Newer::Member] {
        let (v1, v2) = chain_items();
        let mut doc = Document::new();
        insert(&mut doc, &v1, prov("table", "t1", &v1), 0.0);
        let table = doc
            .component_ids()
            .into_iter()
            .find(|&c| !doc.is_linked_set(c))
            .expect("the table");
        let a = doc
            .component_ids()
            .into_iter()
            .find(|&c| {
                doc.is_linked_set(c)
                    && doc
                        .def_member_nodes(c)
                        .is_some_and(|m| m.iter().any(|n| matches!(n, NodeId::Group(_))))
            })
            .expect("A");
        let b = doc
            .component_ids()
            .into_iter()
            .find(|&c| c != table && c != a)
            .expect("B");
        doc.place_instance(a, shift(8.0)).unwrap();
        let (mut doc, ids) = with_newer(&doc, b, at, &[table, a, b]);
        let (table, a, b) = (ids[0], ids[1], ids[2]);
        assert_eq!(doc.definition_usage(a), 2, "{at:?}: two copies of A");
        let lone_a = world_copy(&doc, a);
        let before = doc.state_hash();
        let depth = doc.undo_depth();

        let lock = doc.library_update_lock(table);
        assert!(
            lock.as_ref().is_some_and(is_newer),
            "{at:?}: expected NewerNode, got {lock:?}"
        );

        let (report, _) = doc
            .update_definitions_from_items(&[update(table, &v2, prov("table", "t2", &v2))], digest)
            .unwrap_or_else(|e| panic!("{at:?}: the update refused whole: {e:?}"));
        assert!(report.updated.is_empty(), "{at:?}: {report:?}");
        assert!(
            matches!(&report.skipped[..], [(d, e)] if *d == table && is_newer(e)),
            "{at:?}: {report:?}"
        );
        assert_eq!(doc.state_hash(), before, "{at:?}: untouched");
        assert_eq!(doc.undo_depth(), depth, "{at:?}: nothing recorded");
        assert_eq!(doc.instance_def(lone_a), Some(a), "{at:?}: A not baked");
        assert!(doc.is_linked_set(b), "{at:?}: B stays a set");
    }
}

// --------------------------------------------- the status and a set, twice

/// Where the old contents hold the two copies of the set.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// Both among the table's own members.
    Direct,
    /// One among the table's members, one inside its nested drawer.
    Split,
}

/// "Table" items whose old contents place linked set S twice, as `held`
/// says. v2 keeps `keep` (0 or 1) of those copies, the table's own one
/// first, and explodes or deletes the others.
fn twice_items(held: Held, keep: usize) -> (Document, Document) {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, 1.0);
    let (_, c1, _) = src.wrap_linked(NodeId::Object(o)).unwrap();
    let s = src.instance_def(c1).unwrap();
    let c2 = src.place_instance(s, shift(2.0)).unwrap().0;
    let plain = boxed(&mut src, 5.0, 0.5);
    let table_members = match held {
        Held::Direct => vec![
            NodeId::Instance(c1),
            NodeId::Instance(c2),
            NodeId::Object(plain),
        ],
        Held::Split => {
            let (_, drawer_i, _) = src
                .make_component(&[NodeId::Instance(c2), NodeId::Object(plain)])
                .unwrap();
            vec![NodeId::Instance(c1), NodeId::Instance(drawer_i)]
        }
    };
    let (_, table_i, _) = src.make_component(&table_members).unwrap();
    let v1 = src
        .extract_item(&[NodeId::Instance(table_i)], true)
        .unwrap();
    let v1 = Document::load(&v1.save()).unwrap();

    let mut v2 = v1.clone();
    let placed = v2
        .instance_ids()
        .into_iter()
        .find(|&i| v2.owner_definition(NodeId::Instance(i)).is_none())
        .expect("the item's placement");
    let copies = |d: &Document| -> Vec<InstanceId> {
        d.instance_ids()
            .into_iter()
            .filter(|&i| {
                i != placed
                    && d.instance_pose(i) != Some(shift(20.0))
                    && d.instance_is_world(i)
                    && d.instance_def(i).is_some_and(|c| d.is_linked_set(c))
            })
            .collect()
    };
    // A spare copy beside the table keeps the set from dropping to one
    // copy while the table's are exploded; the update reads only the table.
    let set_in_item = copies_of_set(&v2);
    v2.place_instance(set_in_item, shift(20.0)).unwrap();
    v2.open_explode_session(placed).unwrap();
    match held {
        Held::Direct => {
            for &i in copies(&v2).iter().skip(keep) {
                v2.explode_instance(i).unwrap();
            }
        }
        Held::Split => {
            let drawer = v2
                .instance_ids()
                .into_iter()
                .find(|&i| {
                    i != placed
                        && v2.instance_is_world(i)
                        && v2.instance_def(i).is_some_and(|c| !v2.is_linked_set(c))
                })
                .expect("the drawer, surfaced");
            let own = copies(&v2);
            v2.open_explode_session(drawer).unwrap();
            let inner: Vec<InstanceId> = copies(&v2)
                .into_iter()
                .filter(|i| !own.contains(i))
                .collect();
            assert_eq!(inner.len(), 1, "the drawer's copy");
            v2.explode_instance(inner[0]).unwrap();
            v2.close_explode_session().unwrap();
            if keep == 0 {
                for i in copies(&v2) {
                    v2.explode_instance(i).unwrap();
                }
            }
        }
    }
    v2.close_explode_session().unwrap();
    let v2 = Document::load(&v2.save()).unwrap();
    let placed = v2
        .instance_ids()
        .into_iter()
        .find(|&i| v2.instance_def(i).is_some_and(|c| !v2.is_linked_set(c)))
        .expect("the item's placement");
    let table = v2.instance_def(placed).unwrap();
    assert_eq!(
        set_copies_under(&v2, table),
        keep,
        "{held:?}: copies v2's table places"
    );
    (v1, v2)
}

/// Copies of linked sets anywhere in `def`'s contents, nested plain
/// definitions and groups included.
fn set_copies_under(d: &Document, def: ComponentId) -> usize {
    let mut nodes = d.def_member_nodes(def).expect("live");
    let mut n = 0;
    while let Some(node) = nodes.pop() {
        match node {
            NodeId::Instance(i) => {
                let c = d.instance_def(i).expect("live");
                if d.is_linked_set(c) {
                    n += 1;
                } else {
                    nodes.extend(d.def_member_nodes(c).expect("live"));
                }
            }
            NodeId::Group(g) => nodes.extend(d.group_members(g).expect("live")),
            NodeId::Object(_) => {}
        }
    }
    n
}

fn copies_of_set(d: &Document) -> ComponentId {
    d.component_ids()
        .into_iter()
        .find(|&c| d.is_linked_set(c))
        .expect("the linked set")
}

/// A document holding `held`'s v1 table, with one more world copy of its
/// set when `world`; returns it with the set, the table and v2.
fn twice_doc(
    held: Held,
    keep: usize,
    world: bool,
) -> (Document, ComponentId, ComponentId, Document) {
    let (v1, v2) = twice_items(held, keep);
    let mut doc = Document::new();
    insert(&mut doc, &v1, prov("table", "t1", &v1), 0.0);
    let set = copies_of_set(&doc);
    assert_eq!(doc.definition_usage(set), 2, "{held:?}: two held copies");
    let table = doc
        .component_ids()
        .into_iter()
        .find(|&c| {
            !doc.is_linked_set(c)
                && doc
                    .instance_ids()
                    .into_iter()
                    .any(|i| doc.instance_def(i) == Some(c) && doc.instance_is_world(i))
        })
        .expect("the table");
    if world {
        doc.place_instance(set, shift(12.0)).unwrap();
    }
    (doc, set, table, v2)
}

/// What the status says of the table and what updating it alone does,
/// for each case of `held` with v2 keeping each of `keeps` copies, with
/// and without a world copy, and with the newer data on the set's
/// definition and on its member: `(case, the status's answer, the
/// update's)`, each `"none"`, `"newer"`, `"taken"` or the report.
fn status_and_update(held: Held, keeps: &[usize]) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for &keep in keeps {
        for world in [false, true] {
            for at in [Newer::Definition, Newer::Member] {
                let case = format!("{held:?} keep={keep} world={world} {at:?}");
                let (doc, set, table, v2) = twice_doc(held, keep, world);
                let (mut doc, ids) = with_newer(&doc, set, at, &[table]);
                let table = ids[0];
                let lock = match doc.library_update_lock(table) {
                    None => "none".to_string(),
                    Some(e) if is_newer(&e) => "newer".to_string(),
                    Some(e) => format!("{e:?}"),
                };
                let (report, _) = doc
                    .update_definitions_from_items(
                        &[update(table, &v2, prov("table", "t2", &v2))],
                        digest,
                    )
                    .unwrap_or_else(|e| panic!("{case}: the update refused whole: {e:?}"));
                let outcome = if report.updated == vec![table] && report.skipped.is_empty() {
                    "taken".to_string()
                } else if report.updated.is_empty()
                    && matches!(&report.skipped[..], [(d, e)] if *d == table && is_newer(e))
                {
                    "newer".to_string()
                } else {
                    format!("{report:?}")
                };
                out.push((case, lock, outcome));
            }
        }
    }
    out
}

/// Every case of `held` and `keeps`, with the status's answer and the
/// update's that `expect(keep, world)` gives; fails on any other answer,
/// and when no case ran.
fn assert_status_and_update(
    held: Held,
    keeps: &[usize],
    expect: impl Fn(usize, bool) -> (&'static str, &'static str),
) {
    let got = status_and_update(held, keeps);
    assert_eq!(got.len(), keeps.len() * 4, "{held:?}: every case ran");
    let mut want = Vec::new();
    for &keep in keeps {
        for world in [false, true] {
            for at in [Newer::Definition, Newer::Member] {
                let (lock, outcome) = expect(keep, world);
                want.push((
                    format!("{held:?} keep={keep} world={world} {at:?}"),
                    lock.to_string(),
                    outcome.to_string(),
                ));
            }
        }
    }
    assert_eq!(got, want, "(case, status, update)");
}

/// Both of the newer set's old copies are among the table's own members,
/// with or without a world copy. Taking the old contents away takes both,
/// so the status reports the table in every case. The update skips it with
/// `NewerNode` unless the new contents keep a copy and the set has its
/// world copy: then nothing is baked and the update takes the table though
/// the status reported it (the prediction is stricter here). Without the
/// world copy the old contents alone place the set, and a set they alone
/// place that newer data freezes refuses the update whatever the new
/// contents hold, as a lock does (OW-1).
#[test]
fn a_newer_set_placed_twice_among_the_members_is_reported_and_taken_only_with_a_world_copy_and_one_kept()
 {
    assert_status_and_update(Held::Direct, &[0, 1], |keep, world| match (keep, world) {
        (1, true) => ("newer", "taken"),
        _ => ("newer", "newer"),
    });
}

/// One of the two old copies sits inside the table's nested drawer, which
/// the update replaces in place in the same step, and the new contents keep
/// one copy: the status offers the table, and the update takes it.
#[test]
fn a_split_pair_of_a_newer_set_is_offered_and_taken_when_the_new_contents_keep_one_copy() {
    assert_status_and_update(Held::Split, &[1], |_, _| ("none", "taken"));
}

/// The status is a prediction for the last-copy rule and the update
/// decides. With the two old copies split between the table and its nested
/// drawer and the new contents placing the set nowhere, neither definition
/// alone takes both away, so the status offers the table; the update, which
/// replaces both in one step, skips it with `NewerNode` and leaves the
/// document as it was. In a batch the other parts still go through.
#[test]
fn a_split_pair_of_a_newer_set_is_offered_but_skipped_when_the_new_contents_drop_both() {
    for world in [false, true] {
        for at in [Newer::Definition, Newer::Member] {
            let case = format!("world={world} {at:?}");
            let (mut doc, set, table, v2) = twice_doc(Held::Split, 0, world);
            let (chair_v1, chair_v2) = (chair_item(0.5), chair_item(0.8));
            let before_chair = doc.component_ids();
            insert(&mut doc, &chair_v1, prov("chair", "c1", &chair_v1), 30.0);
            let chair = doc
                .component_ids()
                .into_iter()
                .find(|c| !before_chair.contains(c))
                .expect("the chair");
            let (mut doc, ids) = with_newer(&doc, set, at, &[table, chair]);
            let (table, chair) = (ids[0], ids[1]);
            let before = doc.state_hash();
            let depth = doc.undo_depth();

            let lock = doc.library_update_lock(table);
            assert!(lock.is_none(), "{case}: {lock:?}");

            let (report, _) = doc
                .update_definitions_from_items(
                    &[update(table, &v2, prov("table", "t2", &v2))],
                    digest,
                )
                .unwrap_or_else(|e| panic!("{case}: the update refused whole: {e:?}"));
            assert!(report.updated.is_empty(), "{case}: {report:?}");
            assert!(
                matches!(&report.skipped[..], [(d, e)] if *d == table && is_newer(e)),
                "{case}: {report:?}"
            );
            assert_eq!(doc.state_hash(), before, "{case}: untouched");
            assert_eq!(doc.undo_depth(), depth, "{case}: nothing recorded");

            let (report, _) = doc
                .update_definitions_from_items(
                    &[
                        update(table, &v2, prov("table", "t2", &v2)),
                        update(chair, &chair_v2, prov("chair", "c2", &chair_v2)),
                    ],
                    digest,
                )
                .unwrap_or_else(|e| panic!("{case}: the batch refused whole: {e:?}"));
            assert_eq!(report.updated, vec![chair], "{case}: {report:?}");
            assert!(
                matches!(&report.skipped[..], [(d, e)] if *d == table && is_newer(e)),
                "{case}: {report:?}"
            );
            assert_ne!(doc.state_hash(), before, "{case}: the chair changed");
            assert_eq!(doc.undo_depth(), depth + 1, "{case}: one step");
            doc.undo().unwrap();
            assert_eq!(doc.state_hash(), before, "{case}: undo restores");
        }
    }
}

/// A one-box component item of height `h`.
fn chair_item(h: f64) -> Document {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, h);
    let (_, i, _) = src.make_component(&[NodeId::Object(o)]).unwrap();
    let item = src.extract_item(&[NodeId::Instance(i)], true).unwrap();
    Document::load(&item.save()).unwrap()
}

/// The split shape with a user's lock on the set in place of newer data. A
/// plain lock is no prediction: a table the update would skip has a status
/// that is not `None`.
#[test]
fn a_split_pair_of_a_locked_set_is_not_offered_when_the_update_would_skip_it() {
    let mut broken: Vec<String> = Vec::new();
    for keep in [0, 1] {
        for world in [false, true] {
            let case = format!("keep={keep} world={world}");
            let (mut doc, set, table, v2) = twice_doc(Held::Split, keep, world);
            let member = doc.def_members(set).expect("live")[0];
            doc.set_nodes_locked(&[NodeId::Object(member)], true)
                .unwrap();
            let lock = doc.library_update_lock(table);
            let (report, _) = doc
                .update_definitions_from_items(
                    &[update(table, &v2, prov("table", "t2", &v2))],
                    digest,
                )
                .unwrap_or_else(|e| panic!("{case}: the update refused whole: {e:?}"));
            // Not vacuous: the lock is in the old contents, so every case
            // is one the update skips.
            assert!(!report.skipped.is_empty(), "{case}: {report:?}");
            if !report.skipped.is_empty() && lock.is_none() {
                broken.push(format!("{case}: offered, but {report:?}"));
            }
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

// ------------------------------------------- the node a refusal names

/// A "cabinet" item: a component placing a nested plain component that
/// holds one box of height `h`. Updating it places new instances.
fn cabinet_item(h: f64) -> Document {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, h);
    let (_, inner, _) = src.make_component(&[NodeId::Object(o)]).unwrap();
    let (_, i, _) = src.make_component(&[NodeId::Instance(inner)]).unwrap();
    let item = src.extract_item(&[NodeId::Instance(i)], true).unwrap();
    Document::load(&item.save()).unwrap()
}

/// Whether `e` is `NewerNode` naming a live copy of `set` in `doc`.
fn names_a_live_copy_of(doc: &Document, e: &DocumentError, set: ComponentId) -> bool {
    matches!(e, DocumentError::NewerNode { node: NodeId::Instance(i), .. }
        if doc.instance_def(*i) == Some(set))
}

/// In the chain of bakes the copy of B the update would leave lone exists
/// only once A's world copy is baked, in a state that is thrown away. The
/// refusal names a copy of B that is live in the document as it stands
/// (the one inside A), from the status and from the update, also when
/// another part in the batch places new instances.
#[test]
fn a_chain_of_bakes_names_a_live_copy_of_the_newer_set() {
    for at in [Newer::Definition, Newer::Member] {
        let (v1, v2) = chain_items();
        let (cab_v1, cab_v2) = (cabinet_item(0.5), cabinet_item(0.8));
        let mut doc = Document::new();
        insert(&mut doc, &v1, prov("table", "t1", &v1), 0.0);
        let table = doc
            .component_ids()
            .into_iter()
            .find(|&c| !doc.is_linked_set(c))
            .expect("the table");
        let a = doc
            .component_ids()
            .into_iter()
            .find(|&c| {
                doc.is_linked_set(c)
                    && doc
                        .def_member_nodes(c)
                        .is_some_and(|m| m.iter().any(|n| matches!(n, NodeId::Group(_))))
            })
            .expect("A");
        let b = doc
            .component_ids()
            .into_iter()
            .find(|&c| c != table && c != a)
            .expect("B");
        doc.place_instance(a, shift(8.0)).unwrap();
        let before_cab = doc.component_ids();
        insert(&mut doc, &cab_v1, prov("cabinet", "c1", &cab_v1), 20.0);
        let cabinet = doc
            .component_ids()
            .into_iter()
            .find(|&c| {
                !before_cab.contains(&c)
                    && doc
                        .instance_ids()
                        .into_iter()
                        .any(|i| doc.instance_def(i) == Some(c))
            })
            .expect("the cabinet");
        let (mut doc, ids) = with_newer(&doc, b, at, &[table, b, cabinet]);
        let (table, b, cabinet) = (ids[0], ids[1], ids[2]);

        let lock = doc.library_update_lock(table).expect("reported");
        assert!(
            names_a_live_copy_of(&doc, &lock, b),
            "{at:?}: the status names {lock:?}"
        );

        let (report, _) = doc
            .update_definitions_from_items(&[update(table, &v2, prov("table", "t2", &v2))], digest)
            .unwrap_or_else(|e| panic!("{at:?}: the update refused whole: {e:?}"));
        assert!(
            matches!(&report.skipped[..], [(d, e)] if *d == table && names_a_live_copy_of(&doc, e, b)),
            "{at:?}: {report:?}"
        );

        let (report, _) = doc
            .update_definitions_from_items(
                &[
                    update(table, &v2, prov("table", "t2", &v2)),
                    update(cabinet, &cab_v2, prov("cabinet", "c2", &cab_v2)),
                ],
                digest,
            )
            .unwrap_or_else(|e| panic!("{at:?}: the batch refused whole: {e:?}"));
        assert_eq!(report.updated, vec![cabinet], "{at:?}: {report:?}");
        assert!(
            matches!(&report.skipped[..], [(d, e)] if *d == table && names_a_live_copy_of(&doc, e, b)),
            "{at:?}: {report:?}"
        );
    }
}

// ------------------------------------------------ the order of a batch

/// The component of `doc` named `name`.
fn def_named(doc: &Document, name: &str) -> ComponentId {
    doc.component_ids()
        .into_iter()
        .find(|&c| doc.component_name(c) == Some(name))
        .unwrap_or_else(|| panic!("no component named {name}"))
}

/// The instance placed in the world, or surfaced by an open session, whose
/// definition is `def`.
fn surfaced(doc: &Document, def: ComponentId) -> InstanceId {
    doc.instance_ids()
        .into_iter()
        .find(|&i| doc.instance_is_world(i) && doc.instance_def(i) == Some(def))
        .expect("surfaced")
}

/// Explodes the one copy of linked set `set` inside `part`, itself placed
/// in `outer`'s world copy, through two sessions.
fn explode_set_copy_in(
    doc: &mut Document,
    outer: ComponentId,
    part: ComponentId,
    set: ComponentId,
) {
    let o = surfaced(doc, outer);
    doc.open_explode_session(o).unwrap();
    let p = surfaced(doc, part);
    doc.open_explode_session(p).unwrap();
    let before: Vec<InstanceId> = doc.instance_ids();
    let copy = before
        .into_iter()
        .find(|&i| {
            doc.instance_is_world(i)
                && doc.instance_def(i) == Some(set)
                && doc.instance_pose(i) != Some(shift(30.0))
        })
        .expect("the set's copy, surfaced");
    doc.explode_instance(copy).unwrap();
    doc.close_explode_session().unwrap();
    doc.close_explode_session().unwrap();
}

/// A "rack" item: "Rack" places parts "A" and "B", each holding a box and
/// one copy of linked set S. v2 is v1 with A's copy exploded.
fn rack_items() -> (Document, Document) {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, 1.0);
    let (_, s1, _) = src.wrap_linked(NodeId::Object(o)).unwrap();
    let s = src.instance_def(s1).unwrap();
    let s2 = src.place_instance(s, shift(2.0)).unwrap().0;
    let box_a = boxed(&mut src, 4.0, 0.5);
    let box_b = boxed(&mut src, 6.0, 0.7);
    let (a, a_i, _) = src
        .make_component(&[NodeId::Instance(s1), NodeId::Object(box_a)])
        .unwrap();
    let (b, b_i, _) = src
        .make_component(&[NodeId::Instance(s2), NodeId::Object(box_b)])
        .unwrap();
    src.set_component_name(a, Some("A".into())).unwrap();
    src.set_component_name(b, Some("B".into())).unwrap();
    let (rack, rack_i, _) = src
        .make_component(&[NodeId::Instance(a_i), NodeId::Instance(b_i)])
        .unwrap();
    src.set_component_name(rack, Some("Rack".into())).unwrap();
    let v1 = src.extract_item(&[NodeId::Instance(rack_i)], true).unwrap();
    let v1 = Document::load(&v1.save()).unwrap();
    let mut v2 = v1.clone();
    let (rack, a) = (def_named(&v2, "Rack"), def_named(&v2, "A"));
    let s = copies_of_set(&v2);
    // A spare copy keeps the set from dropping to one copy meanwhile.
    v2.place_instance(s, shift(30.0)).unwrap();
    explode_set_copy_in(&mut v2, rack, a, s);
    let v2 = Document::load(&v2.save()).unwrap();
    (v1, v2)
}

/// Parts A and B of one rack each held a copy of newer set S, and S has a
/// world copy. Here B's copy was exploded, so S has A's copy and the world
/// one. Updating A takes its copy away, which alone would leave the world
/// copy lone; updating B places a copy again. Asked together, in either
/// order, both parts update and S keeps two copies: A is tried again
/// after B.
#[test]
fn a_part_the_last_copy_rule_refuses_is_taken_when_another_part_places_the_set_again() {
    for at in [Newer::Definition, Newer::Member] {
        for a_first in [true, false] {
            let case = format!("{at:?} a_first={a_first}");
            let (v1, v2) = rack_items();
            let mut doc = Document::new();
            insert(&mut doc, &v1, prov("rack", "r1", &v1), 0.0);
            let (rack, a, b) = (
                def_named(&doc, "Rack"),
                def_named(&doc, "A"),
                def_named(&doc, "B"),
            );
            let s = copies_of_set(&doc);
            doc.place_instance(s, shift(12.0)).unwrap();
            explode_set_copy_in(&mut doc, rack, b, s);
            assert_eq!(
                doc.definition_usage(s),
                2,
                "{case}: A's copy and the world's"
            );
            let (mut doc, ids) = with_newer(&doc, s, at, &[a, b, s]);
            let (a, b, s) = (ids[0], ids[1], ids[2]);
            let before = doc.state_hash();

            let (ua, ub) = (
                update(a, &v2, prov("rack", "r2", &v2)),
                update(b, &v2, prov("rack", "r2", &v2)),
            );
            let (batch, order) = if a_first {
                ([ua, ub], vec![a, b])
            } else {
                ([ub, ua], vec![b, a])
            };
            let (report, _) = doc
                .update_definitions_from_items(&batch, digest)
                .unwrap_or_else(|e| panic!("{case}: the batch refused whole: {e:?}"));
            assert_eq!(report.updated, order, "{case}: {report:?}");
            assert!(report.skipped.is_empty(), "{case}: {report:?}");
            assert!(doc.is_linked_set(s), "{case}: S stays a set");
            assert_eq!(
                doc.definition_usage(s),
                2,
                "{case}: B's copy and the world's"
            );
            doc.undo().unwrap();
            assert_eq!(doc.state_hash(), before, "{case}: undo restores");
        }
    }
}
