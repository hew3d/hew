//! Untangling of world-side group membership cycles at `Document::load`.
//!
//! Maintainer-approved behavior (pass 6 of load, before pass 6b): every group
//! that lies on a membership cycle (two-group, three-group, and a group that
//! lists itself) is taken OUT of the member list that closes the cycle and
//! becomes a TOP-LEVEL node. Its other members stay with it. Nothing is
//! deleted and no geometry moves. The result is deterministic: the same file
//! gives the same document on every load, in every process.
//!
//! Public, session-only (never saved) signature the oracle is written against:
//!
//! ```text
//! impl Document { pub fn groups_untangled_on_load(&self) -> usize }
//! ```
//!
//! COUNT RULE (the minimal reading, one removal per cycle). Walk the groups
//! in file (dense index) order, each member list in file order, as a depth
//! first search. The edge that first points at a group that is on the current
//! search path is the cycle's CLOSING edge `u -> v`. The closing edge is cut:
//! `v` is removed from `u`'s member list and `v` becomes top-level. The moved
//! group is `v` (the target of the closing edge); `u` and every other group on
//! the cycle stay inside `v`'s chain. The count is the number of cut edges =
//! the number of groups moved to the top level:
//! self-listing 1, two-group 1, three-group 1, acyclic 0.
//! The reading "every group on the cycle leaves" would give 2 and 3 and would
//! tear the cycle into separate top-level groups; it is not what "its other
//! members stay with it" says, so it is NOT used. Which group is `v` depends
//! on dense index order and is deliberately not asserted by name: the spec
//! asserts the shape (exactly one top-level group, nothing lists it, every
//! node reachable exactly once) and byte-identical determinism instead.
//!
//! Fixtures are the ones of `parent_cycle_specs.rs` (repository writer plus a
//! manifest edit), re-built here: plain, two, three, self. The walk oracle of
//! `parent_cycle_specs.rs` is copied (not imported) and must still pass on
//! the loaded, untangled document; each (operation, fixture) runs in a child
//! process under `ulimit -v` 3 GB and 15 s. Run the whole file under
//! `systemd-run --user --scope -p MemoryMax=16G -p MemorySwapMax=0 --quiet
//! timeout 300 cargo test -p kernel --test all untangle_specs::`.
//!
//! Guards-still-needed tests (`guard_*`) build the same cycles IN MEMORY on an
//! acyclic loaded document through a test-support hook, because a loaded file
//! can no longer cycle. They are compiled only with
//! `--cfg untangle_guard_hook` until the implementation adds
//! `Document::set_group_links_for_test(group, parent, members)` (a
//! `#[doc(hidden)]` test-support setter, like `set_edge_soft_for_test`);
//! the implementer then deletes the two `cfg(untangle_guard_hook)` lines.
//!
//! World-side DOUBLE membership is pinned by `double_membership_specs.rs`.

#![allow(unexpected_cfgs)]

use crate::common::format_scan::{read_zip, write_zip};
use kernel::{
    DefRecipe, Document, DocumentError, GroupId, ImportNode, ImportScene, LinkPolicy, MeshRecipe,
    NodeId, Point3, Transform, Vec3,
};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const KINDS: [&str; 4] = ["plain", "two", "three", "self"];
const KIND_ENV: &str = "HEW_UNTANGLE_KIND";
const WALL: Duration = Duration::from_secs(15);

// ---------------------------------------------------------------- fixtures

fn box_recipe(name: &str) -> MeshRecipe {
    let (a, b) = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0));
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

fn group(name: &str, children: Vec<ImportNode>) -> ImportNode {
    ImportNode::Group {
        name: name.into(),
        children,
        tags: Vec::new(),
        hidden: false,
        key: None,
        locked: false,
    }
}

/// A chain of `n` groups; the innermost holds the box. Plus one free box.
fn chain_bytes(n: usize) -> Vec<u8> {
    let mut node = group("g0", vec![ImportNode::Mesh(box_recipe("b"))]);
    for i in 1..n {
        node = group(&format!("g{i}"), vec![node]);
    }
    let scene = ImportScene {
        materials: vec![],
        defs: Vec::<DefRecipe>::new(),
        roots: vec![node, ImportNode::Mesh(box_recipe("free"))],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).unwrap();
    doc.save()
}

