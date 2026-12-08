//! `Scene::node_for_public_id` (Plugins M5 D46, preview only): the node a
//! public entity id names, for Shop Mode's plugin lists. The wasm export
//! returns `{ kind, id }` (id as a decimal string, so JavaScript keeps all
//! 64 bits) or `null`; a `JsValue` cannot be built or read outside a
//! browser, so the export is a thin wrapper over
//! `Scene::node_for_public_id_parts(&self, public_id: &str) ->
//! Option<(&'static str, u64)>`, which these tests drive. `kind` is
//! `"object"`, `"group"` or `"instance"`, the words `NodeJs::kind` uses;
//! `id` is the same handle `top_level_nodes` and `object_ids` give.
//!
//! The export names a document node only. Every other kind of entity (a
//! sketch, a component, a guide, a material, a tag, an annotation), a
//! malformed id, an id with no entity and an id whose prefix does not
//! match its entity's kind is `None`.

use super::*;
use kernel::EntityRef;

/// A box at `x`: a rectangle extruded half a meter. Its object.
fn box_at(scene: &mut Scene, x: f64) -> ObjectId {
    let s = scene.doc.add_sketch(ground_plane());
    scene.doc.begin_sketch_gesture(s).unwrap();
    let sk = scene.doc.sketch_mut(s).unwrap();
    let c = [
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 1.0, 0.0, 0.0),
        Point3::new(x + 1.0, 1.0, 0.0),
        Point3::new(x, 1.0, 0.0),
    ];
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    scene.doc.end_sketch_gesture(s).unwrap();
    let regions = scene.doc.extrudable_regions(s).unwrap();
    scene.doc.extrude_region(s, regions[0], 0.5).unwrap();
    *scene.doc.live_object_ids().last().unwrap()
}

fn public(scene: &Scene, entity: &EntityRef) -> String {
    api::IdResolver::new(&scene.doc)
        .public_of(&scene.doc, entity)
        .expect("a live entity carries a stable id")
}

/// An object, a group (of two more objects) and an instance.
struct Document {
    scene: Scene,
    object: ObjectId,
    group: kernel::GroupId,
    member: ObjectId,
    instance: u64,
}

fn document() -> Document {
    let mut scene = Scene::new();
    let object = box_at(&mut scene, 0.0);
    let member = box_at(&mut scene, 3.0);
    let other = box_at(&mut scene, 6.0);
    let (group, _) = scene
        .doc
        .group_nodes(&[NodeId::Object(member), NodeId::Object(other)])
        .unwrap();
    let placed = box_at(&mut scene, 9.0);
    let instance = scene
        .make_component(&[0], &[placed.data().as_ffi()])
        .expect("an object becomes a component's instance");
    Document {
        scene,
        object,
        group,
        member,
        instance,
    }
}

#[test]
fn an_object_a_group_and_an_instance_are_named_by_kind_and_handle() {
    let d = document();
    let s = &d.scene;
    assert_eq!(
        s.node_for_public_id_parts(&public(s, &EntityRef::Object(d.object))),
        Some(("object", d.object.data().as_ffi()))
    );
    assert_eq!(
        s.node_for_public_id_parts(&public(s, &EntityRef::Group(d.group))),
        Some(("group", d.group.data().as_ffi()))
    );
    let instance = InstanceId::from(slotmap::KeyData::from_ffi(d.instance));
    assert_eq!(
        s.node_for_public_id_parts(&public(s, &EntityRef::Instance(instance))),
        Some(("instance", d.instance))
    );
}

#[test]
fn an_object_inside_a_group_is_still_an_object() {
    let d = document();
    assert_eq!(
        d.scene
            .node_for_public_id_parts(&public(&d.scene, &EntityRef::Object(d.member))),
        Some(("object", d.member.data().as_ffi()))
    );
}

#[test]
fn the_handle_is_the_one_the_scene_lists() {
    let d = document();
    let (kind, id) = d
        .scene
        .node_for_public_id_parts(&public(&d.scene, &EntityRef::Object(d.object)))
        .unwrap();
    assert_eq!(kind, "object");
    assert!(d.scene.object_ids().contains(&id));
}

#[test]
fn an_id_that_names_nothing_is_none() {
    let d = document();
    for id in [
        "",
        "obj",
        "obj_",
        "_1",
        "obj_zz",
        "obj_ffffffffffff",
        "obj_1_2",
        "OBJ_1",
        "object_1",
        "ins_ffffffffffff",
        "grp_ffffffffffff",
        " obj_1",
        "obj_1\n",
    ] {
        assert_eq!(d.scene.node_for_public_id_parts(id), None, "{id:?}");
    }
    assert_eq!(d.scene.node_for_public_id_parts(&"9".repeat(10_000)), None);
}

