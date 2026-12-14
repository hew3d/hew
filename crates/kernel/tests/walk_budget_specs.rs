//! Oracle specs for the group-walk budget (`WalkBudget`, S14 round 4, F2),
//! plus the F12 timing spec for `untangle_group_cycles`.
//!
//! DEFECT UNDER TEST (F2): `Document::walk_budget()` is `groups.len()` and is
//! spent on every group EXPANSION, not once per distinct group. A loadable
//! document in which one group is listed twice (twice under one parent, or
//! under two parents: world-side double membership) makes a walk expand that group twice (and everything below it twice), so
//! the budget runs out before later, DISTINCT groups are expanded and their
//! leaves are silently dropped. Before round 4 (349cd517) those walks had no
//! budget and returned every leaf.
//!
//! Each spec asserts that every walk-down entry point still sees EVERY distinct
//! leaf (each object and each instance at least once). Counts of visits for
//! walks that visit duplicates are printed as `COUNT ...` lines so the
//! pre-round-4 values can be read off a run at 349cd517 (see the results
//! note). The cycle specs build an in-memory parent cycle through
//! `set_group_links_for_test` and assert only that the same entries return
//! (termination), which must stay true after any fix. A load keeps a
//! double-listed node in one list only, so the double listings are built IN
//! MEMORY too: the acyclic file is loaded, then `set_group_links_for_test`
//! appends each extra `group -> group` entry and points the listed group's
//! parent at the appending group (the last lister, as a load's pass 6 did).
//!
//! Each (spec, fixture) runs in a child process under `ulimit -v` 3 GB with a
//! wall-clock guard. Run with
//! `systemd-run --user --scope -p MemoryMax=16G -p MemorySwapMax=0 --quiet
//! timeout 300 cargo test -p kernel --test all walk_budget_specs:: -- --nocapture`.

use crate::common::format_scan::{read_zip, write_zip};
use kernel::{
    DefRecipe, Document, GroupId, ImportNode, ImportScene, InstanceId, LinkPolicy, MeshRecipe,
    NodeId, ObjectId, Point3, Transform, Vec3,
};
use std::collections::BTreeSet;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const KIND_ENV: &str = "HEW_WALKBUDGET_KIND";
const WALL: Duration = Duration::from_secs(25);
/// Distinct groups placed AFTER the shared group in walk order.
const K: usize = 30;
const SHAPES: [&str; 3] = ["twice", "diamond", "wide"];
const CYCLE_SHAPES: [&str; 3] = ["cyc_plain", "cyc_twice", "cyc_diamond"];

// ---------------------------------------------------------------- fixtures

