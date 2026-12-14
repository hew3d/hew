//! Double membership of world-side groups, untangled at `Document::load`.
//!
//! Maintainer-approved behavior: in the same load pass as the group-cycle
//! untangle, BEFORE the cycle search, a node (object, instance or group)
//! listed by more than one world-side group, or more than once by one group,
//! stays in exactly ONE member list, once. The list that keeps it is the one
//! of the group that owns the node's parent pointer today: the highest-index
//! group listing it (pass 6 of load is last-writer-wins), so no document that
//! loads today changes which parent a node has. Every other entry is removed.
//! The count is the number of NODES this happened to:
//!
//! ```text
//! impl Document { pub fn items_in_two_groups_on_load(&self) -> usize }
//! ```
//!
//! Session-only (never saved). The load is not an edit: history generation
//! equals a plain load's, the undo stack is empty, undo/redo do nothing. The
//! result is deterministic across loads and processes; a save then a reopen
//! reports 0 and saves identical bytes. Component-DEFINITION double
//! membership keeps being refused exactly as today (`MalformedManifest`).
//!
//! The expected owner of each node is derived HERE from the manifest by an
//! independent reference (highest group index wins), not from the kernel.
//!
//! Every fixture runs in a bounded child process (`ulimit -v` 3 GB, 20 s
//! wall guard). Run the file under
//! `systemd-run --user --scope -p MemoryMax=16G -p MemorySwapMax=0 --quiet
//! timeout 300 cargo test -p kernel --test all double_membership_specs::`.

use crate::common::format_scan::{read_zip, write_zip};
use kernel::{
    DefRecipe, Document, GroupId, ImportNode, ImportScene, LoadError, MeshRecipe, NodeId, Point3,
    Transform, Vec3,
};
use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const KIND_ENV: &str = "HEW_DM_KIND";
const WALL: Duration = Duration::from_secs(20);

fn items_moved(doc: &Document) -> usize {
    doc.items_in_two_groups_on_load()
}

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