/// Rewrites the manifest: the innermost group (the one whose members hold
/// an object) additionally lists `target_of(chain)` (the outermost group
/// of the chain, or itself for the self-listing case).
fn with_cycle(bytes: &[u8], chain: usize, self_listing: bool) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    let groups = v["groups"].as_array_mut().unwrap();
    assert_eq!(groups.len(), chain, "manifest groups: {groups:?}");
    let has = |g: &serde_json::Value, kind: &str| {
        g["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == kind)
    };
    let inner = groups
        .iter()
        .position(|g| has(g, "object"))
        .expect("inner group");
    // The outermost group is the one no other group lists.
    let listed: Vec<u64> = groups
        .iter()
        .flat_map(|g| g["members"].as_array().unwrap().clone())
        .filter(|m| m["kind"] == "group")
        .map(|m| m["id"].as_u64().unwrap())
        .collect();
    let outer = groups
        .iter()
        .position(|g| !listed.contains(&g["id"].as_u64().unwrap()))
        .expect("outer group");
    let target = if self_listing { inner } else { outer };
    let target_id = groups[target]["id"].clone();
    groups[inner]["members"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"kind": "group", "id": target_id}));
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
}

fn fixture_bytes(kind: &str) -> Vec<u8> {
    match kind {
        "plain" => chain_bytes(2),
        "two" => with_cycle(&chain_bytes(2), 2, false),
        "three" => with_cycle(&chain_bytes(3), 3, false),
        "self" => with_cycle(&chain_bytes(1), 1, true),
        k if MULTI.iter().any(|(n, _, _)| *n == k) => {
            let (_, _, edges) = MULTI.iter().find(|(n, _, _)| *n == k).unwrap();
            link_groups(&multi_base(k), edges)
        }
        other => panic!("unknown fixture {other}"),
    }
}

/// The loaded document, its groups and the free object.
struct Cyc {
    kind: String,
    doc: Document,
    groups: Vec<GroupId>,
    nodes: Vec<NodeId>,
}

fn load(kind: &str) -> Cyc {
    if let Some(n) = kind.strip_prefix("guard_") {
        return guard_cyc(n);
    }
    let doc = Document::load(&fixture_bytes(kind))
        .unwrap_or_else(|e| panic!("load must accept the {kind} fixture: {e:?}"));
    let groups = doc.group_ids();
    let mut nodes: Vec<NodeId> = groups.iter().map(|g| NodeId::Group(*g)).collect();
    nodes.extend(doc.visible_object_ids().into_iter().map(NodeId::Object));
    Cyc {
        kind: kind.to_string(),
        doc,
        groups,
        nodes,
    }
}

fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

// ----------------------------------------------------------------- harness

/// Runs `body` for every fixture, each in a bounded child process.
fn each_fixture(test: &str, body: fn(&mut Cyc)) {
    each_fixture_of(&KINDS, test, body)
}

fn each_fixture_of(kinds: &[&str], test: &str, body: fn(&mut Cyc)) {
    if let Ok(kind) = std::env::var(KIND_ENV) {
        let mut c = load(&kind);
        body(&mut c);
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let mut failures = Vec::new();
    for &kind in kinds {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("ulimit -v 3000000; exec \"$0\" \"$@\"")
            .arg(&exe)
            .args([test, "--exact", "--nocapture", "--test-threads=1"])
            .env(KIND_ENV, kind)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let t_out = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = so.read_to_string(&mut s);
            s
        });
        let t_err = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            s
        });
        let start = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break Some(s);
            }
            if start.elapsed() > WALL {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        let (out, err) = (t_out.join().unwrap(), t_err.join().unwrap());
        let tail = |s: &str| {
            let l: Vec<&str> = s.lines().rev().take(6).collect();
            l.into_iter().rev().collect::<Vec<_>>().join(" | ")
        };
        match status {
            None => failures.push(format!("[{kind}] TIMEOUT after {WALL:?} (hang)")),
            Some(s) if !s.success() => failures.push(format!(
                "[{kind}] child died: {s}; {} {}",
                tail(&err),
                tail(&out)
            )),
            Some(_) if !out.contains("running 1 test") || !out.contains("1 passed") => {
                failures.push(format!("[{kind}] child ran no test: {}", tail(&out)))
            }
            Some(_) => {}
        }
    }
    assert!(failures.is_empty(), "{test}:\n{}", failures.join("\n"));
}

/// After an edit: undo, redo, undo, save, reload. Results are ignored
/// except that a reload of our own save must load.
fn settle(c: &mut Cyc) {
    let _ = c.doc.undo();
    let _ = c.doc.redo();
    let _ = c.doc.undo();
    let bytes = c.doc.save();
    Document::load(&bytes).expect("a saved cyclic document reloads");
}

