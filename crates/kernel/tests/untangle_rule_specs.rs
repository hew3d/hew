//! Which member entry the load cuts when a file's group member lists loop.
//!
//! `untangle_specs.rs` checks the shape of an untangled document (one
//! top-level group per loop, every node reachable once) but deliberately not
//! WHICH entry is cut. This file pins the rule itself against a small
//! reference implementation that reads the manifest JSON: a depth-first
//! search over `groups[]` in array order, each member list in order; the
//! first entry naming a group on the current search path is cut. Every
//! group's member list after the load must equal the reference's, by name.
//! Before that search the reference applies the double-membership rule: a
//! group listed more than once stays only in the LAST group (in `groups[]`
//! order) that lists it, at its first entry there.
//! `double_membership_counts_nodes_and_keeps_the_last_lister` pins that rule
//! for objects and groups, and that the count is of nodes, not entries.
//!
//! Fixtures are acyclic files from the repository writer with extra
//! `group -> group` member entries appended by name.

use crate::common::format_scan::{read_zip, write_zip};
use kernel::{DefRecipe, Document, ImportNode, ImportScene, MeshRecipe, NodeId, Point3};
use std::collections::BTreeMap;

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

fn g(name: &str, children: Vec<ImportNode>) -> ImportNode {
    ImportNode::Group {
        name: name.into(),
        children,
        tags: Vec::new(),
        hidden: false,
        key: None,
        locked: false,
    }
}

fn bx(name: &str) -> ImportNode {
    ImportNode::Mesh(box_recipe(name))
}

fn save(roots: Vec<ImportNode>) -> Vec<u8> {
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

fn manifest(bytes: &[u8]) -> serde_json::Value {
    let entries = read_zip(bytes).unwrap();
    let m = entries.iter().find(|(n, _)| n == "manifest.json").unwrap();
    serde_json::from_slice(&m.1).unwrap()
}

/// Appends `group from -> group to` member entries, by group name.
fn link(bytes: &[u8], edges: &[(&str, &str)]) -> Vec<u8> {
    link_at(bytes, edges, false)
}

/// The same, with each entry put FIRST in the member list.
fn link_front(bytes: &[u8], edges: &[(&str, &str)]) -> Vec<u8> {
    link_at(bytes, edges, true)
}

fn link_at(bytes: &[u8], edges: &[(&str, &str)], front: bool) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    let groups = v["groups"].as_array_mut().unwrap();
    for (from, to) in edges {
        let to_id = groups.iter().find(|g| g["name"] == *to).unwrap()["id"].clone();
        let f = groups.iter_mut().find(|g| g["name"] == *from).unwrap();
        let list = f["members"].as_array_mut().unwrap();
        let entry = serde_json::json!({"kind": "group", "id": to_id});
        if front {
            list.insert(0, entry);
        } else {
            list.push(entry);
        }
    }
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
}

/// The reference: group name -> child group names after the cuts, and the
/// number of cuts.
fn reference(bytes: &[u8]) -> (BTreeMap<String, Vec<String>>, usize) {
    let v = manifest(bytes);
    let groups = v["groups"].as_array().unwrap();
    let index_of_id: BTreeMap<u64, usize> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g["id"].as_u64().unwrap(), i))
        .collect();
    let mut lists: Vec<Vec<Option<usize>>> = groups
        .iter()
        .map(|g| {
            g["members"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| (m["kind"] == "group").then(|| index_of_id[&m["id"].as_u64().unwrap()]))
                .collect()
        })
        .collect();
    let n = groups.len();
    // Double membership first: each group child stays only in its last
    // lister, once (its first entry there).
    let mut last: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, l) in lists.iter().enumerate() {
        for &c in l.iter().flatten() {
            last.insert(c, i);
        }
    }
    for (i, l) in lists.iter_mut().enumerate() {
        let mut kept = std::collections::BTreeSet::new();
        l.retain(|e| match e {
            Some(c) => last[c] == i && kept.insert(*c),
            None => true,
        });
    }
    let mut state = vec![0u8; n];
    let mut cuts = 0;
    fn visit(u: usize, lists: &mut Vec<Vec<Option<usize>>>, state: &mut [u8], cuts: &mut usize) {
        state[u] = 1;
        let mut i = 0;
        while i < lists[u].len() {
            match lists[u][i] {
                Some(v) if state[v] == 1 => {
                    lists[u].remove(i);
                    *cuts += 1;
                    continue;
                }
                Some(v) if state[v] == 0 => visit(v, lists, state, cuts),
                _ => {}
            }
            i += 1;
        }
        state[u] = 2;
    }
    for root in 0..n {
        if state[root] == 0 {
            visit(root, &mut lists, &mut state, &mut cuts);
        }
    }
    let name = |i: usize| groups[i]["name"].as_str().unwrap().to_string();
    let out = (0..n)
        .map(|i| {
            (
                name(i),
                lists[i].iter().flatten().map(|&c| name(c)).collect(),
            )
        })
        .collect();
    (out, cuts)
}

