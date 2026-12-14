//! Operations on a 100,000-level group chain, run on a small fixed stack.
//!
//! Import is iterative, but the kernel walks that run after it (select,
//! move, copy, reparent) recurse over group members. In the browser the
//! kernel runs on the wasm stack, 1 MiB by default (nothing in this
//! repository raises it: no `stack-size` link argument anywhere), so a deep
//! hierarchy that imports fine must also survive these calls there.
//!
//! A stack overflow aborts the whole process, so each operation runs in its
//! own child process: the test re-executes this test binary with only itself
//! selected and `HEW_DEEP_TREE_CHILD=1`, and the child does the work on a
//! thread with a 1 MiB stack. The parent fails if the child did not exit 0.
//! Red looks like: `child died: signal: 6 (SIGABRT)` with the child's
//! "has overflowed its stack" text above it.
//!
//! Run one: `cargo test -p kernel --test all deep_tree_ops_specs::select`

use crate::common::future_file::{self as ff, Feature, Kit};
use kernel::{
    DefRecipe, Document, DocumentError, DrawingInsert, EntityRef, FreezeReason, ImportNode,
    ImportScene, InsertOptions, LinkPolicy, MeshRecipe, NodeId, Point3, Transform, Vec3,
};

const DEPTH: usize = 100_000;
const STACK: usize = 1024 * 1024;
const CHILD_ENV: &str = "HEW_DEEP_TREE_CHILD";

fn box_recipe(name: &str) -> MeshRecipe {
    box_recipe_at(name, 0.0)
}

/// A unit box starting at `x`.
fn box_recipe_at(name: &str, x: f64) -> MeshRecipe {
    let (a, b) = (Point3::new(x, 0.0, 0.0), Point3::new(x + 1.0, 1.0, 1.0));
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            Point3::new(a.x, a.y, a.z),
            Point3::new(b.x, a.y, a.z),
            Point3::new(b.x, b.y, a.z),
            Point3::new(a.x, b.y, a.z),
            Point3::new(a.x, a.y, b.z),
            Point3::new(b.x, a.y, b.z),
            Point3::new(b.x, b.y, b.z),
            Point3::new(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// A chain of `depth` nested groups with a box at every level, built from
/// the inside out with no recursion.
fn box_chain(depth: usize) -> ImportNode {
    let mut node: Option<ImportNode> = None;
    for level in (0..depth).rev() {
        let mut children = vec![ImportNode::Mesh(box_recipe(&format!("box{level}")))];
        children.extend(node.take());
        node = Some(ImportNode::Group {
            name: format!("g{level}"),
            children,
            tags: Vec::new(),
            hidden: false,
            key: None,
            locked: false,
        });
    }
    node.unwrap()
}

fn scene(roots: Vec<ImportNode>) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: Vec::<DefRecipe>::new(),
        roots,
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

fn deep_document() -> (Document, NodeId) {
    chain_document(DEPTH)
}

/// A document holding one `depth`-level chain, and its top group.
fn chain_document(depth: usize) -> (Document, NodeId) {
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene(vec![box_chain(depth)]), vec![]).unwrap();
    assert_eq!(report.objects_created, depth);
    let top = doc
        .group_ids()
        .into_iter()
        .find(|g| doc.node_parent(NodeId::Group(*g)).is_none())
        .expect("a top group");
    (doc, NodeId::Group(top))
}

/// Runs `body` on a 1 MiB-stack thread in a child process (see module docs).
/// The child must have run exactly one test and passed it: a test name
/// that selects nothing exits 0 too ("running 0 tests"), which must not
/// pass for the operation it was meant to run.
fn on_small_stack(test_name: &str, body: fn()) {
    if std::env::var_os(CHILD_ENV).is_some() {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(body)
            .unwrap()
            .join()
            .expect("operation panicked");
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test_name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "child died: {}\n{}{}",
        out.status,
        stdout,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("running 1 test\n") && stdout.contains("test result: ok. 1 passed"),
        "the child did not run exactly one test ({test_name}):\n{stdout}"
    );
}

fn select_body() {
    let (doc, top) = deep_document();
    assert_eq!(doc.leaf_objects_under(top).len(), DEPTH);
}

fn move_body() {
    let (mut doc, top) = deep_document();
    let NodeId::Group(g) = top else {
        unreachable!()
    };
    doc.transform_group(g, &Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();
}

fn copy_body() {
    let (mut doc, top) = deep_document();
    let (copy, _) = doc
        .duplicate_node(
            top,
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Independent,
        )
        .unwrap();
    assert_eq!(doc.leaf_objects_under(copy).len(), DEPTH);
}

fn reparent_body() {
    let (mut doc, top) = deep_document();
    doc.ingest(scene(vec![target_group()]), vec![]).unwrap();
    let target = doc
        .group_ids()
        .into_iter()
        .find(|g| doc.node_parent(NodeId::Group(*g)).is_none() && NodeId::Group(*g) != top)
        .expect("second top group");
    doc.reparent_nodes(&[top], Some(target)).unwrap();
}

/// A one-group, one-box tree (for the reparent target).
fn target_group() -> ImportNode {
    ImportNode::Group {
        name: "target".into(),
        children: vec![ImportNode::Mesh(box_recipe("t"))],
        tags: Vec::new(),
        hidden: false,
        key: None,
        locked: false,
    }
}

fn save_reload_body() {
    let (doc, _) = deep_document();
    let bytes = doc.save();
    let back = Document::load(&bytes).unwrap();
    assert_eq!(
        back.visible_object_ids().len(),
        doc.visible_object_ids().len()
    );
    assert_eq!(back.group_ids().len(), DEPTH);
}

const P: &str = "deep_tree_ops_specs::";

#[test]
fn select_deep_tree_on_small_stack() {
    on_small_stack(&format!("{P}select_deep_tree_on_small_stack"), select_body);
}
#[test]
fn move_deep_tree_on_small_stack() {
    on_small_stack(&format!("{P}move_deep_tree_on_small_stack"), move_body);
}
#[test]
fn copy_deep_tree_on_small_stack() {
    on_small_stack(&format!("{P}copy_deep_tree_on_small_stack"), copy_body);
}
#[test]
fn reparent_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}reparent_deep_tree_on_small_stack"),
        reparent_body,
    );
}
#[test]
fn save_reload_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}save_reload_deep_tree_on_small_stack"),
        save_reload_body,
    );
}