macro_rules! spec {
    ($name:ident, $body:expr) => {
        #[test]
        fn $name() {
            each_fixture(concat!("untangle_specs::", stringify!($name)), $body);
        }
    };
}

// ------------------------------------------------------------------ queries

spec!(load_accepts_and_basic_queries, |c| {
    assert!(!c.groups.is_empty());
    for &n in &c.nodes {
        let _ = c.doc.node_parent(n);
        let _ = c.doc.node_is_live(n);
    }
    for &g in &c.groups {
        let _ = c.doc.group_members(g);
        let _ = c.doc.group_name(g);
    }
    let _ = c.doc.top_level_nodes();
    let _ = c.doc.visible_object_ids();
    let _ = c.doc.instance_ids();
    let _ = c.doc.component_ids();
});

spec!(select_leaf_walks, |c| {
    for &n in &c.nodes {
        let _ = c.doc.leaf_objects_under(n);
        let _ = c.doc.leaf_instances_under(n);
    }
});

spec!(freeze_queries, |c| {
    for &n in &c.nodes {
        let _ = c.doc.node_frozen(n);
        let _ = c.doc.node_frozen_reason(n);
        let _ = c.doc.node_frozen_by_lock(n);
        let _ = c.doc.frozen_by_container(n);
        let _ = c.doc.node_locked(n);
    }
});

spec!(freeze_queries_with_a_lock_set, |c| {
    // Lock the free object's sibling state through the API where it is
    // allowed; the freeze climbs then have something to find.
    for &g in &c.groups {
        let _ = c.doc.node_frozen(NodeId::Group(g));
        let _ = c.doc.node_frozen_by_lock(NodeId::Group(g));
    }
    let _ = c.doc.set_nodes_locked(&c.nodes.clone(), true);
    for &n in &c.nodes {
        let _ = c.doc.node_frozen(n);
        let _ = c.doc.node_frozen_reason(n);
        let _ = c.doc.node_frozen_by_lock(n);
        let _ = c.doc.frozen_by_container(n);
    }
    settle(c);
});

spec!(world_bounds_queries, |c| {
    for &n in &c.nodes {
        let _ = c.doc.world_bounds(&[n]);
    }
    let all = c.nodes.clone();
    let _ = c.doc.world_bounds(&all);
});

spec!(hidden_and_tag_queries, |c| {
    for &n in &c.nodes {
        let _ = c.doc.node_effectively_hidden(n);
        let _ = c.doc.node_user_hidden(n);
        let _ = c.doc.node_tags(n);
    }
    let _ = c.doc.user_hidden_nodes();
    let _ = c.doc.tag_hidden(&["t".to_string()]);
});

spec!(extract_item_queries, |c| {
    let nodes = c.nodes.clone();
    for &n in &nodes {
        let _ = c.doc.extract_item(&[n], false);
        let _ = c.doc.extract_clipboard_item(&[n], "origin");
        let _ = c.doc.extract_placement(&[n]);
    }
    let _ = c.doc.extract_item(&nodes, false);
});

spec!(save_and_reload, |c| {
    let b = c.doc.save();
    let back = Document::load(&b).expect("reload");
    assert_eq!(back.group_ids().len(), c.groups.len());
    let _ = back.top_level_nodes();
});

// -------------------------------------------------------------------- edits

spec!(move_transform, |c| {
    for &g in &c.groups.clone() {
        let _ = c.doc.transform_group(g, &shift(1.0));
        settle(c);
    }
    let nodes = c.nodes.clone();
    let _ = c.doc.transform_selection(&nodes, &[], &shift(2.0));
    settle(c);
    let _ = c
        .doc
        .transform_mixed_selection(&nodes, &[], &[], &shift(3.0));
    settle(c);
});

spec!(copy_duplicate, |c| {
    for &n in &c.nodes.clone() {
        let _ = c
            .doc
            .duplicate_node(n, &shift(5.0), LinkPolicy::Independent);
        settle(c);
    }
});

spec!(linked_copy, |c| {
    for &n in &c.nodes.clone() {
        let _ = c.doc.duplicate_node(n, &shift(5.0), LinkPolicy::Linked);
        settle(c);
    }
});

spec!(array_copy, |c| {
    let n = std::num::NonZeroU32::new(2).unwrap();
    let nodes = c.nodes.clone();
    let _ = c
        .doc
        .duplicate_nodes_array(&nodes, &shift(4.0), n, LinkPolicy::Independent);
    settle(c);
    let _ = c
        .doc
        .duplicate_nodes_array(&nodes, &shift(4.0), n, LinkPolicy::Linked);
    settle(c);
});