fn loaded(doc: &Document) -> BTreeMap<String, Vec<String>> {
    doc.group_ids()
        .into_iter()
        .map(|gid| {
            let kids = doc
                .group_members(gid)
                .unwrap()
                .into_iter()
                .filter_map(|m| match m {
                    NodeId::Group(c) => Some(doc.group_name(c).unwrap().to_string()),
                    _ => None,
                })
                .collect();
            (doc.group_name(gid).unwrap().to_string(), kids)
        })
        .collect()
}

#[test]
fn the_load_cuts_the_closing_entry_of_each_loop_in_file_order() {
    let chain3 = || {
        save(vec![
            g("a", vec![g("b", vec![g("c", vec![bx("o")])])]),
            bx("free"),
        ])
    };
    let rich = || {
        save(vec![g(
            "p",
            vec![
                bx("op"),
                g("kp", vec![bx("okp")]),
                g(
                    "q",
                    vec![bx("oq"), g("r", vec![bx("or"), g("kr", vec![bx("okr")])])],
                ),
            ],
        )])
    };
    let two_trees = || {
        save(vec![
            g("p1", vec![g("q1", vec![bx("o1")])]),
            g("p2", vec![g("q2", vec![bx("o2")])]),
            g("s", vec![bx("os")]),
        ])
    };
    let cases: Vec<(&str, Vec<u8>, usize)> = vec![
        ("self", link(&chain3(), &[("c", "c")]), 1),
        ("c->a", link(&chain3(), &[("c", "a")]), 1),
        ("c->b", link(&chain3(), &[("c", "b")]), 1),
        ("b->a", link(&chain3(), &[("b", "a")]), 1),
        // b is also listed by c (double membership): it stays in its last
        // lister only, which leaves one loop to cut.
        (
            "two back edges",
            link(&chain3(), &[("c", "a"), ("c", "b")]),
            1,
        ),
        // The same for c -> b; the b -> a loop is then the only one.
        (
            "nested loops",
            link(&chain3(), &[("c", "b"), ("b", "a")]),
            1,
        ),
        ("rich r->p", link(&rich(), &[("r", "p")]), 1),
        ("rich kr->q", link(&rich(), &[("kr", "q")]), 1),
        (
            "separate",
            link(&two_trees(), &[("q1", "p1"), ("q2", "p2"), ("s", "s")]),
            3,
        ),
        // A group listed inside itself twice: kept once (double
        // membership), then that one entry is cut.
        ("self twice", link(&chain3(), &[("c", "c"), ("c", "c")]), 1),
        // The closing entry first in its list, before the object.
        ("front c->a", link_front(&chain3(), &[("c", "a")]), 1),
        ("front self", link_front(&chain3(), &[("b", "b")]), 1),
        // A loop closed by an entry that loses a double membership: p1 stays
        // only in its last lister p2, so no loop is left to cut.
        (
            "outside lister",
            link(&two_trees(), &[("q1", "p1"), ("p2", "p1")]),
            0,
        ),
    ];
    for (name, bytes, count) in cases {
        let (want, cuts) = reference(&bytes);
        assert_eq!(cuts, count, "[{name}] reference cut count");
        let doc = Document::load(&bytes).unwrap_or_else(|e| panic!("[{name}] load: {e:?}"));
        assert_eq!(doc.groups_untangled_on_load(), count, "[{name}] count");
        assert_eq!(loaded(&doc), want, "[{name}] member lists after the cut");
        // Every cut group nothing else lists is top-level.
        for gid in doc.group_ids() {
            let listed = doc
                .group_ids()
                .into_iter()
                .any(|h| doc.group_members(h).unwrap().contains(&NodeId::Group(gid)));
            assert_eq!(
                doc.node_parent(NodeId::Group(gid)).is_none(),
                !listed,
                "[{name}] parent pointer of {:?}",
                doc.group_name(gid)
            );
        }
    }
}

/// Appends `group from -> (kind, name)` member entries by manifest edit.
fn list_node(bytes: &[u8], edits: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    for (from, kind, name) in edits {
        let arr = if *kind == "object" {
            "objects"
        } else {
            "groups"
        };
        let id = v[arr]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == *name)
            .unwrap()["id"]
            .clone();
        let f = v["groups"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|g| g["name"] == *from)
            .unwrap();
        f["members"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"kind": kind, "id": id}));
    }
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
}

