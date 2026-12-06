//! Save to Library and newer-build `tied` data (future-proof-files D13).
//!
//! The Library stamp (`Document::stamp_library_source`) writes the
//! `hew.library` attribute namespace outside the undo history. That
//! namespace is left out of the fingerprint that decides whether an
//! owner's `tied` data is still written, so a stamp on its own never costs
//! an owner its data, and undoing an earlier edit brings the data back
//! even when a stamp landed on the owner since. Every other attribute is
//! still part of the fingerprint.

use std::collections::BTreeSet;

use kernel::{
    AttrTarget, AttrValue, ComponentId, CompoundMeta, Document, EntityRef, GroupId, HistoryOrigin,
    InstanceId, LibraryProvenance, LinkPolicy, NodeId, ObjectId,
};

use crate::common::format_scan as raw;
use crate::common::future_file::{self as ff, Feature, Kit};

/// The newer-build key every owner of the fixture carries.
const KEY: &str = "future_t";

/// A file from a newer build with `tied` data on every kind of owner a
/// Library stamp writes: two loose boxes (one with an attribute of its
/// own), a group, a component placed twice, and a linked set (a nameless
/// shared definition, not yet a component) placed twice.
struct Fx {
    bytes: Vec<u8>,
    box_plain: u64,
    box_attrs: u64,
    group: u64,
    comp: u64,
    inst_1: u64,
    inst_2: u64,
    linked: u64,
    linked_1: u64,
}

fn fixture() -> Fx {
    let mut doc = Document::new();
    let box_plain = ff::board(&mut doc, 0.0);
    let box_attrs = ff::board(&mut doc, 2.0);
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(box_attrs)),
        "acme",
        "part",
        AttrValue::Text("A-1".into()),
    )
    .expect("attribute");
    let g1 = ff::board(&mut doc, 4.0);
    let g2 = ff::board(&mut doc, 6.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(g1), NodeId::Object(g2)])
        .expect("group");
    let def_box = ff::board(&mut doc, 8.0);
    let (comp, i1, _) = doc
        .make_component(&[NodeId::Object(def_box)])
        .expect("component");
    let (i2, _) = doc.place_instance(comp, ff::shift(3.0)).expect("place");
    let l_box = ff::board(&mut doc, 12.0);
    let (linked, l1, _) = doc.wrap_linked(NodeId::Object(l_box)).expect("wrap");
    doc.duplicate_node(NodeId::Instance(l1), &ff::shift(2.0), LinkPolicy::Linked)
        .expect("linked copy");
    assert!(doc.is_linked_set(linked));

    let sid = |e| ff::sid(&doc, e);
    let fx_sids = [
        ("objects", sid(EntityRef::Object(box_plain))),
        ("objects", sid(EntityRef::Object(box_attrs))),
        ("groups", sid(EntityRef::Group(group))),
        ("components", sid(EntityRef::Component(comp))),
        ("instances", sid(EntityRef::Instance(i1))),
        ("instances", sid(EntityRef::Instance(i2))),
        ("components", sid(EntityRef::Component(linked))),
        ("instances", sid(EntityRef::Instance(l1))),
    ];
    let mut kit = Kit::from_saved(&doc.save()).feature(Feature::new(
        "future-tied-owners",
        "tied",
        &[
            "objects.future_t",
            "groups.future_t",
            "components.future_t",
            "instances.future_t",
        ],
    ));
    for (array, s) in fx_sids {
        let i = kit.index_of(array, s);
        kit = kit.entry_key(array, i, KEY, &format!("{{\"owner\":{s}}}"));
    }
    Fx {
        bytes: kit.finish(),
        box_plain: fx_sids[0].1,
        box_attrs: fx_sids[1].1,
        group: fx_sids[2].1,
        comp: fx_sids[3].1,
        inst_1: fx_sids[4].1,
        inst_2: fx_sids[5].1,
        linked: fx_sids[6].1,
        linked_1: fx_sids[7].1,
    }
}

fn load(fx: &Fx) -> Document {
    Document::load(&fx.bytes).expect("the fixture loads")
}

/// The `(array, sid)` owners a save now writes the newer-build key on.
fn held(doc: &Document) -> BTreeSet<(String, u64)> {
    raw::scan(&doc.save())
        .expect("a raw container scan")
        .entries
        .into_iter()
        .filter(|e| e.post_keys.iter().any(|k| k == KEY))
        .filter_map(|e| Some((e.array, e.sid?)))
        .collect()
}