// ---- More walks over the same chain (each was a recursive walk of its own).

fn group_of(top: NodeId) -> kernel::GroupId {
    let NodeId::Group(g) = top else {
        unreachable!()
    };
    g
}

fn min_x(doc: &Document, id: kernel::ObjectId) -> f64 {
    doc.object(id)
        .unwrap()
        .vertices()
        .values()
        .map(|v| v.position.x)
        .fold(f64::INFINITY, f64::min)
}

/// A move bakes the translation into every box at every depth.
fn move_bakes_transforms_body() {
    let (mut doc, top) = deep_document();
    let before: Vec<f64> = doc
        .leaf_objects_under(top)
        .into_iter()
        .map(|o| min_x(&doc, o))
        .collect();
    doc.transform_group(
        group_of(top),
        &Transform::translation(Vec3::new(5.0, 0.0, 0.0)),
    )
    .unwrap();
    let after: Vec<f64> = doc
        .leaf_objects_under(top)
        .into_iter()
        .map(|o| min_x(&doc, o))
        .collect();
    assert_eq!(before.len(), DEPTH);
    assert_eq!(after.len(), DEPTH);
    for (b, a) in before.iter().zip(&after) {
        assert!((a - b - 5.0).abs() < 1e-9, "box moved {} not 5", a - b);
    }
    // And back, through undo and redo.
    doc.undo().unwrap();
    assert!((min_x(&doc, doc.leaf_objects_under(top)[DEPTH - 1]) - before[DEPTH - 1]).abs() < 1e-9);
    doc.redo().unwrap();
    assert!((min_x(&doc, doc.leaf_objects_under(top)[DEPTH - 1]) - after[DEPTH - 1]).abs() < 1e-9);
}