/// Every node listed more than once (four entries of one object over three
/// groups, a group in two groups) is kept once, by the last group in file
/// order that lists it; the count is the number of such NODES.
#[test]
fn double_membership_counts_nodes_and_keeps_the_last_lister() {
    let bytes = save(vec![
        g("p1", vec![g("q1", vec![bx("o1")])]),
        g("p2", vec![g("q2", vec![bx("o2")])]),
        g("s", vec![bx("os")]),
    ]);
    let bytes = list_node(
        &bytes,
        &[
            ("p2", "object", "o1"),
            ("p2", "object", "o1"),
            ("s", "object", "o1"),
            ("s", "group", "q2"),
        ],
    );
    let v = manifest(&bytes);
    let index = |name: &str| {
        v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .position(|g| g["name"] == name)
            .unwrap()
    };
    let last = |names: [&'static str; 2]| -> &'static str {
        if index(names[0]) > index(names[1]) {
            names[0]
        } else {
            names[1]
        }
    };
    let o1_owner = last([last(["q1", "p2"]), "s"]);
    let q2_owner = last(["p2", "s"]);

    let doc = Document::load(&bytes).unwrap();
    assert_eq!(doc.items_in_two_groups_on_load(), 2, "nodes, not entries");
    assert_eq!(doc.groups_untangled_on_load(), 0);
    let by_name = |name: &str| {
        doc.group_ids()
            .into_iter()
            .find(|&g| doc.group_name(g) == Some(name))
            .unwrap()
    };
    let o1 = doc
        .visible_object_ids()
        .into_iter()
        .find(|&o| doc.object_name(o) == Some("o1"))
        .unwrap();
    for gname in ["p1", "q1", "p2", "q2", "s"] {
        let members = doc.group_members(by_name(gname)).unwrap();
        let o1_entries = members.iter().filter(|&&m| m == NodeId::Object(o1)).count();
        assert_eq!(o1_entries, usize::from(gname == o1_owner), "o1 in {gname}");
        let q2_entries = members
            .iter()
            .filter(|&&m| m == NodeId::Group(by_name("q2")))
            .count();
        assert_eq!(q2_entries, usize::from(gname == q2_owner), "q2 in {gname}");
    }
    assert_eq!(doc.node_parent(NodeId::Object(o1)), Some(by_name(o1_owner)));
    assert_eq!(
        doc.node_parent(NodeId::Group(by_name("q2"))),
        Some(by_name(q2_owner))
    );
    // A save writes the single listing; the reopen reports nothing.
    let again = Document::load(&doc.save()).unwrap();
    assert_eq!(again.items_in_two_groups_on_load(), 0);
}

/// Separate two-group loops (`p_i` holds `q_i`, and `q_i` also lists
/// `p_i`), none of them self-listing and none a double membership.
const MANY_LOOPS: usize = 20_000;
/// The load measured 53 ms in the debug test profile; a cut that only
/// scanned every group's list once (work per cut growing with the 40,000
/// groups) measured 1.3 s.
const MANY_LOOPS_BOUND: std::time::Duration = std::time::Duration::from_millis(750);

/// Many genuine loops load untangled within a bounded time, each counted.
#[test]
fn many_separate_loops_load_fast_and_are_all_counted() {
    let roots = (0..MANY_LOOPS)
        .map(|i| g(&format!("p{i}"), vec![g(&format!("q{i}"), vec![])]))
        .collect();
    let bytes = save(roots);
    // Append q_i -> p_i by manifest edit, in one pass.
    let mut entries = read_zip(&bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&m.1).unwrap();
    let groups = v["groups"].as_array_mut().unwrap();
    let id_of: BTreeMap<String, serde_json::Value> = groups
        .iter()
        .map(|g| (g["name"].as_str().unwrap().to_string(), g["id"].clone()))
        .collect();
    assert_eq!(id_of.len(), 2 * MANY_LOOPS, "every group was written");
    for grp in groups.iter_mut() {
        let name = grp["name"].as_str().unwrap().to_string();
        if let Some(i) = name.strip_prefix('q') {
            let p = id_of[&format!("p{i}")].clone();
            grp["members"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"kind": "group", "id": p}));
        }
    }
    m.1 = serde_json::to_vec(&v).unwrap();
    let bytes = write_zip(&entries);

    let t = std::time::Instant::now();
    let doc = Document::load(&bytes).unwrap();
    let took = t.elapsed();
    assert_eq!(doc.groups_untangled_on_load(), MANY_LOOPS);
    assert_eq!(doc.items_in_two_groups_on_load(), 0);
    assert!(
        took < MANY_LOOPS_BOUND,
        "load took {took:?}, bound {MANY_LOOPS_BOUND:?}"
    );
}
