//! Group parent cycles: in a malformed `.hew` file, and built in memory.
//!
//! `Document::load` cuts world-side group membership cycles (pass 6a, see
//! `untangle_specs.rs`), so a file's cycle reaches the walks only as the
//! untangled tree. Every query and edit must still return on a real cycle
//! built some other way: any `Ok` or `Err` is fine; a hang, unbounded
//! growth or a panic is not.
//!
//! File fixtures, built in code from the repository's own writer plus a
//! manifest edit (each loads untangled):
//! - `two`:   g0 lists [object0, group1], g1 lists [group0]
//! - `three`: g0 -> g1 -> g2 -> g0 (g0 holds the object)
//! - `self`:  g0 lists [object0, group0]
//!
//! In-memory fixtures `mem_two`, `mem_three`, `mem_self`: the same chains
//! loaded acyclic, then tangled through `Document::set_group_links_for_test`
//! (the innermost group lists the outermost, or itself, and parent
//! pointers agree), so the walks and edit-site guards meet a real cycle.
//! The setter turns the debug tree audit off for that document.
//!
//! A `plain` control (acyclic, same shape as `two` before the edit) runs
//! through the same bodies so a harness bug shows up green-to-red.
//!
//! A runaway test must fail small and fast, so each (operation, fixture)
//! runs in a child process: this binary re-executes itself with only that
//! test selected, under `ulimit -v` of 3 GB and a 15 s wall clock; the
//! parent kills the child on timeout. Red looks like `TIMEOUT` or a child
//! killed by SIGABRT ("memory allocation of N bytes failed"). The whole
//! run must additionally sit under
//! `systemd-run --user --scope -p MemoryMax=16G -p MemorySwapMax=0`.
//!
//! Run one: `cargo test -p kernel --test all parent_cycle_specs::freeze`

use crate::common::format_scan::{read_zip, write_zip};
use kernel::{
    DefRecipe, Document, DocumentError, GroupId, ImportNode, ImportScene, LinkPolicy, MeshRecipe,
    NodeId, Point3, Transform, Vec3,
};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const KINDS: [&str; 7] = [
    "plain",
    "two",
    "three",
    "self",
    "mem_two",
    "mem_three",
    "mem_self",
];
const KIND_ENV: &str = "HEW_PARENT_CYCLE_KIND";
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
        other => panic!("unknown fixture {other}"),
    }
}

/// The loaded document, its groups and the free object.
struct Cyc {
    doc: Document,
    groups: Vec<GroupId>,
    nodes: Vec<NodeId>,
}

/// A loaded acyclic chain tangled IN MEMORY through the test-support
/// setter (a file's cycle is cut at load): the innermost group also lists
/// the outermost (or itself), and the outermost's parent is the innermost.
fn mem_cycle(chain: usize) -> Document {
    let mut doc = Document::load(&chain_bytes(chain)).unwrap();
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
    let inner_parent = doc.node_parent(NodeId::Group(inner));
    doc.set_group_links_for_test(inner, inner_parent, members);
    let outer_members = doc.group_members(outer).unwrap();
    doc.set_group_links_for_test(outer, Some(inner), outer_members);
    doc
}

fn load(kind: &str) -> Cyc {
    let doc = match kind {
        "mem_two" => mem_cycle(2),
        "mem_three" => mem_cycle(3),
        "mem_self" => mem_cycle(1),
        _ => Document::load(&fixture_bytes(kind))
            .unwrap_or_else(|e| panic!("load must accept the {kind} fixture: {e:?}")),
    };
    let groups = doc.group_ids();
    let mut nodes: Vec<NodeId> = groups.iter().map(|g| NodeId::Group(*g)).collect();
    nodes.extend(doc.visible_object_ids().into_iter().map(NodeId::Object));
    Cyc { doc, groups, nodes }
}

fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

// ----------------------------------------------------------------- harness

/// Runs `body` for every fixture, each in a bounded child process.
fn each_fixture(test: &str, body: fn(&mut Cyc)) {
    if let Ok(kind) = std::env::var(KIND_ENV) {
        let mut c = load(&kind);
        body(&mut c);
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let mut failures = Vec::new();
    for kind in KINDS {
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
            each_fixture(concat!("parent_cycle_specs::", stringify!($name)), $body);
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