fn every(fx: &Fx) -> BTreeSet<(String, u64)> {
    [
        ("objects", fx.box_plain),
        ("objects", fx.box_attrs),
        ("groups", fx.group),
        ("components", fx.comp),
        ("instances", fx.inst_1),
        ("instances", fx.inst_2),
        ("components", fx.linked),
        ("instances", fx.linked_1),
    ]
    .into_iter()
    .map(|(a, s)| (a.to_string(), s))
    .collect()
}

fn without(fx: &Fx, gone: &[(&str, u64)]) -> BTreeSet<(String, u64)> {
    let mut s = every(fx);
    for (a, sid) in gone {
        assert!(s.remove(&(a.to_string(), *sid)), "{a} {sid} is an owner");
    }
    s
}

fn object(doc: &Document, sid: u64) -> ObjectId {
    ff::object_by_sid(doc, sid)
}
fn group(doc: &Document, sid: u64) -> GroupId {
    match ff::entity_by_sid(doc, sid) {
        Some(EntityRef::Group(g)) => g,
        other => panic!("sid {sid} is not a group: {other:?}"),
    }
}
fn component(doc: &Document, sid: u64) -> ComponentId {
    match ff::entity_by_sid(doc, sid) {
        Some(EntityRef::Component(c)) => c,
        other => panic!("sid {sid} is not a component: {other:?}"),
    }
}
fn instance(doc: &Document, sid: u64) -> InstanceId {
    match ff::entity_by_sid(doc, sid) {
        Some(EntityRef::Instance(i)) => i,
        other => panic!("sid {sid} is not an instance: {other:?}"),
    }
}

fn prov() -> LibraryProvenance {
    LibraryProvenance {
        source_id: "item-1".to_string(),
        content_hash: "h1".to_string(),
        prints: Default::default(),
    }
}

/// Save to Library on `nodes`, as the app and the API do it.
fn stamp(doc: &mut Document, nodes: &[NodeId]) {
    doc.stamp_library_source(nodes, &prov(), Some(7));
}

/// The saved `attrs` of `(array, sid)`, or `None` when the entry has none.
fn saved_attrs(doc: &Document, array: &str, sid: u64) -> Option<serde_json::Value> {
    let z = raw::read_zip(&doc.save()).expect("zip");
    let m: serde_json::Value =
        serde_json::from_slice(&z.into_iter().find(|(n, _)| n == "manifest.json").unwrap().1)
            .unwrap();
    m[array]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["sid"].as_u64() == Some(sid)))
        .and_then(|r| r.get("attrs").cloned())
}

fn user_attr(doc: &mut Document, e: EntityRef, value: &str) {
    doc.attr_set(
        AttrTarget::Entity(e),
        "acme",
        "note",
        AttrValue::Text(value.into()),
    )
    .expect("attribute");
}

#[test]
fn d13_save_to_library_keeps_tied_data_on_object_group_component_and_placement() {
    let fx = fixture();
    let mut doc = load(&fx);
    assert_eq!(held(&doc), every(&fx), "the fixture's data loads whole");
    let nodes = [
        NodeId::Object(object(&doc, fx.box_plain)),
        NodeId::Object(object(&doc, fx.box_attrs)),
        NodeId::Group(group(&doc, fx.group)),
        NodeId::Instance(instance(&doc, fx.inst_1)),
    ];
    stamp(&mut doc, &nodes);
    // The stamp reached every owner: the placement and its definition too.
    for (array, sid) in [
        ("objects", fx.box_plain),
        ("objects", fx.box_attrs),
        ("groups", fx.group),
        ("components", fx.comp),
        ("instances", fx.inst_1),
    ] {
        let attrs = saved_attrs(&doc, array, sid).expect("stamped");
        assert!(attrs.get("hew.library").is_some(), "{array} {sid}: {attrs}");
    }
    assert_eq!(held(&doc), every(&fx), "a stamp costs no owner its data");
    assert_eq!(doc.newer_data().touched, 0);
    assert_eq!(doc.carry_touched_full(), 0);
}