fn box_at(name: &str, x: f64) -> MeshRecipe {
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

fn inst(x: f64) -> ImportNode {
    ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 5.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

fn mesh(name: &str, x: f64) -> ImportNode {
    ImportNode::Mesh(box_at(name, x))
}

/// A group with one object and one instance.
fn leafy(name: &str, x: f64) -> Vec<ImportNode> {
    vec![mesh(&format!("o_{name}"), x), inst(x)]
}

type Edge = (&'static str, &'static str);

/// Returns the acyclic file bytes and the extra `group -> group` entries. The
/// shared group is `S` (or `G`); `D1..DK` are the distinct groups after it.
/// The entries are added in memory by `load_shape`.
fn bytes_for(shape: &str) -> (Vec<u8>, Vec<Edge>) {
    let base = shape.strip_prefix("cyc_").unwrap_or(shape);
    let ds = |from: usize| -> Vec<ImportNode> {
        (1..=K)
            .map(|i| {
                group(
                    &format!("D{i}"),
                    leafy(&format!("D{i}"), from as f64 + 10.0 * i as f64),
                )
            })
            .collect()
    };
    let (root, edges): (ImportNode, Vec<Edge>) = match base {
        // R = [W, D1..DK]; W lists G twice (same parent, adjacent).
        "twice" => {
            let g = group("G", {
                let mut v = leafy("G", 0.0);
                v.push(group("GG", vec![mesh("o_GG", 2.0)]));
                v
            });
            let mut kids = vec![group("W", vec![g])];
            kids.extend(ds(100));
            (group("R", kids), vec![("W", "G")])
        }
        // R lists A and B; both list S (two parents); then D1..DK.
        "diamond" => {
            let s = group("S", {
                let mut v = leafy("S", 0.0);
                v.push(group("SS", vec![mesh("o_SS", 2.0)]));
                v
            });
            let mut kids = vec![group("A", vec![s]), group("B", vec![mesh("o_B", 4.0)])];
            kids.extend(ds(100));
            (group("R", kids), vec![("B", "S")])
        }
        // The distinct groups sit under their own child M, after the diamond.
        "wide" => {
            let s = group("S", {
                let mut v = leafy("S", 0.0);
                v.push(group("SS", vec![mesh("o_SS", 2.0)]));
                v
            });
            let kids = vec![
                group("A", vec![s]),
                group("B", vec![mesh("o_B", 4.0)]),
                group("M", ds(100)),
            ];
            (group("R", kids), vec![("B", "S")])
        }
        // An acyclic plain tree (the cycle is added in memory).
        "plain" => {
            let mut kids = vec![group("S", leafy("S", 0.0))];
            kids.extend(ds(100));
            (group("R", kids), vec![])
        }
        o => panic!("unknown shape {o}"),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![DefRecipe::from_meshes(
            Some("d".into()),
            vec![box_at("dm", 0.0)],
        )],
        roots: vec![root],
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
    (doc.save(), edges)
}

/// Appends each `from -> to` group entry in memory and points `to`'s parent
/// at `from`.
fn link_groups(doc: &mut Document, edges: &[Edge]) {
    let by_name = |doc: &Document, name: &str| -> GroupId {
        doc.group_ids()
            .into_iter()
            .find(|&g| doc.group_name(g).unwrap() == name)
            .unwrap()
    };
    for (from, to) in edges {
        let (f, t) = (by_name(doc, from), by_name(doc, to));
        let mut members = doc.group_members(f).unwrap();
        members.push(NodeId::Group(t));
        let fp = doc.node_parent(NodeId::Group(f));
        doc.set_group_links_for_test(f, fp, members);
        let tm = doc.group_members(t).unwrap();
        doc.set_group_links_for_test(t, Some(f), tm);
    }
}

struct W {
    shape: String,
    doc: Document,
    root: GroupId,
    objs: BTreeSet<ObjectId>,
    insts: BTreeSet<InstanceId>,
}

fn load_shape(shape: &str) -> W {
    let (bytes, edges) = bytes_for(shape);
    let mut doc = Document::load(&bytes)
        .unwrap_or_else(|e| panic!("load must accept the {shape} fixture: {e:?}"));
    link_groups(&mut doc, &edges);
    let groups = doc.group_ids();
    let root = *groups
        .iter()
        .find(|&&g| doc.node_parent(NodeId::Group(g)).is_none())
        .expect("a top-level group");
    let objs: BTreeSet<ObjectId> = doc.visible_object_ids().into_iter().collect();
    let insts: BTreeSet<InstanceId> = doc.instance_ids().into_iter().collect();
    assert_eq!(
        objs.len(),
        if shape.contains("plain") {
            31
        } else {
            objs.len()
        }
    );
    if shape.strip_prefix("cyc_").is_some() {
        // an in-memory cycle: the deepest childless-of-groups group of the
        // first D lists the root, and the root's parent points back at it.
        let leaf_group = *groups
            .iter()
            .find(|&&g| {
                doc.node_parent(NodeId::Group(g)) == Some(root)
                    && doc
                        .group_members(g)
                        .unwrap()
                        .iter()
                        .all(|m| !matches!(m, NodeId::Group(_)))
            })
            .expect("a leaf group");
        let mut members = doc.group_members(leaf_group).unwrap();
        members.push(NodeId::Group(root));
        doc.set_group_links_for_test(leaf_group, Some(root), members);
        let rm = doc.group_members(root).unwrap();
        doc.set_group_links_for_test(root, Some(leaf_group), rm);
    }
    eprintln!(
        "NOTE {shape}: groups={} root_members={} objs={} insts={}",
        groups.len(),
        doc.group_members(root).unwrap().len(),
        objs.len(),
        insts.len()
    );
    W {
        shape: shape.to_string(),
        doc,
        root,
        objs,
        insts,
    }
}

// ----------------------------------------------------------------- harness

fn each_shape(kinds: &[&str], test: &str, body: fn(&mut W)) {
    if let Ok(kind) = std::env::var(KIND_ENV) {
        let mut w = load_shape(&kind);
        body(&mut w);
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let mut failures = Vec::new();
    for &kind in kinds {
        let child = Command::new("sh")
            .arg("-c")
            .arg("ulimit -v 3000000; exec \"$0\" \"$@\"")
            .arg(&exe)
            .args([test, "--exact", "--nocapture", "--test-threads=1"])
            .env(KIND_ENV, kind)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(child.wait_with_output());
        });
        match rx.recv_timeout(WALL) {
            Ok(Ok(out)) => {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                for l in text
                    .lines()
                    .filter(|l| l.contains("COUNT ") || l.contains("NOTE "))
                {
                    println!("[{kind}] {l}");
                }
                if !out.status.success() {
                    let tail: Vec<&str> = text
                        .lines()
                        .filter(|l| {
                            l.contains("panicked") || l.starts_with("  ") || l.contains("assert")
                        })
                        .take(8)
                        .collect();
                    failures.push(format!("{kind}: {:?}: {}", out.status, tail.join(" | ")));
                }
            }
            _ => {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
                failures.push(format!("{kind}: did not finish in {WALL:?} (hang)"));
            }
        }
    }
    assert!(failures.is_empty(), "{test}: {failures:#?}");
}

/// The debug-build tree validator (`debug_validate_tree`) panics after ANY
/// mutation of a document with double membership ("lists a member twice",
/// "parent disagrees with its container"), which is right for a malformed
/// tree; these double listings are built in memory on purpose. It is skipped once
/// `set_group_links_for_test` has been used, so the mutation specs call it
/// with the root's own links (a no-op) to reach the walks under test.
fn mute_validator(w: &mut W) {
    let p = w.doc.node_parent(NodeId::Group(w.root));
    let m = w.doc.group_members(w.root).unwrap();
    w.doc.set_group_links_for_test(w.root, p, m);
}

fn nodes_of(w: &W) -> Vec<NodeId> {
    vec![NodeId::Group(w.root)]
}

fn all_leaf_nodes(w: &W) -> Vec<NodeId> {
    let mut v: Vec<NodeId> = w.objs.iter().map(|&o| NodeId::Object(o)).collect();
    v.extend(w.insts.iter().map(|&i| NodeId::Instance(i)));
    v
}

// ------------------------------------------------- distinct leaves, all walks

#[test]
fn leaf_objects_under_sees_every_distinct_object() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::leaf_objects_under_sees_every_distinct_object",
        |w| {
            let got = w.doc.leaf_objects_under(NodeId::Group(w.root));
            eprintln!(
                "COUNT leaf_objects_under visits={} distinct_expected={}",
                got.len(),
                w.objs.len()
            );
            let set: BTreeSet<ObjectId> = got.into_iter().collect();
            let missing = w.objs.difference(&set).count();
            assert_eq!(
                missing,
                0,
                "{}: {missing} of {} objects dropped",
                w.shape,
                w.objs.len()
            );
        },
    );
}

