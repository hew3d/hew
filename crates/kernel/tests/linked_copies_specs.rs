//! Specs for linked copies: wrapping an Object or Group as a linked set
//! (`wrap_linked`), copies that link by default (`LinkPolicy::Linked` on
//! the duplicating ops, one undo entry with the wraps), a linked set going
//! with its last placement, promote, edits through a placement, and the
//! change-set fields (`linked`, `copied_from`). DEVELOPMENT.md rule 3: the
//! properties at the end.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use kernel::{
    Anchor, AttrTarget, AttrValue, ChangeRecord, ChangeRef, ComponentId, Document, DocumentError,
    EntityRef, GroupId, InsertOptions, InstanceId, KernelOp, LinkPolicy, LinkedJoin, LinkedWrap,
    Material, NodeId, ObjectId, Plane, Point3, Rgba8, Transform, Vec3,
};
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;

use LinkPolicy::{Independent, Linked};

// ------------------------------------------------------------- helpers

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

fn extrude_box(doc: &mut Document, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let corners = [
        (Point3::new(x0, y0, 0.0), Point3::new(x1, y0, 0.0)),
        (Point3::new(x1, y0, 0.0), Point3::new(x1, y1, 0.0)),
        (Point3::new(x1, y1, 0.0), Point3::new(x0, y1, 0.0)),
        (Point3::new(x0, y1, 0.0), Point3::new(x0, y0, 0.0)),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for (a, b) in corners {
        sk.add_segment(a, b).expect("segment");
    }
    let regions = doc.extrudable_regions(s).expect("sketch is live");
    doc.extrude_region(s, regions[0], h).expect("extrude").0
}

fn board(doc: &mut Document, x: f64) -> ObjectId {
    extrude_box(doc, x, 0.0, x + 1.0, 1.0, 1.0)
}

fn tag(path: &[&str]) -> Vec<String> {
    path.iter().map(|s| s.to_string()).collect()
}

/// A board with a name, tags, and `com.example` attributes.
fn named_board(
    doc: &mut Document,
    x: f64,
    name: &str,
    tags: &[&[&str]],
    attrs: &[(&str, &str)],
) -> ObjectId {
    let o = board(doc, x);
    doc.set_node_name(NodeId::Object(o), Some(name.to_string()))
        .unwrap();
    for t in tags {
        doc.add_node_tag(NodeId::Object(o), tag(t)).unwrap();
    }
    for (k, v) in attrs {
        doc.attr_set(
            AttrTarget::Entity(EntityRef::Object(o)),
            "com.example",
            k,
            AttrValue::Text((*v).to_string()),
        )
        .unwrap();
    }
    o
}

fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

fn polys(doc: &Document, o: ObjectId) -> Vec<Point3> {
    doc.object(o).expect("object is live").to_polygons().0
}

fn top_face(doc: &Document, object: ObjectId) -> kernel::FaceId {
    let obj = doc.object(object).expect("object is live");
    obj.faces()
        .iter()
        .max_by(|(_, a), (_, b)| {
            a.plane
                .normal()
                .z
                .partial_cmp(&b.plane.normal().z)
                .expect("finite normals")
        })
        .map(|(id, _)| id)
        .expect("object has faces")
}

fn max_z(doc: &Document, object: ObjectId) -> f64 {
    polys(doc, object)
        .iter()
        .map(|p| p.z)
        .fold(f64::NEG_INFINITY, f64::max)
}

fn entity_dict(doc: &Document, e: EntityRef) -> Option<kernel::AttrDict> {
    doc.attr_get(&AttrTarget::Entity(e)).unwrap().cloned()
}

fn ins(n: NodeId) -> InstanceId {
    match n {
        NodeId::Instance(i) => i,
        other => panic!("expected an instance, got {other:?}"),
    }
}

fn last_record(doc: &Document) -> ChangeRecord {
    doc.change_records_since_epoch(0)
        .expect("covered")
        .last()
        .expect("a record")
        .clone()
}

fn cref(doc: &Document, e: EntityRef) -> ChangeRef {
    ChangeRef {
        sid: doc.sid_of(&e).expect("a stable id"),
        entity: e,
    }
}

/// The world-space minimum x of every placement of `object`.
fn placed_min_x(doc: &Document, object: ObjectId) -> Vec<f64> {
    let local = polys(doc, object);
    let mut xs: Vec<f64> = doc
        .expanded_placements()
        .into_iter()
        .filter(|(o, _, _)| *o == object)
        .map(|(_, pose, _)| {
            local
                .iter()
                .map(|p| pose.apply_point(*p).x)
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn last_label(doc: &Document) -> String {
    doc.history_entries()
        .undo
        .last()
        .expect("an undo entry")
        .label
        .clone()
}

/// What renders: visible world objects plus every expanded placement.
fn rendered(doc: &Document) -> usize {
    doc.visible_object_ids().len() + doc.expanded_placements().len()
}

// ------------------------------------------------------------------ wrap

#[test]
fn wrap_linked_keeps_the_object_id_name_tags_attributes_and_history() {
    let mut doc = Document::new();
    let o = named_board(
        &mut doc,
        0.0,
        "Leg",
        &[&["Structure", "Leg"]],
        &[("uuid", "b-1")],
    );
    let top = top_face(&doc, o);
    doc.apply_object_op(
        o,
        KernelOp::PushPull {
            face: top,
            distance: 0.5,
        },
    )
    .unwrap();
    let attrs = entity_dict(&doc, EntityRef::Object(o));

    let (def, _, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();

    assert_eq!(doc.def_members(def).unwrap(), vec![o], "same object id");
    assert_eq!(doc.object_owner_component(o), Some(def));
    assert_eq!(doc.object_name(o), Some("Leg"));
    assert_eq!(
        doc.node_tags(NodeId::Object(o)),
        [tag(&["Structure", "Leg"])]
    );
    assert_eq!(entity_dict(&doc, EntityRef::Object(o)), attrs);
    // The history came along: after the wrap is undone, the push/pull
    // before it still undoes on the same object.
    doc.undo().unwrap();
    assert!(approx(max_z(&doc, o), 1.5));
    doc.undo().unwrap();
    assert!(approx(max_z(&doc, o), 1.0));
}

#[test]
fn wrap_linked_makes_a_definition_named_after_the_node_carrying_hew_linked() {
    let mut doc = Document::new();
    let o = named_board(&mut doc, 0.0, "Shelf", &[], &[]);
    let (def, _, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    assert_eq!(doc.component_name(def), Some("Shelf"));
    assert!(doc.is_linked_set(def));
    let dict = entity_dict(&doc, EntityRef::Component(def)).expect("a dictionary");
    assert_eq!(
        dict.get(kernel::HEW_ATTR_NS)
            .and_then(|ns| ns.get(kernel::LINKED_ATTR_KEY)),
        Some(&AttrValue::Bool(true))
    );

    let nameless = board(&mut doc, 3.0);
    let (def2, _, _) = doc.wrap_linked(NodeId::Object(nameless)).unwrap();
    assert_eq!(
        doc.component_name(def2),
        None,
        "a nameless node, a nameless set"
    );
    assert!(doc.is_linked_set(def2));
}

#[test]
fn wrap_linked_leaves_geometry_untouched_and_the_instance_at_identity() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 2.0, 3.0, 4.0, 5.0, 1.5);
    let before = polys(&doc, o);
    let (_, instance, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    assert_eq!(polys(&doc, o), before, "no vertex moved");
    assert_eq!(doc.instance_pose(instance), Some(Transform::IDENTITY));
    assert_eq!(placed_min_x(&doc, o), vec![2.0]);
}

#[test]
fn wrap_linked_splices_the_instance_into_the_old_parent_at_the_old_position() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let c = board(&mut doc, 4.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b), NodeId::Object(c)])
        .unwrap();
    let (_, instance, _) = doc.wrap_linked(NodeId::Object(b)).unwrap();
    assert_eq!(
        doc.group_members(g).unwrap(),
        vec![
            NodeId::Object(a),
            NodeId::Instance(instance),
            NodeId::Object(c)
        ]
    );
    assert_eq!(doc.node_parent(NodeId::Instance(instance)), Some(g));
}

#[test]
fn wrap_linked_instance_takes_the_nodes_tags_and_base_material_but_no_name() {
    let mut doc = Document::new();
    let m = doc.add_material(Material::solid("Oak", Rgba8::rgb(150, 100, 50)));
    let o = named_board(&mut doc, 0.0, "Leg", &[&["Legs"], &["Oak"]], &[]);
    doc.set_object_material(o, Some(m)).unwrap();
    let (_, instance, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    assert_eq!(
        doc.node_tags(NodeId::Instance(instance)),
        [tag(&["Legs"]), tag(&["Oak"])]
    );
    assert_eq!(doc.instance_name(instance), None);
    assert_eq!(
        doc.instance_material(instance),
        Some(Some(m)),
        "the Object's base material moves to its placement"
    );
    assert_eq!(
        doc.object(o).unwrap().default_material(),
        None,
        "and leaves the shared member"
    );
    assert_eq!(
        entity_dict(&doc, EntityRef::Instance(instance)),
        None,
        "an empty dictionary"
    );
    assert_eq!(
        doc.node_tags(NodeId::Object(o)),
        [tag(&["Legs"]), tag(&["Oak"])],
        "the node keeps its own copy"
    );
}

#[test]
fn wrap_linked_a_group_keeps_its_whole_subtree_and_nothing_is_flattened() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Group(inner)])
        .unwrap();
    doc.set_node_name(NodeId::Group(g), Some("Blank".into()))
        .unwrap();
    let (def, _, _) = doc.wrap_linked(NodeId::Group(g)).unwrap();
    assert_eq!(doc.def_member_nodes(def).unwrap(), vec![NodeId::Group(g)]);
    assert_eq!(
        doc.group_members(g).unwrap(),
        vec![NodeId::Object(a), NodeId::Group(inner)]
    );
    assert_eq!(doc.group_members(inner).unwrap(), vec![NodeId::Object(b)]);
    assert_eq!(doc.object_owner_component(a), Some(def));
    assert_eq!(doc.object_owner_component(b), Some(def));
    assert_eq!(doc.group_name(g), Some("Blank"));
    assert_eq!(doc.component_name(def), Some("Blank"));
    assert_eq!(doc.owner_definition(NodeId::Group(inner)), Some(def));
}

#[test]
fn wrap_linked_refuses_an_instance_not_wrappable_and_stale_nodes_unknown() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (_, i, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let gone = board(&mut doc, 3.0);
    doc.delete_node(NodeId::Object(gone)).unwrap();
    let x = board(&mut doc, 6.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(x)]).unwrap();
    doc.delete_node(NodeId::Group(g)).unwrap();
    let hash = doc.state_hash();
    let generation = doc.history_generation();

    assert_eq!(
        doc.wrap_linked(NodeId::Instance(i)).unwrap_err(),
        DocumentError::NotWrappable
    );
    assert_eq!(
        doc.wrap_linked(NodeId::Object(gone)).unwrap_err(),
        DocumentError::UnknownObject
    );
    assert_eq!(
        doc.wrap_linked(NodeId::Group(g)).unwrap_err(),
        DocumentError::UnknownGroup
    );
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.history_generation(), generation);
}

#[test]
fn wrap_linked_a_definition_owned_node_makes_a_definition_owned_placement() {
    // L13: a group holding two placements, inside an outer definition.
    let mut doc = Document::new();
    let p = board(&mut doc, 0.0);
    let (def_p, i1, _) = doc.make_component(&[NodeId::Object(p)]).unwrap();
    let (i2, _) = doc.place_instance(def_p, shift(3.0)).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(i1), NodeId::Instance(i2)])
        .unwrap();
    let extra = board(&mut doc, 10.0);
    let (outer, o1, _) = doc
        .make_component(&[NodeId::Group(g), NodeId::Object(extra)])
        .unwrap();
    let before = placed_min_x(&doc, p);
    let hash = doc.state_hash();

    let (def, instance, change) = doc.wrap_linked(NodeId::Group(g)).unwrap();

    assert_eq!(
        doc.owner_definition(NodeId::Instance(instance)),
        Some(outer)
    );
    assert_eq!(doc.owner_definition(NodeId::Group(g)), Some(def));
    assert_eq!(doc.owner_definition(NodeId::Instance(i1)), Some(def));
    assert_eq!(
        doc.def_member_nodes(outer).unwrap(),
        vec![NodeId::Instance(instance), NodeId::Object(extra)],
        "the placement takes the group's spot"
    );
    assert!(doc.is_linked_set(def));
    assert_eq!(placed_min_x(&doc, p), before, "nothing moved");
    assert!(change.instances_touched.contains(&o1));
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
}

#[test]
fn wrap_linked_leaves_hew_part_frame_on_the_wrapped_node() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let frame = AttrValue::Text("x:1,0,0;y:0,1,0".into());
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        "hew.part",
        "frame",
        frame.clone(),
    )
    .unwrap();
    let (def, instance, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let dict = entity_dict(&doc, EntityRef::Object(o)).unwrap();
    assert_eq!(
        dict.get("hew.part").and_then(|ns| ns.get("frame")),
        Some(&frame)
    );
    assert!(entity_dict(&doc, EntityRef::Instance(instance)).is_none());
    let def_dict = entity_dict(&doc, EntityRef::Component(def)).unwrap();
    assert!(!def_dict.contains_key("hew.part"));
}

#[test]
fn wrap_linked_detaches_annotations_anchored_to_the_node() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let note = doc
        .add_leader_text(
            Anchor {
                node: Some(NodeId::Object(o)),
                point: Point3::new(0.5, 0.5, 1.0),
            },
            Vec3::new(0.0, 0.0, 1.0),
            "Leg".into(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(note), Some(false));
    doc.wrap_linked(NodeId::Object(o)).unwrap();
    assert_eq!(doc.annotation_detached(note), Some(true));
    doc.undo().unwrap();
    assert_eq!(doc.annotation_detached(note), Some(false));
}

#[test]
fn undo_of_a_wrap_restores_the_loose_node_exactly() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let o = named_board(&mut doc, 2.0, "Leg", &[&["Legs"]], &[("uuid", "b-1")]);
    let c = board(&mut doc, 4.0);
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        "hew.part",
        "frame",
        AttrValue::Text("f".into()),
    )
    .unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(o), NodeId::Object(c)])
        .unwrap();
    let members = doc.group_members(g).unwrap();
    let attrs = entity_dict(&doc, EntityRef::Object(o));
    let sketches = doc.object_owned_sketches(o);
    let hash = doc.state_hash();

    let (def, instance, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    doc.undo().unwrap();

    assert_eq!(doc.state_hash(), hash);
    assert!(doc.is_world_object(o));
    assert_eq!(doc.object_owner_component(o), None);
    assert_eq!(doc.object_name(o), Some("Leg"));
    assert_eq!(doc.node_tags(NodeId::Object(o)), [tag(&["Legs"])]);
    assert_eq!(entity_dict(&doc, EntityRef::Object(o)), attrs);
    assert_eq!(doc.group_members(g).unwrap(), members);
    assert_eq!(doc.node_parent(NodeId::Object(o)), Some(g));
    assert_eq!(doc.object_owned_sketches(o), sketches);
    assert_eq!(doc.instance_def(instance), None, "the placement is gone");
    assert!(!doc.component_ids().contains(&def));
}

#[test]
fn redo_of_a_wrap_reproduces_the_post_state_hash() {
    let mut doc = Document::new();
    let o = named_board(&mut doc, 0.0, "Leg", &[&["Legs"]], &[]);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let _ = g;
    doc.wrap_linked(NodeId::Object(o)).unwrap();
    let post = doc.state_hash();
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "stable across cycles");
}

#[test]
fn wrap_linked_reports_the_wrap_in_doc_change_linked() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (def, instance, change) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    assert_eq!(
        change.linked,
        vec![LinkedWrap {
            source: NodeId::Object(o),
            instance,
            definition: def,
        }]
    );
    assert!(change.instances_touched.contains(&instance));
    assert!(change.components_touched.contains(&def));
    assert!(change.objects_touched.contains(&o));
    let undo = doc.undo().unwrap();
    assert!(undo.linked.is_empty(), "an undo wraps nothing");
}

// ---------------------------------------------------------------- copies

#[test]
fn linked_copy_wraps_a_loose_object_and_returns_the_new_placements() {
    // L1.
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (root, change) = doc
        .duplicate_node(NodeId::Object(o), &shift(2.0), Linked)
        .unwrap();
    let copy = ins(root);
    assert_eq!(change.linked.len(), 1);
    let wrap = change.linked[0];
    assert_eq!(wrap.source, NodeId::Object(o));
    assert_eq!(doc.instance_def(copy), Some(wrap.definition));
    assert_eq!(doc.instance_def(wrap.instance), Some(wrap.definition));
    assert_eq!(doc.def_members(wrap.definition).unwrap(), vec![o]);
    assert_eq!(doc.instances_of(wrap.definition).len(), 2);
    assert_eq!(placed_min_x(&doc, o), vec![0.0, 2.0]);
    assert_eq!(doc.live_object_ids().len(), 1, "no geometry was copied");
}

#[test]
fn linked_copy_poses_compose_the_step_k_times_onto_the_identity() {
    // L3: a grid of six placements.
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let grid: Vec<Transform> = (0..6)
        .map(|k| {
            Transform::translation(Vec3::new(2.0 * (k % 3) as f64, 2.0 * (k / 3) as f64, 0.0))
                .then(&shift(0.0))
        })
        .collect();
    let (roots, change) = doc
        .duplicate_nodes_placements(&[NodeId::Object(o)], &grid, Linked)
        .unwrap();
    assert_eq!(roots.len(), 6);
    for (r, p) in roots.iter().zip(&grid) {
        assert_eq!(
            doc.instance_pose(ins(*r)),
            Some(Transform::IDENTITY.then(p))
        );
        assert_eq!(doc.instance_def(ins(*r)), Some(change.linked[0].definition));
    }
    // The array form composes `step^k` exactly as the independent array.
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let step = Transform::translation(Vec3::new(0.3, 0.1, 0.0));
    let (roots, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(o)],
            &step,
            NonZeroU32::new(3).unwrap(),
            Linked,
        )
        .unwrap();
    let mut want = step;
    for (k, r) in roots.iter().enumerate() {
        if k > 0 {
            want = want.then(&step);
        }
        assert_eq!(
            doc.instance_pose(ins(*r)),
            Some(Transform::IDENTITY.then(&want))
        );
    }
}

#[test]
fn a_grid_of_placements_makes_one_set_with_the_right_poses() {
    // C4: a 5 by 4 lattice, the original's slot skipped: 19 placements of
    // one shared set, 20 with the wrapped original, each at i*2 in x and
    // j*3 in y.
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let mut grid: Vec<Transform> = Vec::new();
    for i in 0..5 {
        for j in 0..4 {
            if i == 0 && j == 0 {
                continue;
            }
            grid.push(Transform::translation(Vec3::new(
                2.0 * i as f64,
                3.0 * j as f64,
                0.0,
            )));
        }
    }
    assert_eq!(grid.len(), 19);
    let (roots, change) = doc
        .duplicate_nodes_placements(&[NodeId::Object(o)], &grid, Linked)
        .unwrap();
    assert_eq!(roots.len(), 19);
    assert_eq!(change.linked.len(), 1, "one wrap for the one source");
    let def = change.linked[0].definition;
    assert_eq!(doc.instances_of(def).len(), 20);
    for (r, p) in roots.iter().zip(&grid) {
        assert_eq!(
            doc.instance_pose(ins(*r)),
            Some(Transform::IDENTITY.then(p))
        );
    }
    assert_eq!(doc.live_object_ids().len(), 1, "no geometry was copied");
    // The 20 expanded placements cover the lattice exactly once.
    let mut slots: Vec<(i64, i64)> = doc
        .expanded_placements()
        .into_iter()
        .filter(|(obj, _, _)| *obj == o)
        .map(|(_, pose, _)| {
            let q = pose.apply_point(Point3::new(0.0, 0.0, 0.0));
            (q.x.round() as i64, q.y.round() as i64)
        })
        .collect();
    slots.sort_unstable();
    let mut want: Vec<(i64, i64)> = (0..5)
        .flat_map(|i| (0..4).map(move |j| (2 * i, 3 * j)))
        .collect();
    want.sort_unstable();
    assert_eq!(slots, want);
}

#[test]
fn linked_array_of_n_makes_one_set_of_n_plus_one_placements() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (roots, change) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(o)],
            &shift(2.0),
            NonZeroU32::new(4).unwrap(),
            Linked,
        )
        .unwrap();
    assert_eq!(roots.len(), 4);
    let def = change.linked[0].definition;
    assert_eq!(doc.instances_of(def).len(), 5);
    assert_eq!(placed_min_x(&doc, o), vec![0.0, 2.0, 4.0, 6.0, 8.0]);
}

#[test]
fn linked_copy_by_rotation_places_rotated_instances_and_bakes_nothing() {
    // L4.
    let mut doc = Document::new();
    let o = board(&mut doc, 2.0);
    let before = polys(&doc, o);
    let rot = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap();
    let (roots, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(o)],
            &rot,
            NonZeroU32::new(3).unwrap(),
            Linked,
        )
        .unwrap();
    assert_eq!(polys(&doc, o), before, "the shared member never bakes");
    let mut want = rot;
    for (k, r) in roots.iter().enumerate() {
        if k > 0 {
            want = want.then(&rot);
        }
        assert_eq!(
            doc.instance_pose(ins(*r)),
            Some(Transform::IDENTITY.then(&want))
        );
    }
}

