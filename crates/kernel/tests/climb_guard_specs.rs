//! Cycle specs for the parent-climb guards that no other spec reaches
//! (S14 round 5 mutation table). Four guards are covered: removing
//! `refuse_cascade_into_lock`, `world_node_hidden`, `node_in_group_scope` or
//! `node_is_inside` turns its spec red. `visibly_hidden` is unreachable on a
//! cycle (its callers run on an extracted, acyclic copy), so its spec only
//! checks that the entry returns and cannot go red. Plus bounded variants
//! for `node_freeze`'s chain bound and the strict tree audit.
//!
//! Every spec builds an in-memory parent cycle with
//! `Document::set_group_links_for_test`, calls one public entry, and asserts
//! that it returns (with a sane result). Each (spec, fixture) runs in a child
//! process under `ulimit -v` and a short wall-clock guard, so a removed guard
//! turns the spec RED quickly (a timeout, or an allocation abort at the low
//! memory limit) instead of hanging or exhausting the machine.

use kernel::{
    DefRecipe, Document, GroupId, ImportNode, ImportScene, InstanceId, LinkPolicy, MeshRecipe,
    NodeId, ObjectId, Point3, Transform, Vec3,
};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const KIND_ENV: &str = "HEW_CLIMB_KIND";
const WALL: Duration = Duration::from_secs(12);
/// Child address-space limit in kB: a guard removed from a climb that grows a
/// vector aborts here in well under a second instead of taking 3 GB.
const ULIMIT_KB: u64 = 1_500_000;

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

fn mesh(name: &str, x: f64) -> ImportNode {
    ImportNode::Mesh(box_at(name, x))
}

fn inst(def: usize, x: f64) -> ImportNode {
    ImportNode::Instance {
        def,
        pose: Transform::translation(Vec3::new(x, 5.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

/// Also a top-level group T = [obj] (the only group a session can open). R = [D1 = [obj, inst], D2 = [obj, inst]]; a world placement IA of def A,
/// where A = [group GA = [nested placement of B, box]]; def B = a box.
fn fixture() -> Fx {
    let scene = ImportScene {
        materials: vec![],
        defs: vec![
            DefRecipe {
                name: Some("A".into()),
                children: vec![group("GA", vec![inst(1, 0.0), mesh("a_box", 3.0)])],
                locked: false,
            },
            DefRecipe::from_meshes(Some("B".into()), vec![box_at("b_box", 0.0)]),
            DefRecipe::from_meshes(Some("d".into()), vec![box_at("d_box", 0.0)]),
        ],
        roots: vec![
            group(
                "R",
                vec![
                    group("D1", vec![mesh("o1", 10.0), inst(2, 10.0)]),
                    group("D2", vec![mesh("o2", 20.0), inst(2, 20.0)]),
                ],
            ),
            group("T", vec![mesh("ot", 30.0)]),
            inst(0, 40.0),
        ],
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
    let doc = Document::load(&doc.save()).unwrap();
    let groups = doc.group_ids();
    let r = *groups
        .iter()
        .find(|&&g| doc.node_parent(NodeId::Group(g)).is_none())
        .expect("R");
    let kids: Vec<GroupId> = doc
        .group_members(r)
        .unwrap()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Group(g) => Some(g),
            _ => None,
        })
        .collect();
    let objs_of = |g: GroupId| -> Vec<ObjectId> {
        doc.group_members(g)
            .unwrap()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Object(o) => Some(o),
                _ => None,
            })
            .collect()
    };
    let t = *groups
        .iter()
        .find(|&&g| g != r && !kids.contains(&g) && doc.node_parent(NodeId::Group(g)).is_none())
        .expect("T");
    let (d1, d2) = (kids[0], kids[1]);
    let (o1, o2) = (objs_of(d1)[0], objs_of(d2)[0]);
    let ia = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.node_parent(NodeId::Instance(i)).is_none())
        .expect("IA");
    let def_a = doc.instance_def(ia).unwrap();
    let ga = doc
        .def_member_nodes(def_a)
        .unwrap()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(g) => Some(g),
            _ => None,
        })
        .expect("GA");
    let nested = doc
        .group_members(ga)
        .unwrap()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .expect("nested placement");
    Fx {
        doc,
        r,
        d1,
        d2,
        t,
        o1,
        o2,
        ia,
        ga,
        nested,
    }
}

