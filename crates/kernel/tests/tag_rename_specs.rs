//! Executable specs for `Document::rename_tag` (`DocAction::TagRenamed`):
//! a tag keeps its identity across a rename, nested paths follow, node tag
//! lists are rewritten, collisions refuse, undo/redo round-trip.

use kernel::{Document, DocumentError, EntityRef, NodeId, ObjectId, Plane, Point3, SceneProps};

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane")
}

fn extrude_box(doc: &mut Document, x0: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let corners = [
        (Point3::new(x0, 0.0, 0.0), Point3::new(x0 + 1.0, 0.0, 0.0)),
        (
            Point3::new(x0 + 1.0, 0.0, 0.0),
            Point3::new(x0 + 1.0, 1.0, 0.0),
        ),
        (Point3::new(x0 + 1.0, 1.0, 0.0), Point3::new(x0, 1.0, 0.0)),
        (Point3::new(x0, 1.0, 0.0), Point3::new(x0, 0.0, 0.0)),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for (a, b) in corners {
        sk.add_segment(a, b).expect("segment");
    }
    let r = doc.extrudable_regions(s).expect("regions")[0];
    doc.extrude_region(s, r, 1.0).expect("extrude").0
}

fn p(segs: &[&str]) -> Vec<String> {
    segs.iter().map(|s| s.to_string()).collect()
}

#[test]
fn rename_moves_registry_identity_and_rewrites_nested_node_tags() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 2.0);
    doc.add_node_tag(NodeId::Object(a), p(&["Hardware"]))
        .unwrap();
    doc.add_node_tag(NodeId::Object(b), p(&["Hardware", "Screws"]))
        .unwrap();
    doc.add_node_tag(NodeId::Object(b), p(&["Oak"])).unwrap();
    // Node-carried tags are implicit; the REGISTRY (with stable ids) holds
    // only tags something registered — hiding, importing, or the API. Both
    // paths here get an entry so the rename has identities to carry.
    doc.set_tag_hidden(p(&["Hardware"]), false);
    doc.set_tag_hidden(p(&["Hardware", "Screws"]), true);
    let sid_root = doc.sid_of(&EntityRef::Tag(p(&["Hardware"]))).unwrap();
    let sid_child = doc
        .sid_of(&EntityRef::Tag(p(&["Hardware", "Screws"])))
        .unwrap();
    // A Scene capturing the hidden child tag references it by sid.
    let scene = doc
        .add_scene(None, SceneProps::ALL, None, None, None)
        .unwrap();

    let depth = doc.undo_depth();
    let change = doc
        .rename_tag(&p(&["Hardware"]), p(&["Fixings"]))
        .expect("rename");
    assert_eq!(change.objects_touched.len(), 2);
    assert_eq!(doc.undo_depth(), depth + 1);

    // Registry moved, identity + flags intact.
    assert!(
        !doc.tag_meta()
            .any(|(path, _)| path == p(&["Hardware"]).as_slice())
    );
    assert_eq!(doc.sid_of(&EntityRef::Tag(p(&["Fixings"]))), Some(sid_root));
    assert_eq!(
        doc.sid_of(&EntityRef::Tag(p(&["Fixings", "Screws"]))),
        Some(sid_child)
    );
    assert!(doc.tag_hidden(&p(&["Fixings", "Screws"])));
    // Nodes rewritten (nested too), untouched tags untouched.
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[p(&["Fixings"])]);
    assert_eq!(
        doc.node_tags(NodeId::Object(b)),
        &[p(&["Fixings", "Screws"]), p(&["Oak"])]
    );
    // The Scene still resolves the (renamed) hidden tag.
    let resolved = doc.resolve_scene(scene).unwrap();
    assert_eq!(
        resolved.hidden_tag_paths,
        Some(vec![p(&["Fixings", "Screws"])])
    );

    // Undo restores everything; redo re-applies.
    doc.undo().unwrap();
    assert_eq!(
        doc.sid_of(&EntityRef::Tag(p(&["Hardware"]))),
        Some(sid_root)
    );
    assert_eq!(
        doc.node_tags(NodeId::Object(b)),
        &[p(&["Hardware", "Screws"]), p(&["Oak"])]
    );
    assert!(doc.tag_hidden(&p(&["Hardware", "Screws"])));
    doc.redo().unwrap();
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[p(&["Fixings"])]);
    assert_eq!(
        doc.sid_of(&EntityRef::Tag(p(&["Fixings", "Screws"]))),
        Some(sid_child)
    );
}

