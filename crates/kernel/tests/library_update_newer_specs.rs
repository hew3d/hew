//! Executable specs for Update from Library (OW-2) meeting data from a
//! newer Hew (future-proof-files D18, D19) through the last-copy rule.
//!
//! The contract under test:
//! - `Document::update_definitions_from_items` has no error of its own
//!   ("every refusal is per definition, in the report"). A part whose old
//!   contents hold a copy of a linked set, leaving that set with one world
//!   copy whose set holds `readonly` data, cannot have that copy baked
//!   (D19), so that part is skipped and named with `NewerNode`; the rest
//!   of the batch updates in one undo step;
//! - `Document::library_update_lock` (and `library_links().frozen`, which
//!   the status the app shows is built from) predicts that skip here, where
//!   the copy is in the part's own old contents. For the last-copy rule the
//!   status is a prediction, read from one part's old contents, and the
//!   update decides (`library_update_newer_chain_specs` has the cases where
//!   the two differ);
//! - the skipped part, the set and its last copy are left exactly as they
//!   were; undo of the step restores the prior state exactly; the
//!   readonly data still saves.

use std::collections::BTreeMap;

use kernel::{
    ComponentId, Document, DocumentError, EntityRef, InsertOptions, InstanceId, KernelOp,
    LibraryProvenance, LibraryUpdate, NodeId, ObjectId, Plane, Point3, Transform, Vec3,
};

use crate::common::future_file::{self as ff, Feature, Kit};

// ------------------------------------------------------------- helpers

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

fn print(doc: &Document, c: ComponentId) -> String {
    doc.content_print(c, digest).expect("print")
}

fn update<'a>(def: ComponentId, item: &'a Document, p: LibraryProvenance) -> LibraryUpdate<'a> {
    LibraryUpdate {
        definition: def,
        item,
        provenance: p,
    }
}

/// The "table" items: v1 holds one copy of a linked set (a board); v2 is
/// the same table with that copy exploded into a plain board, so updating
/// to v2 retires the copy.
fn table_items() -> (Document, Document) {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, 1.0);
    let (_, copy, _) = src.wrap_linked(NodeId::Object(o)).unwrap();
    let (_, table_i, _) = src.make_component(&[NodeId::Instance(copy)]).unwrap();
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
    let inner = v2
        .instance_ids()
        .into_iter()
        .find(|&i| i != placed && v2.instance_def(i).is_some_and(|d| v2.is_linked_set(d)))
        .expect("the copy, surfaced");
    v2.explode_instance(inner).unwrap();
    v2.close_explode_session().unwrap();
    let v2 = Document::load(&v2.save()).unwrap();
    (v1, v2)
}

/// The "shelf" items: one box, then the same box taller.
fn shelf_items() -> (Document, Document) {
    let mut src = Document::new();
    let o = boxed(&mut src, 0.0, 0.2);
    let (_, i, _) = src.make_component(&[NodeId::Object(o)]).unwrap();
    let v1 = src.extract_item(&[NodeId::Instance(i)], true).unwrap();
    let v1 = Document::load(&v1.save()).unwrap();
    let mut v2 = v1.clone();
    let c = v2.component_ids()[0];
    let m = v2.def_members(c).unwrap()[0];
    let face = v2
        .object(m)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .unwrap();
    v2.apply_def_op(
        c,
        m,
        KernelOp::PushPull {
            face,
            distance: 0.1,
        },
    )
    .unwrap();
    let v2 = Document::load(&v2.save()).unwrap();
    (v1, v2)
}

/// Where the linked set's `readonly` data sits.
#[derive(Clone, Copy, Debug)]
enum Newer {
    /// On the set's definition row.
    Definition,
    /// On the board Object inside the set.
    Member,
}

struct Fixture {
    doc: Document,
    table: ComponentId,
    shelf: ComponentId,
    set: ComponentId,
    /// The set's copy standing alone in the model (its other copy is
    /// inside the table).
    lone: InstanceId,
    table_v2: Document,
    shelf_v2: Document,
}