fn delete_body() {
    let (mut doc, top) = deep_document();
    doc.delete_node(top).unwrap();
    assert!(doc.visible_object_ids().is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.visible_object_ids().len(), DEPTH);
}

fn hide_body() {
    let (mut doc, top) = deep_document();
    doc.set_node_user_hidden(top, true);
    assert!(doc.node_effectively_hidden(top));
    doc.set_node_user_hidden(top, false);
    assert!(!doc.node_effectively_hidden(top));
}

fn ungroup_body() {
    let (mut doc, top) = deep_document();
    doc.ungroup(group_of(top)).unwrap();
    assert_eq!(doc.visible_object_ids().len(), DEPTH);
}

fn linked_copy_body() {
    let (mut doc, top) = deep_document();
    let (copy, _) = doc
        .duplicate_node(
            top,
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Linked,
        )
        .unwrap();
    // The set is now one definition placed twice; the boxes live in it.
    assert_eq!(doc.instance_ids().len(), 2);
    assert!(matches!(copy, NodeId::Instance(_)));
}

/// Make Component, place a second copy, Make Unique on it, explode both.
fn component_body() {
    let (mut doc, top) = deep_document();
    let (_, inst, _) = doc.make_component(&[top]).unwrap();
    let (copy, _) = doc
        .duplicate_node(
            NodeId::Instance(inst),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Linked,
        )
        .unwrap();
    let NodeId::Instance(copy) = copy else {
        unreachable!()
    };
    doc.make_unique(copy).unwrap();
    let (made, _) = doc.explode_instance(copy).unwrap();
    assert_eq!(made.len(), DEPTH);
    let (made, _) = doc.explode_instance(inst).unwrap();
    assert_eq!(made.len(), DEPTH);
}

#[test]
fn move_bakes_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}move_bakes_deep_tree_on_small_stack"),
        move_bakes_transforms_body,
    );
}
#[test]
fn delete_deep_tree_on_small_stack() {
    on_small_stack(&format!("{P}delete_deep_tree_on_small_stack"), delete_body);
}
#[test]
fn hide_deep_tree_on_small_stack() {
    on_small_stack(&format!("{P}hide_deep_tree_on_small_stack"), hide_body);
}
#[test]
fn ungroup_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}ungroup_deep_tree_on_small_stack"),
        ungroup_body,
    );
}
#[test]
fn linked_copy_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}linked_copy_deep_tree_on_small_stack"),
        linked_copy_body,
    );
}
#[test]
fn component_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}component_deep_tree_on_small_stack"),
        component_body,
    );
}

// ---- Leaf order, locks and newer data, library round trip.

/// `leaf_objects_under` lists leaves pre-order with members in order, and
/// a copy lists its leaves in the same order. The deep chain has one
/// child group per level, so only a tree with several children per
/// group pins the order.
#[test]
fn leaf_order_is_preorder_with_members_in_order() {
    let mesh = |i: usize| ImportNode::Mesh(box_recipe_at(&format!("b{i}"), 10.0 * i as f64));
    let group = |name: &str, children: Vec<ImportNode>| ImportNode::Group {
        name: name.into(),
        children,
        tags: Vec::new(),
        hidden: false,
        key: None,
        locked: false,
    };
    let tree = group(
        "top",
        vec![
            mesh(0),
            group("a", vec![mesh(1), mesh(2), group("a1", vec![mesh(3)])]),
            mesh(4),
            group("b", vec![mesh(5), mesh(6)]),
        ],
    );
    let mut doc = Document::new();
    doc.ingest(scene(vec![tree]), vec![]).unwrap();
    let top = NodeId::Group(
        doc.group_ids()
            .into_iter()
            .find(|g| doc.node_parent(NodeId::Group(*g)).is_none())
            .unwrap(),
    );
    let xs = |doc: &Document, node: NodeId| -> Vec<f64> {
        doc.leaf_objects_under(node)
            .into_iter()
            .map(|o| min_x(doc, o).round())
            .collect()
    };
    let want: Vec<f64> = (0..7).map(|i| 10.0 * i as f64).collect();
    assert_eq!(xs(&doc, top), want);
    let (copy, _) = doc
        .duplicate_node(
            top,
            &Transform::translation(Vec3::new(100.0, 0.0, 0.0)),
            LinkPolicy::Independent,
        )
        .unwrap();
    let shifted: Vec<f64> = want.iter().map(|x| x + 100.0).collect();
    assert_eq!(xs(&doc, copy), shifted);
}