spec!(delete, |c| {
    for &n in &c.nodes.clone() {
        let _ = c.doc.delete_node(n);
        settle(c);
    }
    let nodes = c.nodes.clone();
    let _ = c.doc.delete_selection(&nodes, &[], &[]);
    settle(c);
});

spec!(hide_unhide, |c| {
    for &n in &c.nodes.clone() {
        c.doc.set_node_user_hidden(n, true);
        let _ = c.doc.node_effectively_hidden(n);
        let _ = c.doc.visible_object_ids();
        c.doc.set_node_user_hidden(n, false);
        let _ = c.doc.node_effectively_hidden(n);
    }
    settle(c);
});

spec!(lock_unlock, |c| {
    for &n in &c.nodes.clone() {
        let _ = c.doc.set_nodes_locked(&[n], true);
        let _ = c.doc.node_frozen(n);
        settle(c);
        let _ = c.doc.set_nodes_locked(&[n], false);
        settle(c);
    }
    let _ = c.doc.unlock_all();
    settle(c);
});

spec!(ungroup, |c| {
    for &g in &c.groups.clone() {
        let _ = c.doc.ungroup(g);
        settle(c);
    }
});

spec!(group_nodes, |c| {
    let nodes = c.nodes.clone();
    let _ = c.doc.group_nodes(&nodes);
    settle(c);
});

spec!(reparent, |c| {
    let groups = c.groups.clone();
    let nodes = c.nodes.clone();
    for &n in &nodes {
        let _ = c.doc.reparent_nodes(&[n], None);
        settle(c);
        for &g in &groups {
            let _ = c.doc.reparent_nodes(&[n], Some(g));
            settle(c);
        }
    }
});

spec!(make_component_and_instance_ops, |c| {
    for &n in &c.nodes.clone() {
        if let Ok((_def, inst, _)) = c.doc.make_component(&[n]) {
            let copy =
                c.doc
                    .duplicate_node(NodeId::Instance(inst), &shift(5.0), LinkPolicy::Linked);
            if let Ok((NodeId::Instance(ci), _)) = copy {
                let _ = c.doc.make_unique(ci);
                let _ = c.doc.explode_instance(ci);
            }
            let _ = c.doc.explode_instance(inst);
        }
        settle(c);
    }
});

spec!(library_insert_after_extract, |c| {
    let nodes = c.nodes.clone();
    for &n in &nodes {
        if let Ok(item) = c.doc.extract_item(&[n], false) {
            let opts = kernel::InsertOptions {
                pose: shift(7.0),
                provenance: None,
                origin: None,
                drawing: kernel::DrawingInsert::Skip,
                hidden_objects: Default::default(),
            };
            let _ = c.doc.insert_document(&item, &opts);
            settle(c);
        }
    }
});

spec!(flip_and_rename_and_tag, |c| {
    let nodes = c.nodes.clone();
    let _ = c.doc.flip_nodes(
        &nodes,
        &[],
        Vec3::new(1.0, 0.0, 0.0),
        kernel::FlipAbout::Center,
    );
    settle(c);
    for &n in &nodes {
        let _ = c.doc.set_node_name(n, Some("renamed".into()));
        settle(c);
        let _ = c.doc.add_node_tag(n, vec!["t".to_string()]);
        let _ = c.doc.node_tags(n);
        settle(c);
    }
});

spec!(group_session, |c| {
    for &g in &c.groups.clone() {
        let _ = c.doc.open_group_session(g);
        let _ = c.doc.top_level_nodes();
        let _ = c.doc.close_group_session();
        settle(c);
    }
});

/// Guards the harness itself: an error answer is a pass, not a failure.
#[test]
fn harness_accepts_error_answers() {
    let _: Result<(), DocumentError> = Err(DocumentError::EmptySelection);
}

// ================================================== untangle: the new oracle

/// Expected number of groups moved to the top level, by fixture.
fn expected_count(kind: &str) -> usize {
    match kind {
        "plain" => 0,
        "two" | "three" | "self" => 1,
        other => panic!("no count for {other}"),
    }
}

fn chain_len(kind: &str) -> usize {
    match kind {
        "plain" | "two" => 2,
        "three" => 3,
        "self" => 1,
        other => panic!("no chain for {other}"),
    }
}