#[test]
fn leaf_instances_under_sees_every_distinct_instance() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::leaf_instances_under_sees_every_distinct_instance",
        |w| {
            let got = w.doc.leaf_instances_under(NodeId::Group(w.root));
            eprintln!(
                "COUNT leaf_instances_under visits={} distinct_expected={}",
                got.len(),
                w.insts.len()
            );
            let set: BTreeSet<InstanceId> = got.into_iter().collect();
            let missing = w.insts.difference(&set).count();
            assert_eq!(
                missing,
                0,
                "{}: {missing} of {} instances dropped",
                w.shape,
                w.insts.len()
            );
        },
    );
}

#[test]
fn world_bounds_covers_every_distinct_leaf() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::world_bounds_covers_every_distinct_leaf",
        |w| {
            let mut exp: Option<(Point3, Point3)> = None;
            for n in all_leaf_nodes(w) {
                if let Some((lo, hi)) = w.doc.world_bounds(&[n]) {
                    exp = Some(match exp {
                        None => (lo, hi),
                        Some((a, b)) => (
                            Point3::new(a.x.min(lo.x), a.y.min(lo.y), a.z.min(lo.z)),
                            Point3::new(b.x.max(hi.x), b.y.max(hi.y), b.z.max(hi.z)),
                        ),
                    });
                }
            }
            let (elo, ehi) = exp.expect("leaf bounds");
            let (lo, hi) = w.doc.world_bounds(&nodes_of(w)).expect("root bounds");
            let eps = 1e-6;
            assert!(
                (lo.x - elo.x).abs() < eps
                    && (lo.y - elo.y).abs() < eps
                    && (hi.x - ehi.x).abs() < eps
                    && (hi.y - ehi.y).abs() < eps
                    && (hi.z - ehi.z).abs() < eps,
                "{}: root bounds {lo:?}..{hi:?} != union of leaf bounds {elo:?}..{ehi:?}",
                w.shape
            );
        },
    );
}