#[test]
fn a_group_copy_wraps_as_one_set() {
    // L6.
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (root, change) = doc
        .duplicate_node(NodeId::Group(g), &shift(5.0), Linked)
        .unwrap();
    assert_eq!(change.linked.len(), 1);
    let def = change.linked[0].definition;
    assert_eq!(doc.def_member_nodes(def).unwrap(), vec![NodeId::Group(g)]);
    assert_eq!(doc.instance_def(ins(root)), Some(def));
    assert_eq!(placed_min_x(&doc, a), vec![0.0, 5.0]);
    assert_eq!(placed_min_x(&doc, b), vec![2.0, 7.0]);
}

#[test]
fn several_objects_wrap_separately_four_boards_make_four_sets() {
    let mut doc = Document::new();
    let boards: Vec<ObjectId> = (0..4).map(|k| board(&mut doc, 2.0 * k as f64)).collect();
    let nodes: Vec<NodeId> = boards.iter().map(|&o| NodeId::Object(o)).collect();
    let (roots, change) = doc
        .duplicate_nodes_array(
            &nodes,
            &shift(0.0).then(&Transform::translation(Vec3::new(0.0, 3.0, 0.0))),
            NonZeroU32::new(1).unwrap(),
            Linked,
        )
        .unwrap();
    assert_eq!(change.linked.len(), 4);
    let defs: BTreeSet<ComponentId> = change.linked.iter().map(|w| w.definition).collect();
    assert_eq!(defs.len(), 4, "four linked sets, not one set of four");
    for (k, w) in change.linked.iter().enumerate() {
        assert_eq!(w.source, nodes[k], "wraps in node order");
        assert_eq!(doc.def_members(w.definition).unwrap(), vec![boards[k]]);
        assert_eq!(doc.instances_of(w.definition).len(), 2);
        assert_eq!(doc.instance_def(ins(roots[k])), Some(w.definition));
    }
}

#[test]
fn an_instance_root_copies_as_today_with_the_same_definition() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (def, i, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let defs = doc.component_ids().len();
    let (root, change) = doc
        .duplicate_node(NodeId::Instance(i), &shift(2.0), Linked)
        .unwrap();
    assert!(change.linked.is_empty());
    assert_eq!(doc.instance_def(ins(root)), Some(def));
    assert_eq!(
        doc.instance_pose(ins(root)),
        Some(Transform::IDENTITY.then(&shift(2.0)))
    );
    assert_eq!(doc.component_ids().len(), defs);
    assert!(!doc.is_linked_set(def), "a named component stays one");
}

/// The fixed scenario [`independent_policy_is_todays_behavior_exactly`]
/// runs; its hash was recorded from the build before linked copies.
fn independent_scenario(doc: &mut Document) -> Vec<NodeId> {
    let o = named_board(doc, 0.0, "Leg", &[&["Legs"]], &[("uuid", "b-1")]);
    let a = board(doc, 3.0);
    let b = board(doc, 5.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let c = board(doc, 8.0);
    let (_, i, _) = doc.make_component(&[NodeId::Object(c)]).unwrap();
    let step = Transform::translation(Vec3::new(0.0, 2.0, 0.0));
    let (roots, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(o), NodeId::Group(g), NodeId::Instance(i)],
            &step,
            NonZeroU32::new(2).unwrap(),
            Independent,
        )
        .unwrap();
    roots
}

/// `state_hash` of [`independent_scenario`] on the build before linked
/// copies existed.
const PRE_STAGE_INDEPENDENT_HASH: u64 = 11_898_056_068_770_004_186;

#[test]
fn independent_policy_is_todays_behavior_exactly() {
    let mut doc = Document::new();
    let roots = independent_scenario(&mut doc);
    let kinds: Vec<&str> = roots
        .iter()
        .map(|r| match r {
            NodeId::Object(_) => "object",
            NodeId::Group(_) => "group",
            NodeId::Instance(_) => "instance",
        })
        .collect();
    assert_eq!(
        kinds,
        ["object", "group", "instance", "object", "group", "instance"],
        "baked copies of the same kind, placement-major"
    );
    assert_eq!(doc.component_ids().len(), 1, "no definition was created");
    assert_eq!(doc.state_hash(), PRE_STAGE_INDEPENDENT_HASH);
}

#[test]
fn a_linked_copy_is_one_undo_entry_with_the_array_and_keeps_the_label() {
    // L2.
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let generation = doc.history_generation();
    let depth = doc.undo_depth();
    doc.duplicate_nodes_array(
        &[NodeId::Object(o)],
        &shift(2.0),
        NonZeroU32::new(3).unwrap(),
        Linked,
    )
    .unwrap();
    assert_eq!(doc.history_generation(), generation + 1);
    assert_eq!(doc.undo_depth(), depth + 1);
    assert_eq!(last_label(&doc), "Copy ×3");

    let p = board(&mut doc, 10.0);
    doc.duplicate_node(NodeId::Object(p), &shift(2.0), Linked)
        .unwrap();
    assert_eq!(last_label(&doc), "Copy");
}

#[test]
fn undo_of_a_linked_copy_restores_the_loose_object_exactly() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let o = named_board(&mut doc, 2.0, "Leg", &[&["Legs"]], &[("uuid", "b-1")]);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(o)])
        .unwrap();
    let members = doc.group_members(g).unwrap();
    let attrs = entity_dict(&doc, EntityRef::Object(o));
    let hash = doc.state_hash();
    let defs = doc.component_ids();

    doc.duplicate_nodes_array(
        &[NodeId::Object(o)],
        &shift(3.0),
        NonZeroU32::new(2).unwrap(),
        Linked,
    )
    .unwrap();
    doc.undo().unwrap();

    assert_eq!(doc.state_hash(), hash);
    assert!(doc.is_world_object(o));
    assert_eq!(doc.object_name(o), Some("Leg"));
    assert_eq!(doc.node_tags(NodeId::Object(o)), [tag(&["Legs"])]);
    assert_eq!(entity_dict(&doc, EntityRef::Object(o)), attrs);
    assert_eq!(doc.group_members(g).unwrap(), members);
    assert_eq!(doc.component_ids(), defs);
}

#[test]
fn redo_of_a_linked_copy_reproduces_the_post_state_hash() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let b = board(&mut doc, 5.0);
    doc.duplicate_nodes_array(
        &[NodeId::Group(g), NodeId::Object(b)],
        &shift(2.0),
        NonZeroU32::new(2).unwrap(),
        Linked,
    )
    .unwrap();
    let post = doc.state_hash();
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
}

/// A doubling ladder of nested definitions to `2^19` expanded placements
/// (just over half the bound); returns its world instance.
fn half_full(doc: &mut Document) -> InstanceId {
    let a = extrude_box(doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    let (mut def, mut inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    for _ in 0..19 {
        let (second, _) = doc.place_instance(def, shift(2.0)).unwrap();
        let (d, i, _) = doc
            .make_component(&[NodeId::Instance(inst), NodeId::Instance(second)])
            .unwrap();
        def = d;
        inst = i;
    }
    inst
}

#[test]
fn a_failing_linked_copy_is_atomic() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let gone = board(&mut doc, 3.0);
    doc.delete_node(NodeId::Object(gone)).unwrap();
    let hash = doc.state_hash();
    let generation = doc.history_generation();
    let singular = Transform::scale(Vec3::new(0.0, 1.0, 1.0));
    assert!(matches!(
        doc.duplicate_node(NodeId::Object(o), &singular, Linked),
        Err(DocumentError::Transform(_))
    ));
    assert_eq!(
        doc.duplicate_nodes_array(
            &[NodeId::Object(o), NodeId::Object(gone)],
            &shift(2.0),
            NonZeroU32::new(1).unwrap(),
            Linked
        )
        .unwrap_err(),
        DocumentError::UnknownObject
    );
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.history_generation(), generation);

    // The expansion cap: the wrap of `b` alone fits, copying the ladder too
    // does not — and `b` is not left wrapped.
    let mut doc = Document::new();
    let inst = half_full(&mut doc);
    let b = board(&mut doc, 50.0);
    let hash = doc.state_hash();
    let generation = doc.history_generation();
    assert_eq!(
        doc.duplicate_nodes_array(
            &[NodeId::Object(b), NodeId::Instance(inst)],
            &shift(100.0),
            NonZeroU32::new(1).unwrap(),
            Linked
        )
        .unwrap_err(),
        DocumentError::ComponentExpansionExceeded
    );
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.history_generation(), generation);
    assert!(doc.is_world_object(b));
}

#[test]
fn a_reflecting_step_makes_a_mirrored_placement_and_bakes_nothing() {
    let mut doc = Document::new();
    let o = board(&mut doc, 2.0);
    let before = polys(&doc, o);
    let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0));
    let (root, _) = doc
        .duplicate_node(NodeId::Object(o), &mirror, Linked)
        .unwrap();
    let pose = doc.instance_pose(ins(root)).unwrap();
    assert!(pose.determinant() < 0.0, "a mirrored placement");
    assert_eq!(
        polys(&doc, o),
        before,
        "the shared member's vertices are unchanged"
    );
    assert_eq!(placed_min_x(&doc, o), vec![-3.0, 2.0]);
}

#[test]
fn a_node_listed_with_its_ancestor_refuses_duplicate_member_when_linked() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let hash = doc.state_hash();
    let nodes = [NodeId::Group(g), NodeId::Object(a)];
    assert_eq!(
        doc.duplicate_nodes_array(&nodes, &shift(2.0), NonZeroU32::new(1).unwrap(), Linked)
            .unwrap_err(),
        DocumentError::DuplicateMember
    );
    assert_eq!(doc.state_hash(), hash);
    // Independent keeps today's behavior: both are cloned.
    let (roots, _) = doc
        .duplicate_nodes_array(
            &nodes,
            &shift(2.0),
            NonZeroU32::new(1).unwrap(),
            Independent,
        )
        .unwrap();
    assert_eq!(roots.len(), 2);
}

#[test]
fn a_linked_copy_inside_a_component_session_folds_back_as_a_nested_pair() {
    let mut doc = Document::new();
    let m = board(&mut doc, 0.0);
    let (c, ci, _) = doc.make_component(&[NodeId::Object(m)]).unwrap();
    doc.transform_instance(ci, &shift(10.0)).unwrap();
    let (c2, _) = doc.place_instance(c, shift(20.0)).unwrap();
    let before_open = doc.state_hash();

    doc.open_explode_session(ci).unwrap();
    let (root, change) = doc
        .duplicate_node(NodeId::Object(m), &shift(2.0), Linked)
        .unwrap();
    let wrap = change.linked[0];
    doc.close_explode_session().unwrap();

    let members = doc.def_member_nodes(c).unwrap();
    assert!(
        !members.contains(&NodeId::Object(m)),
        "m left the definition"
    );
    assert!(members.contains(&NodeId::Instance(wrap.instance)));
    assert!(members.contains(&root));
    assert_eq!(
        doc.owner_definition(NodeId::Instance(wrap.instance)),
        Some(c)
    );
    assert_eq!(doc.owner_definition(root), Some(c));
    assert_eq!(doc.object_owner_component(m), Some(wrap.definition));
    assert!(doc.is_linked_set(wrap.definition));
    // Every placement of the outer definition shows both copies, where the
    // session put them.
    assert_eq!(placed_min_x(&doc, m), vec![10.0, 12.0, 20.0, 22.0]);
    assert!(doc.instance_def(c2).is_some());

    // Undo the close, the copy, and the open: back to the start.
    doc.undo().unwrap();
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before_open);
    // And forward again.
    doc.redo().unwrap();
    doc.redo().unwrap();
    doc.redo().unwrap();
    assert_eq!(placed_min_x(&doc, m), vec![10.0, 12.0, 20.0, 22.0]);
}

#[test]
fn a_linked_copy_inside_a_group_session_folds_the_placement_into_the_group() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let before_open = doc.state_hash();
    doc.open_group_session(g).unwrap();
    let (root, change) = doc
        .duplicate_node(NodeId::Object(a), &shift(5.0), Linked)
        .unwrap();
    let wrap = change.linked[0];
    doc.close_group_session().unwrap();

    let members = doc.group_members(g).unwrap();
    assert_eq!(members.len(), 3);
    assert!(members.contains(&NodeId::Object(b)));
    assert!(members.contains(&NodeId::Instance(wrap.instance)));
    assert!(members.contains(&root));
    assert_eq!(doc.node_parent(root), Some(g));
    assert_eq!(doc.object_owner_component(a), Some(wrap.definition));
    assert_eq!(placed_min_x(&doc, a), vec![0.0, 5.0]);

    doc.undo().unwrap();
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before_open);
}

#[test]
fn a_linked_copy_of_a_definition_member_by_wrap_stays_inside_its_definition() {
    let mut doc = Document::new();
    let x = board(&mut doc, 0.0);
    let y = board(&mut doc, 2.0);
    let (d, di, _) = doc
        .make_component(&[NodeId::Object(x), NodeId::Object(y)])
        .unwrap();
    let (d2, _) = doc.place_instance(d, shift(10.0)).unwrap();
    let (def, instance, _) = doc.wrap_linked(NodeId::Object(x)).unwrap();
    assert_eq!(doc.owner_definition(NodeId::Instance(instance)), Some(d));
    assert_eq!(
        doc.def_member_nodes(d).unwrap(),
        vec![NodeId::Instance(instance), NodeId::Object(y)]
    );
    assert_eq!(doc.object_owner_component(x), Some(def));
    assert_eq!(placed_min_x(&doc, x), vec![0.0, 10.0]);
    assert!(doc.instance_def(di).is_some() && doc.instance_def(d2).is_some());
}

// ----------------------------------------------- delete, explode, unlink

/// A board wrapped as a linked set with `copies` more placements.
fn linked_set(
    doc: &mut Document,
    copies: u32,
) -> (ObjectId, ComponentId, InstanceId, Vec<InstanceId>) {
    let o = board(doc, 0.0);
    let (def, first, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let mut rest = Vec::new();
    if copies > 0 {
        let (roots, _) = doc
            .duplicate_nodes_array(
                &[NodeId::Instance(first)],
                &shift(2.0),
                NonZeroU32::new(copies).unwrap(),
                Linked,
            )
            .unwrap();
        rest = roots.into_iter().map(ins).collect();
    }
    (o, def, first, rest)
}

#[test]
fn deleting_the_last_placement_of_a_linked_set_deletes_the_definition() {
    let mut doc = Document::new();
    let (o, def, first, _) = linked_set(&mut doc, 0);
    let change = doc.delete_node(NodeId::Instance(first)).unwrap();
    assert!(!doc.component_ids().contains(&def));
    assert!(!doc.is_linked_set(def));
    assert!(doc.object(o).is_none(), "its member went with it");
    assert!(change.components_touched.contains(&def));
    // The document still saves and reloads.
    let re = Document::load(&doc.save()).unwrap();
    assert!(re.component_ids().is_empty());
}

#[test]
fn deleting_one_of_several_placements_keeps_the_definition() {
    // Down to two, the set stays (down to one, it is no set: see the
    // last-copy specs below).
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 2);
    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.instances_of(def), vec![first, rest[1]]);
}

#[test]
fn deleting_a_group_holding_the_last_placement_deletes_the_definition() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let other = board(&mut doc, 3.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(o), NodeId::Object(other)])
        .unwrap();
    let (def, _, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    doc.delete_node(NodeId::Group(g)).unwrap();
    assert!(!doc.component_ids().contains(&def));
    assert!(doc.object(o).is_none());
}

#[test]
fn deleting_the_last_placement_of_a_named_component_keeps_it() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (def, i, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.delete_node(NodeId::Instance(i)).unwrap();
    assert!(
        doc.component_ids().contains(&def),
        "a named component stays available"
    );
    assert!(doc.object(o).is_some());
}

#[test]
fn undo_of_deleting_the_last_placement_restores_definition_and_placement() {
    let mut doc = Document::new();
    let (o, def, first, _) = linked_set(&mut doc, 0);
    let hash = doc.state_hash();
    doc.delete_node(NodeId::Instance(first)).unwrap();
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.instance_def(first), Some(def));
    assert!(doc.object(o).is_some());
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    // The selection-delete path takes it as one entry too.
    doc.undo().unwrap();
    doc.delete_selection(&[NodeId::Instance(first)], &[], &[])
        .unwrap();
    assert!(!doc.component_ids().contains(&def));
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
}

#[test]
fn exploding_the_last_placement_of_a_linked_set_hides_the_definition() {
    let mut doc = Document::new();
    let (o, def, first, _) = linked_set(&mut doc, 0);
    let hash = doc.state_hash();
    let (created, _) = doc.explode_instance(first).unwrap();
    assert_eq!(created.len(), 1);
    assert!(doc.is_world_object(created[0]));
    assert!(!doc.component_ids().contains(&def));
    assert!(doc.object(o).is_none());
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
    assert!(doc.is_linked_set(def));
    // With two other placements left, the set stays.
    let (_, _, a, rest) = {
        let mut d2 = Document::new();
        let r = linked_set(&mut d2, 2);
        doc = d2;
        r
    };
    let def2 = doc.instance_def(a).unwrap();
    doc.explode_instance(a).unwrap();
    assert!(doc.is_linked_set(def2));
    assert_eq!(doc.instances_of(def2), rest);
}

#[test]
fn unlinking_the_last_placement_hides_the_old_definition() {
    let mut doc = Document::new();
    let (o, def, first, _) = linked_set(&mut doc, 0);
    let (new_def, leaf, remap, change) = doc.make_unique_by_path(&[first], true, false).unwrap();
    assert_eq!(leaf, first);
    assert!(
        !doc.component_ids().contains(&def),
        "the old set went with its last placement"
    );
    assert!(doc.object(o).is_none());
    assert!(doc.is_linked_set(new_def));
    assert_eq!(remap.components.get(&def), Some(&new_def));
    assert!(change.components_touched.contains(&def));
    assert!(Document::load(&doc.save()).is_ok());
}

#[test]
fn make_unique_on_each_copy_leaves_each_its_own_set_of_one() {
    // Make Unique keeps the placement it forks (callers rely on its id
    // staying a placement): each fork is a set of one, and the copy the
    // forks leave behind is left as it is. Delete, explode and Unlink make
    // a last copy plain (the last-copy specs below); Make Unique does not.
    let mut doc = Document::new();
    let (o, def, first, rest) = linked_set(&mut doc, 2);
    for &c in &rest {
        let (forked, leaf, _, _) = doc.make_unique_by_path(&[c], true, false).unwrap();
        assert_eq!(leaf, c, "the same placement");
        assert!(doc.is_linked_set(forked), "a fork of a linked copy");
        assert_eq!(doc.definition_usage(forked), 1);
    }
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.instances_of(def), vec![first]);
    assert_eq!(doc.def_members(def).unwrap(), vec![o], "the row survives");
    assert!(doc.object(o).is_some());
}

// ------------------------------------- the last copy left by another step

/// The label the history shows for `doc`'s newest entry, after `step` runs
/// on a copy of a set of three (which leaves two copies, so nothing else is
/// baked): what the step reads as on its own.
fn label_without_a_bake(step: impl FnOnce(&mut Document, InstanceId)) -> String {
    let mut doc = Document::new();
    let (_, _, _, rest) = linked_set(&mut doc, 2);
    step(&mut doc, rest[0]);
    last_label(&doc)
}

#[test]
fn deleting_one_of_two_copies_leaves_one_plain_object_and_no_set() {
    let mut doc = Document::new();
    let (member, def, first, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let change = doc.delete_node(NodeId::Instance(rest[0])).unwrap();

    assert!(doc.instance_ids().is_empty(), "no placement is left");
    assert!(!doc.is_linked_set(def), "the set is gone, not a set of one");
    assert!(!doc.component_ids().contains(&def));
    let [plain] = doc.visible_object_ids()[..] else {
        panic!("one plain Object");
    };
    assert!(doc.is_world_object(plain));
    assert_eq!(world_min_xs(&doc), vec![0.0], "where the kept copy stood");
    assert_no_set_of_one(&doc);
    // The history reads as the delete it is.
    assert_eq!(
        last_label(&doc),
        label_without_a_bake(|d, c| {
            d.delete_node(NodeId::Instance(c)).unwrap();
        })
    );
    // The change names the delete and the bake, so the app redraws both.
    assert!(change.instances_touched.contains(&rest[0]));
    assert!(change.instances_touched.contains(&first));
    assert!(change.objects_touched.contains(&plain));
    assert!(change.components_touched.contains(&def));
    assert!(change.objects_touched.contains(&member), "the set's row");

    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo restores the linked pair");
    assert_eq!(doc.instances_of(def), vec![first, rest[0]]);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo is exact");

    let re = Document::load(&doc.save()).unwrap();
    assert!(re.component_ids().is_empty());
    assert!(re.instance_ids().is_empty());
    assert_eq!(world_min_xs(&re), vec![0.0]);
}

#[test]
fn deleting_one_of_two_copies_by_selection_keeps_the_delete_label() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let depth = doc.undo_depth();
    doc.delete_selection(&[NodeId::Instance(first)], &[], &[])
        .unwrap();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert_eq!(
        last_label(&doc),
        label_without_a_bake(|d, c| {
            d.delete_selection(&[NodeId::Instance(c)], &[], &[])
                .unwrap();
        })
    );
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    assert_eq!(world_min_xs(&doc), vec![2.0], "the other copy, plain");
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_eq!(doc.instances_of(def), vec![first, rest[0]]);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
}