#[test]
fn a_prefix_that_does_not_match_the_entity_is_none() {
    let d = document();
    let object = public(&d.scene, &EntityRef::Object(d.object));
    let sid = object.strip_prefix("obj_").unwrap();
    for prefix in ["grp", "ins", "cmp", "skt", "gde", "mat", "tag", "ann"] {
        assert_eq!(
            d.scene.node_for_public_id_parts(&format!("{prefix}_{sid}")),
            None,
            "{prefix}"
        );
    }
}

#[test]
fn other_kinds_of_entity_are_none() {
    let mut d = document();
    let sketch = d.scene.doc.add_sketch(ground_plane());
    let sketch_id = public(&d.scene, &EntityRef::Sketch(sketch));
    assert!(sketch_id.starts_with("skt_"), "{sketch_id}");
    assert_eq!(d.scene.node_for_public_id_parts(&sketch_id), None);
    let instance = InstanceId::from(slotmap::KeyData::from_ffi(d.instance));
    let component = d
        .scene
        .doc
        .instance_def(instance)
        .expect("it has a definition");
    let component_id = public(&d.scene, &EntityRef::Component(component));
    assert!(component_id.starts_with("cmp_"), "{component_id}");
    assert_eq!(d.scene.node_for_public_id_parts(&component_id), None);
}

#[test]
fn an_object_that_was_deleted_is_none() {
    let mut d = document();
    let id = public(&d.scene, &EntityRef::Object(d.object));
    assert!(d.scene.node_for_public_id_parts(&id).is_some());
    d.scene
        .doc
        .delete_node(NodeId::Object(d.object))
        .expect("deletes");
    assert_eq!(d.scene.node_for_public_id_parts(&id), None);
}

#[test]
fn it_reads_the_document_and_changes_nothing() {
    let d = document();
    let before = d.scene.doc.history_generation();
    let id = public(&d.scene, &EntityRef::Object(d.object));
    for _ in 0..3 {
        assert!(d.scene.node_for_public_id_parts(&id).is_some());
    }
    assert_eq!(d.scene.doc.history_generation(), before);
}

/// A component definition's member object and an instance nested in a
/// definition are not world nodes: the scene never lists them, so neither
/// resolves.
#[test]
fn a_definition_member_and_a_nested_instance_are_none() {
    let mut d = document();
    let instance = InstanceId::from(slotmap::KeyData::from_ffi(d.instance));
    let component = d
        .scene
        .doc
        .instance_def(instance)
        .expect("it has a definition");
    let members = d.scene.doc.def_members(component).expect("live definition");
    assert!(!members.is_empty());
    for member in &members {
        assert!(!d.scene.doc.is_world_object(*member));
        let id = public(&d.scene, &EntityRef::Object(*member));
        assert_eq!(d.scene.node_for_public_id_parts(&id), None, "{id}");
    }
    // Wrap the world instance and one more box in an outer component: the
    // first instance is now nested inside the outer definition.
    let extra = box_at(&mut d.scene, 12.0);
    let outer = d
        .scene
        .make_component(&[2, 0], &[d.instance, extra.data().as_ffi()])
        .expect("an instance and an object become a component");
    assert!(
        d.scene.doc.instance_def(instance).is_some(),
        "the nested instance is live"
    );
    assert!(!d.scene.doc.instance_ids().contains(&instance));
    let nested = public(&d.scene, &EntityRef::Instance(instance));
    assert_eq!(d.scene.node_for_public_id_parts(&nested), None, "{nested}");
    let outer_id = InstanceId::from(slotmap::KeyData::from_ffi(outer));
    assert_eq!(
        d.scene
            .node_for_public_id_parts(&public(&d.scene, &EntityRef::Instance(outer_id))),
        Some(("instance", outer))
    );
}

/// The id table is kept between calls (review M07); a part made, deleted
/// or brought back by undo after a lookup is still answered as it is now.
#[test]
fn a_lookup_sees_parts_made_and_deleted_after_the_last_one() {
    let mut d = document();
    let first = public(&d.scene, &EntityRef::Object(d.object));
    assert!(d.scene.node_for_public_id_parts(&first).is_some());
    let later = box_at(&mut d.scene, 20.0);
    let later_id = public(&d.scene, &EntityRef::Object(later));
    assert_eq!(
        d.scene.node_for_public_id_parts(&later_id),
        Some(("object", later.data().as_ffi()))
    );
    d.scene
        .doc
        .delete_node(NodeId::Object(later))
        .expect("deletes");
    assert_eq!(d.scene.node_for_public_id_parts(&later_id), None);
    d.scene.doc.undo().expect("undoes the delete");
    assert_eq!(
        d.scene.node_for_public_id_parts(&later_id),
        Some(("object", later.data().as_ffi()))
    );
}