#[test]
fn set_nodes_locked_freezes_every_distinct_leaf() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::set_nodes_locked_freezes_every_distinct_leaf",
        |w| {
            mute_validator(w);
            w.doc
                .set_nodes_locked(&nodes_of(w), true)
                .expect("lock root");
            let unfrozen = all_leaf_nodes(w)
                .into_iter()
                .filter(|&n| w.doc.node_frozen(n).is_none())
                .count();
            assert_eq!(
                unfrozen, 0,
                "{}: {unfrozen} leaves not frozen under a locked root",
                w.shape
            );
        },
    );
}

#[test]
fn hidden_leaves_expands_a_user_hidden_root_to_every_leaf() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::hidden_leaves_expands_a_user_hidden_root_to_every_leaf",
        |w| {
            w.doc.set_node_user_hidden(NodeId::Group(w.root), true);
            let (o, i) = w.doc.hidden_leaves();
            let (o, i): (BTreeSet<_>, BTreeSet<_>) =
                (o.into_iter().collect(), i.into_iter().collect());
            eprintln!("COUNT hidden_leaves objs={} insts={}", o.len(), i.len());
            assert_eq!(
                w.objs.difference(&o).count(),
                0,
                "{}: objects missing from hidden_leaves",
                w.shape
            );
            assert_eq!(
                w.insts.difference(&i).count(),
                0,
                "{}: instances missing from hidden_leaves",
                w.shape
            );
        },
    );
}

#[test]
fn delete_node_hides_every_distinct_leaf() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::delete_node_hides_every_distinct_leaf",
        |w| {
            mute_validator(w);
            match w.doc.delete_node(NodeId::Group(w.root)) {
                Ok(_) => {}
                Err(e) => {
                    eprintln!("NOTE delete_node refused: {e:?}");
                    return;
                }
            }
            let (o, i) = (w.doc.visible_object_ids().len(), w.doc.instance_ids().len());
            assert_eq!(
                (o, i),
                (0, 0),
                "{}: {o} objects and {i} instances survive delete of the root",
                w.shape
            );
        },
    );
}

#[test]
fn make_component_folds_every_distinct_leaf() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::make_component_folds_every_distinct_leaf",
        |w| {
            mute_validator(w);
            match w.doc.make_component(&nodes_of(w)) {
                Ok(_) => {}
                Err(e) => {
                    eprintln!("NOTE make_component refused: {e:?}");
                    return;
                }
            }
            let o = w.doc.visible_object_ids().len();
            assert_eq!(
                o, 0,
                "{}: {o} world objects left after folding the root into a component",
                w.shape
            );
        },
    );
}

#[test]
fn duplicate_node_copies_every_distinct_leaf() {
    each_shape(
        &SHAPES,
        "walk_budget_specs::duplicate_node_copies_every_distinct_leaf",
        |w| {
            mute_validator(w);
            let before = w.objs.len();
            let shift = Transform::translation(Vec3::new(0.0, 50.0, 0.0));
            let (copy, _) =
                match w
                    .doc
                    .duplicate_node(NodeId::Group(w.root), &shift, LinkPolicy::Independent)
                {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("NOTE duplicate_node refused: {e:?}");
                        return;
                    }
                };
            let after = w.doc.visible_object_ids().len();
            let under = w.doc.leaf_objects_under(copy).len();
            eprintln!(
                "COUNT duplicate_node objs_before={before} objs_after={after} leaves_under_copy={under}"
            );
            assert!(
                after - before >= before,
                "{}: the copy added {} objects; every one of the {before} distinct objects needs at least a copy",
                w.shape,
                after - before
            );
        },
    );
}