/// A model holding an inserted table (whose contents place one copy of a
/// linked set), the set's second copy standing alone, and an inserted
/// shelf; the set carries `readonly` data from a newer Hew where `at`
/// says. Updating the table to v2 retires the copy inside it and would
/// leave the set with its one world copy, which the last-copy rule bakes.
fn fixture(at: Newer) -> Fixture {
    let (table_v1, table_v2) = table_items();
    let (shelf_v1, shelf_v2) = shelf_items();
    let mut doc = Document::new();
    insert(&mut doc, &table_v1, prov("table", "t1", &table_v1), 0.0);
    let set = doc
        .component_ids()
        .into_iter()
        .find(|&c| doc.is_linked_set(c))
        .expect("the linked set");
    let table = doc
        .component_ids()
        .into_iter()
        .find(|&c| c != set)
        .expect("the table");
    doc.place_instance(set, shift(8.0)).unwrap();
    insert(&mut doc, &shelf_v1, prov("shelf", "s1", &shelf_v1), 12.0);
    let set_sid = ff::sid(&doc, EntityRef::Component(set));
    let table_sid = ff::sid(&doc, EntityRef::Component(table));
    let member_sid = ff::sid(
        &doc,
        EntityRef::Object(doc.def_members(set).expect("live")[0]),
    );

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
    let doc = Document::load(&kit.finish()).expect("loads");
    let comp = |sid: u64| match ff::entity_by_sid(&doc, sid) {
        Some(EntityRef::Component(c)) => c,
        other => panic!("sid {sid}: {other:?}"),
    };
    let (set, table) = (comp(set_sid), comp(table_sid));
    let shelf = doc
        .component_ids()
        .into_iter()
        .find(|&c| c != set && c != table)
        .expect("the shelf");
    let lone = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(set) && doc.instance_is_world(i))
        .expect("the set's world copy");
    assert_eq!(doc.definition_usage(set), 2, "{at:?}: two copies");
    Fixture {
        doc,
        table,
        shelf,
        set,
        lone,
        table_v2,
        shelf_v2,
    }
}

fn is_newer(e: &DocumentError) -> bool {
    matches!(e, DocumentError::NewerNode { .. })
}

/// Whether the set still carries its `readonly` data in what a save
/// writes: reloaded, its contents are still frozen by newer data.
fn set_still_carries(doc: &Document, set: ComponentId, at: Newer) -> bool {
    let set_sid = ff::sid(doc, EntityRef::Component(set));
    let re = Document::load(&doc.save()).expect("reloads");
    let Some(EntityRef::Component(c)) = ff::entity_by_sid(&re, set_sid) else {
        return false;
    };
    match at {
        Newer::Definition => re.library_update_lock(c).is_some() || re.def_frozen(c).is_some(),
        Newer::Member => {
            let m = re.def_members(c).expect("live")[0];
            re.node_frozen(NodeId::Object(m)).is_some()
        }
    }
}

// ---------------------------------------------------------------- specs