fn all_nodes(doc: &Document) -> Vec<NodeId> {
    let mut v: Vec<NodeId> = doc.group_ids().into_iter().map(NodeId::Group).collect();
    v.extend(doc.visible_object_ids().into_iter().map(NodeId::Object));
    v.extend(doc.instance_ids().into_iter().map(NodeId::Instance));
    v
}

fn bounds_key(doc: &Document) -> Vec<String> {
    let mut v: Vec<String> = doc
        .visible_object_ids()
        .into_iter()
        .map(|o| format!("{:?}", doc.world_bounds(&[NodeId::Object(o)])))
        .collect();
    v.sort();
    v
}

/// Own bounded walk (never recurses into a node twice): every node is seen
/// exactly once from the top-level set, and parents/members agree.
fn assert_forest(doc: &Document) {
    let nodes = all_nodes(doc);
    let mut seen: Vec<NodeId> = Vec::new();
    let mut stack = doc.top_level_nodes();
    for n in &stack {
        assert_eq!(
            doc.node_parent(*n),
            None,
            "top-level node {n:?} has a parent"
        );
    }
    while let Some(n) = stack.pop() {
        assert!(!seen.contains(&n), "{n:?} reached twice from the top level");
        assert!(seen.len() <= nodes.len() + 1, "walk is not terminating");
        seen.push(n);
        if let NodeId::Group(g) = n {
            for m in doc.group_members(g).expect("live group") {
                assert_eq!(
                    doc.node_parent(m),
                    Some(g),
                    "{m:?} listed by {g:?} but parent differs"
                );
                stack.push(m);
            }
        }
    }
    let mut a = seen.clone();
    let mut b = nodes.clone();
    a.sort_by_key(|n| format!("{n:?}"));
    b.sort_by_key(|n| format!("{n:?}"));
    assert_eq!(
        a, b,
        "every node must be reachable from the top level exactly once"
    );
}

fn top_level_groups(doc: &Document) -> Vec<GroupId> {
    doc.top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Group(g) => Some(g),
            _ => None,
        })
        .collect()
}

spec!(untangle_loads_with_expected_count_and_shape, |c| {
    let kind = c.kind.clone();
    assert_eq!(
        c.doc.groups_untangled_on_load(),
        expected_count(&kind),
        "[{kind}] groups moved to the top level"
    );
    assert_eq!(
        c.groups.len(),
        chain_len(&kind),
        "[{kind}] no group deleted or added"
    );
    assert_eq!(
        c.doc.visible_object_ids().len(),
        2,
        "[{kind}] objects unchanged"
    );
    assert!(c.doc.instance_ids().is_empty());
    assert_forest(&c.doc);
    // One chain, one top-level group, and nothing lists it.
    let tops = top_level_groups(&c.doc);
    assert_eq!(
        tops.len(),
        1,
        "[{kind}] exactly one top-level group: {tops:?}"
    );
    let moved = tops[0];
    assert_eq!(c.doc.node_parent(NodeId::Group(moved)), None);
    assert!(c.doc.top_level_nodes().contains(&NodeId::Group(moved)));
    for &g in &c.groups {
        assert!(
            !c.doc
                .group_members(g)
                .unwrap()
                .contains(&NodeId::Group(moved)),
            "[{kind}] a group still lists the moved group"
        );
    }
    // Its other members stay with it: the chain is intact beneath it and the
    // object still sits in the innermost group.
    let under: usize = c.groups.iter().filter(|&&g| g != moved).count();
    assert_eq!(under, chain_len(&kind) - 1);
    let reach = c.doc.leaf_objects_under(NodeId::Group(moved));
    assert_eq!(
        reach.len(),
        1,
        "[{kind}] the grouped box stays under the moved group"
    );
    // Transforms and bounds unchanged against the plain chain of equal size.
    let plain = Document::load(&chain_bytes(chain_len(&kind))).unwrap();
    assert_eq!(
        bounds_key(&c.doc),
        bounds_key(&plain),
        "[{kind}] bounds changed"
    );
    if kind == "plain" {
        // Control: identical to a plain load, structure and bytes.
        assert_eq!(c.doc.save(), plain.save());
    }
});