// ------------------------------------------------ termination on a real cycle

#[test]
fn walks_still_terminate_on_an_in_memory_cycle() {
    each_shape(
        &CYCLE_SHAPES,
        "walk_budget_specs::walks_still_terminate_on_an_in_memory_cycle",
        |w| {
            let root = NodeId::Group(w.root);
            let all: Vec<NodeId> = w
                .doc
                .group_ids()
                .into_iter()
                .map(NodeId::Group)
                .chain(all_leaf_nodes(w))
                .collect();
            for &n in &all {
                let _ = w.doc.leaf_objects_under(n);
                let _ = w.doc.leaf_instances_under(n);
                let _ = w.doc.world_bounds(&[n]);
                let _ = w.doc.node_frozen(n);
                let _ = w.doc.node_effectively_hidden(n);
            }
            let _ = w.doc.world_bounds(&all);
            w.doc.set_node_user_hidden(root, true);
            let _ = w.doc.hidden_leaves();
            w.doc.set_node_user_hidden(root, false);
            let _ = w.doc.set_nodes_locked(&[root], true);
            let shift = Transform::translation(Vec3::new(0.0, 50.0, 0.0));
            let _ = w.doc.duplicate_node(root, &shift, LinkPolicy::Independent);
            let _ = w.doc.make_component(&[root]);
            let _ = w.doc.delete_node(root);
        },
    );
}

// ------------------------------------------------------ F12: hostile self-list

const SELF_ENTRIES: usize = 100_000;
/// Measured today (debug test profile) well above this; see the results note.
const F12_BOUND: Duration = Duration::from_millis(500);

fn hostile_self_listing_bytes() -> Vec<u8> {
    let scene = ImportScene {
        materials: vec![],
        defs: Vec::<DefRecipe>::new(),
        roots: vec![group("g", vec![mesh("o", 0.0)])],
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
    let mut entries = read_zip(&doc.save()).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    let g = &mut v["groups"].as_array_mut().unwrap()[0];
    let id = g["id"].clone();
    let members = g["members"].as_array_mut().unwrap();
    for _ in 0..SELF_ENTRIES {
        members.push(serde_json::json!({"kind": "group", "id": id}));
    }
    m.1 = serde_json::to_vec(&v).unwrap();
    write_zip(&entries)
}

#[test]
fn hostile_hundred_thousand_self_entries_load_untangled_fast() {
    const T: &str = "walk_budget_specs::hostile_hundred_thousand_self_entries_load_untangled_fast";
    if std::env::var(KIND_ENV).is_ok() {
        let bytes = hostile_self_listing_bytes();
        let t = Instant::now();
        let doc = Document::load(&bytes).expect("a self-listing group loads");
        let took = t.elapsed();
        eprintln!("COUNT load_took_ms={}", took.as_millis());
        let g = doc.group_ids()[0];
        assert!(
            !doc.group_members(g).unwrap().contains(&NodeId::Group(g)),
            "the group still lists itself"
        );
        assert!(doc.groups_untangled_on_load() >= 1);
        assert!(took < F12_BOUND, "load took {took:?}, bound {F12_BOUND:?}");
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let child = Command::new("sh")
        .arg("-c")
        .arg("ulimit -v 3000000; exec \"$0\" \"$@\"")
        .arg(&exe)
        .args([T, "--exact", "--nocapture", "--test-threads=1"])
        .env(KIND_ENV, "f12")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut child = child;
        let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (mut a, mut b) = (String::new(), String::new());
        let _ = so.read_to_string(&mut a);
        let _ = se.read_to_string(&mut b);
        let st = child.wait();
        let _ = tx.send((st, a + &b));
    });
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok((st, text)) => {
            for l in text.lines().filter(|l| l.contains("COUNT ")) {
                println!("{l}");
            }
            assert!(
                st.unwrap().success(),
                "{}",
                text.lines()
                    .filter(|l| l.contains("took") || l.contains("panicked"))
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
        Err(_) => {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            panic!("hostile load did not finish in 60 s (hang)");
        }
    }
}