#[test]
fn deleting_two_of_three_copies_in_one_selection_leaves_one_plain() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 2);
    let before = doc.state_hash();
    doc.delete_selection(
        &[NodeId::Instance(first), NodeId::Instance(rest[1])],
        &[],
        &[],
    )
    .unwrap();
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    assert_eq!(world_min_xs(&doc), vec![2.0]);
    assert_eq!(last_label(&doc), "Delete 2 items");
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn deleting_both_of_two_copies_in_one_selection_leaves_nothing() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    doc.delete_selection(
        &[NodeId::Instance(first), NodeId::Instance(rest[0])],
        &[],
        &[],
    )
    .unwrap();
    assert!(doc.visible_object_ids().is_empty(), "no copy is made plain");
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.component_ids().contains(&def));
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn deleting_a_group_holding_one_of_two_copies_makes_the_other_plain() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let other = board(&mut doc, 9.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(rest[0]), NodeId::Object(other)])
        .unwrap();
    let before = doc.state_hash();
    doc.delete_node(NodeId::Group(g)).unwrap();
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    assert_eq!(world_min_xs(&doc), vec![0.0], "the copy outside the group");
    assert!(doc.instance_def(first).is_none());
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn the_last_copy_keeps_its_name_tags_hidden_flag_material_and_pose() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let (member, def, first, rest) = linked_set(&mut doc, 1);
    // Mirrored in x, turned a quarter about z, doubled, moved to x = 10.
    let pose = Transform::scale(Vec3::new(-1.0, 1.0, 1.0))
        .then(&Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap())
        .then(&Transform::uniform_scale(2.0))
        .then(&Transform::translation(Vec3::new(10.0, 0.0, 0.0)));
    doc.transform_instance(first, &pose).unwrap();
    doc.set_node_name(NodeId::Instance(first), Some("Left".to_string()))
        .unwrap();
    doc.add_node_tag(NodeId::Instance(first), tag(&["Legs"]))
        .unwrap();
    doc.set_instance_material(first, Some(red)).unwrap();
    doc.set_node_user_hidden(NodeId::Instance(first), true);
    let shown = placed_points(&doc, member, first);
    let before = doc.state_hash();

    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    let [plain] = doc.visible_object_ids()[..] else {
        panic!("one plain Object");
    };
    assert!(!doc.is_linked_set(def));
    assert_eq!(doc.object_name(plain), Some("Left"));
    assert_eq!(
        doc.node_tags(NodeId::Object(plain)).to_vec(),
        vec![tag(&["Legs"])]
    );
    assert!(doc.node_user_hidden(NodeId::Object(plain)), "still hidden");
    assert_eq!(doc.object(plain).unwrap().default_material(), Some(red));
    assert_eq!(point_set(polys(&doc, plain)), shown, "where the copy stood");
    assert_eq!(
        doc.object(plain).unwrap().watertight(),
        kernel::WatertightState::Watertight
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert!(doc.node_user_hidden(NodeId::Instance(first)));
}

#[test]
fn a_last_copy_that_cannot_be_baked_stays_a_set_of_one_and_the_delete_succeeds() {
    // A stretched copy of a set holding a drawing cannot be made plain (the
    // drawing's curves would not survive the stretch): it stays a
    // placement of a set of one, which reads as not linked.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    doc.transform_instance(first, &Transform::scale(Vec3::new(2.0, 1.0, 1.0)))
        .unwrap();
    let (s, _) = doc
        .begin_sketch_on_plane_in_instance(first, ground())
        .unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(0.2, 0.2, 0.0), Point3::new(0.6, 0.2, 0.0))
        .unwrap();
    assert_eq!(
        doc.unlink_copies(&[first]),
        Err(DocumentError::CannotExplodeNonUniformScale),
        "not bakeable"
    );
    let before = doc.state_hash();
    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    assert_eq!(doc.instances_of(def), vec![first]);
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.definition_usage(def), 1);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_last_copy_inside_another_definition_stays_and_goes_plain_with_it() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let (d, d_place, _) = doc.make_component(&[NodeId::Instance(rest[0])]).unwrap();
    assert_eq!(doc.owner_definition(NodeId::Instance(rest[0])), Some(d));
    let before = doc.state_hash();
    // The world copy goes; the one inside the component stays, since
    // making it plain would edit the component.
    doc.delete_node(NodeId::Instance(first)).unwrap();
    assert_eq!(doc.instances_of(def), vec![rest[0]]);
    assert!(doc.is_linked_set(def));
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);

    // Deleting the component instead leaves the world copy alone in the
    // set, and it is made plain in the same entry.
    doc.delete_node(NodeId::Instance(d_place)).unwrap();
    assert!(
        doc.is_linked_set(def),
        "a component placed nowhere still holds it"
    );
    let depth = doc.undo_depth();
    doc.delete_definition(d).unwrap();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    assert_eq!(world_min_xs(&doc), vec![0.0]);
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.instances_of(def), vec![first, rest[0]]);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
}

#[test]
fn exploding_one_of_two_copies_makes_the_other_plain_too() {
    let mut doc = Document::new();
    let (_, def, _, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let depth = doc.undo_depth();
    let (created, change) = doc.explode_instance(rest[0]).unwrap();
    assert_eq!(created.len(), 1, "the exploded copy's own Objects");
    assert!(approx(min_x(&doc, created[0]), 2.0));
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    assert_eq!(world_min_xs(&doc), vec![0.0, 2.0]);
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert_eq!(
        last_label(&doc),
        label_without_a_bake(|d, c| {
            d.explode_instance(c).unwrap();
        })
    );
    let other = doc
        .visible_object_ids()
        .into_iter()
        .find(|o| !created.contains(o))
        .unwrap();
    assert!(change.objects_touched.contains(&other));
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
    let re = Document::load(&doc.save()).unwrap();
    assert!(re.component_ids().is_empty());
}

#[test]
fn exploding_several_copies_at_once_makes_the_last_one_plain_once() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 2);
    let before = doc.state_hash();
    // Two of three: the third is made plain after both are gone.
    let (roots, _) = doc.explode_instances(&[first, rest[0]]).unwrap();
    assert_eq!(roots.len(), 2, "one list per listed copy");
    assert!(roots.iter().all(|r| matches!(r[..], [NodeId::Object(_)])));
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    assert_eq!(world_min_xs(&doc), vec![0.0, 2.0, 4.0]);
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "one undo entry");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
    // Both of two: nothing is left to make plain, and neither is taken
    // before its own explode.
    let mut doc = Document::new();
    let (_, _, first, rest) = linked_set(&mut doc, 1);
    let (roots, _) = doc.explode_instances(&[first, rest[0]]).unwrap();
    assert_eq!(roots.len(), 2);
    assert_eq!(world_min_xs(&doc), vec![0.0, 2.0]);
    let hash = doc.state_hash();
    assert_eq!(
        doc.explode_instances(&[first]),
        Err(DocumentError::UnknownInstance)
    );
    assert_eq!(doc.state_hash(), hash);
}

#[test]
fn deleting_one_copy_of_a_group_set_leaves_a_plain_group() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 0.0);
    doc.transform_object(b, &Transform::translation(Vec3::new(0.0, 0.0, 1.0)))
        .unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.set_node_name(NodeId::Group(g), Some("Shelf".to_string()))
        .unwrap();
    let (copies, change) = doc
        .duplicate_nodes_array(
            &[NodeId::Group(g)],
            &shift(3.0),
            NonZeroU32::new(1).unwrap(),
            Linked,
        )
        .unwrap();
    let wrap = change.linked[0];
    let before = doc.state_hash();
    doc.delete_node(copies[0]).unwrap();
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(wrap.definition));
    let [plain] = doc.group_ids()[..] else {
        panic!("one plain group");
    };
    assert_eq!(doc.group_members(plain).unwrap().len(), 2);
    assert_eq!(world_min_xs(&doc), vec![0.0, 0.0]);
    assert_eq!(doc.group_name(plain), Some("Shelf"));
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_last_copy_a_bake_brings_out_of_another_shape_is_made_plain_too() {
    // A board set with one copy loose and one inside a group; the group is
    // copied linked, so the inner copy now belongs to the group's set.
    // Deleting the loose board copy and one group copy leaves the other
    // group copy alone: it is made plain, which brings the inner copy out
    // as the board set's only copy, and that is made plain as well.
    let mut doc = Document::new();
    let (_, board_set, first, rest) = linked_set(&mut doc, 1);
    let (g, _) = doc.group_nodes(&[NodeId::Instance(rest[0])]).unwrap();
    let (copies, change) = doc
        .duplicate_nodes_array(
            &[NodeId::Group(g)],
            &shift(5.0),
            NonZeroU32::new(1).unwrap(),
            Linked,
        )
        .unwrap();
    let group_set = change.linked[0].definition;
    let wrap = NodeId::Instance(change.linked[0].instance);
    assert_eq!(doc.definition_usage(board_set), 2);
    let before = doc.state_hash();
    doc.delete_selection(&[wrap, NodeId::Instance(first)], &[], &[])
        .unwrap();
    assert!(doc.instance_ids().is_empty(), "no set of one anywhere");
    assert!(!doc.is_linked_set(group_set) && !doc.is_linked_set(board_set));
    assert_eq!(world_min_xs(&doc), vec![7.0], "the group copy's board");
    assert!(doc.instance_def(ins(copies[0])).is_none());
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
}

/// A set whose shape holds a copy of another set directly (here a
/// component marked linked, as a file can hold one) is exploded together
/// with that other set's loose copy: the copy the first explode brings out
/// is returned as a root, so the same call never makes it plain under the
/// caller (it would hand back a stale id). It stays a set of one.
#[test]
fn explode_instances_never_makes_a_returned_root_plain() {
    let mut doc = Document::new();
    let (_, inner_set, first, rest) = linked_set(&mut doc, 1);
    let (outer, outer_place, _) = doc.make_component(&[NodeId::Instance(first)]).unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Component(outer)),
        "hew",
        "linked",
        AttrValue::Bool(true),
    )
    .unwrap();
    assert!(doc.is_linked_set(outer));
    let loose = rest[0];
    let before = doc.state_hash();
    let (roots, _) = doc.explode_instances(&[outer_place, loose]).unwrap();
    let [NodeId::Instance(brought_out)] = roots[0][..] else {
        panic!("the outer copy explodes into a placement: {:?}", roots[0]);
    };
    assert!(
        doc.instance_def(brought_out).is_some(),
        "a returned root is still live"
    );
    assert_eq!(doc.instance_def(brought_out), Some(inner_set));
    assert_eq!(doc.definition_usage(inner_set), 1, "a set of one");
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

/// A clipboard paste into this document at `x`, with `origin`.
fn paste(doc: &mut Document, item: &Document, origin: &str, x: f64) -> kernel::InsertReport {
    doc.insert_document(
        item,
        &InsertOptions {
            pose: shift(x),
            provenance: None,
            origin: Some(origin.to_string()),
            drawing: kernel::DrawingInsert::Skip,
            hidden_objects: Default::default(),
        },
    )
    .expect("paste")
    .0
}

#[test]
fn cutting_one_of_two_copies_leaves_the_other_a_set_of_one() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let depth = doc.undo_depth();
    doc.cut_selection(&[NodeId::Instance(rest[0])]).unwrap();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert_eq!(
        last_label(&doc),
        label_without_a_bake(|d, c| {
            d.delete_selection(&[NodeId::Instance(c)], &[], &[])
                .unwrap();
        }),
        "a Cut's entry reads as the delete it is"
    );
    assert_eq!(doc.instances_of(def), vec![first], "not made plain");
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.definition_usage(def), 1);
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
}

#[test]
fn a_cut_copy_pasted_back_rejoins_its_set_and_a_deleted_one_does_not() {
    const ORIGIN: &str = "window-a#0";
    // Cut, then paste: the paste links to the live set again.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let item = doc
        .extract_clipboard_item(&[NodeId::Instance(rest[0])], ORIGIN)
        .unwrap();
    doc.cut_selection(&[NodeId::Instance(rest[0])]).unwrap();
    let report = paste(&mut doc, &item, ORIGIN, 3.0);
    assert_eq!(report.definitions_linked, 1, "linked, not copied");
    let [NodeId::Instance(pasted)] = report.roots[..] else {
        panic!("a pasted placement: {:?}", report.roots);
    };
    assert_eq!(doc.instance_def(pasted), Some(def));
    assert_eq!(doc.instances_of(def), vec![first, pasted]);
    assert_no_set_of_one(&doc);

    // A plain delete of the same still makes the other copy plain, so the
    // set is gone and the same paste copies.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let item = doc
        .extract_clipboard_item(&[NodeId::Instance(rest[0])], ORIGIN)
        .unwrap();
    doc.delete_selection(&[NodeId::Instance(rest[0])], &[], &[])
        .unwrap();
    assert!(doc.instance_def(first).is_none(), "baked");
    let report = paste(&mut doc, &item, ORIGIN, 3.0);
    assert_eq!(report.definitions_linked, 0);
    assert!(!doc.is_linked_set(def));
}

#[test]
fn a_paste_preview_works_beside_a_set_of_two() {
    // The preview deletes every node of a scratch copy but the pasted
    // ones; with two loose copies of a set, deleting the first must not
    // make the second plain before its own delete.
    const ORIGIN: &str = "window-a#0";
    let mut doc = Document::new();
    let (_, def, _, _) = linked_set(&mut doc, 1);
    let o = board(&mut doc, 9.0);
    let (_, comp, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let item = doc
        .extract_clipboard_item(&[NodeId::Instance(comp)], ORIGIN)
        .unwrap();
    let before = doc.state_hash();
    let preview = doc
        .preview_clipboard_paste(&item, ORIGIN)
        .expect("the preview builds")
        .expect("a linked definition to show");
    assert_eq!(preview.instance_ids().len(), 1, "only the pasted placement");
    assert_eq!(doc.state_hash(), before, "this document is untouched");
    assert_eq!(doc.definition_usage(def), 2);
}

#[test]
fn a_last_copy_with_an_annotation_stays_a_set_of_one() {
    // The automatic bake would detach the leader anchored to the copy the
    // person did not touch: that copy stays a placement instead.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let note = doc
        .add_leader_text(
            Anchor {
                node: Some(NodeId::Instance(first)),
                point: Point3::new(0.5, 0.5, 1.0),
            },
            Vec3::new(0.0, 0.0, 1.0),
            "Leg".into(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(note), Some(false));
    let before = doc.state_hash();
    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    assert_eq!(doc.instances_of(def), vec![first], "left as it is");
    assert_eq!(doc.annotation_detached(note), Some(false), "still attached");
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    // An explicit Unlink of that copy still makes it plain (and detaches).
    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    doc.unlink_copies(&[first]).unwrap();
    assert!(doc.instance_ids().is_empty());
    assert_eq!(doc.annotation_detached(note), Some(true));
    // Without the annotation, the same delete makes it plain.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    assert!(doc.instance_def(first).is_none());
    assert!(!doc.is_linked_set(def));
}

#[test]
fn a_delete_inside_a_group_session_bakes_a_last_copy_only_inside_the_session() {
    // The copy left outside the open group is not the session's to change:
    // it stays a set of one and the delete succeeds.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let other = board(&mut doc, 9.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(rest[0]), NodeId::Object(other)])
        .unwrap();
    doc.open_group_session(g).unwrap();
    doc.delete_selection(&[NodeId::Instance(rest[0])], &[], &[])
        .unwrap();
    assert_eq!(doc.instances_of(def), vec![first], "left as it is");
    assert_eq!(doc.definition_usage(def), 1);
    doc.close_group_session().unwrap();
    assert_eq!(doc.instances_of(def), vec![first]);

    // Both copies inside the open group: the one left is made plain, and
    // the close keeps it in the group.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(first), NodeId::Instance(rest[0])])
        .unwrap();
    doc.open_group_session(g).unwrap();
    let before = doc.state_hash();
    doc.delete_selection(&[NodeId::Instance(rest[0])], &[], &[])
        .unwrap();
    assert!(doc.instance_ids().is_empty());
    assert!(!doc.is_linked_set(def));
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
    doc.close_group_session().unwrap();
    let members = doc.group_members(g).unwrap();
    assert!(matches!(members[..], [NodeId::Object(_)]), "{members:?}");
}

#[test]
fn undo_of_an_unlink_restores_the_set() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let hash = doc.state_hash();
    doc.make_unique_by_path(&[rest[0]], true, false).unwrap();
    doc.make_unique_by_path(&[first], true, false).unwrap();
    assert!(!doc.component_ids().contains(&def));
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.instances_of(def).len(), 2);
}

// ------------------------------------------------ Unlink (unlink_copies)

/// The world-space minimum x of a world Object.
fn min_x(doc: &Document, o: ObjectId) -> f64 {
    polys(doc, o)
        .iter()
        .map(|p| p.x)
        .fold(f64::INFINITY, f64::min)
}

/// Every visible world Object's minimum x, sorted.
fn world_min_xs(doc: &Document) -> Vec<f64> {
    let mut xs: Vec<f64> = doc
        .visible_object_ids()
        .into_iter()
        .map(|o| min_x(doc, o))
        .collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs
}

/// No live linked set is placed exactly once at the world level: a set
/// that drops to one placement is no set at all.
fn assert_no_set_of_one(doc: &Document) {
    for c in doc.component_ids() {
        if doc.is_linked_set(c) {
            assert_ne!(
                doc.definition_usage(c),
                1,
                "a linked set of one is left: {c:?}"
            );
        }
    }
}

#[test]
fn unlinking_one_of_two_copies_leaves_two_plain_objects() {
    let mut doc = Document::new();
    let (_, def, _, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let (roots, change) = doc.unlink_copies(&[rest[0]]).unwrap();

    assert_eq!(roots.len(), 1, "the copy became one node");
    let NodeId::Object(copy) = roots[0] else {
        panic!("an Object, got {roots:?}");
    };
    assert!(doc.is_world_object(copy));
    assert!(approx(min_x(&doc, copy), 2.0), "where the copy stood");
    assert!(doc.instance_ids().is_empty(), "no placement is left");
    assert!(!doc.is_linked_set(def), "the set is gone, not a set of one");
    assert!(!doc.component_ids().contains(&def));
    assert_eq!(world_min_xs(&doc), vec![0.0, 2.0], "two plain Objects");
    assert_eq!(last_label(&doc), "Unlink");
    assert!(change.objects_touched.contains(&copy));
    assert!(change.components_touched.contains(&def));

    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo restores the linked pair");
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.instances_of(def).len(), 2);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo is exact");

    // It saves and reopens as two plain Objects, no set.
    let re = Document::load(&doc.save()).unwrap();
    assert!(re.component_ids().is_empty());
    assert!(re.instance_ids().is_empty());
    assert_eq!(world_min_xs(&re), vec![0.0, 2.0]);
}

#[test]
fn unlinking_one_of_three_copies_leaves_the_other_two_linked() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 2);
    let (roots, _) = doc.unlink_copies(&[rest[0]]).unwrap();
    assert!(matches!(roots[..], [NodeId::Object(_)]));
    assert!(doc.is_linked_set(def));
    assert_eq!(doc.instances_of(def), vec![first, rest[1]]);
    assert_eq!(doc.visible_object_ids().len(), 1, "only the unlinked one");
    assert_no_set_of_one(&doc);
}

#[test]
fn unlinking_every_copy_leaves_none_linked() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 2);
    let before = doc.state_hash();
    let all = [first, rest[0], rest[1]];
    let (roots, _) = doc.unlink_copies(&all).unwrap();
    assert_eq!(roots.len(), 3, "one root per listed copy, in order");
    let xs: Vec<f64> = roots
        .iter()
        .map(|r| match r {
            NodeId::Object(o) => min_x(&doc, *o),
            other => panic!("an Object, got {other:?}"),
        })
        .collect();
    assert_eq!(xs, vec![0.0, 2.0, 4.0]);
    assert!(!doc.is_linked_set(def));
    assert!(doc.instance_ids().is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn unlinking_down_to_one_by_steps_leaves_no_set_of_one() {
    // Unlink one of three, then one of the two left: all three are plain.
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 2);
    doc.unlink_copies(&[rest[1]]).unwrap();
    doc.unlink_copies(&[first]).unwrap();
    assert!(!doc.is_linked_set(def));
    assert!(doc.instance_ids().is_empty());
    assert_eq!(world_min_xs(&doc), vec![0.0, 2.0, 4.0]);
    assert_no_set_of_one(&doc);
}

#[test]
fn an_unlinked_copy_keeps_its_name_and_tags_and_the_other_keeps_the_sets_name() {
    let mut doc = Document::new();
    let o = named_board(&mut doc, 0.0, "Leg", &[&["Legs"]], &[]);
    let (copies, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(o)],
            &shift(2.0),
            NonZeroU32::new(1).unwrap(),
            Linked,
        )
        .unwrap();
    let copy = ins(copies[0]);
    doc.set_node_name(NodeId::Instance(copy), Some("Front leg".to_string()))
        .unwrap();
    doc.add_node_tag(NodeId::Instance(copy), tag(&["Front"]))
        .unwrap();
    let (roots, _) = doc.unlink_copies(&[copy]).unwrap();
    let NodeId::Object(made) = roots[0] else {
        panic!("an Object");
    };
    assert_eq!(doc.object_name(made), Some("Front leg"));
    assert_eq!(
        doc.node_tags(NodeId::Object(made)).to_vec(),
        vec![tag(&["Legs"]), tag(&["Front"])],
        "the copy's own tags"
    );
    let other = doc
        .visible_object_ids()
        .into_iter()
        .find(|&x| x != made)
        .unwrap();
    assert_eq!(doc.object_name(other), Some("Leg"), "the set's name");
    assert_eq!(
        doc.node_tags(NodeId::Object(other)).to_vec(),
        vec![tag(&["Legs"])]
    );
}