spec!(untangle_does_not_mark_the_document_dirty, |c| {
    // The app's dirty signal is the undo history (history_generation moves
    // on every recorded action); a load that untangles must leave it where a
    // plain load leaves it, with nothing to undo.
    let kind = c.kind.clone();
    let plain = Document::load(&chain_bytes(chain_len(&kind))).unwrap();
    assert_eq!(
        c.doc.history_generation(),
        plain.history_generation(),
        "[{kind}] generation"
    );
    assert_eq!(
        c.doc.history_generation(),
        0,
        "[{kind}] fresh load starts at generation 0"
    );
    assert!(!c.doc.can_undo(), "[{kind}] undo stack must be empty");
    assert!(!c.doc.can_redo());
    assert_eq!(c.doc.undo_depth(), 0);
    let hash = c.doc.state_hash();
    let tops = c.doc.top_level_nodes();
    assert!(
        c.doc.undo().is_err(),
        "[{kind}] undo must answer 'nothing to undo'"
    );
    assert_eq!(c.doc.state_hash(), hash, "[{kind}] undo changed state");
    assert_eq!(c.doc.top_level_nodes(), tops);
    assert_eq!(
        c.doc.history_generation(),
        0,
        "[{kind}] a refused undo is still no edit"
    );
    assert!(c.doc.redo().is_err());
    assert_eq!(c.doc.state_hash(), hash);
});

spec!(untangle_then_save_reload_is_clean_and_byte_stable, |c| {
    let kind = c.kind.clone();
    let b1 = c.doc.save();
    let back = Document::load(&b1).expect("the untangled save reloads");
    assert_eq!(
        back.groups_untangled_on_load(),
        0,
        "[{kind}] nothing left to untangle"
    );
    assert_forest(&back);
    assert_eq!(
        back.save(),
        b1,
        "[{kind}] second save must be byte-identical"
    );
    assert_eq!(back.group_ids().len(), chain_len(&kind));
});

spec!(untangle_structural_audit_passes_right_after_load, |c| {
    // debug_validate (the debug structural audit, including the tree check)
    // runs at the end of every document edit and panics on a violation; with
    // no tolerance flag for loaded cycles it must hold on the first edit.
    let kind = c.kind.clone();
    let free = c
        .doc
        .visible_object_ids()
        .into_iter()
        .map(NodeId::Object)
        .find(|n| c.doc.node_parent(*n).is_none())
        .expect("free object");
    c.doc
        .set_node_name(free, Some(format!("audit {kind}")))
        .expect("an ordinary edit succeeds on the untangled document");
    assert_forest(&c.doc);
});

fn hash_bytes(b: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(b);
    h.finish()
}

/// Probe for the cross-process determinism test: does nothing unless the
/// parent set the env var; then loads twice, requires equal saves, prints it.
#[test]
fn untangle_hash_probe() {
    let Ok(kind) = std::env::var("HEW_UNTANGLE_PROBE") else {
        return;
    };
    let a = Document::load(&fixture_bytes(&kind)).unwrap().save();
    let b = Document::load(&fixture_bytes(&kind)).unwrap().save();
    assert_eq!(a, b, "two loads in one process must save identical bytes");
    println!("SAVEHASH={:016x}", hash_bytes(&a));
}