/// The chain's leaves top to bottom, and each one's parent group.
fn leaves_and_groups(doc: &Document, top: NodeId) -> (Vec<kernel::ObjectId>, Vec<NodeId>) {
    let leaves = doc.leaf_objects_under(top);
    let groups = leaves
        .iter()
        .map(|&o| NodeId::Group(doc.node_parent(NodeId::Object(o)).unwrap()))
        .collect();
    (leaves, groups)
}

/// A lock on the top or a middle group of a `depth`-level chain freezes
/// everything beneath it, and only that; `readonly` data from a newer Hew
/// on the deepest group freezes it and its box, beats a lock above it,
/// and does not stop a delete from above (the lock audit then climbs the
/// whole deleted chain).
fn locked_and_newer_body(depth: usize) {
    let (mut doc, top) = chain_document(depth);
    let (leaves, groups) = leaves_and_groups(&doc, top);
    let (first, last) = (NodeId::Object(leaves[0]), NodeId::Object(leaves[depth - 1]));
    let mid = groups[depth / 2];

    doc.set_nodes_locked(&[top], true).unwrap();
    assert_eq!(doc.node_frozen(last), Some(top));
    assert_eq!(doc.node_frozen_reason(last), Some(FreezeReason::Lock));
    assert!(matches!(
        doc.transform_object(leaves[depth - 1], &ff::shift(1.0)),
        Err(DocumentError::LockedNode { node, .. }) if node == top
    ));
    doc.set_nodes_locked(&[top], false).unwrap();

    doc.set_nodes_locked(&[mid], true).unwrap();
    assert_eq!(doc.node_frozen(last), Some(mid));
    assert_eq!(doc.node_frozen(first), None);
    assert_eq!(doc.frozen_by_container(mid), None);
    assert!(matches!(
        doc.delete_node(top),
        Err(DocumentError::LockedNode { node, .. }) if node == mid
    ));
    doc.set_nodes_locked(&[mid], false).unwrap();

    // Newer data on the deepest group, through a saved file.
    let deepest = groups[depth - 1];
    let NodeId::Group(dg) = deepest else {
        unreachable!()
    };
    let (top_sid, deep_sid, last_sid) = (
        ff::sid(&doc, EntityRef::Group(group_of(top))),
        ff::sid(&doc, EntityRef::Group(dg)),
        ff::sid(&doc, EntityRef::Object(leaves[depth - 1])),
    );
    let kit = Kit::from_saved(&doc.save());
    let gi = kit.index_of("groups", deep_sid);
    let bytes = kit
        .feature(Feature::new("future-ro", "readonly", &["groups.future_ro"]))
        .entry_key("groups", gi, "future_ro", "1")
        .finish();
    let mut doc = Document::load(&bytes).unwrap();
    let (top, deepest, last) = (
        ff::node_by_sid(&doc, top_sid),
        ff::node_by_sid(&doc, deep_sid),
        ff::node_by_sid(&doc, last_sid),
    );
    assert!(matches!(
        doc.node_frozen_reason(last),
        Some(FreezeReason::Newer { .. })
    ));
    assert_eq!(doc.node_frozen(last), Some(deepest));
    assert_eq!(doc.node_frozen_by_lock(last), None);
    assert_eq!(doc.node_frozen(top), None);
    doc.set_nodes_locked(&[top], true).unwrap();
    assert_eq!(doc.node_frozen(top), Some(top));
    assert_eq!(
        doc.node_frozen(last),
        Some(deepest),
        "newer beats the lock above"
    );
    assert_eq!(doc.node_frozen_by_lock(last), Some(top));
    doc.set_nodes_locked(&[top], false).unwrap();
    doc.delete_node(top).unwrap();
    assert!(doc.visible_object_ids().is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.visible_object_ids().len(), depth);
}