/// The stamped entry, `hew.library` left out, hashes as one that has no
/// `attrs` key at all.
#[test]
fn d13_a_stamp_on_an_owner_with_no_attributes_leaves_its_fingerprint() {
    let fx = fixture();
    let mut doc = load(&fx);
    let sids = [fx.box_plain, fx.group, fx.comp, fx.inst_1];
    for (array, sid) in [
        ("objects", fx.box_plain),
        ("groups", fx.group),
        ("components", fx.comp),
        ("instances", fx.inst_1),
    ] {
        assert_eq!(saved_attrs(&doc, array, sid), None, "{array} {sid}");
    }
    let before: Vec<_> = sids.iter().map(|&s| doc.carry_fingerprint_now(s)).collect();
    let nodes = [
        NodeId::Object(object(&doc, fx.box_plain)),
        NodeId::Group(group(&doc, fx.group)),
        NodeId::Instance(instance(&doc, fx.inst_1)),
    ];
    stamp(&mut doc, &nodes);
    let after: Vec<_> = sids.iter().map(|&s| doc.carry_fingerprint_now(s)).collect();
    assert!(before.iter().all(Option::is_some));
    assert_eq!(before, after);
    assert_eq!(held(&doc), every(&fx));
}

#[test]
fn d13_a_stamp_on_an_owner_with_other_attributes_leaves_its_fingerprint() {
    let fx = fixture();
    let mut doc = load(&fx);
    let attrs = saved_attrs(&doc, "objects", fx.box_attrs).expect("its own attribute");
    assert!(attrs.get("acme").is_some() && attrs.get("hew.library").is_none());
    let before = doc.carry_fingerprint_now(fx.box_attrs);
    let n = NodeId::Object(object(&doc, fx.box_attrs));
    stamp(&mut doc, &[n]);
    let attrs = saved_attrs(&doc, "objects", fx.box_attrs).unwrap();
    assert!(attrs.get("acme").is_some() && attrs.get("hew.library").is_some());
    assert_eq!(doc.carry_fingerprint_now(fx.box_attrs), before);
    assert_eq!(held(&doc), every(&fx));
}

/// A second Save to Library re-stamps (last write wins): still no change.
#[test]
fn d13_a_restamp_leaves_the_fingerprint() {
    let fx = fixture();
    let mut doc = load(&fx);
    let n = NodeId::Instance(instance(&doc, fx.inst_1));
    stamp(&mut doc, &[n]);
    let other = LibraryProvenance {
        source_id: "item-2".to_string(),
        content_hash: "h2".to_string(),
        prints: Default::default(),
    };
    doc.stamp_library_source(&[n], &other, None);
    assert_eq!(held(&doc), every(&fx));
    assert_eq!(doc.newer_data().touched, 0);
}