#[test]
fn rename_refuses_collisions_and_invalid_targets_and_noops_the_same_name() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 2.0);
    doc.add_node_tag(NodeId::Object(a), p(&["Hardware"]))
        .unwrap();
    doc.add_node_tag(NodeId::Object(b), p(&["Oak"])).unwrap();
    let depth = doc.undo_depth();

    assert_eq!(
        doc.rename_tag(&p(&["Hardware"]), p(&["Oak"])),
        Err(DocumentError::DuplicateTag)
    );
    assert_eq!(
        doc.rename_tag(&p(&["Hardware"]), p(&["Hardware", "Nested"])),
        Err(DocumentError::InvalidTagPath)
    );
    assert_eq!(
        doc.rename_tag(&p(&["Hardware"]), p(&[])),
        Err(DocumentError::InvalidTagPath)
    );
    assert_eq!(
        doc.rename_tag(&p(&["Hardware"]), p(&["A", " "])),
        Err(DocumentError::InvalidTagPath)
    );
    doc.rename_tag(&p(&["Hardware"]), p(&["Hardware"])).unwrap();
    doc.rename_tag(&p(&["Nope"]), p(&["Whatever"])).unwrap();
    assert_eq!(
        doc.undo_depth(),
        depth,
        "refusals and no-ops record nothing"
    );
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[p(&["Hardware"])]);
}

#[test]
fn rename_survives_save_and_load() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    doc.add_node_tag(NodeId::Object(a), p(&["Hardware"]))
        .unwrap();
    doc.set_tag_hidden(p(&["Hardware"]), true);
    doc.rename_tag(&p(&["Hardware"]), p(&["Fixings"])).unwrap();
    let bytes = doc.save();
    let loaded = Document::load(&bytes).unwrap();
    let paths: Vec<Vec<String>> = loaded.tag_meta().map(|(p, _)| p.to_vec()).collect();
    assert_eq!(paths, vec![p(&["Fixings"])]);
    assert!(loaded.tag_hidden(&p(&["Fixings"])));
    let obj = loaded.visible_object_ids()[0];
    assert_eq!(loaded.node_tags(NodeId::Object(obj)), &[p(&["Fixings"])]);
    assert_eq!(loaded.save(), bytes);
}

/// A guide carries tags as a node does: a rename rewrites them, a delete
/// strips them, undo and redo replay both, and a hidden tag hides the
/// guide from drawing and snapping while a save keeps it.
#[test]
fn rename_and_delete_carry_a_guides_tags_with_undo() {
    use kernel::{ImportGuide, ImportScene, ImportTag, Vec3};
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: vec![
            ImportGuide::Line {
                dash: kernel::GuideDash::default(),
                origin: Point3::ORIGIN,
                direction: Vec3::new(1.0, 0.0, 0.0),
                tags: vec![p(&["Rig"]), p(&["Cameras"])],
                span: kernel::GuideSpan::INFINITE,
            },
            ImportGuide::Point {
                position: Point3::new(1.0, 2.0, 3.0),
                tags: vec![p(&["Cameras"])],
            },
        ],
        tags: vec![
            ImportTag {
                path: p(&["Rig"]),
                hidden: false,
            },
            ImportTag {
                path: p(&["Cameras"]),
                hidden: false,
            },
        ],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, Vec::new()).unwrap();
    let ids = doc.guide_ids();
    assert_eq!(ids.len(), 2);
    let (line, point) = (ids[0], ids[1]);
    assert_eq!(doc.guide_tags(line), &[p(&["Rig"]), p(&["Cameras"])]);

    // Hidden through a tag: in the document, not shown.
    doc.set_tag_hidden(p(&["Cameras"]), true);
    assert!(!doc.guide_shown(line) && !doc.guide_shown(point));
    assert_eq!(doc.guide_ids().len(), 2, "a save keeps a hidden guide");
    doc.set_tag_hidden(p(&["Cameras"]), false);
    assert!(doc.guide_shown(line));

    let change = doc.rename_tag(&p(&["Cameras"]), p(&["Views"])).unwrap();
    assert_eq!(change.guides_touched.len(), 2);
    assert_eq!(doc.guide_tags(line), &[p(&["Rig"]), p(&["Views"])]);
    assert_eq!(doc.guide_tags(point), &[p(&["Views"])]);
    doc.undo().unwrap();
    assert_eq!(doc.guide_tags(point), &[p(&["Cameras"])]);
    doc.redo().unwrap();
    assert_eq!(doc.guide_tags(point), &[p(&["Views"])]);

    let change = doc.delete_tag(&p(&["Views"])).unwrap();
    assert_eq!(change.guides_touched.len(), 2);
    assert_eq!(doc.guide_tags(line), &[p(&["Rig"])]);
    assert!(doc.guide_tags(point).is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.guide_tags(point), &[p(&["Views"])]);
    doc.redo().unwrap();
    assert!(doc.guide_tags(point).is_empty());

    // The tags survive a save.
    let loaded = Document::load(&doc.save()).unwrap();
    let ids = loaded.guide_ids();
    assert_eq!(loaded.guide_tags(ids[0]), &[p(&["Rig"])]);
}

// ── Tag rename and delete while a session is open ───────────────────────────
//
// An open session hides a record that is still live: the group a group
// session entered, and the instance a component session entered. Both come
// back when the session closes, so a rename or delete made meanwhile must
// reach them, exactly as `replace_material` reaches the entered copy.