fn probe_once(kind: &str) -> Result<String, String> {
    let exe = std::env::current_exe().unwrap();
    let child = Command::new("sh")
        .arg("-c")
        .arg("ulimit -v 3000000; exec \"$0\" \"$@\"")
        .arg(&exe)
        .args([
            "untangle_specs::untangle_hash_probe",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("HEW_UNTANGLE_PROBE", kind)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let pid = child.id();
    let waiter = std::thread::spawn(move || child.wait_with_output());
    while !waiter.is_finished() {
        if start.elapsed() > WALL {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            return Err("TIMEOUT".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let out = waiter.join().unwrap().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        return Err(format!(
            "child failed: {} {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    text.lines()
        .find_map(|l| l.split_once("SAVEHASH=").map(|(_, h)| h.trim().to_string()))
        .ok_or_else(|| format!("no hash printed: {text}"))
}

#[test]
fn untangle_is_deterministic_across_loads_and_processes() {
    if std::env::var("HEW_UNTANGLE_PROBE").is_ok() || std::env::var(KIND_ENV).is_ok() {
        return;
    }
    let mut failures = Vec::new();
    for kind in KINDS {
        match (probe_once(kind), probe_once(kind)) {
            (Ok(a), Ok(b)) if a == b => {}
            (Ok(a), Ok(b)) => failures.push(format!(
                "[{kind}] save hash differs across processes: {a} vs {b}"
            )),
            (a, b) => failures.push(format!("[{kind}] probe failed: {a:?} / {b:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ------------------------------------------ guards are still needed (hook)

/// A loaded acyclic chain of `n` groups, tangled in memory: the outermost
/// group gets the innermost as parent and the innermost lists it.
fn guard_cyc(n: &str) -> Cyc {
    let len = match n {
        "two" => 2,
        "three" => 3,
        "self" => 1,
        o => panic!("unknown guard fixture {o}"),
    };
    let mut doc = Document::load(&chain_bytes(len)).unwrap();
    let groups = doc.group_ids();
    let outer = *groups
        .iter()
        .find(|&&g| doc.node_parent(NodeId::Group(g)).is_none())
        .unwrap();
    let inner = *groups
        .iter()
        .find(|&&g| {
            doc.group_members(g)
                .unwrap()
                .iter()
                .any(|m| matches!(m, NodeId::Object(_)))
        })
        .unwrap();
    let mut members = doc.group_members(inner).unwrap();
    members.push(NodeId::Group(outer));
    doc.set_group_links_for_test(inner, doc.node_parent(NodeId::Group(inner)), members);
    let (p, m) = (Some(inner), doc.group_members(outer).unwrap());
    doc.set_group_links_for_test(outer, p, m);
    let mut nodes: Vec<NodeId> = groups.iter().map(|g| NodeId::Group(*g)).collect();
    nodes.extend(doc.visible_object_ids().into_iter().map(NodeId::Object));
    Cyc {
        kind: format!("guard_{n}"),
        doc,
        groups,
        nodes,
    }
}

/// The freeze climbs (`node_freeze`, `raw_node_freeze`), the hidden climb,
/// `world_bounds` and `collect_leaves` are private; these are their public
/// entry points. Each must return on an in-memory cycle (what the deleted
/// unit test freeze_walks_terminate_on_a_parent_cycle covered).
#[test]
fn guard_walks_terminate_on_an_in_memory_parent_cycle() {
    each_fixture_of(
        &["guard_two", "guard_three", "guard_self"],
        "untangle_specs::guard_walks_terminate_on_an_in_memory_parent_cycle",
        |c| {
            for &n in &c.nodes {
                let _ = c.doc.node_frozen(n);
                let _ = c.doc.node_frozen_reason(n);
                let _ = c.doc.node_frozen_by_lock(n);
                let _ = c.doc.frozen_by_container(n);
                let _ = c.doc.node_effectively_hidden(n);
                let _ = c.doc.world_bounds(&[n]);
                let _ = c.doc.leaf_objects_under(n);
                let _ = c.doc.leaf_instances_under(n);
            }
            let all = c.nodes.clone();
            let _ = c.doc.world_bounds(&all);
            let _ = c.doc.set_nodes_locked(&all, true);
            for &n in &c.nodes {
                let _ = c.doc.node_frozen(n);
            }
        },
    );
}

// ============================== several cycles, and cycles with rich contents

/// (fixture, expected groups moved, closing-style edges "from lists to").
/// Names are unique, so the manifest edit finds groups by name.
type Edge = (&'static str, &'static str);
const MULTI: [(&str, usize, &[Edge]); 4] = [
    // a self-listing group, plus a two-group loop
    ("sep_self_two", 2, &[("s", "s"), ("q", "p")]),
    // two separate two-group loops
    ("sep_two_two", 2, &[("q1", "p1"), ("q2", "p2")]),
    // a two-group loop with objects and ordinary child groups on each group
    ("rich_two", 1, &[("q", "p")]),
    // the same on a three-group loop
    ("rich_three", 1, &[("r", "p")]),
];
const MULTI_KINDS: [&str; 4] = ["sep_self_two", "sep_two_two", "rich_two", "rich_three"];

fn bx(n: &str) -> ImportNode {
    ImportNode::Mesh(box_recipe(n))
}

/// The acyclic file of a MULTI fixture (what the cycle edges are added to).
fn multi_base(kind: &str) -> Vec<u8> {
    let roots = match kind {
        "sep_self_two" => vec![
            group("s", vec![bx("os")]),
            group("p", vec![group("q", vec![bx("oq")])]),
        ],
        "sep_two_two" => vec![
            group("p1", vec![group("q1", vec![bx("o1")])]),
            group("p2", vec![group("q2", vec![bx("o2")])]),
        ],
        "rich_two" => vec![group(
            "p",
            vec![
                bx("op"),
                group("kp", vec![bx("okp")]),
                group(
                    "q",
                    vec![
                        bx("oq"),
                        group("kq", vec![bx("okq"), group("kq2", vec![bx("okq2")])]),
                    ],
                ),
            ],
        )],
        "rich_three" => vec![group(
            "p",
            vec![
                bx("op"),
                group("kp", vec![bx("okp")]),
                group(
                    "q",
                    vec![
                        bx("oq"),
                        group("kq", vec![bx("okq")]),
                        group("r", vec![bx("or"), group("kr", vec![bx("okr")])]),
                    ],
                ),
            ],
        )],
        other => panic!("unknown fixture {other}"),
    };
    let scene = ImportScene {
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
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).unwrap();
    doc.save()
}

/// Adds each (from, to): group `from` additionally lists group `to`.
fn link_groups(bytes: &[u8], edges: &[Edge]) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    let groups = v["groups"].as_array_mut().unwrap();
    let id_of = |groups: &Vec<serde_json::Value>, name: &str| {
        let g = groups
            .iter()
            .find(|g| g["name"] == name)
            .unwrap_or_else(|| panic!("no group named {name}"));
        g["id"].clone()
    };
    for (from, to) in edges {
        let to_id = id_of(groups, to);
        let g = groups.iter_mut().find(|g| g["name"] == *from).unwrap();
        g["members"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"kind": "group", "id": to_id}));
    }
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
}

/// Every group below `g` (not counting `g`), by a bounded walk.
fn groups_below(doc: &Document, g: GroupId, cap: usize) -> usize {
    let mut n = 0;
    let mut stack = doc.group_members(g).unwrap();
    while let Some(m) = stack.pop() {
        assert!(n <= cap, "walk is not terminating");
        if let NodeId::Group(h) = m {
            n += 1;
            stack.extend(doc.group_members(h).unwrap());
        }
    }
    n
}

fn multi_body(c: &mut Cyc) {
    let kind = c.kind.clone();
    let (_, count, _) = MULTI.iter().find(|(n, _, _)| *n == kind).unwrap();
    let base = Document::load(&multi_base(&kind)).unwrap();
    assert_eq!(
        c.doc.groups_untangled_on_load(),
        *count,
        "[{kind}] groups moved"
    );
    // Nothing deleted or added, nothing moved.
    assert_eq!(
        c.doc.group_ids().len(),
        base.group_ids().len(),
        "[{kind}] groups"
    );
    assert_eq!(
        c.doc.visible_object_ids().len(),
        base.visible_object_ids().len(),
        "[{kind}] objects"
    );
    assert_eq!(
        c.doc.instance_ids().len(),
        base.instance_ids().len(),
        "[{kind}] instances"
    );
    assert_eq!(
        bounds_key(&c.doc),
        bounds_key(&base),
        "[{kind}] bounds changed"
    );
    // Every node is reachable from the top level exactly once.
    assert_forest(&c.doc);
    // Each cut is its own top-level group, and nothing else is top-level
    // among the groups: one top-level group per cycle.
    let tops = top_level_groups(&c.doc);
    assert_eq!(
        tops.len(),
        *count,
        "[{kind}] one top-level group per cut: {tops:?}"
    );
    // The cut groups carry the rest of their loop (and every ordinary
    // child and object) inside them: together they hold all of it.
    let below: usize = tops.iter().map(|&g| groups_below(&c.doc, g, 64)).sum();
    assert_eq!(
        below + tops.len(),
        c.doc.group_ids().len(),
        "[{kind}] groups carried"
    );
    let leaves: usize = tops
        .iter()
        .map(|&g| c.doc.leaf_objects_under(NodeId::Group(g)).len())
        .sum();
    assert_eq!(
        leaves,
        c.doc.visible_object_ids().len(),
        "[{kind}] objects carried"
    );
    if kind.starts_with("rich") {
        // One cycle: one cut group holds every other group of the file.
        assert_eq!(
            groups_below(&c.doc, tops[0], 64),
            c.doc.group_ids().len() - 1
        );
    }
    // Save and reopen: nothing left to untangle, byte-stable.
    let b1 = c.doc.save();
    let back = Document::load(&b1).expect("reload");
    assert_eq!(back.groups_untangled_on_load(), 0, "[{kind}] second load");
    assert_forest(&back);
    assert_eq!(back.save(), b1);
    // History untouched.
    assert!(!c.doc.can_undo());
    assert_eq!(c.doc.history_generation(), 0);
}

/// Instances: not covered; an instance member needs a definition recipe and
/// the existing fixtures carry none (documented gap, the object and group
/// cases above exercise the same member-list code).
#[test]
fn untangle_several_cycles_and_rich_cycles() {
    each_fixture_of(
        &MULTI_KINDS,
        "untangle_specs::untangle_several_cycles_and_rich_cycles",
        multi_body,
    );
}