struct Fx {
    doc: Document,
    r: GroupId,
    d1: GroupId,
    d2: GroupId,
    t: GroupId,
    o1: ObjectId,
    #[allow(dead_code)]
    o2: ObjectId,
    ia: InstanceId,
    ga: GroupId,
    nested: InstanceId,
}

impl Fx {
    /// D1 lists R and R's parent is D1: the two-group parent cycle R <-> D1.
    fn cycle(&mut self) {
        let mut m = self.doc.group_members(self.d1).unwrap();
        m.push(NodeId::Group(self.r));
        let p = self.doc.node_parent(NodeId::Group(self.d1));
        self.doc.set_group_links_for_test(self.d1, p, m);
        let rm = self.doc.group_members(self.r).unwrap();
        self.doc.set_group_links_for_test(self.r, Some(self.d1), rm);
    }

    /// GA (a definition's member group) lists itself.
    fn cycle_def_group(&mut self) {
        let mut m = self.doc.group_members(self.ga).unwrap();
        m.push(NodeId::Group(self.ga));
        self.doc.set_group_links_for_test(self.ga, Some(self.ga), m);
    }
}

// ----------------------------------------------------------------- harness

fn in_child(test: &str, kinds: &[&str], body: fn(&str)) {
    if let Ok(kind) = std::env::var(KIND_ENV) {
        body(&kind);
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let mut failures = Vec::new();
    for &kind in kinds {
        let child = Command::new("sh")
            .arg("-c")
            .arg(format!("ulimit -v {ULIMIT_KB}; exec \"$0\" \"$@\""))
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
            Ok(Ok(out)) if out.status.success() => {}
            Ok(Ok(out)) => {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                let tail: Vec<&str> = text
                    .lines()
                    .filter(|l| {
                        l.contains("panicked") || l.contains("memory") || l.contains("assert")
                    })
                    .take(4)
                    .collect();
                failures.push(format!("{kind}: {:?}: {}", out.status, tail.join(" | ")));
            }
            _ => {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
                failures.push(format!(
                    "{kind}: no result in {WALL:?} (the climb does not end)"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{test}: {failures:#?}");
}

// ------------------------------------------------------------------- specs

/// `node_is_inside` (flip_mixed_copy, duplicate_linked): a selected node under
/// the cycle and a selected group outside it; the climb from the node never
/// meets the group.
#[test]
fn node_is_inside_ends_on_a_parent_cycle() {
    in_child(
        "climb_guard_specs::node_is_inside_ends_on_a_parent_cycle",
        &["linked_placements", "linked_array"],
        |k| {
            let mut f = fixture();
            f.cycle();
            let nodes = [NodeId::Object(f.o1), NodeId::Group(f.d2)];
            let shift = Transform::translation(Vec3::new(0.0, 60.0, 0.0));
            match k {
                "linked_placements" => {
                    let _ = f
                        .doc
                        .duplicate_nodes_placements(&nodes, &[shift], LinkPolicy::Linked);
                }
                _ => {
                    let _ = f.doc.duplicate_nodes_array(
                        &nodes,
                        &shift,
                        std::num::NonZeroU32::new(2).unwrap(),
                        LinkPolicy::Linked,
                    );
                }
            }
        },
    );
}

/// `node_in_group_scope`: a group session on D2 is open; ungrouping D1 (inside
/// the cycle, outside the session) asks whether D1 is in scope.
#[test]
fn node_in_group_scope_ends_on_a_parent_cycle() {
    in_child(
        "climb_guard_specs::node_in_group_scope_ends_on_a_parent_cycle",
        &["delete_outside", "frame_sketches"],
        |k| {
            let mut f = fixture();
            f.doc
                .open_group_session(f.t)
                .expect("open the group session");
            f.cycle();
            match k {
                "delete_outside" => {
                    let r = f.doc.ungroup(f.d1);
                    assert!(
                        r.is_err(),
                        "a node outside the session must be refused, got {r:?}"
                    );
                }
                _ => {
                    let _ = f.doc.session_frame_sketches();
                }
            }
        },
    );
}

/// `visibly_hidden`: extract a copy of content under the cycle. A
/// termination check only: the guard is unreachable on a cycle, so removing
/// it leaves this green.
#[test]
fn visibly_hidden_ends_on_a_parent_cycle() {
    in_child(
        "climb_guard_specs::visibly_hidden_ends_on_a_parent_cycle",
        &["extract_item", "extract_placement"],
        |k| {
            let mut f = fixture();
            f.cycle();
            let nodes = [NodeId::Group(f.r)];
            match k {
                "extract_item" => {
                    let _ = f.doc.extract_item(&nodes, false);
                    let _ = f.doc.extract_item(&[NodeId::Object(f.o1)], false);
                }
                _ => {
                    let _ = f.doc.extract_placement(&nodes);
                    let _ = f.doc.extract_placement(&[NodeId::Object(f.o1)]);
                }
            }
        },
    );
}

/// `refuse_cascade_into_lock`: Make Unique down a path whose second placement
/// sits in a definition group that lists itself.
#[test]
fn refuse_cascade_into_lock_ends_on_a_parent_cycle() {
    in_child(
        "climb_guard_specs::refuse_cascade_into_lock_ends_on_a_parent_cycle",
        &["cascade"],
        |_| {
            let mut f = fixture();
            f.cycle_def_group();
            let _ = f.doc.make_unique_by_path(&[f.ia, f.nested], true, false);
        },
    );
}

/// `world_node_hidden`: shown-flags of a definition on loan to an open
/// session whose surfaced content sits in a group that lists itself.
#[test]
fn world_node_hidden_ends_on_a_parent_cycle() {
    in_child(
        "climb_guard_specs::world_node_hidden_ends_on_a_parent_cycle",
        &["explode_session"],
        |_| {
            let mut f = fixture();
            let def_a = f.doc.instance_def(f.ia).unwrap();
            f.doc
                .open_explode_session(f.ia)
                .expect("open the component session");
            // The group the session surfaced from the definition.
            let surfaced: Vec<GroupId> = f
                .doc
                .group_ids()
                .into_iter()
                .filter(|&g| g != f.r && g != f.d1 && g != f.d2)
                .collect();
            for g in surfaced {
                let mut m = f.doc.group_members(g).unwrap();
                m.push(NodeId::Group(g));
                f.doc.set_group_links_for_test(g, Some(g), m);
            }
            let shown = f.doc.expanded_def_placements_shown(def_a);
            assert!(!shown.is_empty());
            let _ = f.doc.expanded_def_sketch_placements(def_a);
        },
    );
}

/// `node_freeze`'s chain bound, bounded: a small cycle, a 1.5 GB address
/// limit and a wall clock, so a removed bound fails in about a second. (The
/// larger untangle_specs guard test dies at 2.9 GB without these limits.)
#[test]
fn node_freeze_climb_is_bounded_on_a_small_cycle() {
    in_child(
        "climb_guard_specs::node_freeze_climb_is_bounded_on_a_small_cycle",
        &["freeze"],
        |_| {
            let mut f = fixture();
            f.cycle();
            let _ = f.doc.node_frozen(NodeId::Object(f.o1));
            let _ = f.doc.node_frozen(NodeId::Group(f.d1));
            let _ = f.doc.node_frozen_reason(NodeId::Object(f.o1));
            let _ = f.doc.node_frozen_by_lock(NodeId::Group(f.r));
            let _ = f.doc.frozen_by_container(NodeId::Object(f.o1));
            let _ = f.doc.set_nodes_locked(&[NodeId::Group(f.d1)], true);
        },
    );
}