/// An edit made in a case: the nodes to stamp after it, and the owners
/// whose data it drops.
type EditCase = Box<dyn Fn(&mut Document, &Fx) -> (Vec<NodeId>, Vec<(&'static str, u64)>)>;

/// An edit drops the owner's data; a stamp after it; undoing the edit
/// brings the data back although the stamp stays.
#[test]
fn d13_undo_of_an_edit_before_a_stamp_brings_the_data_back() {
    let fx = fixture();
    let mut cases: Vec<(&str, EditCase)> = Vec::new();
    cases.push((
        "move a box",
        Box::new(|doc, fx| {
            let o = object(doc, fx.box_plain);
            doc.transform_object(o, &ff::shift(0.5)).unwrap();
            (vec![NodeId::Object(o)], vec![("objects", fx.box_plain)])
        }),
    ));
    // A group's entry holds no pose (a move rewrites its members), so its
    // edit is an attribute.
    cases.push((
        "an attribute on a group",
        Box::new(|doc, fx| {
            let g = group(doc, fx.group);
            user_attr(doc, EntityRef::Group(g), "edited");
            (vec![NodeId::Group(g)], vec![("groups", fx.group)])
        }),
    ));
    cases.push((
        "move a placement",
        Box::new(|doc, fx| {
            let i = instance(doc, fx.inst_1);
            doc.transform_instance(i, &ff::shift(0.5)).unwrap();
            (vec![NodeId::Instance(i)], vec![("instances", fx.inst_1)])
        }),
    ));
    cases.push((
        "Make Unique a placement",
        Box::new(|doc, fx| {
            let i = instance(doc, fx.inst_2);
            doc.make_unique(i).unwrap();
            (vec![NodeId::Instance(i)], vec![("instances", fx.inst_2)])
        }),
    ));
    cases.push((
        "an attribute on a definition",
        Box::new(|doc, fx| {
            let c = component(doc, fx.comp);
            user_attr(doc, EntityRef::Component(c), "edited");
            let i = instance(doc, fx.inst_1);
            (vec![NodeId::Instance(i)], vec![("components", fx.comp)])
        }),
    ));
    for (what, edit) in cases {
        let mut doc = load(&fx);
        let (nodes, gone) = edit(&mut doc, &fx);
        assert_eq!(held(&doc), without(&fx, &gone), "{what}: the edit drops it");
        stamp(&mut doc, &nodes);
        assert_eq!(held(&doc), without(&fx, &gone), "{what}: after the stamp");
        doc.undo().unwrap();
        assert_eq!(held(&doc), every(&fx), "{what}: undo brings it back");
        assert_eq!(doc.newer_data().touched, 0, "{what}");
        doc.redo().unwrap();
        assert_eq!(
            held(&doc),
            without(&fx, &gone),
            "{what}: redo drops it again"
        );
    }
}

/// Every attribute other than the `hew.library` namespace is still part
/// of the fingerprint, before a stamp and after one.
#[test]
fn d13_another_attribute_change_still_drops_tied_data() {
    let fx = fixture();
    let owners = |doc: &Document| {
        [
            (
                EntityRef::Object(object(doc, fx.box_plain)),
                ("objects", fx.box_plain),
            ),
            (
                EntityRef::Object(object(doc, fx.box_attrs)),
                ("objects", fx.box_attrs),
            ),
            (EntityRef::Group(group(doc, fx.group)), ("groups", fx.group)),
            (
                EntityRef::Component(component(doc, fx.comp)),
                ("components", fx.comp),
            ),
            (
                EntityRef::Instance(instance(doc, fx.inst_1)),
                ("instances", fx.inst_1),
            ),
        ]
    };
    for stamped_first in [false, true] {
        let mut doc = load(&fx);
        if stamped_first {
            let nodes = [
                NodeId::Object(object(&doc, fx.box_plain)),
                NodeId::Object(object(&doc, fx.box_attrs)),
                NodeId::Group(group(&doc, fx.group)),
                NodeId::Instance(instance(&doc, fx.inst_1)),
            ];
            stamp(&mut doc, &nodes);
            assert_eq!(held(&doc), every(&fx));
        }
        for (e, (array, sid)) in owners(&doc) {
            let mut d = doc.clone();
            user_attr(&mut d, e, "x");
            assert_eq!(
                held(&d),
                without(&fx, &[(array, sid)]),
                "{array} {sid}, stamped first: {stamped_first}"
            );
            d.undo().unwrap();
            assert_eq!(held(&d), every(&fx));
        }
        // Changing the attribute the box already had.
        let mut d = doc.clone();
        let o = object(&d, fx.box_attrs);
        d.attr_set(
            AttrTarget::Entity(EntityRef::Object(o)),
            "acme",
            "part",
            AttrValue::Text("A-2".into()),
        )
        .unwrap();
        assert_eq!(held(&d), without(&fx, &[("objects", fx.box_attrs)]));
    }
}

/// Saving a linked set to the Library first makes it a component, as the
/// app does it: one undo step that drops the set's `hew/linked` mark and
/// names the definition. That is a real edit of the definition, so its
/// data goes; the stamp follows. Undoing the promotion brings the data
/// back.
#[test]
fn d13_saving_a_linked_set_promotes_it_and_undo_brings_the_data_back() {
    let fx = fixture();
    let mut doc = load(&fx);
    let def = component(&doc, fx.linked);
    let inst = instance(&doc, fx.linked_1);
    assert!(doc.is_linked_set(def));
    let txn = doc.begin_transaction();
    doc.promote_linked(def).expect("promote");
    doc.set_component_name(def, Some("Leg".into()))
        .expect("name");
    doc.commit_transaction(
        txn,
        CompoundMeta {
            label: "Make Component".into(),
            origin: HistoryOrigin::User,
            coalesce: None,
        },
    )
    .expect("commit");
    assert!(!doc.is_linked_set(def));
    let promoted = without(&fx, &[("components", fx.linked)]);
    assert_eq!(held(&doc), promoted, "the promotion is an edit");
    stamp(&mut doc, &[NodeId::Instance(inst)]);
    assert_eq!(held(&doc), promoted, "the stamp adds no loss");
    doc.undo().unwrap();
    assert!(doc.is_linked_set(def));
    assert_eq!(held(&doc), every(&fx), "undo of the promotion");
    assert_eq!(doc.newer_data().touched, 0);
}