fn bx(name: &str) -> ImportNode {
    ImportNode::Mesh(box_recipe(name))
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

fn inst(name: &str, x: f64) -> ImportNode {
    ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: Some(name.into()),
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

fn scene_bytes(defs: Vec<DefRecipe>, roots: Vec<ImportNode>) -> Vec<u8> {
    let scene = ImportScene {
        materials: vec![],
        defs,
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

fn one_def() -> Vec<DefRecipe> {
    vec![DefRecipe::from_meshes(
        Some("D".into()),
        vec![box_recipe("dbox")],
    )]
}

type Ref = (&'static str, &'static str); // (kind, name)
/// (fixture, "group lists node" edits appended to the manifest, in order).
type Edit = (&'static str, Ref);

/// Each fixture: (name, expected nodes moved, expected cycle cuts, edits).
struct Fx {
    kind: &'static str,
    items: usize,
    cuts: usize,
    edits: &'static [Edit],
}

const FIXTURES: [Fx; 10] = [
    // (a) an object of group A also listed in group B (B is the higher index)
    Fx {
        kind: "ab_high_lists_low_object",
        items: 1,
        cuts: 0,
        edits: &[("gB", ("object", "a1"))],
    },
    // (a) mirrored: an object of B also listed in the LOWER index group A
    Fx {
        kind: "ab_low_lists_high_object",
        items: 1,
        cuts: 0,
        edits: &[("gA", ("object", "b1"))],
    },
    // (b) one object listed twice by one group
    Fx {
        kind: "twice_by_one_group",
        items: 1,
        cuts: 0,
        edits: &[("gA", ("object", "a1"))],
    },
    // (b) two nodes, each listed twice by its own group
    Fx {
        kind: "twice_two_nodes",
        items: 2,
        cuts: 0,
        edits: &[("gA", ("object", "a1")), ("gB", ("object", "b1"))],
    },
    // (c) a GROUP listed by two groups; the second lister is the higher index
    Fx {
        kind: "group_in_two_groups_high",
        items: 1,
        cuts: 0,
        edits: &[("gP", ("group", "gI"))],
    },
    // (c) a group also listed by a LOWER index group (gZ is the first root)
    Fx {
        kind: "group_in_two_groups_low",
        items: 1,
        cuts: 0,
        edits: &[("gZ", ("group", "gI"))],
    },
    // (e) an instance listed twice by one group
    Fx {
        kind: "instance_twice_by_one_group",
        items: 1,
        cuts: 0,
        edits: &[("gA", ("instance", "i1"))],
    },
    // (e) an instance listed by two groups
    Fx {
        kind: "instance_in_two_groups",
        items: 1,
        cuts: 0,
        edits: &[("gB", ("instance", "i1"))],
    },
    // (d) a double membership AND a cycle: both counted
    Fx {
        kind: "double_and_cycle",
        items: 1,
        cuts: 1,
        edits: &[("q", ("group", "p")), ("r", ("object", "op"))],
    },
    // (d) the dedupe runs BEFORE the cycle search: the closing entry q->p is
    // the losing listing of p (z is the higher index), so it is removed as a
    // double membership and no cycle is left to cut.
    Fx {
        kind: "cycle_dissolves_by_dedupe",
        items: 1,
        cuts: 0,
        edits: &[("q", ("group", "p")), ("z", ("group", "p"))],
    },
];

fn fx(kind: &str) -> &'static Fx {
    FIXTURES
        .iter()
        .find(|f| f.kind == kind)
        .unwrap_or_else(|| panic!("unknown fixture {kind}"))
}

fn all_kinds() -> Vec<&'static str> {
    FIXTURES.iter().map(|f| f.kind).collect()
}

/// The acyclic, untangled file a fixture's edits are applied to.
fn base_bytes(kind: &str) -> Vec<u8> {
    match kind {
        "double_and_cycle" => scene_bytes(
            vec![],
            vec![
                group("p", vec![bx("op"), group("q", vec![bx("oq")])]),
                group("r", vec![bx("or")]),
            ],
        ),
        "cycle_dissolves_by_dedupe" => scene_bytes(
            vec![],
            vec![
                group("p", vec![bx("op"), group("q", vec![bx("oq")])]),
                group("z", vec![bx("oz")]),
            ],
        ),
        k if k.starts_with("group_in_two_groups_low") => scene_bytes(
            vec![],
            vec![
                group("gZ", vec![bx("z1")]),
                group("gO", vec![group("gI", vec![bx("x1")])]),
                group("gP", vec![bx("y1")]),
            ],
        ),
        k if k.starts_with("group_in_two_groups") => scene_bytes(
            vec![],
            vec![
                group("gO", vec![group("gI", vec![bx("x1")])]),
                group("gP", vec![bx("y1")]),
            ],
        ),
        k if k.starts_with("instance") => scene_bytes(
            one_def(),
            vec![
                group("gA", vec![bx("a1"), inst("i1", 3.0)]),
                group("gB", vec![bx("b1")]),
            ],
        ),
        _ => scene_bytes(
            vec![],
            vec![
                group("gA", vec![bx("a1"), bx("a2")]),
                group("gB", vec![bx("b1")]),
            ],
        ),
    }
}

fn with_manifest(bytes: &[u8], f: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    f(&mut v);
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
}

/// Dense index of the named node of `kind` in the manifest ("objects",
/// "groups" or "instances" array).
fn dense(v: &serde_json::Value, kind: &str, name: &str) -> u64 {
    let key = match kind {
        "object" => "objects",
        "group" => "groups",
        "instance" => "instances",
        k => panic!("bad kind {k}"),
    };
    let arr = v[key]
        .as_array()
        .unwrap_or_else(|| panic!("manifest has no {key}"));
    let i = arr
        .iter()
        .position(|e| e["name"] == name)
        .unwrap_or_else(|| panic!("no {kind} named {name} in manifest {key}"));
    arr[i]["id"].as_u64().unwrap_or(i as u64)
}

fn fixture_bytes(kind: &str) -> Vec<u8> {
    let f = fx(kind);
    with_manifest(&base_bytes(kind), |v| {
        for (lister, (nk, nn)) in f.edits {
            let id = dense(v, nk, nn);
            let gi = dense(v, "group", lister) as usize;
            v["groups"][gi]["members"]
                .as_array_mut()
                .expect("group members array")
                .push(serde_json::json!({"kind": nk, "id": id}));
        }
    })
}

// ------------------------------------------------- the reference (manifest)

type Key = (String, u64);

/// Per group dense index: its member list as written in the manifest.
fn manifest_lists(bytes: &[u8]) -> Vec<Vec<Key>> {
    let entries = read_zip(bytes).unwrap();
    let m = entries.iter().find(|(n, _)| n == "manifest.json").unwrap();
    let v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            g["members"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| {
                    (
                        m["kind"].as_str().unwrap().to_string(),
                        m["id"].as_u64().unwrap(),
                    )
                })
                .collect()
        })
        .collect()
}

/// Reference owner of each node: the highest group index listing it
/// (what pass 6 of load gives today: last writer wins). Also the number of
/// nodes listed more than once in total.
fn reference_owner(lists: &[Vec<Key>]) -> (BTreeMap<Key, usize>, usize) {
    let mut owner = BTreeMap::new();
    let mut seen: BTreeMap<Key, usize> = BTreeMap::new();
    for (gi, l) in lists.iter().enumerate() {
        for k in l {
            owner.insert(k.clone(), gi);
            *seen.entry(k.clone()).or_insert(0) += 1;
        }
    }
    let doubled = seen.values().filter(|&&n| n > 1).count();
    (owner, doubled)
}

// ------------------------------------------------------------ the document

struct Ctx {
    kind: String,
    bytes: Vec<u8>,
    doc: Document,
}

fn load(kind: &str) -> Ctx {
    let bytes = fixture_bytes(kind);
    let doc = Document::load(&bytes)
        .unwrap_or_else(|e| panic!("load must accept the {kind} fixture: {e:?}"));
    Ctx {
        kind: kind.to_string(),
        bytes,
        doc,
    }
}

fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

fn all_nodes(doc: &Document) -> Vec<NodeId> {
    let mut v: Vec<NodeId> = doc.group_ids().into_iter().map(NodeId::Group).collect();
    v.extend(doc.visible_object_ids().into_iter().map(NodeId::Object));
    v.extend(doc.instance_ids().into_iter().map(NodeId::Instance));
    v
}

/// Dense (manifest) key of a live node: position in the document's id lists.
fn key_of(doc: &Document, n: NodeId) -> Key {
    match n {
        NodeId::Group(g) => (
            "group".into(),
            doc.group_ids().iter().position(|&x| x == g).unwrap() as u64,
        ),
        NodeId::Object(o) => (
            "object".into(),
            doc.visible_object_ids()
                .iter()
                .position(|&x| x == o)
                .unwrap() as u64,
        ),
        NodeId::Instance(i) => (
            "instance".into(),
            doc.instance_ids().iter().position(|&x| x == i).unwrap() as u64,
        ),
    }
}

fn node_of(doc: &Document, k: &Key) -> NodeId {
    match k.0.as_str() {
        "group" => NodeId::Group(doc.group_ids()[k.1 as usize]),
        "object" => NodeId::Object(doc.visible_object_ids()[k.1 as usize]),
        "instance" => NodeId::Instance(doc.instance_ids()[k.1 as usize]),
        o => panic!("bad kind {o}"),
    }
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

/// Every node reachable from the top level exactly once; parent pointer and
/// the one member list that holds the node agree.
fn assert_forest(doc: &Document) {
    let nodes = all_nodes(doc);
    let mut seen: Vec<NodeId> = Vec::new();
    let mut stack = doc.top_level_nodes();
    for n in &stack {
        assert_eq!(doc.node_parent(*n), None, "top-level {n:?} has a parent");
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
                    "{m:?} listed by {g:?} but its parent differs"
                );
                stack.push(m);
            }
        }
    }
    let mut a = seen;
    let mut b = nodes;
    a.sort_by_key(|n| format!("{n:?}"));
    b.sort_by_key(|n| format!("{n:?}"));
    assert_eq!(a, b, "every node must be reachable exactly once");
}