#[test]
fn a_hidden_copy_stays_hidden_when_its_sibling_is_unlinked() {
    let mut doc = Document::new();
    let (_, _, first, rest) = linked_set(&mut doc, 1);
    doc.set_node_user_hidden(NodeId::Instance(first), true);
    let before = doc.state_hash();
    doc.unlink_copies(&[rest[0]]).unwrap();
    let hidden: Vec<ObjectId> = doc
        .visible_object_ids()
        .into_iter()
        .filter(|&o| doc.node_user_hidden(NodeId::Object(o)))
        .collect();
    assert_eq!(hidden.len(), 1, "the hidden copy is a hidden Object");
    assert!(approx(min_x(&doc, hidden[0]), 0.0));
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert!(doc.node_user_hidden(NodeId::Instance(first)));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after);
    assert!(doc.node_user_hidden(NodeId::Object(hidden[0])));
}

#[test]
fn unlinking_a_group_copy_leaves_plain_groups() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 0.0);
    doc.transform_object(b, &Transform::translation(Vec3::new(0.0, 0.0, 1.0)))
        .unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (copies, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Group(g)],
            &shift(3.0),
            NonZeroU32::new(1).unwrap(),
            Linked,
        )
        .unwrap();
    let (roots, _) = doc.unlink_copies(&[ins(copies[0])]).unwrap();
    assert!(matches!(roots[..], [NodeId::Group(_)]));
    assert!(doc.instance_ids().is_empty());
    assert_eq!(doc.group_ids().len(), 2, "two plain groups");
    assert_eq!(world_min_xs(&doc), vec![0.0, 0.0, 3.0, 3.0]);
}

#[test]
fn unlink_refuses_what_is_not_a_linked_copy_and_touches_nothing() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (_, comp, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (_, _, first, _) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let depth = doc.undo_depth();
    assert!(matches!(
        doc.unlink_copies(&[]),
        Err(DocumentError::EmptySelection)
    ));
    assert!(matches!(
        doc.unlink_copies(&[comp]),
        Err(DocumentError::UnknownAttr)
    ));
    assert!(matches!(
        doc.unlink_copies(&[first, comp]),
        Err(DocumentError::UnknownAttr)
    ));
    doc.delete_node(NodeId::Instance(first)).unwrap();
    let before_stale = doc.state_hash();
    assert!(matches!(
        doc.unlink_copies(&[first]),
        Err(DocumentError::UnknownInstance)
    ));
    assert_eq!(doc.state_hash(), before_stale);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_eq!(doc.undo_depth(), depth);
}

#[test]
fn unlink_refuses_while_a_session_is_open_outside_it() {
    let mut doc = Document::new();
    let (_, _, first, rest) = linked_set(&mut doc, 1);
    let other = board(&mut doc, 9.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(other)]).unwrap();
    doc.open_group_session(g).unwrap();
    let before = doc.state_hash();
    assert!(matches!(
        doc.unlink_copies(&[first]),
        Err(DocumentError::ExplodeSessionScope)
    ));
    assert!(matches!(
        doc.unlink_copies(&[rest[0]]),
        Err(DocumentError::ExplodeSessionScope)
    ));
    assert_eq!(doc.state_hash(), before);
}

// ------------------------- Ctrl/Cmd Push/Pull (new object) through a copy

#[test]
fn a_new_object_from_a_copys_face_stands_on_that_copy_and_the_set_is_unchanged() {
    let mut doc = Document::new();
    let (member, def, first, rest) = linked_set(&mut doc, 1);
    let before = doc.state_hash();
    let face = top_face(&doc, member);
    let (made, change) = doc
        .extrude_face_as_new_object_in_instance(rest[0], member, face, 0.5)
        .unwrap();
    assert!(doc.is_world_object(made), "a plain top-level Object");
    assert_eq!(change.objects_touched, vec![made]);
    assert!(approx(min_x(&doc, made), 2.0), "on the clicked copy");
    let zs: Vec<f64> = polys(&doc, made).iter().map(|p| p.z).collect();
    assert!(zs.iter().all(|&z| (1.0 - 1e-9..=1.5 + 1e-9).contains(&z)));
    assert_eq!(
        doc.instances_of(def),
        vec![first, rest[0]],
        "the set as it was"
    );
    assert!(
        approx(max_z(&doc, member), 1.0),
        "the shared shape as it was"
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn a_new_object_from_a_rotated_mirrored_scaled_copy_follows_its_pose() {
    let mut doc = Document::new();
    let (member, def, _, _) = linked_set(&mut doc, 0);
    // Turned a quarter about z, mirrored in x, doubled, moved to x = 10.
    let pose = Transform::scale(Vec3::new(-1.0, 1.0, 1.0))
        .then(&Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap())
        .then(&Transform::uniform_scale(2.0))
        .then(&Transform::translation(Vec3::new(10.0, 0.0, 0.0)));
    let (placed, _) = doc.place_instance(def, pose).unwrap();
    let face = top_face(&doc, member);
    let (made, _) = doc
        .extrude_face_as_new_object_in_instance(placed, member, face, 0.5)
        .unwrap();
    // The copy's top is at z = 2 (doubled); the new Object rises 0.5 above
    // it in WORLD units and covers the copy's footprint.
    let pts = polys(&doc, made);
    let zmin = pts.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
    let zmax = pts.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
    assert!(approx(zmin, 2.0) && approx(zmax, 2.5), "{zmin}..{zmax}");
    let placed_pts: Vec<Point3> = polys(&doc, member)
        .iter()
        .map(|p| pose.apply_point(*p))
        .collect();
    let foot = |ps: &[Point3]| {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in ps {
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        }
        b.map(|v| (v * 1e6).round() as i64)
    };
    assert_eq!(foot(&pts), foot(&placed_pts), "the copy's footprint");
    assert_eq!(
        doc.object(made).unwrap().watertight(),
        kernel::WatertightState::Watertight
    );
}

#[test]
fn a_new_object_through_a_copy_refuses_bad_inputs_and_touches_nothing() {
    let mut doc = Document::new();
    let (member, def, first, _) = linked_set(&mut doc, 0);
    let loose = board(&mut doc, 5.0);
    let face = top_face(&doc, member);
    let before = doc.state_hash();
    assert!(matches!(
        doc.extrude_face_as_new_object_in_instance(first, loose, top_face(&doc, loose), 0.5),
        Err(DocumentError::UnknownObject)
    ));
    // A stretched copy is not a bad input: the flat face has one answer.
    let (stretched, _) = doc
        .place_instance(def, Transform::scale(Vec3::new(1.0, 2.0, 1.0)))
        .unwrap();
    let placed = doc.state_hash();
    doc.extrude_face_as_new_object_in_instance(stretched, member, face, 0.5)
        .unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), placed);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    // The plain entry point still refuses a member, as it always has.
    assert!(matches!(
        doc.extrude_face_as_new_object(member, face, 0.5),
        Err(DocumentError::UnknownObject)
    ));
}

// ------------------------------------------------ nested linked sets

/// No live linked set is left with zero live placements (decision 7,
/// applied transitively). Only meaningful with no session open: a
/// definition on loan has its entered instance hidden by the bake.
fn assert_no_orphaned_linked_set(doc: &Document) {
    for c in doc.component_ids() {
        if doc.is_linked_set(c) {
            assert!(
                doc.definition_usage(c) > 0,
                "linked set {c:?} is live with no live placement"
            );
        }
    }
}

/// Repro A's shape: a linked set `SA` with placements `a1`, `a2`, grouped
/// as `G`, and `G` copied linked, so `G` is the member of a second set
/// `SG` with placements `g1` (the wrap) and `g2` (the copy).
struct Nested {
    o: ObjectId,
    sa: ComponentId,
    a: [InstanceId; 2],
    g: GroupId,
    sg: ComponentId,
    gp: [InstanceId; 2],
}

fn nested_sets(doc: &mut Document) -> Nested {
    let o = board(doc, 0.0);
    let (sa, a1, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (a2, _) = doc
        .duplicate_node(NodeId::Instance(a1), &shift(2.0), Linked)
        .unwrap();
    let a2 = ins(a2);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(a1), NodeId::Instance(a2)])
        .unwrap();
    let (g2, change) = doc
        .duplicate_node(NodeId::Group(g), &shift(5.0), Linked)
        .unwrap();
    let wrap = change.linked[0];
    assert_eq!(wrap.source, NodeId::Group(g));
    assert_eq!(
        doc.owner_definition(NodeId::Instance(a1)),
        Some(wrap.definition)
    );
    assert_eq!(
        doc.owner_definition(NodeId::Instance(a2)),
        Some(wrap.definition)
    );
    Nested {
        o,
        sa,
        a: [a1, a2],
        g,
        sg: wrap.definition,
        gp: [wrap.instance, ins(g2)],
    }
}

/// [`nested_sets`] with the group wrapped but not copied: `SG` has the
/// one placement `gp[0]` (`gp[1]` repeats it).
fn nested_set_of_one(doc: &mut Document) -> Nested {
    let o = board(doc, 0.0);
    let (sa, a1, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (a2, _) = doc
        .duplicate_node(NodeId::Instance(a1), &shift(2.0), Linked)
        .unwrap();
    let a2 = ins(a2);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(a1), NodeId::Instance(a2)])
        .unwrap();
    let (sg, gp, _) = doc.wrap_linked(NodeId::Group(g)).unwrap();
    Nested {
        o,
        sa,
        a: [a1, a2],
        g,
        sg,
        gp: [gp, gp],
    }
}

/// Deleting one of two outer copies makes the other a plain group holding
/// the inner set's two placements, so the inner set lives on, linked.
#[test]
fn deleting_one_of_two_outer_copies_makes_the_other_a_plain_group_and_keeps_the_inner_set() {
    let mut doc = Document::new();
    let n = nested_sets(&mut doc);
    let hash = doc.state_hash();
    doc.delete_node(NodeId::Instance(n.gp[0])).unwrap();
    assert!(!doc.component_ids().contains(&n.sg), "no outer set of one");
    assert!(doc.is_linked_set(n.sa));
    assert_eq!(doc.definition_usage(n.sa), 2, "copied out with the group");
    assert_eq!(
        doc.instance_ids().len(),
        2,
        "only the inner set's two copies"
    );
    assert_no_orphaned_linked_set(&doc);
    assert_no_set_of_one(&doc);
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
}

#[test]
fn deleting_the_last_placements_of_an_outer_set_takes_the_inner_set_with_it() {
    // Repro A. Both outer copies go in one delete: one at a time, the
    // first delete makes the other copy plain (the last-copy rule).
    let mut doc = Document::new();
    let n = nested_sets(&mut doc);
    doc.delete_selection(
        &[NodeId::Instance(n.gp[0]), NodeId::Instance(n.gp[1])],
        &[],
        &[],
    )
    .unwrap();
    assert!(!doc.component_ids().contains(&n.sg));
    assert!(
        !doc.component_ids().contains(&n.sa),
        "the inner set lost its last placements with the outer one"
    );
    assert!(!doc.is_linked_set(n.sa));
    assert!(doc.object(n.o).is_none());
    assert_no_orphaned_linked_set(&doc);
}

#[test]
fn undo_and_redo_of_the_nested_delete_restore_and_rehide_both_definitions() {
    let mut doc = Document::new();
    let n = nested_sets(&mut doc);
    let mid = doc.state_hash();
    doc.delete_selection(
        &[NodeId::Instance(n.gp[0]), NodeId::Instance(n.gp[1])],
        &[],
        &[],
    )
    .unwrap();
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(
        doc.state_hash(),
        mid,
        "undo reveals both sets and every row"
    );
    assert!(doc.is_linked_set(n.sg) && doc.is_linked_set(n.sa));
    assert_eq!(doc.instance_def(n.a[0]), Some(n.sa));
    assert_eq!(doc.instance_def(n.a[1]), Some(n.sa));
    assert!(doc.object(n.o).is_some());
    assert_eq!(
        doc.def_member_nodes(n.sg).unwrap(),
        vec![NodeId::Group(n.g)]
    );
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo hides both again");
    assert_no_orphaned_linked_set(&doc);
}

#[test]
fn the_nested_delete_survives_save_and_load() {
    let mut doc = Document::new();
    let n = nested_sets(&mut doc);
    doc.delete_selection(
        &[NodeId::Instance(n.gp[0]), NodeId::Instance(n.gp[1])],
        &[],
        &[],
    )
    .unwrap();
    assert!(!doc.component_ids().contains(&n.sa));
    let re = Document::load(&doc.save()).unwrap();
    assert!(re.component_ids().is_empty(), "neither set is saved");
    assert_no_orphaned_linked_set(&re);
    // Undone, both sets and their placements save and reload.
    doc.undo().unwrap();
    let re = Document::load(&doc.save()).unwrap();
    assert_eq!(re.component_ids().len(), 2);
    assert_no_orphaned_linked_set(&re);
}

#[test]
fn the_nested_delete_change_lists_every_member_hidden_with_the_sets() {
    // S3: per-node caches of the hidden members must hear of them.
    let mut doc = Document::new();
    let n = nested_sets(&mut doc);
    let check = |change: &kernel::DocChange, what: &str| {
        assert!(change.components_touched.contains(&n.sg), "{what}: SG");
        assert!(change.components_touched.contains(&n.sa), "{what}: SA");
        assert!(change.groups_touched.contains(&n.g), "{what}: G");
        assert!(change.objects_touched.contains(&n.o), "{what}: o");
        for a in n.a {
            assert!(change.instances_touched.contains(&a), "{what}: {a:?}");
        }
    };
    let change = doc
        .delete_selection(
            &[NodeId::Instance(n.gp[0]), NodeId::Instance(n.gp[1])],
            &[],
            &[],
        )
        .unwrap();
    check(&change, "delete");
    let change = doc.undo().unwrap();
    check(&change, "undo");
    let change = doc.redo().unwrap();
    check(&change, "redo");
}

#[test]
fn exploding_the_last_outer_placement_keeps_the_inner_set_placed_by_the_copies() {
    // The outer set is down to one placement by a bare wrap (deleting the
    // other copy would make this one plain already, the same bake).
    let mut doc = Document::new();
    let n = nested_set_of_one(&mut doc);
    let hash = doc.state_hash();
    let (_, change) = doc.explode_instance(n.gp[0]).unwrap();
    assert!(!doc.component_ids().contains(&n.sg));
    // The explode copied a1 and a2 out as world placements of SA.
    assert!(doc.is_linked_set(n.sa));
    let placed = doc.instances_of(n.sa);
    assert_eq!(placed.len(), 2);
    assert!(!placed.contains(&n.a[0]) && !placed.contains(&n.a[1]));
    assert!(change.groups_touched.contains(&n.g));
    assert!(change.instances_touched.contains(&n.a[0]));
    assert_no_orphaned_linked_set(&doc);
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
}

#[test]
fn exploding_through_a_grouped_last_placement_hides_an_emptied_inner_set() {
    // An outer set whose only member is the inner set's only placement:
    // exploding the outer set's last placement bakes a copy of the inner
    // placement, so the inner set lives on.
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (sa, a1, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (g, _) = doc.group_nodes(&[NodeId::Instance(a1)]).unwrap();
    let (sg, g1, _) = doc.wrap_linked(NodeId::Group(g)).unwrap();
    let hash = doc.state_hash();
    doc.explode_instance(g1).unwrap();
    assert!(!doc.component_ids().contains(&sg));
    assert!(doc.is_linked_set(sa));
    assert_eq!(doc.definition_usage(sa), 1);
    assert_no_orphaned_linked_set(&doc);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
}

/// Repro B's shape: an outer linked set `s` whose member group holds two
/// placements `a` of an inner linked set `sa`; `s` has the one placement
/// `p` a bare wrap gives it (a second one copied and deleted would make `p`
/// plain).
struct Outer {
    o: ObjectId,
    sa: ComponentId,
    a: [InstanceId; 2],
    s: ComponentId,
    p: InstanceId,
}

fn outer_holding_two_inner(doc: &mut Document) -> Outer {
    let o = board(doc, 0.0);
    let (sa, a1, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (a2, _) = doc
        .duplicate_node(NodeId::Instance(a1), &shift(2.0), Linked)
        .unwrap();
    let a2 = ins(a2);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(a1), NodeId::Instance(a2)])
        .unwrap();
    let (s, p, _) = doc.wrap_linked(NodeId::Group(g)).unwrap();
    assert_eq!(doc.definition_usage(s), 1);
    Outer {
        o,
        sa,
        a: [a1, a2],
        s,
        p,
    }
}

#[test]
fn a_deep_unlink_of_the_last_outer_placement_takes_the_inner_set_with_it() {
    // Repro B.
    let mut doc = Document::new();
    let n = outer_holding_two_inner(&mut doc);
    let (s, p) = (n.s, n.p);
    let hash = doc.state_hash();
    let (new_def, _, remap, change) = doc.make_unique_by_path(&[p], false, true).unwrap();
    assert!(
        !doc.component_ids().contains(&s),
        "the old outer set is gone"
    );
    assert!(
        !doc.component_ids().contains(&n.sa),
        "every copy of the inner placements moved to the private fork"
    );
    let inner_fork = *remap.components.get(&n.sa).expect("SA was forked");
    assert!(doc.is_linked_set(inner_fork));
    assert_eq!(doc.definition_usage(inner_fork), 2);
    assert!(doc.is_linked_set(new_def));
    assert!(doc.object(n.o).is_none());
    assert!(change.components_touched.contains(&n.sa));
    assert!(change.objects_touched.contains(&n.o));
    assert!(change.instances_touched.contains(&n.a[0]));
    assert_no_orphaned_linked_set(&doc);

    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash, "undo reveals both definitions");
    assert!(doc.is_linked_set(s) && doc.is_linked_set(n.sa));
    assert_eq!(doc.instance_def(n.a[0]), Some(n.sa));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    assert_no_orphaned_linked_set(&doc);
    let re = Document::load(&doc.save()).unwrap();
    assert_eq!(re.component_ids().len(), 2, "the two forks");
    assert_no_orphaned_linked_set(&re);
}

#[test]
fn a_shallow_unlink_of_the_last_outer_placement_keeps_the_inner_set() {
    // The copies inside the fork still share SA, so SA stays.
    let mut doc = Document::new();
    let n = outer_holding_two_inner(&mut doc);
    doc.make_unique_by_path(&[n.p], false, false).unwrap();
    assert!(!doc.component_ids().contains(&n.s));
    assert!(doc.is_linked_set(n.sa));
    assert_eq!(doc.definition_usage(n.sa), 2);
    assert_no_orphaned_linked_set(&doc);
}

#[test]
fn deleting_a_definition_takes_a_linked_set_placed_only_inside_it() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (sa, a1, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (d, _, _) = doc.make_component(&[NodeId::Instance(a1)]).unwrap();
    let hash = doc.state_hash();
    let change = doc.delete_definition(d).unwrap();
    assert!(!doc.component_ids().contains(&sa));
    assert!(change.components_touched.contains(&sa));
    assert!(change.objects_touched.contains(&o));
    assert_no_orphaned_linked_set(&doc);
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
    assert!(doc.is_linked_set(sa));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    assert!(Document::load(&doc.save()).is_ok());
}

#[test]
fn purging_an_unused_definition_with_a_linked_set_inside_purges_both() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (sa, a1, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (d, di, _) = doc.make_component(&[NodeId::Instance(a1)]).unwrap();
    doc.delete_node(NodeId::Instance(di)).unwrap();
    // The named definition stays, and so does the set it places.
    assert!(doc.component_ids().contains(&d) && doc.is_linked_set(sa));
    let hash = doc.state_hash();
    let report = doc.purge_unused().unwrap();
    assert_eq!(report.definitions, 2);
    assert!(doc.component_ids().is_empty());
    assert_no_orphaned_linked_set(&doc);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash);
}

// ------------------------------------------- a wrap inside a session