/// A group of two boxes and a loose box, both tagged with the registered
/// tag "Walls".
fn tagged_group() -> (Document, kernel::GroupId, NodeId) {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 2.0);
    let loose = NodeId::Object(extrude_box(&mut doc, 4.0));
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.set_tag_hidden(p(&["Walls"]), false);
    doc.add_node_tag(NodeId::Group(g), p(&["Walls"])).unwrap();
    doc.add_node_tag(loose, p(&["Walls"])).unwrap();
    (doc, g, loose)
}

/// A component of two boxes, its instance tagged with the registered tag
/// "Walls".
fn tagged_instance() -> (Document, kernel::InstanceId) {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 2.0);
    let (_, i, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.set_tag_hidden(p(&["Walls"]), false);
    doc.add_node_tag(NodeId::Instance(i), p(&["Walls"]))
        .unwrap();
    (doc, i)
}

#[test]
fn rename_during_a_group_session_reaches_the_entered_group() {
    let (mut doc, g, loose) = tagged_group();
    doc.open_group_session(g).unwrap();
    doc.rename_tag(&p(&["Walls"]), p(&["Frame"])).unwrap();
    doc.close_group_session().unwrap();
    assert_eq!(doc.node_tags(loose), &[p(&["Frame"])]);
    assert_eq!(doc.node_tags(NodeId::Group(g)), &[p(&["Frame"])]);
}

#[test]
fn delete_during_a_group_session_reaches_the_entered_group() {
    let (mut doc, g, loose) = tagged_group();
    doc.open_group_session(g).unwrap();
    doc.delete_tag(&p(&["Walls"])).unwrap();
    doc.close_group_session().unwrap();
    assert!(doc.node_tags(loose).is_empty());
    assert!(
        doc.node_tags(NodeId::Group(g)).is_empty(),
        "the entered group kept the deleted tag: {:?}",
        doc.node_tags(NodeId::Group(g))
    );
}

#[test]
fn rename_during_a_component_session_reaches_the_entered_instance() {
    let (mut doc, i) = tagged_instance();
    doc.open_explode_session(i).unwrap();
    doc.rename_tag(&p(&["Walls"]), p(&["Frame"])).unwrap();
    doc.close_explode_session().unwrap();
    assert_eq!(doc.node_tags(NodeId::Instance(i)), &[p(&["Frame"])]);
}

#[test]
fn delete_during_a_component_session_reaches_the_entered_instance() {
    let (mut doc, i) = tagged_instance();
    doc.open_explode_session(i).unwrap();
    doc.delete_tag(&p(&["Walls"])).unwrap();
    doc.close_explode_session().unwrap();
    assert!(
        doc.node_tags(NodeId::Instance(i)).is_empty(),
        "the entered instance kept the deleted tag: {:?}",
        doc.node_tags(NodeId::Instance(i))
    );
}

#[test]
fn a_rename_during_a_session_undoes_on_the_entered_group_too() {
    let (mut doc, g, _) = tagged_group();
    doc.open_group_session(g).unwrap();
    doc.rename_tag(&p(&["Walls"]), p(&["Frame"])).unwrap();
    doc.undo().unwrap();
    doc.redo().unwrap();
    doc.close_group_session().unwrap();
    assert_eq!(doc.node_tags(NodeId::Group(g)), &[p(&["Frame"])]);
}

#[test]
fn a_rename_onto_the_entered_groups_tag_is_refused_as_a_duplicate() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 2.0);
    let loose = NodeId::Object(extrude_box(&mut doc, 4.0));
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.add_node_tag(NodeId::Group(g), p(&["Frame"])).unwrap();
    doc.add_node_tag(loose, p(&["Walls"])).unwrap();
    // Outside a session the same rename is refused.
    assert!(matches!(
        doc.clone().rename_tag(&p(&["Walls"]), p(&["Frame"])),
        Err(DocumentError::DuplicateTag)
    ));
    doc.open_group_session(g).unwrap();
    assert!(matches!(
        doc.rename_tag(&p(&["Walls"]), p(&["Frame"])),
        Err(DocumentError::DuplicateTag)
    ));
}

#[test]
fn a_rename_in_a_nested_group_session_reaches_every_entered_group() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 2.0);
    let c = extrude_box(&mut doc, 4.0);
    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .unwrap();
    doc.add_node_tag(NodeId::Group(outer), p(&["Walls"]))
        .unwrap();
    doc.add_node_tag(NodeId::Group(inner), p(&["Walls"]))
        .unwrap();
    doc.open_group_session(outer).unwrap();
    doc.open_group_session(inner).unwrap();
    doc.rename_tag(&p(&["Walls"]), p(&["Frame"])).unwrap();
    doc.close_group_session().unwrap();
    doc.close_group_session().unwrap();
    assert_eq!(doc.node_tags(NodeId::Group(outer)), &[p(&["Frame"])]);
    assert_eq!(doc.node_tags(NodeId::Group(inner)), &[p(&["Frame"])]);
}