#[test]
fn locked_and_newer_chain() {
    locked_and_newer_body(6);
}
#[test]
fn locked_and_newer_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}locked_and_newer_deep_tree_on_small_stack"),
        || locked_and_newer_body(DEPTH),
    );
}

/// A stand-in for the API layer's SHA-256: any fixed function of the bytes.
fn digest(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (i, &b) in bytes.iter().enumerate() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        out[i % 32] ^= (h >> 24) as u8;
    }
    out
}

fn insert_options() -> InsertOptions {
    InsertOptions {
        pose: Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
        provenance: None,
        origin: None,
        drawing: DrawingInsert::Skip,
        hidden_objects: Default::default(),
    }
}

/// The chain goes to the library and back: extracted as a group and as a
/// component, inserted, the definition printed, its members moved, and
/// Make Unique on a second placement undone. Counts, prints and the saved
/// document come back the same.
fn library_round_trip_body(depth: usize) {
    let (mut doc, top) = chain_document(depth);
    let before = doc.save();

    let item = doc.extract_item(&[top], false).unwrap();
    assert_eq!(item.visible_object_ids().len(), depth);
    assert_eq!(item.group_ids().len(), depth);
    let (report, _) = doc.insert_document(&item, &insert_options()).unwrap();
    assert_eq!(report.roots.len(), 1);
    assert_eq!(doc.leaf_objects_under(report.roots[0]).len(), depth);
    assert_eq!(doc.visible_object_ids().len(), 2 * depth);
    doc.undo().unwrap();
    assert_eq!(doc.save(), before, "undo of the insert gives the same file");

    // As a component: the definition's print is the same in the item.
    let (cdef, cinst, _) = doc.make_component(&[top]).unwrap();
    let print = doc.content_print(cdef, digest).unwrap();
    let wrapped = doc.extract_item(&[NodeId::Instance(cinst)], false).unwrap();
    let wdefs = wrapped.component_ids();
    assert_eq!(wdefs.len(), 1);
    assert_eq!(wrapped.content_print(wdefs[0], digest).unwrap(), print);
    let (report, _) = doc.insert_document(&wrapped, &insert_options()).unwrap();
    assert_eq!(report.definitions_added, 1);
    let NodeId::Instance(inst) = report.roots[0] else {
        panic!("a wrapped item inserts as a placement")
    };
    let def = doc.instance_def(inst).unwrap();
    assert_eq!(doc.content_print(def, digest).unwrap(), print);

    // The definition's member leaves, moved and moved back.
    let members = doc.def_member_nodes(def).unwrap();
    doc.transform_def_members(
        def,
        &members,
        &Transform::translation(Vec3::new(2.0, 0.0, 0.0)),
    )
    .unwrap();
    assert_ne!(doc.content_print(def, digest).unwrap(), print);
    doc.undo().unwrap();
    assert_eq!(doc.content_print(def, digest).unwrap(), print);

    // Make Unique on a second placement, undone and redone.
    let (copy, _) = doc
        .duplicate_node(
            NodeId::Instance(inst),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Linked,
        )
        .unwrap();
    let NodeId::Instance(copy) = copy else {
        unreachable!()
    };
    let (own, _) = doc.make_unique(copy).unwrap();
    assert_ne!(own, def);
    assert_eq!(doc.content_print(own, digest).unwrap(), print);
    assert_eq!(doc.component_ids().len(), 3);
    doc.undo().unwrap();
    assert_eq!(doc.instance_def(copy), Some(def));
    assert_eq!(doc.component_ids().len(), 2);
    doc.redo().unwrap();
    assert_eq!(doc.instance_def(copy), Some(own));
    assert_eq!(doc.content_print(own, digest).unwrap(), print);
    assert_eq!(doc.content_print(def, digest).unwrap(), print);
}

#[test]
fn library_round_trip_chain() {
    library_round_trip_body(6);
}
#[test]
fn library_round_trip_deep_tree_on_small_stack() {
    on_small_stack(
        &format!("{P}library_round_trip_deep_tree_on_small_stack"),
        || library_round_trip_body(DEPTH),
    );
}