#[test]
fn a_session_member_wrapped_mid_session_is_no_longer_session_geometry() {
    // S2: the scope reads agree with the close, which leaves a re-owned
    // member where the wrap put it.
    let mut doc = Document::new();
    let m = board(&mut doc, 0.0);
    let other = board(&mut doc, 3.0);
    let (_, ci, _) = doc
        .make_component(&[NodeId::Object(m), NodeId::Object(other)])
        .unwrap();
    doc.open_explode_session(ci).unwrap();
    let objects = doc.explode_session_objects().unwrap();
    assert!(objects.contains(&m) && objects.contains(&other));
    let (wrapped, _, _) = doc.wrap_linked(NodeId::Object(m)).unwrap();
    assert_eq!(doc.object_owner_component(m), Some(wrapped));
    let objects = doc.explode_session_objects().unwrap();
    assert!(!objects.contains(&m), "the wrapped member left the session");
    assert!(objects.contains(&other));
    // Session-scoped edits refuse it like any outside geometry.
    assert_eq!(
        doc.wrap_linked(NodeId::Object(m)).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    doc.close_explode_session().unwrap();
}

#[test]
fn a_wrap_or_linked_copy_refuses_while_component_frames_are_stacked() {
    // Found by the session fuzz: in a drill-down two frames walk the same
    // geometry, so a fold in the inner one changed what the siblings render.
    let mut doc = Document::new();
    let m = board(&mut doc, 0.0);
    let (_, inner, _) = doc.make_component(&[NodeId::Object(m)]).unwrap();
    let (_, outer, _) = doc.make_component(&[NodeId::Instance(inner)]).unwrap();
    doc.open_explode_session(outer).unwrap();
    doc.open_explode_session(inner).unwrap();
    let hash = doc.state_hash();
    assert_eq!(
        doc.wrap_linked(NodeId::Object(m)).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(
        doc.duplicate_node(NodeId::Object(m), &shift(2.0), Linked)
            .unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(doc.state_hash(), hash);
    doc.close_explode_session().unwrap();
    doc.close_explode_session().unwrap();
}

// ---------------------------------------------------- attribute, promote

#[test]
fn hew_linked_survives_save_and_load_and_an_ordinary_definition_attribute_does_too() {
    // L14.
    let mut doc = Document::new();
    let o = named_board(&mut doc, 0.0, "Leg", &[], &[]);
    let (def, _, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let p = named_board(&mut doc, 5.0, "Top", &[], &[]);
    let (named, _, _) = doc.make_component(&[NodeId::Object(p)]).unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Component(named)),
        "com.example",
        "role",
        AttrValue::Text("top".into()),
    )
    .unwrap();
    let _ = def;
    let re = Document::load(&doc.save()).unwrap();
    let by_name = |d: &Document, n: &str| {
        d.component_ids()
            .into_iter()
            .find(|&c| d.component_name(c) == Some(n))
            .expect("the definition")
    };
    assert!(re.is_linked_set(by_name(&re, "Leg")));
    let top = by_name(&re, "Top");
    assert!(!re.is_linked_set(top));
    assert_eq!(
        entity_dict(&re, EntityRef::Component(top))
            .unwrap()
            .get("com.example")
            .and_then(|ns| ns.get("role")),
        Some(&AttrValue::Text("top".into()))
    );
}

#[test]
fn promote_linked_removes_the_attribute_in_one_undo_entry_and_keeps_placements() {
    let mut doc = Document::new();
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let depth = doc.undo_depth();
    doc.promote_linked(def).unwrap();
    assert_eq!(doc.undo_depth(), depth + 1);
    assert!(!doc.is_linked_set(def));
    assert_eq!(doc.instances_of(def).len(), 2);
    assert_eq!(doc.instance_def(first), Some(def));
    assert_eq!(doc.instance_def(rest[0]), Some(def));
    assert_eq!(
        doc.promote_linked(def).unwrap_err(),
        DocumentError::UnknownAttr
    );
    doc.undo().unwrap();
    assert!(doc.is_linked_set(def));
    // A promoted set is a named component: its last placement's delete
    // keeps it.
    doc.redo().unwrap();
    doc.delete_node(NodeId::Instance(first)).unwrap();
    doc.delete_node(NodeId::Instance(rest[0])).unwrap();
    assert!(doc.component_ids().contains(&def));
}

// ----------------------------------------------- edits through a placement

#[test]
fn push_pull_through_a_placement_reaches_every_placement() {
    // L7.
    let mut doc = Document::new();
    let (o, def, _, _) = linked_set(&mut doc, 2);
    let top = top_face(&doc, o);
    doc.apply_def_op(
        def,
        o,
        KernelOp::PushPull {
            face: top,
            distance: 1.0,
        },
    )
    .unwrap();
    assert!(approx(max_z(&doc, o), 2.0));
    let tops: Vec<f64> = doc
        .expanded_placements()
        .into_iter()
        .filter(|(m, _, _)| *m == o)
        .map(|(_, pose, _)| {
            polys(&doc, o)
                .iter()
                .map(|p| pose.apply_point(*p).z)
                .fold(f64::NEG_INFINITY, f64::max)
        })
        .collect();
    assert_eq!(tops.len(), 3);
    assert!(tops.iter().all(|&z| approx(z, 2.0)), "every copy changed");
}

#[test]
fn painting_a_face_through_a_placement_shows_on_every_copy() {
    // L12.
    let mut doc = Document::new();
    let m = doc.add_material(Material::solid("Edge", Rgba8::rgb(200, 30, 30)));
    let (o, def, _, _) = linked_set(&mut doc, 1);
    let top = top_face(&doc, o);
    doc.paint_face(o, top, Some(m)).unwrap();
    assert_eq!(doc.face_material(o, top), Some(m));
    // One shared member, two placements: every copy shows the face.
    assert_eq!(doc.def_members(def).unwrap(), vec![o]);
    assert_eq!(doc.instances_of(def).len(), 2);
}

#[test]
fn a_negative_scale_on_a_placement_reflects_the_pose_and_bakes_nothing() {
    // L5.
    let mut doc = Document::new();
    let (o, _, _, rest) = linked_set(&mut doc, 1);
    let before = polys(&doc, o);
    doc.transform_instance(rest[0], &Transform::scale(Vec3::new(-1.0, 1.0, 1.0)))
        .unwrap();
    assert!(doc.instance_pose(rest[0]).unwrap().determinant() < 0.0);
    assert_eq!(polys(&doc, o), before);
}

#[test]
fn name_material_and_attributes_are_per_placement_and_definition_attributes_are_shared() {
    // L11.
    let mut doc = Document::new();
    let m = doc.add_material(Material::solid("Walnut", Rgba8::rgb(90, 60, 40)));
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    let copy = rest[0];
    doc.set_node_name(NodeId::Instance(copy), Some("Left".into()))
        .unwrap();
    doc.set_instance_material(copy, Some(m)).unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Instance(copy)),
        "com.example",
        "slot",
        AttrValue::Text("L".into()),
    )
    .unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Component(def)),
        "com.example",
        "species",
        AttrValue::Text("walnut".into()),
    )
    .unwrap();
    assert_eq!(doc.instance_name(copy), Some("Left"));
    assert_eq!(doc.instance_name(first), None);
    assert_eq!(doc.instance_material(copy), Some(Some(m)));
    assert_eq!(doc.instance_material(first), Some(None));
    assert!(entity_dict(&doc, EntityRef::Instance(first)).is_none());
    for i in [first, copy] {
        let d = doc.instance_def(i).unwrap();
        assert_eq!(
            entity_dict(&doc, EntityRef::Component(d))
                .unwrap()
                .get("com.example")
                .and_then(|ns| ns.get("species")),
            Some(&AttrValue::Text("walnut".into()))
        );
    }
}

#[test]
fn slice_def_member_through_a_placement_reaches_every_placement() {
    let mut doc = Document::new();
    let (o, def, _, rest) = linked_set(&mut doc, 1);
    let plane =
        Plane::from_point_normal(Point3::new(2.5, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)).unwrap();
    // The copy sits at x = 2..3, so the world plane x = 2.5 halves it.
    let ((a, b), _) = doc.slice_def_member(rest[0], o, &plane).unwrap();
    let members: BTreeSet<ObjectId> = doc
        .def_members(def)
        .unwrap()
        .into_iter()
        .filter(|&m| doc.object(m).is_some())
        .collect();
    assert_eq!(members, BTreeSet::from([a, b]));
    assert_eq!(
        doc.expanded_placements().len(),
        4,
        "both placements show both halves"
    );
}

// ------------------------------------------------------------ change sets

#[test]
fn change_set_of_a_linked_copy_lists_linked_wraps_and_copied_from_pairs() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (roots, change) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(o)],
            &shift(2.0),
            NonZeroU32::new(2).unwrap(),
            Linked,
        )
        .unwrap();
    let wrap = change.linked[0];
    let r = last_record(&doc);
    assert_eq!(r.changes.linked, vec![wrap]);
    let src = cref(&doc, EntityRef::Instance(wrap.instance));
    for root in &roots {
        let new = cref(&doc, EntityRef::Instance(ins(*root)));
        assert!(r.changes.copied_from.contains(&(new.clone(), src.clone())));
        assert!(r.changes.added.contains(&new));
    }
    assert!(
        r.changes
            .added
            .contains(&cref(&doc, EntityRef::Component(wrap.definition)))
    );
    assert!(r.changes.added.contains(&src));
    assert!(
        r.changes
            .modified
            .contains(&cref(&doc, EntityRef::Object(o)))
    );
}

#[test]
fn change_set_of_an_independent_copy_lists_node_to_node_pairs() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    let (root, _) = doc
        .duplicate_node(NodeId::Object(o), &shift(2.0), Independent)
        .unwrap();
    let NodeId::Object(copy) = root else {
        panic!("an object copy")
    };
    let r = last_record(&doc);
    assert!(r.changes.linked.is_empty());
    assert_eq!(
        r.changes.copied_from,
        vec![(
            cref(&doc, EntityRef::Object(copy)),
            cref(&doc, EntityRef::Object(o))
        )]
    );
}

#[test]
fn change_set_of_an_unlink_lists_every_remap_pair() {
    let mut doc = Document::new();
    let (o, def, _, rest) = linked_set(&mut doc, 1);
    let (new_def, _, remap, _) = doc.make_unique_by_path(&[rest[0]], true, false).unwrap();
    let r = last_record(&doc);
    assert!(r.changes.copied_from.contains(&(
        cref(&doc, EntityRef::Component(new_def)),
        cref(&doc, EntityRef::Component(def))
    )));
    let copy = remap.objects[&o];
    assert!(r.changes.copied_from.contains(&(
        cref(&doc, EntityRef::Object(copy)),
        cref(&doc, EntityRef::Object(o))
    )));
    assert_eq!(
        r.changes.copied_from.len(),
        remap.objects.len() + remap.groups.len() + remap.instances.len() + remap.components.len()
    );
}

#[test]
fn an_undo_change_set_clears_linked_and_copied_from() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0);
    doc.duplicate_node(NodeId::Object(o), &shift(2.0), Linked)
        .unwrap();
    let generation = doc.history_generation();
    doc.undo().unwrap();
    let r = last_record(&doc);
    assert_eq!(r.kind, kernel::ChangeKind::Undo);
    let undone = r.changes.swapped();
    assert!(undone.linked.is_empty());
    assert!(undone.copied_from.is_empty());
    let since = doc.changes_since_generation(generation).unwrap();
    assert!(since.linked.is_empty());
    assert!(since.copied_from.is_empty());
    // A redo reports the wrap again.
    doc.redo().unwrap();
    assert_eq!(last_record(&doc).changes.linked.len(), 1);
}

// ------------------------------------------------------------- properties

#[derive(Debug, Clone)]
struct Case {
    /// Boards along x; each is loose, or grouped with the next
    /// (`group_next`), or folded into a component (`component`).
    boards: usize,
    group_first_two: bool,
    component_last: bool,
    /// Which top-level nodes the copy lists (bitmask over them).
    pick: u8,
    step: (f64, f64, bool),
    count: u32,
    linked: bool,
}

fn arb_case() -> impl Strategy<Value = Case> {
    (
        2usize..5,
        any::<bool>(),
        any::<bool>(),
        1u8..=255,
        (-3.0f64..3.0, -3.0f64..3.0, any::<bool>()),
        1u32..4,
        any::<bool>(),
    )
        .prop_map(
            |(boards, group_first_two, component_last, pick, step, count, linked)| Case {
                boards,
                group_first_two,
                component_last,
                pick,
                step,
                count,
                linked,
            },
        )
}

fn build(case: &Case) -> (Document, Vec<NodeId>) {
    let mut doc = Document::new();
    let objs: Vec<ObjectId> = (0..case.boards)
        .map(|k| board(&mut doc, 2.0 * k as f64))
        .collect();
    let mut roots: Vec<NodeId> = objs.iter().map(|&o| NodeId::Object(o)).collect();
    if case.group_first_two {
        let (g, _) = doc.group_nodes(&[roots[0], roots[1]]).unwrap();
        roots.drain(0..2);
        roots.insert(0, NodeId::Group(g));
    }
    if case.component_last {
        let last = *roots.last().unwrap();
        let (_, i, _) = doc.make_component(&[last]).unwrap();
        *roots.last_mut().unwrap() = NodeId::Instance(i);
    }
    let picked: Vec<NodeId> = roots
        .iter()
        .enumerate()
        .filter(|(k, _)| case.pick & (1 << k) != 0)
        .map(|(_, &n)| n)
        .collect();
    let picked = if picked.is_empty() {
        vec![roots[0]]
    } else {
        picked
    };
    (doc, picked)
}

fn step_of(case: &Case) -> Transform {
    let t = Transform::translation(Vec3::new(case.step.0, case.step.1, 0.5));
    if case.step.2 {
        Transform::scale(Vec3::new(-1.0, 1.0, 1.0)).then(&t)
    } else {
        t
    }
}

proptest! {
    #[test]
    fn linked_copy_then_undo_is_the_identity(case in arb_case()) {
        let (mut doc, nodes) = build(&case);
        let before = doc.state_hash();
        let policy = if case.linked { Linked } else { Independent };
        let result = doc.duplicate_nodes_array(
            &nodes,
            &step_of(&case),
            NonZeroU32::new(case.count).unwrap(),
            policy,
        );
        match result {
            Ok(_) => {
                let post = doc.state_hash();
                doc.undo().unwrap();
                prop_assert_eq!(doc.state_hash(), before);
                doc.redo().unwrap();
                prop_assert_eq!(doc.state_hash(), post);
            }
            // An independent reflecting copy bakes a mirrored solid, which
            // is legal; any refusal must leave the document untouched.
            Err(_) => prop_assert_eq!(doc.state_hash(), before),
        }
    }

    #[test]
    fn linked_copy_preserves_total_solid_count_and_adds_only_placements(
        boards in 1usize..5,
        count in 1u32..4,
        dx in 0.5f64..4.0,
    ) {
        let mut doc = Document::new();
        let roots: Vec<NodeId> = (0..boards)
            .map(|k| NodeId::Object(board(&mut doc, 3.0 * k as f64)))
            .collect();
        let solids = doc.live_object_ids().len();
        let shown = rendered(&doc);
        let instances = doc.instance_ids().len();
        doc.duplicate_nodes_array(
            &roots,
            &Transform::translation(Vec3::new(0.0, dx, 0.0)),
            NonZeroU32::new(count).unwrap(),
            Linked,
        )
        .unwrap();
        prop_assert_eq!(doc.live_object_ids().len(), solids, "no solid was copied");
        prop_assert_eq!(rendered(&doc), shown + count as usize * boards);
        prop_assert_eq!(
            doc.instance_ids().len(),
            instances + boards * (count as usize + 1),
            "one placement per wrap plus the copies"
        );
    }

    #[test]
    fn unlink_all_then_undo_all_restores_the_document(copies in 1u32..4, order in any::<u64>()) {
        let mut doc = Document::new();
        let (_, def, first, rest) = linked_set(&mut doc, copies);
        let before = doc.state_hash();
        let mut all = vec![first];
        all.extend(rest);
        // A deterministic shuffle of the unlink order.
        let k = all.len();
        all.rotate_left((order as usize) % k);
        for &i in &all {
            doc.make_unique_by_path(&[i], true, false).unwrap();
        }
        prop_assert!(!doc.component_ids().contains(&def));
        for _ in 0..all.len() {
            doc.undo().unwrap();
        }
        prop_assert_eq!(doc.state_hash(), before);
    }

    /// Unlink any copies of a set, in steps: what renders is the same
    /// solids in the same places, no set of one is ever left, the copies
    /// that stay linked are exactly the ones a set of two or more holds,
    /// and undoing every step restores the document exactly, redo too.
    #[test]
    fn unlink_steps_keep_the_solids_leave_no_set_of_one_and_undo_exactly(
        copies in 1u32..5,
        picks in proptest::collection::vec(0usize..8, 1..4),
        locked in any::<bool>(),
    ) {
        let mut doc = Document::new();
        let (_, def, first, rest) = linked_set(&mut doc, copies);
        if locked {
            doc.set_nodes_locked(&[NodeId::Instance(first)], true).unwrap();
        }
        let before = doc.state_hash();
        let solids = rendered(&doc);
        let total = 1 + rest.len();
        let mut posts = Vec::new();
        for p in picks {
            let live = doc.instances_of(def);
            if live.is_empty() {
                break;
            }
            let pick = live[p % live.len()];
            doc.unlink_copies(&[pick]).unwrap();
            posts.push(doc.state_hash());
            prop_assert_eq!(rendered(&doc), solids, "the same solids render");
            assert_no_set_of_one(&doc);
            let left = doc.instances_of(def).len();
            prop_assert!(left == 0 || left >= 2, "{} left", left);
            prop_assert_eq!(doc.visible_object_ids().len(), total - left);
            if locked {
                prop_assert!(doc
                    .visible_object_ids()
                    .iter()
                    .all(|&o| doc.node_locked(NodeId::Object(o))));
            }
        }
        for _ in 0..posts.len() {
            doc.undo().unwrap();
        }
        prop_assert_eq!(doc.state_hash(), before);
        for post in &posts {
            doc.redo().unwrap();
            prop_assert_eq!(doc.state_hash(), *post);
        }
    }
}

// ------------------------------- property: no set of one after a step

/// One step of [`no_step_leaves_a_bakeable_set_of_one`]; indices pick
/// among the live world nodes, modulo their count.
#[derive(Debug, Clone)]
enum Step {
    Copy(usize, u32),
    DeleteOne(usize),
    DeleteTwo(usize, usize),
    Explode(usize),
    ExplodeTwo(usize, usize),
    Unlink(usize),
    Group(usize, usize),
    Undo,
    Redo,
}

fn arb_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0usize..16, 1u32..3).prop_map(|(k, n)| Step::Copy(k, n)),
        (0usize..16).prop_map(Step::DeleteOne),
        (0usize..16, 0usize..16).prop_map(|(a, b)| Step::DeleteTwo(a, b)),
        (0usize..16).prop_map(Step::Explode),
        (0usize..16, 0usize..16).prop_map(|(a, b)| Step::ExplodeTwo(a, b)),
        (0usize..16).prop_map(Step::Unlink),
        (0usize..16, 0usize..16).prop_map(|(a, b)| Step::Group(a, b)),
        Just(Step::Undo),
        Just(Step::Redo),
    ]
}

/// Every live world node: plain Objects, groups, and placements, in a
/// stable order.
fn world_nodes(doc: &Document) -> Vec<NodeId> {
    let mut out: Vec<NodeId> = doc
        .visible_object_ids()
        .into_iter()
        .filter(|&o| doc.is_world_object(o))
        .map(NodeId::Object)
        .collect();
    out.extend(
        doc.group_ids()
            .into_iter()
            .filter(|&g| doc.owner_definition(NodeId::Group(g)).is_none())
            .map(NodeId::Group),
    );
    out.extend(world_placements(doc).into_iter().map(NodeId::Instance));
    out
}

fn world_placements(doc: &Document) -> Vec<InstanceId> {
    doc.instance_ids()
        .into_iter()
        .filter(|&i| doc.owner_definition(NodeId::Instance(i)).is_none())
        .collect()
}

fn pick<T: Copy>(list: &[T], k: usize) -> Option<T> {
    (!list.is_empty()).then(|| list[k % list.len()])
}

/// A linked set with one placement left is allowed only where that copy
/// may not be made plain; in these documents (no session, no lock, no
/// drawing in a shape, no stretch) that is a copy inside another set.
fn assert_no_bakeable_set_of_one(doc: &Document) -> Result<(), TestCaseError> {
    for c in doc.component_ids() {
        if doc.is_linked_set(c) && doc.definition_usage(c) == 1 {
            let only = doc.instances_of(c);
            prop_assert!(
                only.iter()
                    .all(|&i| doc.owner_definition(NodeId::Instance(i)).is_some()),
                "a world linked set of one is left: {:?} placed by {:?}",
                c,
                only
            );
        }
    }
    Ok(())
}

proptest! {
    /// Copies, deletes (one node or two at once), explodes, unlinks and
    /// groups in any order never leave a world linked set of one; a
    /// refused step changes nothing, and every step undoes and redoes
    /// exactly.
    #[test]
    fn no_step_leaves_a_bakeable_set_of_one(steps in proptest::collection::vec(arb_step(), 1..14)) {
        let mut doc = Document::new();
        let (_, _, _, _) = linked_set(&mut doc, 1);
        board(&mut doc, 9.0);
        let mut states = vec![doc.state_hash()];
        let mut redo: Vec<u64> = Vec::new();
        for step in steps {
            let nodes = world_nodes(&doc);
            let placements = world_placements(&doc);
            let before = doc.state_hash();
            let depth = doc.undo_depth();
            let outcome: Option<Result<(), DocumentError>> = match step {
                Step::Undo => {
                    if states.len() > 1 {
                        doc.undo().unwrap();
                        redo.push(states.pop().unwrap());
                        prop_assert_eq!(doc.state_hash(), *states.last().unwrap());
                    }
                    None
                }
                Step::Redo => {
                    if let Some(h) = redo.pop() {
                        doc.redo().unwrap();
                        prop_assert_eq!(doc.state_hash(), h);
                        states.push(h);
                    }
                    None
                }
                Step::Copy(k, n) => pick(&nodes, k).map(|node| {
                    doc.duplicate_nodes_array(
                        &[node],
                        &shift(1.5),
                        NonZeroU32::new(n).unwrap(),
                        Linked,
                    )
                    .map(|_| ())
                }),
                Step::DeleteOne(k) => pick(&nodes, k).map(|n| doc.delete_node(n).map(|_| ())),
                Step::DeleteTwo(a, b) => pick(&nodes, a).zip(pick(&nodes, b)).map(|(x, y)| {
                    let list = if x == y { vec![x] } else { vec![x, y] };
                    doc.delete_selection(&list, &[], &[]).map(|_| ())
                }),
                Step::Explode(k) => {
                    pick(&placements, k).map(|i| doc.explode_instance(i).map(|_| ()))
                }
                Step::ExplodeTwo(a, b) => pick(&placements, a)
                    .zip(pick(&placements, b))
                    .filter(|(x, y)| x != y)
                    .map(|(x, y)| {
                        doc.explode_instances(&[x, y]).map(|(roots, _)| {
                            // Every placement returned as a root is live.
                            for r in roots.iter().flatten() {
                                if let NodeId::Instance(i) = r {
                                    assert!(doc.instance_def(*i).is_some(), "stale root {i:?}");
                                }
                            }
                        })
                    }),
                Step::Unlink(k) => {
                    let linked: Vec<InstanceId> = placements
                        .iter()
                        .copied()
                        .filter(|&i| doc.instance_def(i).is_some_and(|d| doc.is_linked_set(d)))
                        .collect();
                    pick(&linked, k).map(|i| {
                        doc.unlink_copies(&[i]).map(|(roots, _)| {
                            for r in &roots {
                                if let NodeId::Instance(p) = r {
                                    assert!(doc.instance_def(*p).is_some(), "stale root {p:?}");
                                }
                            }
                        })
                    })
                }
                Step::Group(a, b) => pick(&nodes, a).zip(pick(&nodes, b)).map(|(x, y)| {
                    let list = if x == y { vec![x] } else { vec![x, y] };
                    doc.group_nodes(&list).map(|_| ())
                }),
            };
            match outcome {
                Some(Ok(())) => {
                    if doc.undo_depth() != depth {
                        states.push(doc.state_hash());
                        redo.clear();
                    }
                }
                Some(Err(_)) => {
                    prop_assert_eq!(doc.state_hash(), before, "a refused step changes nothing");
                    prop_assert_eq!(doc.undo_depth(), depth);
                }
                None => {}
            }
            assert_no_bakeable_set_of_one(&doc)?;
            assert_no_orphaned_linked_set(&doc);
        }
        // Back to the start, and forward again, exactly.
        let ends: Vec<u64> = states.clone();
        while states.len() > 1 {
            doc.undo().unwrap();
            states.pop();
            prop_assert_eq!(doc.state_hash(), *states.last().unwrap());
        }
        for &h in &ends[1..] {
            doc.redo().unwrap();
            prop_assert_eq!(doc.state_hash(), h);
        }
    }
}