/// No node appears twice in the manifest's group lists (what a save wrote).
fn assert_saved_lists_single(bytes: &[u8]) {
    let lists = manifest_lists(bytes);
    let mut seen: BTreeMap<Key, usize> = BTreeMap::new();
    for l in &lists {
        for k in l {
            *seen.entry(k.clone()).or_insert(0) += 1;
        }
    }
    let dup: Vec<_> = seen.iter().filter(|&(_, &n)| n > 1).collect();
    assert!(dup.is_empty(), "saved manifest lists a node twice: {dup:?}");
}

// ----------------------------------------------------------------- harness

fn each_fixture_of(kinds: &[&str], test: &str, body: fn(&mut Ctx)) {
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
            let l: Vec<&str> = s.lines().rev().take(8).collect();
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

macro_rules! spec {
    ($name:ident, $body:expr) => {
        #[test]
        fn $name() {
            each_fixture_of(
                &all_kinds(),
                concat!("double_membership_specs::", stringify!($name)),
                $body,
            );
        }
    };
}

// ------------------------------------------------------------------- specs

spec!(load_keeps_each_node_once_in_the_owners_list, |c| {
    let kind = c.kind.clone();
    let f = fx(&kind);
    let lists = manifest_lists(&c.bytes);
    let (owner, doubled) = reference_owner(&lists);
    // The fixture really is what its name says.
    assert_eq!(doubled, f.items, "[{kind}] fixture precondition");

    // The base (nothing edited): same object, group and instance counts,
    // same bounds.
    let base = Document::load(&base_bytes(&kind)).unwrap();
    assert_eq!(items_moved(&base), 0, "[{kind}] the base is not tangled");

    assert_eq!(
        items_moved(&c.doc),
        f.items,
        "[{kind}] nodes that were in two groups"
    );
    assert_eq!(
        c.doc.groups_untangled_on_load(),
        f.cuts,
        "[{kind}] cycle cuts (dedupe first, then the cycle search)"
    );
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
    assert_forest(&c.doc);

    // Parent pointers: what main's pass 6 gives (highest-index group wins).
    // Group members are only checked where no cycle was cut (a cut moves a
    // group to the top level on purpose).
    for (k, &gi) in &owner {
        if f.cuts > 0 && k.0 == "group" {
            continue;
        }
        let n = node_of(&c.doc, k);
        let want = c.doc.group_ids()[gi];
        assert_eq!(
            c.doc.node_parent(n),
            Some(want),
            "[{kind}] parent of {k:?} must be group index {gi}"
        );
    }
    // Each group's list: exactly the nodes it owns, each once.
    if f.cuts == 0 {
        for (gi, g) in c.doc.group_ids().into_iter().enumerate() {
            let mut have: Vec<Key> = c
                .doc
                .group_members(g)
                .unwrap()
                .into_iter()
                .map(|m| key_of(&c.doc, m))
                .collect();
            have.sort();
            let mut want: Vec<Key> = owner
                .iter()
                .filter(|&(_, &o)| o == gi)
                .map(|(k, _)| k.clone())
                .collect();
            want.sort();
            assert_eq!(have, want, "[{kind}] member list of group index {gi}");
        }
    }
    // Transforms unchanged: every object keeps the box it had in the base.
    for (o_new, o_old) in c
        .doc
        .visible_object_ids()
        .into_iter()
        .zip(base.visible_object_ids())
    {
        assert_eq!(
            c.doc.world_bounds(&[NodeId::Object(o_new)]),
            base.world_bounds(&[NodeId::Object(o_old)]),
            "[{kind}] an object moved"
        );
    }
});

spec!(load_is_not_an_edit, |c| {
    let kind = c.kind.clone();
    let plain = Document::load(&base_bytes(&kind)).unwrap();
    assert_eq!(
        c.doc.history_generation(),
        plain.history_generation(),
        "[{kind}] generation"
    );
    assert_eq!(c.doc.history_generation(), 0);
    assert!(!c.doc.can_undo(), "[{kind}] undo stack must be empty");
    assert!(!c.doc.can_redo());
    assert_eq!(c.doc.undo_depth(), 0);
    // The count is only meaningful if the load really untangled something.
    assert_eq!(items_moved(&c.doc), fx(&kind).items);
    let hash = c.doc.state_hash();
    let tops = c.doc.top_level_nodes();
    assert!(c.doc.undo().is_err(), "[{kind}] undo must do nothing");
    assert!(c.doc.redo().is_err(), "[{kind}] redo must do nothing");
    assert_eq!(c.doc.state_hash(), hash);
    assert_eq!(c.doc.top_level_nodes(), tops);
    assert_eq!(c.doc.history_generation(), 0);
});

spec!(save_then_reopen_reports_zero_and_is_byte_stable, |c| {
    let kind = c.kind.clone();
    assert_eq!(items_moved(&c.doc), fx(&kind).items, "[{kind}] first load");
    let b1 = c.doc.save();
    assert_saved_lists_single(&b1);
    let back = Document::load(&b1).expect("the untangled save reloads");
    assert_eq!(items_moved(&back), 0, "[{kind}] nothing left to move");
    assert_eq!(back.groups_untangled_on_load(), 0, "[{kind}] no cuts left");
    assert_forest(&back);
    assert_eq!(
        back.save(),
        b1,
        "[{kind}] second save must be byte-identical"
    );
    assert_eq!(back.group_ids().len(), c.doc.group_ids().len());
});

/// One edit, then undo / redo / undo, a save and a reopen. Every step runs
/// the debug tree audit (it panics on any inconsistency). The tree must stay
/// a forest after each step, and the saved file must hold every node once.
fn after_edit(c: &mut Ctx, _ok: bool) {
    let kind = c.kind.clone();
    assert_forest(&c.doc);
    let b = c.doc.save();
    assert_saved_lists_single(&b);
    let back = Document::load(&b).expect("a saved document reloads");
    assert_eq!(items_moved(&back), 0, "[{kind}] reopen after edit");
    assert_forest(&back);
    // A no-op edit (a move to where the node already is) records nothing.
    if c.doc.can_undo() {
        c.doc.undo().expect("undo of a recorded edit");
        assert_forest(&c.doc);
        c.doc.redo().expect("redo of the undone edit");
        assert_forest(&c.doc);
        c.doc.undo().expect("second undo");
        assert_forest(&c.doc);
    }
}

fn fresh(c: &Ctx) -> Document {
    Document::load(&c.bytes).unwrap()
}

spec!(audit_stays_quiet_through_move_and_ungroup, |c| {
    let nodes = all_nodes(&c.doc);
    for &n in &nodes {
        c.doc = fresh(c);
        let r = c.doc.transform_selection(&[n], &[], &shift(2.0));
        after_edit(c, r.is_ok());
    }
    let groups = c.doc.group_ids();
    for &g in &groups {
        c.doc = fresh(c);
        let r = c.doc.transform_group(g, &shift(1.0));
        after_edit(c, r.is_ok());
        c.doc = fresh(c);
        let r = c.doc.ungroup(g);
        after_edit(c, r.is_ok());
    }
});

spec!(audit_stays_quiet_through_reparent, |c| {
    let nodes = all_nodes(&c.doc);
    let groups = c.doc.group_ids();
    for &n in &nodes {
        c.doc = fresh(c);
        let r = c.doc.reparent_nodes(&[n], None);
        after_edit(c, r.is_ok());
        for &g in &groups {
            c.doc = fresh(c);
            let r = c.doc.reparent_nodes(&[n], Some(g));
            after_edit(c, r.is_ok());
        }
    }
});

spec!(audit_stays_quiet_through_delete, |c| {
    let nodes = all_nodes(&c.doc);
    for &n in &nodes {
        c.doc = fresh(c);
        let r = c.doc.delete_node(n);
        after_edit(c, r.is_ok());
    }
    c.doc = fresh(c);
    let r = c.doc.delete_selection(&nodes, &[], &[]);
    after_edit(c, r.is_ok());
});

spec!(audit_stays_quiet_through_group_and_rename, |c| {
    let nodes = all_nodes(&c.doc);
    c.doc = fresh(c);
    let r = c.doc.group_nodes(&nodes);
    after_edit(c, r.is_ok());
    for &n in &nodes {
        c.doc = fresh(c);
        let r = c.doc.set_node_name(n, Some("renamed".into()));
        after_edit(c, r.is_ok());
    }
});

// The first edit after load, with nothing else done: the audit runs at the
// end of every edit, so a leftover disagreement panics here.
spec!(first_edit_after_load_passes_the_audit, |c| {
    let free = all_nodes(&c.doc)
        .into_iter()
        .find(|n| c.doc.node_parent(*n).is_none())
        .expect("a top-level node");
    c.doc
        .set_node_name(free, Some("audit".into()))
        .expect("an ordinary edit succeeds");
    assert_forest(&c.doc);
});

// ---------------------------------------- determinism across loads/processes

fn hash_bytes(b: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(b);
    h.finish()
}

/// Probe: loads twice, requires equal saves and equal counts, prints them.
#[test]
fn double_membership_hash_probe() {
    let Ok(kind) = std::env::var("HEW_DM_PROBE") else {
        return;
    };
    let (a, b) = (
        Document::load(&fixture_bytes(&kind)).unwrap(),
        Document::load(&fixture_bytes(&kind)).unwrap(),
    );
    assert_eq!(a.save(), b.save(), "two loads must save identical bytes");
    assert_eq!(items_moved(&a), items_moved(&b));
    println!(
        "SAVEHASH={:016x} ITEMS={}",
        hash_bytes(&a.save()),
        items_moved(&a)
    );
}

fn probe_once(kind: &str) -> Result<String, String> {
    let exe = std::env::current_exe().unwrap();
    let child = Command::new("sh")
        .arg("-c")
        .arg("ulimit -v 3000000; exec \"$0\" \"$@\"")
        .arg(&exe)
        .args([
            "double_membership_specs::double_membership_hash_probe",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("HEW_DM_PROBE", kind)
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
fn double_membership_load_is_deterministic_across_loads_and_processes() {
    if std::env::var("HEW_DM_PROBE").is_ok() || std::env::var(KIND_ENV).is_ok() {
        return;
    }
    let mut failures = Vec::new();
    for kind in all_kinds() {
        match (probe_once(kind), probe_once(kind)) {
            (Ok(a), Ok(b)) if a == b => {
                let want = format!("ITEMS={}", fx(kind).items);
                if !a.ends_with(&want) {
                    failures.push(format!("[{kind}] probe line {a:?} lacks {want}"));
                }
            }
            (Ok(a), Ok(b)) => {
                failures.push(format!("[{kind}] differs across processes: {a} vs {b}"))
            }
            (a, b) => failures.push(format!("[{kind}] probe failed: {a:?} / {b:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ------------------------- component DEFINITION double membership: unchanged

/// A definition holding an object and a group (with an object), one placement
/// of it in a world group; then a world group is made to list a
/// definition-owned node. Refused today and still refused after the pass.
fn definition_fixture(what: &str) -> Vec<u8> {
    let defs = vec![DefRecipe {
        name: Some("D".into()),
        children: vec![bx("dobj"), group("dgrp", vec![bx("dinner")])],
        locked: false,
    }];
    let base = scene_bytes(
        defs,
        vec![
            group("gW", vec![inst("i1", 0.0)]),
            group("gV", vec![bx("w1")]),
        ],
    );
    with_manifest(&base, |v| {
        let comps = v["components"]
            .as_array()
            .expect("components array")
            .clone();
        assert!(!comps.is_empty(), "a definition exists: {comps:?}");
        let (kind, id) = match what {
            "object" => ("object", dense(v, "object", "dobj")),
            "group" => ("group", dense(v, "group", "dgrp")),
            "object_in_definition_group" => ("object", dense(v, "object", "dinner")),
            o => panic!("unknown definition fixture {o}"),
        };
        let gi = dense(v, "group", "gV") as usize;
        v["groups"][gi]["members"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"kind": kind, "id": id}));
    })
}

/// The definition-side plain file loads (control), and each double-listing of
/// a definition-owned node by a world group is refused as MalformedManifest.
#[test]
fn definition_double_membership_stays_refused() {
    let control = scene_bytes(
        vec![DefRecipe {
            name: Some("D".into()),
            children: vec![bx("dobj"), group("dgrp", vec![bx("dinner")])],
            locked: false,
        }],
        vec![
            group("gW", vec![inst("i1", 0.0)]),
            group("gV", vec![bx("w1")]),
        ],
    );
    Document::load(&control).expect("the control file loads");
    for what in ["object", "group", "object_in_definition_group"] {
        match Document::load(&definition_fixture(what)) {
            Err(LoadError::MalformedManifest { what: msg }) => {
                assert!(
                    msg.contains("definition"),
                    "[{what}] refusal should name the definition: {msg}"
                );
            }
            Err(e) => panic!("[{what}] wrong refusal: {e:?}"),
            Ok(_) => panic!("[{what}] a definition-owned node listed by a world group loaded"),
        }
    }
}

/// A definition member listed twice by ITS OWN definition list stays refused
/// the same way (not "fixed" by the world-side pass).
#[test]
fn definition_member_listed_twice_in_the_definition_stays_refused() {
    let base = scene_bytes(
        vec![DefRecipe {
            name: Some("D".into()),
            children: vec![bx("dobj")],
            locked: false,
        }],
        vec![group("gW", vec![inst("i1", 0.0)])],
    );
    let bytes = with_manifest(&base, |v| {
        let id = dense(v, "object", "dobj");
        v["components"][0]["members"]
            .as_array_mut()
            .expect("component members")
            .push(serde_json::json!({"kind": "object", "id": id}));
    });
    match Document::load(&bytes) {
        Err(LoadError::MalformedManifest { .. }) => {}
        other => panic!(
            "expected MalformedManifest, got {:?}",
            other.map(|_| "loaded")
        ),
    }
}

/// Guards the harness itself: the plain base files carry no double membership.
#[test]
fn bases_are_untangled_and_load_clean() {
    for kind in all_kinds() {
        let d = Document::load(&base_bytes(kind)).unwrap();
        assert_forest(&d);
        let _: Vec<GroupId> = d.group_ids();
    }
}