/// The batch: the table is skipped and named with `NewerNode`, the shelf
/// updates, one undo step; the table, the set and its world copy are as
/// they were; undo restores the exact prior state; the data still saves.
#[test]
fn a_part_whose_update_would_bake_a_newer_last_copy_is_skipped_and_the_rest_update() {
    for at in [Newer::Definition, Newer::Member] {
        let mut fx = fixture(at);
        let doc = &mut fx.doc;
        let before = doc.state_hash();
        let depth = doc.undo_depth();
        let table_print = print(doc, fx.table);
        let table_members = doc.def_member_nodes(fx.table).unwrap();

        let (report, _) = doc
            .update_definitions_from_items(
                &[
                    update(fx.table, &fx.table_v2, prov("table", "t2", &fx.table_v2)),
                    update(fx.shelf, &fx.shelf_v2, prov("shelf", "s2", &fx.shelf_v2)),
                ],
                digest,
            )
            .unwrap_or_else(|e| panic!("{at:?}: the update refused whole: {e:?}"));
        assert_eq!(report.updated, vec![fx.shelf], "{at:?}: {report:?}");
        assert_eq!(report.skipped.len(), 1, "{at:?}: {report:?}");
        assert_eq!(report.skipped[0].0, fx.table, "{at:?}");
        assert!(is_newer(&report.skipped[0].1), "{at:?}: {report:?}");
        assert_eq!(doc.undo_depth(), depth + 1, "{at:?}: one step");
        assert_eq!(print(doc, fx.table), table_print, "{at:?}: table untouched");
        assert_eq!(doc.def_member_nodes(fx.table).unwrap(), table_members);
        assert_eq!(doc.definition_usage(fx.set), 2, "{at:?}: set untouched");
        assert_eq!(doc.instance_def(fx.lone), Some(fx.set), "{at:?}: not baked");
        assert_eq!(
            print(doc, fx.shelf),
            print(&fx.shelf_v2, fx.shelf_v2.component_ids()[0]),
            "{at:?}: the shelf updated"
        );
        assert!(set_still_carries(doc, fx.set, at), "{at:?}: data kept");

        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), before, "{at:?}: undo restores");
        assert!(set_still_carries(doc, fx.set, at), "{at:?}: data kept");
    }
}

/// The single-part update: the same skip, nothing recorded, document
/// untouched.
#[test]
fn updating_only_that_part_skips_it_and_changes_nothing() {
    for at in [Newer::Definition, Newer::Member] {
        let mut fx = fixture(at);
        let doc = &mut fx.doc;
        let before = doc.state_hash();
        let depth = doc.undo_depth();
        let (report, _) = doc
            .update_definitions_from_items(
                &[update(
                    fx.table,
                    &fx.table_v2,
                    prov("table", "t2", &fx.table_v2),
                )],
                digest,
            )
            .unwrap_or_else(|e| panic!("{at:?}: the update refused whole: {e:?}"));
        assert!(report.updated.is_empty(), "{at:?}: {report:?}");
        assert!(
            matches!(&report.skipped[..], [(d, e)] if *d == fx.table && is_newer(e)),
            "{at:?}: {report:?}"
        );
        assert_eq!(doc.state_hash(), before, "{at:?}: untouched");
        assert_eq!(doc.undo_depth(), depth, "{at:?}: nothing recorded");
        assert!(set_still_carries(doc, fx.set, at), "{at:?}: data kept");
    }
}

/// The predictor: `library_update_lock` names the refusal as `NewerNode`
/// (the status shows `lockedReason: "newer"` from it), and
/// `library_links().frozen` agrees, so the part is not offered. The shelf
/// is not frozen.
#[test]
fn library_update_lock_predicts_the_newer_last_copy_skip() {
    for at in [Newer::Definition, Newer::Member] {
        let fx = fixture(at);
        let doc = &fx.doc;
        let lock = doc.library_update_lock(fx.table);
        assert!(
            lock.as_ref().is_some_and(is_newer),
            "{at:?}: expected NewerNode, got {lock:?}"
        );
        assert_eq!(doc.library_update_lock(fx.shelf), None, "{at:?}");
        let lib: BTreeMap<String, BTreeMap<u64, String>> = [
            (
                "table".to_string(),
                fx.table_v2.content_prints_by_sid(digest),
            ),
            (
                "shelf".to_string(),
                fx.shelf_v2.content_prints_by_sid(digest),
            ),
        ]
        .into_iter()
        .collect();
        let links = doc.library_links(&lib, digest);
        let frozen = |c: ComponentId| links.iter().find(|l| l.definition == c).unwrap().frozen;
        assert!(frozen(fx.table), "{at:?}: the status marks the table");
        assert!(!frozen(fx.shelf), "{at:?}");
    }
}