// -------------------------------------- make unique by path: hidden on the path

/// One row of the hidden-on-the-path table: `cascade` x the kind of hidden
/// (the slotmap flag of an undone or deleted record, or the user's display
/// flag), each at the outer and at the inner path element.
fn hidden_on_path(cascade: bool, slotmap_hidden: bool) -> Result<(), String> {
    // `a` (world) places A = { box, b }; `b` places B = { box }.
    fn two_deep(doc: &mut Document) -> (InstanceId, InstanceId) {
        let inner = board(doc, 0.0);
        let (_, b, _) = doc.make_component(&[NodeId::Object(inner)]).unwrap();
        let outer_box = board(doc, 4.0);
        let (_, a, _) = doc
            .make_component(&[NodeId::Object(outer_box), NodeId::Instance(b)])
            .unwrap();
        (a, b)
    }
    if slotmap_hidden {
        // Outer: an undone placement of A.
        let mut doc = Document::new();
        let (a, b) = two_deep(&mut doc);
        let def_a = doc.instance_def(a).unwrap();
        let (a2, _) = doc.place_instance(def_a, shift(10.0)).unwrap();
        doc.undo().unwrap();
        let hash = doc.state_hash();
        match doc.make_unique_by_path(&[a2, b], cascade, false) {
            Err(DocumentError::UnknownInstance) => {}
            other => return Err(format!("outer: {other:?}, not UnknownInstance")),
        }
        if doc.state_hash() != hash {
            return Err("outer: the refusal changed the document".into());
        }
        // Inner: `b` deleted from A inside an edit of `a`.
        let mut doc = Document::new();
        let (a, b) = two_deep(&mut doc);
        doc.open_explode_session(a).unwrap();
        doc.delete_node(NodeId::Instance(b)).unwrap();
        doc.close_explode_session().unwrap();
        let hash = doc.state_hash();
        match doc.make_unique_by_path(&[a, b], cascade, false) {
            Err(DocumentError::UnknownInstance) => {}
            other => return Err(format!("inner: {other:?}, not UnknownInstance")),
        }
        if doc.state_hash() != hash {
            return Err("inner: the refusal changed the document".into());
        }
        return Ok(());
    }
    // User-hidden: a display flag never refuses and the fork keeps it, on
    // either element.
    for hide_outer in [true, false] {
        let mut doc = Document::new();
        let (a, b) = two_deep(&mut doc);
        let hidden = if hide_outer { a } else { b };
        doc.set_node_user_hidden(NodeId::Instance(hidden), true);
        let (_, leaf, _, _) = doc
            .make_unique_by_path(&[a, b], cascade, false)
            .map_err(|e| format!("user-hidden outer={hide_outer}: refused {e:?}"))?;
        let still = if hide_outer {
            doc.node_user_hidden(NodeId::Instance(a))
        } else {
            doc.node_user_hidden(NodeId::Instance(leaf))
        };
        if !still {
            return Err(format!(
                "user-hidden outer={hide_outer}: the fork dropped the flag"
            ));
        }
    }
    Ok(())
}

#[test]
fn hidden_on_a_make_unique_path_answers_the_same_in_both_cascade_modes() {
    let mut failures = Vec::new();
    for cascade in [true, false] {
        for slotmap_hidden in [true, false] {
            if let Err(why) = hidden_on_path(cascade, slotmap_hidden) {
                failures.push(format!(
                    "cascade={cascade} slotmap_hidden={slotmap_hidden}: {why}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn made_unique_undo_and_redo_report_the_same_node_sets() {
    let mut doc = Document::new();
    let doc_nodes = |c: &kernel::DocChange| {
        (
            c.objects_touched.iter().copied().collect::<BTreeSet<_>>(),
            c.groups_touched.iter().copied().collect::<BTreeSet<_>>(),
            c.instances_touched.iter().copied().collect::<BTreeSet<_>>(),
            c.components_touched
                .iter()
                .copied()
                .collect::<BTreeSet<_>>(),
            c.sketches_touched.iter().copied().collect::<BTreeSet<_>>(),
        )
    };
    let x = board(&mut doc, 0.0);
    let y = board(&mut doc, 2.0);
    let (gy, _) = doc.group_nodes(&[NodeId::Object(y)]).unwrap();
    let (def_b, b, _) = doc
        .make_component(&[NodeId::Object(x), NodeId::Group(gy)])
        .unwrap();
    let z = board(&mut doc, 6.0);
    let (_, a1, _) = doc
        .make_component(&[NodeId::Object(z), NodeId::Instance(b)])
        .unwrap();
    let def_a = doc.instance_def(a1).unwrap();
    doc.place_instance(def_a, shift(20.0)).unwrap();
    let _ = def_b;
    // A single fork, deep inside the tree (cascade = false forks only `b`'s
    // definition, in place).
    doc.make_unique_by_path(&[a1, b], false, false).unwrap();
    let undo = doc.undo().unwrap();
    let redo = doc.redo().unwrap();
    assert_eq!(doc_nodes(&undo), doc_nodes(&redo));
    assert!(
        !undo.objects_touched.is_empty(),
        "the private copy's members"
    );
}

#[test]
fn make_unique_keeps_the_definition_name() {
    let mut doc = Document::new();
    let o = named_board(&mut doc, 0.0, "Leg", &[], &[]);
    let (def, i, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    let (copy, _) = doc
        .duplicate_node(NodeId::Instance(i), &shift(2.0), Linked)
        .unwrap();
    let (forked, _, _, _) = doc.make_unique_by_path(&[ins(copy)], true, false).unwrap();
    assert_eq!(doc.component_name(def), Some("Leg"));
    assert_eq!(
        doc.component_name(forked),
        Some("Leg"),
        "a copy is the same part"
    );
}

#[test]
fn group_ids_are_unchanged_by_a_wrap() {
    // A group wrapped as a set keeps its id; it is no longer a world group.
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let ids: Vec<GroupId> = doc.group_ids();
    assert_eq!(ids, vec![g]);
    doc.wrap_linked(NodeId::Group(g)).unwrap();
    assert!(doc.group_ids().is_empty());
    assert_eq!(doc.group_members(g).unwrap(), vec![NodeId::Object(a)]);
}

// ------------------------------------------- join_linked (Link identical copies)

/// A prism over the polygon `pts` (counterclockwise on the ground) of
/// height `h`.
fn prism(doc: &mut Document, pts: &[(f64, f64)], h: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for k in 0..pts.len() {
        let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
        sk.add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .expect("segment");
    }
    let regions = doc.extrudable_regions(s).expect("sketch is live");
    doc.extrude_region(s, regions[0], h).expect("extrude").0
}

/// An L-shaped footprint at `x`, mirrored across the plane x = `x` when
/// `mirrored` (so the two are mirror images, not rotations of each other).
fn l_board(doc: &mut Document, x: f64, mirrored: bool) -> ObjectId {
    let base = L_FOOTPRINT;
    let pts: Vec<(f64, f64)> = if mirrored {
        // Reflecting reverses the winding; walk it backward to keep the
        // footprint counterclockwise.
        base.iter().rev().map(|&(px, py)| (x - px, py)).collect()
    } else {
        base.iter().map(|&(px, py)| (x + px, py)).collect()
    };
    prism(doc, &pts, 0.25)
}

/// The L footprint [`l_board`] draws, counterclockwise on the ground.
const L_FOOTPRINT: [(f64, f64); 6] = [
    (0.0, 0.0),
    (2.0, 0.0),
    (2.0, 0.5),
    (0.5, 0.5),
    (0.5, 1.0),
    (0.0, 1.0),
];

/// The L board at the origin as `pose` (a map of the ground onto itself)
/// places it, drawn as its own prism: the solid `pose` takes the first
/// board onto.
fn posed_l_board(doc: &mut Document, pose: &Transform) -> ObjectId {
    let mut pts: Vec<(f64, f64)> = L_FOOTPRINT
        .iter()
        .map(|&(x, y)| {
            let p = pose.apply_point(Point3::new(x, y, 0.0));
            (p.x, p.y)
        })
        .collect();
    if pose.determinant() < 0.0 {
        pts.reverse();
    }
    prism(doc, &pts, 0.25)
}

/// Every vertex `points` names, quantized, as a set: two solids with the
/// same set occupy the same place.
fn point_set(points: impl IntoIterator<Item = Point3>) -> BTreeSet<(i64, i64, i64)> {
    let q = |v: f64| (v * 1e6).round() as i64;
    points
        .into_iter()
        .map(|p| (q(p.x), q(p.y), q(p.z)))
        .collect()
}

/// The world vertices of `member` as `instance` places it.
fn placed_points(
    doc: &Document,
    member: ObjectId,
    instance: InstanceId,
) -> BTreeSet<(i64, i64, i64)> {
    let pose = doc.instance_pose(instance).expect("a live placement");
    point_set(polys(doc, member).into_iter().map(|p| pose.apply_point(p)))
}

#[test]
fn join_linked_replaces_the_object_with_a_placement_at_the_pose() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let joiner_points = point_set(polys(&doc, joiner));
    let (def, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let solids = doc.live_object_ids().len();
    let shown = rendered(&doc);

    let (
        LinkedJoin {
            instance: placed, ..
        },
        change,
    ) = doc.join_linked(set, joiner, shift(3.0)).unwrap();

    assert_eq!(
        doc.instance_def(placed),
        Some(def),
        "a placement of the set"
    );
    assert_eq!(doc.instance_pose(placed), Some(shift(3.0)));
    assert!(doc.node_is_live(NodeId::Instance(placed)));
    assert!(
        !doc.node_is_live(NodeId::Object(joiner)),
        "the joiner is hidden"
    );
    assert!(
        doc.object(joiner).is_none(),
        "hidden, not deleted: no longer a live object"
    );
    assert_eq!(
        doc.def_members(def).unwrap(),
        vec![first],
        "the member is the first"
    );
    assert_eq!(
        placed_points(&doc, first, placed),
        joiner_points,
        "same place"
    );
    assert_eq!(placed_min_x(&doc, first), vec![0.0, 3.0]);
    assert_eq!(doc.live_object_ids().len(), solids - 1, "one solid fewer");
    assert_eq!(rendered(&doc), shown, "the same boards show");
    assert!(doc.is_linked_set(def));
    assert!(change.instances_touched.contains(&placed));
    assert!(change.objects_touched.contains(&joiner));
    assert!(change.components_touched.contains(&def));

    // The change record: the placement added, the joiner removed, and the
    // placement copied from the set's placement.
    let r = last_record(&doc);
    let new = cref(&doc, EntityRef::Instance(placed));
    assert!(r.changes.added.contains(&new));
    assert!(
        r.changes
            .removed
            .contains(&cref(&doc, EntityRef::Object(joiner)))
    );
    assert_eq!(
        r.changes.copied_from,
        vec![(new, cref(&doc, EntityRef::Instance(set)))]
    );
}

#[test]
fn join_linked_moves_name_tags_and_attributes_to_the_placement() {
    let mut doc = Document::new();
    let first = named_board(
        &mut doc,
        0.0,
        "Leg A",
        &[&["Legs", "Front"]],
        &[("uuid", "a")],
    );
    let joiner = named_board(
        &mut doc,
        3.0,
        "Leg B",
        &[&["Legs", "Back"], &["Oak"]],
        &[("uuid", "b"), ("grain", "long")],
    );
    let first_attrs = entity_dict(&doc, EntityRef::Object(first));
    let joiner_attrs = entity_dict(&doc, EntityRef::Object(joiner));
    assert!(joiner_attrs.is_some());
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();

    let (
        LinkedJoin {
            instance: placed, ..
        },
        _,
    ) = doc.join_linked(set, joiner, shift(3.0)).unwrap();

    assert_eq!(doc.instance_name(placed), Some("Leg B"));
    assert_eq!(
        doc.node_tags(NodeId::Instance(placed)),
        [tag(&["Legs", "Back"]), tag(&["Oak"])]
    );
    assert_eq!(entity_dict(&doc, EntityRef::Instance(placed)), joiner_attrs);
    // The first Object's own name, tags, and attributes stay on the shared
    // member; its placement keeps what the wrap gave it.
    assert_eq!(doc.object_name(first), Some("Leg A"));
    assert_eq!(
        doc.node_tags(NodeId::Object(first)),
        [tag(&["Legs", "Front"])]
    );
    assert_eq!(entity_dict(&doc, EntityRef::Object(first)), first_attrs);
    assert_eq!(doc.instance_name(set), None);
    assert_eq!(entity_dict(&doc, EntityRef::Instance(set)), None);
    // The joiner's own dictionary is gone with it.
    assert_eq!(
        doc.attr_get(&AttrTarget::Entity(EntityRef::Object(joiner))),
        Err(DocumentError::UnknownObject)
    );
}

#[test]
fn join_linked_with_a_reflecting_pose_makes_a_mirrored_placement() {
    let mut doc = Document::new();
    let first = l_board(&mut doc, 0.0, false);
    // The mirror image across x = 5: the reflection x -> 10 - x maps the
    // first onto it.
    let joiner = l_board(&mut doc, 10.0, true);
    let joiner_points = point_set(polys(&doc, joiner));
    let (def, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let first_points = point_set(polys(&doc, first));
    let pose = Transform::scale(Vec3::new(-1.0, 1.0, 1.0)).then(&shift(10.0));
    let solids = doc.live_object_ids().len();

    let (
        LinkedJoin {
            instance: placed, ..
        },
        _,
    ) = doc.join_linked(set, joiner, pose).unwrap();

    assert_eq!(doc.instance_def(placed), Some(def));
    let got = doc.instance_pose(placed).unwrap();
    assert!(got.determinant() < 0.0, "a mirrored placement");
    assert_eq!(placed_points(&doc, first, placed), joiner_points);
    assert_eq!(
        point_set(polys(&doc, first)),
        first_points,
        "nothing is baked into the member"
    );
    assert_eq!(
        doc.live_object_ids().len(),
        solids - 1,
        "no mirrored solid is made"
    );
}

#[test]
fn join_linked_is_one_undo_entry_and_exact() {
    let mut doc = Document::new();
    let first = named_board(&mut doc, 0.0, "Leg A", &[], &[("uuid", "a")]);
    let joiner = named_board(&mut doc, 3.0, "Leg B", &[&["Legs"]], &[("uuid", "b")]);
    let note = doc
        .add_leader_text(
            Anchor {
                node: Some(NodeId::Object(joiner)),
                point: Point3::new(3.5, 0.5, 1.0),
            },
            Vec3::new(0.0, 0.0, 1.0),
            "Back leg".into(),
        )
        .unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let joiner_attrs = entity_dict(&doc, EntityRef::Object(joiner));
    let undo_len = doc.history_entries().undo.len();
    let before = doc.state_hash();

    let (
        LinkedJoin {
            instance: placed, ..
        },
        _,
    ) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    let post = doc.state_hash();
    assert_eq!(doc.history_entries().undo.len(), undo_len + 1, "one entry");
    assert_eq!(last_label(&doc), "Link identical copies");
    assert_eq!(
        doc.annotation_detached(note),
        Some(true),
        "its anchor is gone"
    );

    let undone = doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert!(doc.node_is_live(NodeId::Object(joiner)));
    assert_eq!(doc.object_name(joiner), Some("Leg B"));
    assert_eq!(doc.node_tags(NodeId::Object(joiner)), [tag(&["Legs"])]);
    assert_eq!(entity_dict(&doc, EntityRef::Object(joiner)), joiner_attrs);
    assert!(
        !doc.node_is_live(NodeId::Instance(placed)),
        "the placement is gone"
    );
    assert_eq!(doc.annotation_detached(note), Some(false));
    assert!(undone.instances_touched.contains(&placed));
    assert!(undone.objects_touched.contains(&joiner));

    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    assert_eq!(doc.instance_name(placed), Some("Leg B"));
    assert_eq!(entity_dict(&doc, EntityRef::Instance(placed)), joiner_attrs);
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "stable across cycles");
}

#[test]
fn join_linked_refuses_a_grouped_or_member_object() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let grouped = board(&mut doc, 3.0);
    let other = board(&mut doc, 6.0);
    let member = board(&mut doc, 9.0);
    doc.group_nodes(&[NodeId::Object(grouped), NodeId::Object(other)])
        .unwrap();
    doc.make_component(&[NodeId::Object(member)]).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let before = doc.state_hash();
    let undo_len = doc.history_entries().undo.len();

    assert_eq!(
        doc.join_linked(set, grouped, shift(3.0)).unwrap_err(),
        DocumentError::GroupedOperand,
        "a grouped Object is not loose"
    );
    assert_eq!(
        doc.join_linked(set, member, shift(9.0)).unwrap_err(),
        DocumentError::UnknownObject,
        "a member of another definition is not a world node"
    );
    assert_eq!(
        doc.join_linked(set, first, Transform::IDENTITY)
            .unwrap_err(),
        DocumentError::UnknownObject,
        "the set's own member is not a world node"
    );
    assert_eq!(doc.state_hash(), before, "untouched");
    assert_eq!(doc.history_entries().undo.len(), undo_len);
}

#[test]
fn join_linked_refuses_a_set_that_is_not_linked_a_stale_set_and_a_singular_pose() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let plain = board(&mut doc, 6.0);
    let (_, plain_placement, _) = doc.make_component(&[NodeId::Object(plain)]).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    // Two more copies, one deleted: the set keeps two placements (down to
    // one, `set` would be made plain).
    let (copies, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Instance(set)],
            &shift(12.0),
            NonZeroU32::new(2).unwrap(),
            Linked,
        )
        .unwrap();
    let gone = copies[0];
    doc.delete_node(gone).unwrap();
    let before = doc.state_hash();

    assert_eq!(
        doc.join_linked(plain_placement, joiner, shift(3.0))
            .unwrap_err(),
        DocumentError::UnknownAttr,
        "a placement of a named component is not a linked set"
    );
    assert_eq!(
        doc.join_linked(ins(gone), joiner, shift(3.0)).unwrap_err(),
        DocumentError::UnknownInstance
    );
    assert!(matches!(
        doc.join_linked(set, joiner, Transform::scale(Vec3::new(1.0, 0.0, 1.0))),
        Err(DocumentError::Transform(_))
    ));
    assert_eq!(doc.state_hash(), before, "untouched");
}

#[test]
fn join_linked_refuses_while_a_session_is_open() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let other = board(&mut doc, 6.0);
    let (_, ci, _) = doc.make_component(&[NodeId::Object(other)]).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    doc.open_explode_session(ci).unwrap();
    assert_eq!(
        doc.join_linked(set, joiner, shift(3.0)).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
}

#[test]
fn join_linked_refuses_a_pose_that_does_not_place_the_same_shape() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let wide = extrude_box(&mut doc, 6.0, 0.0, 7.5, 1.0, 1.0);
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let before = doc.state_hash();
    let undo_len = doc.history_entries().undo.len();

    assert_eq!(
        doc.join_linked(set, joiner, shift(4.0)).unwrap_err(),
        DocumentError::NotIdentical,
        "the pose misses the joiner by a meter"
    );
    assert_eq!(
        doc.join_linked(set, joiner, shift(3.0 + 1e-4)).unwrap_err(),
        DocumentError::NotIdentical,
        "a tenth of a millimeter is past the quantum"
    );
    assert_eq!(
        doc.join_linked(set, wide, shift(6.0)).unwrap_err(),
        DocumentError::NotIdentical,
        "a wider board is another shape"
    );
    assert_eq!(
        DocumentError::NotIdentical.to_string(),
        "these aren't the same shape"
    );
    assert_eq!(doc.state_hash(), before, "untouched");
    assert_eq!(doc.history_entries().undo.len(), undo_len);
    // Within the quantum it links.
    assert!(doc.join_linked(set, joiner, shift(3.0 + 1e-7)).is_ok());
}

#[test]
fn join_linked_refuses_a_set_holding_more_than_one_solid() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 1.5);
    let joiner = board(&mut doc, 6.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Group(g)).unwrap();
    let before = doc.state_hash();
    assert_eq!(
        doc.join_linked(set, joiner, shift(6.0)).unwrap_err(),
        DocumentError::NotIdentical
    );
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn join_linked_refuses_a_non_finite_pose() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let before = doc.state_hash();
    let undo_len = doc.history_entries().undo.len();
    let mut nan = shift(3.0).to_affine();
    nan[3] = f64::NAN;
    let mut inf = shift(3.0).to_affine();
    inf[0] = f64::INFINITY;
    for rows in [nan, inf] {
        assert!(matches!(
            doc.join_linked(set, joiner, Transform::from_affine(&rows)),
            Err(DocumentError::Transform(_))
        ));
    }
    assert_eq!(doc.state_hash(), before, "untouched");
    assert_eq!(doc.history_entries().undo.len(), undo_len);
}

#[test]
fn join_linked_refuses_a_deleted_joiner() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    doc.delete_node(NodeId::Object(joiner)).unwrap();
    let before = doc.state_hash();
    assert_eq!(
        doc.join_linked(set, joiner, shift(3.0)).unwrap_err(),
        DocumentError::UnknownObject
    );
    assert_eq!(doc.state_hash(), before);
    // A joiner already joined is hidden too.
    doc.undo().unwrap();
    doc.join_linked(set, joiner, shift(3.0)).unwrap();
    assert_eq!(
        doc.join_linked(set, joiner, shift(3.0)).unwrap_err(),
        DocumentError::UnknownObject
    );
}

#[test]
fn join_linked_refuses_past_the_placement_bound() {
    let mut doc = Document::new();
    let ladder = half_full(&mut doc);
    let keeper = board(&mut doc, 50.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(ladder), NodeId::Object(keeper)])
        .unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Group(g)).unwrap();
    let joiner = board(&mut doc, 60.0);
    let before = doc.state_hash();
    let generation = doc.history_generation();
    assert_eq!(
        doc.join_linked(set, joiner, shift(10.0)).unwrap_err(),
        DocumentError::ComponentExpansionExceeded
    );
    assert_eq!(doc.state_hash(), before);
    assert_eq!(doc.history_generation(), generation);
}

#[test]
fn join_linked_carries_the_user_hidden_flag_and_undo_is_exact() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let shown = board(&mut doc, 6.0);
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    doc.set_node_user_hidden(NodeId::Object(joiner), true);
    let before = doc.state_hash();

    let (
        LinkedJoin {
            instance: placed, ..
        },
        _,
    ) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    assert!(
        doc.node_user_hidden(NodeId::Instance(placed)),
        "a hidden board stays hidden"
    );
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert!(doc.node_user_hidden(NodeId::Object(joiner)));
    doc.redo().unwrap();
    assert!(doc.node_user_hidden(NodeId::Instance(placed)));
    assert_eq!(doc.state_hash(), post);

    // A shown joiner makes a shown placement.
    let (
        LinkedJoin {
            instance: other, ..
        },
        _,
    ) = doc.join_linked(set, shown, shift(6.0)).unwrap();
    assert!(!doc.node_user_hidden(NodeId::Instance(other)));
}

#[test]
fn join_linked_moves_the_object_material_to_the_placement_and_drops_face_paint() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let first = board(&mut doc, 0.0);
    let painted = board(&mut doc, 3.0);
    let plain = board(&mut doc, 6.0);
    doc.set_object_material(painted, Some(blue)).unwrap();
    let top = top_face(&doc, painted);
    doc.paint_face(painted, top, Some(red)).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let before = doc.state_hash();

    let (join, _) = doc.join_linked(set, painted, shift(3.0)).unwrap();
    assert_eq!(doc.instance_material(join.instance), Some(Some(blue)));
    assert!(join.dropped_face_paint, "the red top cannot survive");
    assert!(!join.frame_differed);
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo is exact, paint included");
    assert_eq!(doc.face_material(painted, top), Some(red));
    assert_eq!(doc.object(painted).unwrap().default_material(), Some(blue));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    assert_eq!(doc.instance_material(join.instance), Some(Some(blue)));

    let (join, _) = doc.join_linked(set, plain, shift(6.0)).unwrap();
    assert_eq!(
        doc.instance_material(join.instance),
        Some(None),
        "an unpainted board stays unpainted"
    );
    assert!(!join.dropped_face_paint);
}

/// The material a world placement `p` of a one-solid set shows on a face
/// with no paint: the member's base, else the placement's own.
fn shown_material(doc: &Document, p: InstanceId) -> Option<kernel::MaterialId> {
    let def = doc.instance_def(p).unwrap();
    let member = doc.def_members(def).unwrap()[0];
    doc.object(member)
        .unwrap()
        .default_material()
        .or(doc.instance_material(p).unwrap())
}

#[test]
fn join_linked_keeps_a_red_keeper_red_and_a_blue_joiner_blue() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let keeper = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    doc.set_object_material(keeper, Some(red)).unwrap();
    doc.set_object_material(joiner, Some(blue)).unwrap();
    let (def, set, _) = doc.wrap_linked(NodeId::Object(keeper)).unwrap();
    let (join, _) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    assert_eq!(doc.object(keeper).unwrap().default_material(), None);
    assert_eq!(doc.instance_material(set), Some(Some(red)));
    assert_eq!(doc.instance_material(join.instance), Some(Some(blue)));
    assert_eq!(shown_material(&doc, set), Some(red));
    assert_eq!(shown_material(&doc, join.instance), Some(blue));
    assert_eq!(doc.instances_of(def).len(), 2);
}

#[test]
fn join_linked_moves_a_painted_members_base_onto_every_placement_in_one_undo_entry() {
    // A set whose shared member carries a base (painted "all copies", or
    // a file from before the move): the join moves it onto every existing
    // placement, overriding an instance material the base used to hide,
    // and clears it on the member, so nothing visible changes.
    let mut doc = Document::new();
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let yellow = doc.add_material(Material::solid("Yellow", Rgba8::rgb(200, 200, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let keeper = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 6.0);
    doc.set_object_material(joiner, Some(blue)).unwrap();
    let (copy, _) = doc
        .duplicate_node(NodeId::Object(keeper), &shift(3.0), Linked)
        .unwrap();
    let copy = ins(copy);
    let def = doc.instance_def(copy).unwrap();
    let set = doc
        .instances_of(def)
        .into_iter()
        .find(|&i| i != copy)
        .unwrap();
    doc.set_instance_material(copy, Some(yellow)).unwrap();
    doc.set_definition_material(def, Some(green)).unwrap();
    assert_eq!(shown_material(&doc, set), Some(green));
    assert_eq!(
        shown_material(&doc, copy),
        Some(green),
        "the base hides yellow"
    );
    let before = doc.state_hash();
    let undo_len = doc.history_entries().undo.len();

    let (join, change) = doc.join_linked(set, joiner, shift(6.0)).unwrap();
    assert_eq!(doc.history_entries().undo.len(), undo_len + 1, "one entry");
    assert_eq!(doc.object(keeper).unwrap().default_material(), None);
    assert_eq!(doc.instance_material(set), Some(Some(green)));
    assert_eq!(doc.instance_material(copy), Some(Some(green)));
    assert_eq!(doc.instance_material(join.instance), Some(Some(blue)));
    for p in [set, copy] {
        assert!(change.instances_touched.contains(&p), "{p:?} repaints");
    }
    assert!(change.objects_touched.contains(&keeper));
    let post = doc.state_hash();

    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo is exact");
    assert_eq!(doc.object(keeper).unwrap().default_material(), Some(green));
    assert_eq!(doc.instance_material(set), Some(None));
    assert_eq!(doc.instance_material(copy), Some(Some(yellow)));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo is exact");
    assert_eq!(doc.object(keeper).unwrap().default_material(), None);
    assert_eq!(doc.instance_material(copy), Some(Some(green)));
}

#[test]
fn join_linked_leaves_the_keepers_face_paint_on_the_shared_faces() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let oak = doc.add_material(Material::solid("Oak", Rgba8::rgb(150, 100, 50)));
    let keeper = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    doc.set_object_material(keeper, Some(red)).unwrap();
    let top = top_face(&doc, keeper);
    doc.paint_face(keeper, top, Some(oak)).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(keeper)).unwrap();
    let before = doc.state_hash();
    let (join, _) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    assert!(!join.dropped_face_paint, "the joiner had none");
    assert_eq!(
        doc.face_material(keeper, top),
        Some(oak),
        "the top stays oak"
    );
    assert_eq!(doc.instance_material(set), Some(Some(red)));
    assert_eq!(doc.instance_material(join.instance), Some(None));
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    assert_eq!(doc.face_material(keeper, top), Some(oak));
}

#[test]
fn unlink_after_a_join_gives_each_board_its_color_back_as_its_base() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let keeper = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    doc.set_object_material(keeper, Some(red)).unwrap();
    doc.set_object_material(joiner, Some(blue)).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(keeper)).unwrap();
    let (join, _) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    let joined = doc.state_hash();

    // Unlink the joiner's placement: its private copy takes blue as its
    // base, and the placement's own material moves back onto it.
    let (new_def, leaf, remap, _) = doc
        .make_unique_by_path(&[join.instance], true, false)
        .unwrap();
    assert_eq!(leaf, join.instance);
    let copy = remap.objects[&keeper];
    assert_eq!(doc.def_members(new_def).unwrap(), vec![copy]);
    assert_eq!(doc.object(copy).unwrap().default_material(), Some(blue));
    assert_eq!(doc.instance_material(join.instance), Some(None));
    assert_eq!(shown_material(&doc, join.instance), Some(blue));
    assert_eq!(shown_material(&doc, set), Some(red), "the other keeps red");
    assert_eq!(doc.instance_material(set), Some(Some(red)));
    let unlinked = doc.state_hash();

    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), joined, "undo of unlink is exact");
    assert_eq!(doc.instance_material(join.instance), Some(Some(blue)));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), unlinked, "redo of unlink is exact");

    // Unlink the last one too: red comes back as the keeper copy's base.
    let (_, _, remap, _) = doc.make_unique_by_path(&[set], true, false).unwrap();
    let red_copy = remap.objects[&keeper];
    assert_eq!(doc.object(red_copy).unwrap().default_material(), Some(red));
    assert_eq!(doc.instance_material(set), Some(None));
    assert_eq!(
        doc.object(copy).unwrap().default_material(),
        Some(blue),
        "both colors survive"
    );
}

#[test]
fn explode_after_a_join_gives_each_board_its_color_back_as_its_base() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let keeper = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    doc.set_object_material(keeper, Some(red)).unwrap();
    doc.set_object_material(joiner, Some(blue)).unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(keeper)).unwrap();
    let (join, _) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    // Exploding the joiner's placement leaves the keeper the set's last
    // copy, which the same explode makes plain.
    let (blue_out, _) = doc.explode_instance(join.instance).unwrap();
    assert!(doc.instance_ids().is_empty(), "no set of one is left");
    let red_out: Vec<ObjectId> = doc
        .visible_object_ids()
        .into_iter()
        .filter(|o| !blue_out.contains(o))
        .collect();
    assert_eq!(red_out.len(), 1);
    assert_eq!(
        doc.object(blue_out[0]).unwrap().default_material(),
        Some(blue)
    );
    assert_eq!(
        doc.object(red_out[0]).unwrap().default_material(),
        Some(red)
    );
}

#[test]
fn make_unique_of_a_named_component_leaves_the_instance_material_alone() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let o = board(&mut doc, 0.0);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_instance_material(inst, Some(red)).unwrap();
    let (new_def, _, _, _) = doc.make_unique_by_path(&[inst], true, false).unwrap();
    let member = doc.def_members(new_def).unwrap()[0];
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    assert_eq!(doc.instance_material(inst), Some(Some(red)));
}

#[test]
fn wrap_linked_undo_and_redo_restore_the_moved_base_exactly() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let o = board(&mut doc, 0.0);
    doc.set_object_material(o, Some(red)).unwrap();
    let before = doc.state_hash();
    let (copy, _) = doc
        .duplicate_node(NodeId::Object(o), &shift(3.0), Linked)
        .unwrap();
    let copy = ins(copy);
    assert_eq!(
        doc.instance_material(copy),
        Some(Some(red)),
        "the copy is red"
    );
    assert_eq!(doc.object(o).unwrap().default_material(), None);
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_eq!(doc.object(o).unwrap().default_material(), Some(red));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
    assert_eq!(doc.instance_material(copy), Some(Some(red)));
}

/// Sets `hew.part` / `frame` on `o` to `value`.
fn set_part_frame(doc: &mut Document, o: ObjectId, value: &str) {
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        "hew.part",
        "frame",
        AttrValue::Text(value.into()),
    )
    .unwrap();
}

#[test]
fn join_linked_leaves_the_joiners_part_frame_and_reports_a_difference() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let same = named_board(&mut doc, 3.0, "Same", &[], &[("uuid", "s")]);
    let other = named_board(&mut doc, 6.0, "Other", &[], &[("uuid", "o")]);
    let bare = board(&mut doc, 9.0);
    set_part_frame(&mut doc, first, "a");
    set_part_frame(&mut doc, same, "a");
    set_part_frame(&mut doc, other, "b");
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();

    let (join, _) = doc.join_linked(set, same, shift(3.0)).unwrap();
    assert!(!join.frame_differed, "the same frame");
    let dict = entity_dict(&doc, EntityRef::Instance(join.instance)).unwrap();
    assert!(!dict.contains_key("hew.part"), "the frame is not copied");
    assert_eq!(
        dict.get("com.example").and_then(|ns| ns.get("uuid")),
        Some(&AttrValue::Text("s".into())),
        "the rest moves"
    );

    let (join, _) = doc.join_linked(set, other, shift(6.0)).unwrap();
    assert!(join.frame_differed, "a different frame");
    let dict = entity_dict(&doc, EntityRef::Instance(join.instance)).unwrap();
    assert!(!dict.contains_key("hew.part"));

    let (join, _) = doc.join_linked(set, bare, shift(9.0)).unwrap();
    assert!(join.frame_differed, "the keeper's frame replaces none");
    assert_eq!(entity_dict(&doc, EntityRef::Instance(join.instance)), None);
    // The keeper's frame stays on the member.
    let member = entity_dict(&doc, EntityRef::Object(first)).unwrap();
    assert_eq!(
        member.get("hew.part").and_then(|ns| ns.get("frame")),
        Some(&AttrValue::Text("a".into()))
    );

    // Undo and redo keep the frame off the placement.
    let undo_hash = {
        doc.undo().unwrap();
        doc.state_hash()
    };
    doc.redo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), undo_hash);
}

#[test]
fn join_linked_leaves_library_provenance_behind() {
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = named_board(&mut doc, 3.0, "Leg", &[], &[("uuid", "j")]);
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(joiner)),
        "hew.library",
        "source_id",
        AttrValue::Text("item".into()),
    )
    .unwrap();
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let (join, _) = doc.join_linked(set, joiner, shift(3.0)).unwrap();
    let dict = entity_dict(&doc, EntityRef::Instance(join.instance)).unwrap();
    assert!(!dict.contains_key("hew.library"));
    assert!(dict.contains_key("com.example"));
    doc.undo().unwrap();
    doc.redo().unwrap();
    let dict = entity_dict(&doc, EntityRef::Instance(join.instance)).unwrap();
    assert!(!dict.contains_key("hew.library"), "nor on redo");
}

proptest! {
    #[test]
    fn join_linked_then_undo_is_the_identity_and_redo_reproduces(
        dx in -2.0f64..2.0,
        dy in -2.0f64..2.0,
        angle in 0.0f64..std::f64::consts::TAU,
        mirrored in any::<bool>(),
        joiners in 1usize..4,
    ) {
        let mut doc = Document::new();
        let first = l_board(&mut doc, 0.0, false);
        let spin = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), angle).unwrap();
        let poses: Vec<Transform> = (0..joiners)
            .map(|k| {
                let step = Transform::translation(Vec3::new(dx + 8.0 * (k + 1) as f64, dy, 0.0));
                if mirrored {
                    Transform::scale(Vec3::new(-1.0, 1.0, 1.0)).then(&spin).then(&step)
                } else {
                    spin.then(&step)
                }
            })
            .collect();
        let mut loose = Vec::new();
        let mut notes = Vec::new();
        for (k, pose) in poses.iter().enumerate() {
            let o = posed_l_board(&mut doc, pose);
            doc.attr_set(
                AttrTarget::Entity(EntityRef::Object(o)),
                "com.example",
                "uuid",
                AttrValue::Text(format!("j{k}")),
            )
            .unwrap();
            let note = doc
                .add_leader_text(
                    Anchor {
                        node: Some(NodeId::Object(o)),
                        point: pose.apply_point(Point3::new(0.25, 0.25, 0.25)),
                    },
                    Vec3::new(0.0, 0.0, 1.0),
                    "Joiner".into(),
                )
                .unwrap();
            loose.push(o);
            notes.push(note);
        }
        let (def, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
        let before = doc.state_hash();
        let shown = rendered(&doc);
        let dicts: Vec<_> = loose
            .iter()
            .map(|&o| entity_dict(&doc, EntityRef::Object(o)))
            .collect();
        for (k, (&j, pose)) in loose.iter().zip(&poses).enumerate() {
            let (LinkedJoin { instance: i, .. }, _) = doc.join_linked(set, j, *pose).unwrap();
            prop_assert_eq!(doc.instance_pose(i), Some(*pose));
            prop_assert_eq!(&entity_dict(&doc, EntityRef::Instance(i)), &dicts[k]);
            prop_assert_eq!(doc.annotation_detached(notes[k]), Some(true));
            let r = last_record(&doc);
            let new = cref(&doc, EntityRef::Instance(i));
            prop_assert!(r.changes.added.contains(&new));
            prop_assert!(r.changes.removed.contains(&cref(&doc, EntityRef::Object(j))));
            prop_assert_eq!(
                &r.changes.copied_from,
                &vec![(new, cref(&doc, EntityRef::Instance(set)))]
            );
        }
        prop_assert_eq!(doc.placing_instances(def).len(), joiners + 1);
        prop_assert_eq!(rendered(&doc), shown, "one placement for each solid hidden");
        let post = doc.state_hash();
        for _ in 0..joiners {
            doc.undo().unwrap();
        }
        prop_assert_eq!(doc.state_hash(), before);
        for (&j, &note) in loose.iter().zip(&notes) {
            prop_assert!(doc.node_is_live(NodeId::Object(j)));
            prop_assert_eq!(doc.annotation_detached(note), Some(false));
        }
        for _ in 0..joiners {
            doc.redo().unwrap();
        }
        prop_assert_eq!(doc.state_hash(), post);
    }
}

#[test]
fn join_linked_refuses_a_pose_that_places_the_set_absurdly_far_away() {
    // The match buckets points in cubes of the pose quantum; a pose far
    // past any modeled distance must refuse as another shape, not
    // overflow the bucket arithmetic.
    let mut doc = Document::new();
    let first = board(&mut doc, 0.0);
    let joiner = board(&mut doc, 3.0);
    let (_, set, _) = doc.wrap_linked(NodeId::Object(first)).unwrap();
    let before = doc.state_hash();
    let undo_len = doc.history_entries().undo.len();
    for far in [1e14, -1e14, 1e300, -1e300] {
        for offset in [
            Vec3::new(far, 0.0, 0.0),
            Vec3::new(0.0, far, 0.0),
            Vec3::new(0.0, 0.0, far),
        ] {
            assert_eq!(
                doc.join_linked(set, joiner, Transform::translation(offset))
                    .unwrap_err(),
                DocumentError::NotIdentical,
                "{offset:?} places the set nowhere near the joiner"
            );
        }
    }
    assert_eq!(doc.state_hash(), before, "untouched");
    assert_eq!(doc.history_entries().undo.len(), undo_len);
    assert!(doc.join_linked(set, joiner, shift(3.0)).is_ok());
}

#[test]
fn a_deep_unlink_of_a_painted_linked_placement_gives_the_copy_its_color() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let o = board(&mut doc, 0.0);
    doc.set_object_material(o, Some(red)).unwrap();
    let (copy, _) = doc
        .duplicate_node(NodeId::Object(o), &shift(3.0), Linked)
        .unwrap();
    let copy = ins(copy);
    let def = doc.instance_def(copy).unwrap();
    let set = doc
        .instances_of(def)
        .into_iter()
        .find(|&i| i != copy)
        .unwrap();
    assert_eq!(doc.instance_material(copy), Some(Some(red)));
    let before = doc.state_hash();

    let (new_def, leaf, remap, _) = doc.make_unique_by_path(&[copy], true, true).unwrap();
    assert_eq!(leaf, copy);
    let member = remap.objects[&o];
    assert_eq!(doc.def_members(new_def).unwrap(), vec![member]);
    assert_eq!(doc.object(member).unwrap().default_material(), Some(red));
    assert_eq!(doc.instance_material(copy), Some(None));
    assert_eq!(shown_material(&doc, copy), Some(red));
    assert_eq!(shown_material(&doc, set), Some(red), "the other keeps red");
    let post = doc.state_hash();

    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo is exact");
    assert_eq!(doc.instance_material(copy), Some(Some(red)));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo is exact");
    assert_eq!(doc.instance_material(copy), Some(None));
}

#[test]
fn a_deep_unlink_of_a_painted_outer_placement_keeps_every_inner_color() {
    // The outer set's placement is red, one inner placement is blue and
    // the other unpainted (it shows the outer red). A deep unlink moves
    // red onto the copied inner placement that had none; the nested
    // forks move nothing, so both inner boards look as they did.
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let n = outer_holding_two_inner(&mut doc);
    doc.set_instance_material(n.p, Some(red)).unwrap();
    doc.set_instance_material(n.a[1], Some(blue)).unwrap();
    assert_eq!(doc.inherited_material(&[n.p, n.a[0]]), Some(red));
    assert_eq!(doc.inherited_material(&[n.p, n.a[1]]), Some(blue));
    let before = doc.state_hash();

    let (_, leaf, remap, _) = doc.make_unique_by_path(&[n.p], true, true).unwrap();
    assert_eq!(leaf, n.p);
    let (a0, a1) = (remap.instances[&n.a[0]], remap.instances[&n.a[1]]);
    assert_eq!(doc.instance_material(n.p), Some(None));
    assert_eq!(doc.instance_material(a0), Some(Some(red)));
    assert_eq!(doc.instance_material(a1), Some(Some(blue)));
    assert_eq!(doc.inherited_material(&[n.p, a0]), Some(red));
    assert_eq!(doc.inherited_material(&[n.p, a1]), Some(blue));
    let inner = doc.instance_def(a0).unwrap();
    assert_eq!(doc.instance_def(a1), Some(inner), "one shared inner fork");
    let member = doc.def_members(inner).unwrap()[0];
    assert_eq!(
        doc.object(member).unwrap().default_material(),
        None,
        "a nested fork moves no color onto the shared inner solid"
    );
    assert_no_orphaned_linked_set(&doc);
    let post = doc.state_hash();

    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo is exact");
    assert_eq!(doc.instance_material(n.p), Some(Some(red)));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo is exact");
}

#[test]
fn join_linked_with_a_legacy_member_base_and_a_deleted_placement_stays_consistent() {
    // A member base from "paint all copies" (or an older file), one
    // placement deleted before the join: the join restamps the live
    // placements only, and undoing back past the delete brings the deleted
    // placement back green, as it was.
    let mut doc = Document::new();
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let (keeper, def, set, rest) = linked_set(&mut doc, 2);
    let (gone, kept) = (rest[0], rest[1]);
    let joiner = board(&mut doc, 9.0);
    doc.set_object_material(joiner, Some(blue)).unwrap();
    doc.set_definition_material(def, Some(green)).unwrap();
    doc.delete_node(NodeId::Instance(gone)).unwrap();
    let deleted = doc.state_hash();

    let (join, _) = doc.join_linked(set, joiner, shift(9.0)).unwrap();
    let joined = doc.state_hash();
    assert_eq!(doc.object(keeper).unwrap().default_material(), None);
    for p in [set, kept] {
        assert_eq!(shown_material(&doc, p), Some(green), "{p:?} stays green");
    }
    assert_eq!(shown_material(&doc, join.instance), Some(blue));

    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), deleted, "undo of the join is exact");
    doc.undo().unwrap();
    assert!(doc.node_is_live(NodeId::Instance(gone)));
    assert_eq!(doc.object(keeper).unwrap().default_material(), Some(green));
    for p in [set, kept, gone] {
        assert_eq!(shown_material(&doc, p), Some(green), "{p:?} is green again");
    }
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), deleted);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), joined, "redo of the join is exact");
    assert_eq!(shown_material(&doc, join.instance), Some(blue));
    assert_eq!(shown_material(&doc, kept), Some(green));
}

#[test]
fn join_linked_with_a_legacy_member_base_restamps_a_user_hidden_placement() {
    // User-hidden is view state, off the undo stack: the hidden placement
    // takes the base like any other, so showing it again shows green.
    let mut doc = Document::new();
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let (keeper, def, set, rest) = linked_set(&mut doc, 1);
    let hidden = rest[0];
    let joiner = board(&mut doc, 9.0);
    doc.set_definition_material(def, Some(green)).unwrap();
    doc.set_node_user_hidden(NodeId::Instance(hidden), true);
    let before = doc.state_hash();

    let (join, _) = doc.join_linked(set, joiner, shift(9.0)).unwrap();
    let post = doc.state_hash();
    doc.set_node_user_hidden(NodeId::Instance(hidden), false);
    assert_eq!(doc.object(keeper).unwrap().default_material(), None);
    assert_eq!(shown_material(&doc, hidden), Some(green));
    assert_eq!(shown_material(&doc, set), Some(green));
    assert_eq!(shown_material(&doc, join.instance), None);

    doc.set_node_user_hidden(NodeId::Instance(hidden), true);
    assert_eq!(doc.state_hash(), post);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo is exact");
    doc.set_node_user_hidden(NodeId::Instance(hidden), false);
    assert_eq!(shown_material(&doc, hidden), Some(green));
    doc.set_node_user_hidden(NodeId::Instance(hidden), true);
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo is exact");
}

// ------------------------------- painting one copy of a set (member base)

/// A set of three copies whose shared member carries red as its base —
/// what Ctrl-click inside the open set, a Shift-click replace on
/// unpainted faces, or an older file leaves behind.
fn red_member_set(
    doc: &mut Document,
) -> (
    kernel::MaterialId,
    kernel::MaterialId,
    ObjectId,
    ComponentId,
    Vec<InstanceId>,
) {
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let (member, def, first, rest) = linked_set(doc, 2);
    doc.set_object_material(member, Some(red)).unwrap();
    let mut copies = vec![first];
    copies.extend(rest);
    for &c in &copies {
        assert_eq!(shown_material(doc, c), Some(red));
    }
    (red, blue, member, def, copies)
}

#[test]
fn painting_one_copy_moves_the_members_base_onto_the_others_first() {
    let mut doc = Document::new();
    let (red, blue, member, def, copies) = red_member_set(&mut doc);
    let painted = copies[1];
    let before = doc.state_hash();
    let undo_len = doc.history_entries().undo.len();

    let change = doc.set_instance_material(painted, Some(blue)).unwrap();
    assert_eq!(doc.history_entries().undo.len(), undo_len + 1, "one entry");
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    assert_eq!(shown_material(&doc, painted), Some(blue), "the paint shows");
    for &c in copies.iter().filter(|&&c| c != painted) {
        assert_eq!(doc.instance_material(c), Some(Some(red)));
        assert_eq!(shown_material(&doc, c), Some(red), "the others stay red");
    }
    assert!(change.objects_touched.contains(&member));
    for &c in &copies {
        assert!(change.instances_touched.contains(&c), "{c:?} repaints");
    }
    let r = last_record(&doc);
    assert!(
        r.changes
            .modified
            .contains(&cref(&doc, EntityRef::Object(member)))
    );
    for &c in &copies {
        assert!(
            r.changes
                .modified
                .contains(&cref(&doc, EntityRef::Instance(c))),
            "{c:?} is listed as modified"
        );
    }
    let post = doc.state_hash();
    let label = last_label(&doc);

    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "one undo restores everything");
    assert_eq!(doc.object(member).unwrap().default_material(), Some(red));
    for &c in &copies {
        assert_eq!(doc.instance_material(c), Some(None));
    }
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo reproduces");
    assert_eq!(last_label(&doc), label);
    assert_eq!(shown_material(&doc, painted), Some(blue));
    assert_eq!(doc.instances_of(def).len(), 3);
}

#[test]
fn painting_a_copy_is_labeled_like_any_placement_paint() {
    let mut doc = Document::new();
    let (_, blue, _, _, copies) = red_member_set(&mut doc);
    doc.set_instance_material(copies[0], Some(blue)).unwrap();
    let moved = last_label(&doc);
    // The second paint finds no base and is a plain one.
    doc.set_instance_material(copies[1], Some(blue)).unwrap();
    assert_eq!(last_label(&doc), moved);
}

#[test]
fn painting_a_copy_whose_member_has_no_base_changes_only_that_copy() {
    let mut doc = Document::new();
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let yellow = doc.add_material(Material::solid("Yellow", Rgba8::rgb(200, 200, 30)));
    let (member, _, first, rest) = linked_set(&mut doc, 2);
    doc.set_instance_material(rest[1], Some(yellow)).unwrap();
    let before = doc.state_hash();

    let change = doc.set_instance_material(rest[0], Some(blue)).unwrap();
    assert_eq!(change.instances_touched, vec![rest[0]]);
    assert!(change.objects_touched.is_empty());
    assert_eq!(doc.instance_material(first), Some(None));
    assert_eq!(doc.instance_material(rest[1]), Some(Some(yellow)));
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn painting_a_placement_of_a_named_component_leaves_its_base_alone() {
    // A named component's base means "every copy": painting one placement
    // keeps it, so the base still shows.
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 200)));
    let o = board(&mut doc, 0.0);
    let (def, first, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (second, _) = doc.place_instance(def, shift(3.0)).unwrap();
    doc.set_object_material(o, Some(red)).unwrap();
    let before = doc.state_hash();

    let change = doc.set_instance_material(second, Some(blue)).unwrap();
    assert_eq!(doc.object(o).unwrap().default_material(), Some(red));
    assert_eq!(doc.instance_material(first), Some(None));
    assert_eq!(doc.instance_material(second), Some(Some(blue)));
    assert_eq!(shown_material(&doc, second), Some(red));
    assert!(change.objects_touched.is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn painting_one_copy_restamps_a_user_hidden_copy_too() {
    let mut doc = Document::new();
    let (red, blue, member, _, copies) = red_member_set(&mut doc);
    let hidden = copies[2];
    doc.set_node_user_hidden(NodeId::Instance(hidden), true);
    let before = doc.state_hash();

    doc.set_instance_material(copies[0], Some(blue)).unwrap();
    let post = doc.state_hash();
    assert_eq!(doc.instance_material(hidden), Some(Some(red)));
    doc.set_node_user_hidden(NodeId::Instance(hidden), false);
    assert_eq!(shown_material(&doc, hidden), Some(red), "shown again: red");
    doc.set_node_user_hidden(NodeId::Instance(hidden), true);
    assert_eq!(doc.state_hash(), post);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_eq!(doc.object(member).unwrap().default_material(), Some(red));
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);
}

#[test]
fn painting_a_sibling_copy_inside_an_open_set_restamps_the_entered_copy() {
    // With one copy entered (hidden for the session), painting another
    // copy still moves the base onto it, and the close keeps the cleared
    // base: the member counts as touched.
    let mut doc = Document::new();
    let (red, blue, member, _, copies) = red_member_set(&mut doc);
    let entered = copies[0];
    let painted = copies[1];
    doc.open_explode_session(entered).unwrap();
    let opened = doc.state_hash();

    doc.set_instance_material(painted, Some(blue)).unwrap();
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), opened, "undo inside the session is exact");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post);

    doc.close_explode_session().unwrap();
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    assert_eq!(shown_material(&doc, entered), Some(red));
    assert_eq!(shown_material(&doc, painted), Some(blue));
    assert_eq!(shown_material(&doc, copies[2]), Some(red));
}

#[test]
fn clearing_one_copys_paint_also_moves_the_base_so_that_copy_shows_unpainted() {
    let mut doc = Document::new();
    let (red, _, member, _, copies) = red_member_set(&mut doc);
    let before = doc.state_hash();
    doc.set_instance_material(copies[0], None).unwrap();
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    assert_eq!(shown_material(&doc, copies[0]), None);
    assert_eq!(shown_material(&doc, copies[1]), Some(red));
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before);
}

#[test]
fn replacing_unpainted_model_wide_paints_unpainted_copies_not_the_linked_member() {
    // Shift-click replace on unpainted faces: a linked member's empty base
    // stays empty and each unpainted copy takes the color, so a copy with
    // its own color keeps it. A loose Object and a named component's
    // member still take it as their base.
    let mut doc = Document::new();
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let yellow = doc.add_material(Material::solid("Yellow", Rgba8::rgb(200, 200, 30)));
    let (member, _, first, rest) = linked_set(&mut doc, 2);
    doc.set_instance_material(first, Some(yellow)).unwrap();
    let loose = board(&mut doc, 20.0);
    let named = board(&mut doc, 30.0);
    let (_, named_ins, _) = doc.make_component(&[NodeId::Object(named)]).unwrap();
    let before = doc.state_hash();

    let change = doc
        .replace_material(kernel::MaterialScope::Document, None, Some(green))
        .unwrap();
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    assert_eq!(shown_material(&doc, first), Some(yellow), "yellow stays");
    for &c in &rest {
        assert_eq!(doc.instance_material(c), Some(Some(green)));
        assert!(change.instances_touched.contains(&c));
    }
    assert_eq!(doc.object(loose).unwrap().default_material(), Some(green));
    assert_eq!(doc.object(named).unwrap().default_material(), Some(green));
    assert_eq!(doc.instance_material(named_ins), Some(None));
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo is exact");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo is exact");
}

#[test]
fn a_copy_painted_under_a_member_base_lends_a_new_placement_no_material() {
    // A copy carries its own green, but the shared member's red base covers
    // it: the copy looks red, so a new placement made to look like it (a
    // linked paste) needs no material of its own, and placing it moves
    // nothing.
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let (member, def, first, rest) = linked_set(&mut doc, 1);
    let source = rest[0];
    doc.set_instance_material(source, Some(green)).unwrap();
    doc.set_object_material(member, Some(red)).unwrap();
    assert_eq!(shown_material(&doc, source), Some(red));
    assert_eq!(doc.instance_appearance_material(source), Some(None));

    let (pasted, _) = doc.place_instance(def, shift(9.0)).unwrap();
    if let Some(Some(m)) = doc.instance_appearance_material(source) {
        doc.set_instance_material(pasted, Some(m)).unwrap();
    }
    assert_eq!(doc.object(member).unwrap().default_material(), Some(red));
    for c in [first, source, pasted] {
        assert_eq!(shown_material(&doc, c), Some(red), "{c:?} looks red");
    }
    assert_eq!(doc.instance_material(source), Some(Some(green)));
}

#[test]
fn an_ordinarily_painted_copy_lends_a_new_placement_its_own_material() {
    let mut doc = Document::new();
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let (_, def, first, rest) = linked_set(&mut doc, 1);
    doc.set_instance_material(rest[0], Some(green)).unwrap();
    assert_eq!(doc.instance_appearance_material(rest[0]), Some(Some(green)));
    assert_eq!(doc.instance_appearance_material(first), Some(None));
    let (pasted, _) = doc.place_instance(def, shift(9.0)).unwrap();
    doc.set_instance_material(pasted, Some(green)).unwrap();
    assert_eq!(shown_material(&doc, pasted), Some(green));
    assert_eq!(shown_material(&doc, first), None);
    // A named component's placement lends its own material as before: its
    // base stays put whatever a placement carries.
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 30, 30)));
    let o = board(&mut doc, 30.0);
    let (_, named_ins, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_instance_material(named_ins, Some(green)).unwrap();
    doc.set_object_material(o, Some(red)).unwrap();
    assert_eq!(
        doc.instance_appearance_material(named_ins),
        Some(Some(green))
    );
    assert_eq!(
        doc.instance_appearance_material(InstanceId::default()),
        None
    );
}

#[test]
fn replacing_unpainted_model_wide_paints_the_copy_entered_in_an_open_set_too() {
    // The entered copy is hidden for the session; a model-wide replace of
    // unpainted still gives it the color, so after the close it matches
    // the others (as if the replace ran before the session opened).
    let mut doc = Document::new();
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let (member, _, first, rest) = linked_set(&mut doc, 2);
    doc.open_explode_session(first).unwrap();
    let opened = doc.state_hash();

    doc.replace_material(kernel::MaterialScope::Document, None, Some(green))
        .unwrap();
    let post = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), opened, "undo inside the session is exact");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), post, "redo is exact");

    doc.close_explode_session().unwrap();
    assert_eq!(doc.object(member).unwrap().default_material(), None);
    for c in [first, rest[0], rest[1]] {
        assert_eq!(shown_material(&doc, c), Some(green), "{c:?} took green");
    }
}

#[test]
fn replacing_unpainted_model_wide_leaves_copies_under_a_member_base_alone() {
    // An older file's red member base covers every copy: no face shows
    // unpainted, so the replace changes nothing on the set and stamps no
    // copy (what changed is what shows).
    let mut doc = Document::new();
    let (red, _, member, _, copies) = red_member_set(&mut doc);
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 200, 30)));
    let loose = board(&mut doc, 20.0);

    let change = doc
        .replace_material(kernel::MaterialScope::Document, None, Some(green))
        .unwrap();
    assert_eq!(doc.object(loose).unwrap().default_material(), Some(green));
    assert_eq!(doc.object(member).unwrap().default_material(), Some(red));
    for &c in &copies {
        assert_eq!(doc.instance_material(c), Some(None), "{c:?} not stamped");
        assert!(!change.instances_touched.contains(&c));
        assert_eq!(shown_material(&doc, c), Some(red));
    }
}

/// A member wrapped as a linked copy inside its definition, then that copy
/// duplicated there: a full unwind and replay reaches every depth again.
/// Undoing the wrap restores the definition's member order from before it;
/// it may not drop the duplicate's copies, which stay listed (hidden) while
/// the duplicate is undone, so that its redo has members to reveal, nor
/// keep the placement the wrap put there.
#[test]
fn copies_of_a_wrapped_member_survive_a_full_unwind_and_replay() {
    use crate::common::replay::{Depths, rows, then};
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    let (outer, _, _) = doc.make_component(&[NodeId::Object(o)]).expect("component");
    let mut depths = Depths::watching(&[outer]);
    depths.mark(&doc);
    let prev = rows(&doc, outer);
    let (_, placement, _) = doc.wrap_linked(NodeId::Object(o)).expect("wrap the member");
    let wrapped = vec![NodeId::Instance(placement)];
    assert_eq!(rows(&doc, outer), wrapped);
    depths.mark(&doc);
    let (copies, _) = doc
        .duplicate_def_members_array(
            outer,
            &[NodeId::Instance(placement)],
            &Transform::translation(Vec3::new(0.0, 1.5, 0.0)),
            NonZeroU32::new(2).expect("nonzero"),
        )
        .expect("duplicate the placement inside the definition");
    depths.mark(&doc);

    doc.undo().expect("undo the duplicate");
    doc.undo().expect("undo the wrap");
    assert_eq!(
        rows(&doc, outer),
        then(&prev, &copies),
        "the member, then the copies"
    );
    doc.redo().expect("redo the wrap");
    assert_eq!(
        rows(&doc, outer),
        then(&wrapped, &copies),
        "the placement, then the copies"
    );
    doc.redo().expect("redo the duplicate");

    depths.assert_unwind_and_replay(&mut doc);
    let listed = rows(&doc, outer);
    for n in &copies {
        assert!(listed.contains(n), "a copy left the definition: {n:?}");
    }
}

// ───────────────────────── drawings counted as placements ───────────────────
//
// A drawing that belongs to a definition is one leaf placement per placement
// of the definition, so a linked copy of an Object that owns a drawing
// copies two leaves.

use crate::common::sketch_ladder::{Ladder, Leaf, MAX, solid, solid_with_drawing};

/// The twin of the width-bound half of `a_failing_linked_copy_is_atomic`.
#[test]
fn a_linked_copy_past_the_bound_through_drawings_is_atomic() {
    let mut doc = Document::new();
    let ladder = Ladder::build(&mut doc, Leaf::Drawing, 19);
    let b = board(&mut doc, 50.0);
    let hash = doc.state_hash();
    let generation = doc.history_generation();
    assert_eq!(
        doc.duplicate_nodes_array(
            &[NodeId::Object(b), NodeId::Instance(ladder.top)],
            &shift(5000.0),
            NonZeroU32::new(1).unwrap(),
            Linked
        )
        .unwrap_err(),
        DocumentError::ComponentExpansionExceeded
    );
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.history_generation(), generation);
    assert!(doc.is_world_object(b));
}

/// `others` placements already in the world, and a loose box that owns a
/// drawing.
fn beside_a_box_with_a_drawing(others: usize) -> (Document, ObjectId) {
    let mut doc = Document::new();
    Ladder::totaling(&mut doc, Leaf::Solid, others);
    let (o, _) = solid_with_drawing(&mut doc, 0.0, 9.0);
    (doc, o)
}

#[test]
fn wrapping_a_box_and_its_drawing_up_to_the_bound_is_allowed() {
    let (mut doc, o) = beside_a_box_with_a_drawing(MAX - 2);
    doc.wrap_linked(NodeId::Object(o)).expect("exactly full");

    let (mut doc, o) = beside_a_box_with_a_drawing(MAX - 4);
    doc.duplicate_node(NodeId::Object(o), &shift(5.0), Linked)
        .expect("exactly full");
}

#[test]
fn wrapping_a_box_counts_the_drawing_it_owns() {
    let (mut doc, o) = beside_a_box_with_a_drawing(MAX - 1);
    let hash = doc.state_hash();
    assert_eq!(
        doc.wrap_linked(NodeId::Object(o)).unwrap_err(),
        DocumentError::ComponentExpansionExceeded
    );
    assert_eq!(doc.state_hash(), hash);
}

#[test]
fn a_linked_copy_counts_the_drawing_the_copied_box_owns() {
    // The wrap adds two placements and the copy two more.
    let (mut doc, o) = beside_a_box_with_a_drawing(MAX - 3);
    let hash = doc.state_hash();
    assert_eq!(
        doc.duplicate_node(NodeId::Object(o), &shift(5.0), Linked)
            .unwrap_err(),
        DocumentError::ComponentExpansionExceeded
    );
    assert_eq!(doc.state_hash(), hash);
}

#[test]
fn joining_a_set_counts_the_drawing_in_it() {
    let mut doc = Document::new();
    Ladder::totaling(&mut doc, Leaf::Solid, MAX - 3);
    // The keeper, with its drawing, is the whole set; the joiner is the
    // same box five meters along.
    let (keeper, _) = solid_with_drawing(&mut doc, 0.0, 9.0);
    let joiner = solid(&mut doc, 5.0, 9.0);
    let (_, set, _) = doc.wrap_linked(NodeId::Object(keeper)).expect("wrap");
    let hash = doc.state_hash();
    assert_eq!(
        doc.join_linked(set, joiner, shift(5.0)).unwrap_err(),
        DocumentError::ComponentExpansionExceeded
    );
    assert_eq!(doc.state_hash(), hash);
}
