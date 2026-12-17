// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Oracle for placements that share a persistent id (the root fix:
//! a save makes every placement's pid unique before it reads the model).
//!
//! Part 1 is the 15 probes of the earlier audit, unedited in behavior. Part 2
//! is five specs for the shared-pid case, on the 2017 stream and the 2026
//! container.
//!
//! PA { IA { A 1 m } } and PB { IB { B 2 m } } at the root, with IA and IB
//! carrying one persistent id (what SketchUp leaves when a group is copied
//! with its parent). Open, save, add a box inside one parent, save again
//! with the source the first save returned, save a third time: every save
//! must keep A as a 1 m box and B as a 2 m box.
//!
//! The source a save returns used to record no file position for any node,
//! so the next save picked the first placement that carried the pid and put
//! the other placement's geometry back in its place.

use kernel::{Document, NodeId, Point3, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

/// A named square box with its low corner at (x, 0, 0), `h` tall.
fn boxed(doc: &mut Document, x: f64, h: f64, name: &str) -> NodeId {
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    );
    let c = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    doc.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, h).unwrap();
    let o = *doc.live_object_ids().last().unwrap();
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    NodeId::Object(o)
}

fn group(doc: &mut Document, members: &[NodeId], name: &str) -> NodeId {
    let (g, _) = doc.group_nodes(members).unwrap();
    doc.set_node_name(NodeId::Group(g), Some(name.into()))
        .unwrap();
    NodeId::Group(g)
}

const PIDS: [u32; 3] = [0x00A1_B2C3, 0x00D4_E5F6, 0x00C7_D8E9];

/// G0 (a plain group, made `g0_first` or last) and `n` parents P_k{I_k{box_k}},
/// every I_k carrying one pid.
fn fixture(n: usize, g0_first: bool) -> Vec<u8> {
    fixture_with(n, g0_first, Extra::None)
}

/// What a spec adds to the model before the carriers' pids are made equal.
#[derive(Clone, Copy, PartialEq)]
enum Extra {
    None,
    /// A scene that hides the shared pid.
    HideShared,
    /// A dimension at the root, anchored on the second carrier's box through
    /// the path (second parent, second carrier, the box's own placement).
    DimThroughSecond,
}

fn fixture_with(n: usize, g0_first: bool, extra: Extra) -> Vec<u8> {
    let mut d = Document::new();
    let names = ["A", "B", "C"];
    if g0_first {
        let z = boxed(&mut d, -4.0, 0.25, "Z");
        group(&mut d, &[z], "G0");
    }
    let mut inner = Vec::new();
    for (k, &name) in names.iter().enumerate().take(n) {
        let b = boxed(&mut d, 4.0 * k as f64, 1.0 + k as f64, name);
        inner.push(group(&mut d, &[b], &format!("I{}", name)));
    }
    for k in 0..n {
        group(&mut d, &[inner[k]], &format!("P{}", names[k]));
    }
    if !g0_first {
        let z = boxed(&mut d, -4.0, 0.25, "Z");
        group(&mut d, &[z], "G0");
    }
    let bytes = skp_export::export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    m.dictionaries.clear();
    let def_of = |m: &Model, name: &str| {
        m.definitions
            .iter()
            .find(|d| d.name == name)
            .unwrap()
            .map_index
            .unwrap() as u32
    };
    let pid_of = |m: &Model, def: u32| {
        m.geometry
            .iter()
            .flat_map(|r| r.placed.iter())
            .find(|p| p.defref == def)
            .unwrap()
            .pid
    };
    let pids: Vec<u32> = (0..n)
        .map(|k| pid_of(&m, def_of(&m, &format!("I{}", names[k]))))
        .collect();
    let guid0 = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .find(|p| p.pid == pids[0])
        .unwrap()
        .guid
        .clone();
    for r in &mut m.geometry {
        for p in &mut r.placed {
            if let Some(k) = pids.iter().position(|&x| x == p.pid) {
                p.pid = PIDS[k];
                if k > 0 {
                    p.guid = guid0.clone();
                }
            }
        }
    }
    match extra {
        Extra::None => {}
        Extra::HideShared => {
            m.scenes.push(skpwright::Scene {
                name: "Hide".into(),
                hidden_entities: vec![PIDS[0]],
                ..Default::default()
            });
        }
        Extra::DimThroughSecond => {
            let pb_def = def_of(&m, "PB");
            let pb_pid = pid_of(&m, pb_def);
            let b_def = def_of(&m, "B");
            let b_pid = pid_of(&m, b_def);
            let run = m
                .geometry
                .iter()
                .find(|r| r.def_index == Some(b_def as usize))
                .unwrap();
            let (v0, v1) = (run.mesh.vertex_pids[0], run.mesh.vertex_pids[1]);
            assert!(v0 != 0 && v1 != 0 && v0 != v1, "vertex pids");
            let at = |v: u32| skpwright::Anchor {
                kind: 2,
                entity: Some(v),
                path: vec![pb_pid, PIDS[1], b_pid],
                ..Default::default()
            };
            m.dimensions = vec![skpwright::Dimension {
                def_index: None,
                start: at(v0),
                end: at(v1),
                normal: [0.0, 0.0, 1.0],
                x_axis: [1.0, 0.0, 0.0],
                offset_m: 0.2,
                variant: 1,
                ..Default::default()
            }];
        }
    }
    // run order, for the record
    for (ri, r) in m.geometry.iter().enumerate() {
        let name = r.def_index.and_then(|di| {
            m.definitions
                .iter()
                .find(|d| d.map_index == Some(di))
                .map(|d| d.name.clone())
        });
        eprintln!(
            "run {ri}: {name:?} placed {:?}",
            r.placed.iter().map(|p| p.pid).collect::<Vec<_>>()
        );
    }
    let mut out = skpwright::StreamDocument::from_model_with(&m, skpwright::Release::R2017, env())
        .unwrap()
        .write();
    for &pid in PIDS.iter().take(n).skip(1) {
        let (from, to) = (pid.to_le_bytes(), PIDS[0].to_le_bytes());
        for i in 0..out.len().saturating_sub(3) {
            if out[i..i + 4] == from {
                out[i..i + 4].copy_from_slice(&to);
            }
        }
    }
    let again = Model::parse(&out).unwrap();
    let count = again
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| p.pid == PIDS[0])
        .count();
    assert_eq!(count, n, "placements carrying one pid");
    out
}

/// (name, low corner and top in mm) of every Object below `n`.
fn leaves(doc: &Document, n: NodeId, out: &mut Vec<(String, [i64; 4])>) {
    match n {
        NodeId::Object(o) => {
            let (mut lo, mut hi) = ([f64::MAX; 3], f64::MIN);
            for (_, v) in doc.object(o).unwrap().vertices().iter() {
                let p = [v.position.x, v.position.y, v.position.z];
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                }
                hi = hi.max(p[2]);
            }
            out.push((
                doc.object_name(o).unwrap_or("").to_string(),
                [lo[0], lo[1], lo[2], hi].map(|x| (x * 1000.0).round() as i64),
            ));
        }
        NodeId::Group(g) => {
            for m in doc.group_members(g).unwrap() {
                leaves(doc, m, out);
            }
        }
        NodeId::Instance(_) => panic!("no instances in this fixture"),
    }
}

fn world(doc: &Document) -> Vec<(String, [i64; 4])> {
    let mut out = Vec::new();
    for n in doc.top_level_nodes() {
        leaves(doc, n, &mut out);
    }
    out.sort();
    out
}

fn group_named(doc: &Document, name: &str) -> kernel::GroupId {
    doc.top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(g) if doc.group_name(g) == Some(name) => Some(g),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no top-level group {name}"))
}

/// Opens a session on the group `parent`, draws a box `x` metres along, and
/// closes the session.
fn add_box_inside(doc: &mut Document, parent: &str, x: f64, name: &str) {
    let g = group_named(doc, parent);
    doc.open_group_session(g).unwrap();
    boxed(doc, x, 0.5, name);
    doc.close_group_session().unwrap();
}

fn top(doc: &Document, name: &str) -> NodeId {
    NodeId::Group(group_named(doc, name))
}

fn scenario(n: usize, g0_first: bool, delete_g0: bool, edits: &[&str]) {
    let bytes = fixture(n, g0_first);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let (mut doc, src) = open(&bytes);
        if delete_g0 {
            doc.delete_node(top(&doc, "G0")).unwrap();
        }
        let want = world(&doc);
        let mut saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            world(&open(&saved.export.bytes).0),
            want,
            "{target:?} save 1"
        );
        for (i, e) in edits.iter().enumerate() {
            add_box_inside(&mut doc, e, 20.0 + 4.0 * i as f64, &format!("E{i}"));
            saved = save(&doc, target, env(), Some(&saved.source)).unwrap();
            assert_eq!(
                world(&open(&saved.export.bytes).0),
                world(&doc),
                "{target:?} save {} after editing {e}",
                i + 2
            );
        }
    }
}

#[test]
fn two_g0_first_deleted_edit_pa() {
    scenario(2, true, true, &["PA", "PB"]);
}
#[test]
fn two_g0_first_deleted_edit_pb() {
    scenario(2, true, true, &["PB", "PA"]);
}
#[test]
fn two_g0_last_deleted_edit_pa() {
    scenario(2, false, true, &["PA", "PB"]);
}
#[test]
fn two_g0_last_deleted_edit_pb() {
    scenario(2, false, true, &["PB", "PA"]);
}
#[test]
fn three_kept_edit_pc_pb_pa() {
    scenario(3, true, false, &["PC", "PB", "PA"]);
}
#[test]
fn three_kept_edit_pa_pb_pc() {
    scenario(3, true, false, &["PA", "PB", "PC"]);
}
#[test]
fn three_g0_first_deleted() {
    scenario(3, true, true, &["PA", "PB", "PC"]);
}
#[test]
fn three_g0_first_deleted_rev() {
    scenario(3, true, true, &["PC", "PB", "PA"]);
}

/// P_k{Q_k{I_k{box}}} (depth 2 wrap) or I_k at root (wrap 0); I_k share one pid.
fn fixture_wrap(n: usize, wrap: usize) -> Vec<u8> {
    let mut d = Document::new();
    let names = ["A", "B", "C"];
    let mut cur = Vec::new();
    for (k, &name) in names.iter().enumerate().take(n) {
        let b = boxed(&mut d, 4.0 * k as f64, 1.0 + k as f64, name);
        cur.push(group(&mut d, &[b], &format!("I{}", name)));
    }
    let wraps = ["Q", "P"];
    for w in 0..wrap {
        for k in 0..n {
            cur[k] = group(
                &mut d,
                &[cur[k]],
                &format!("{}{}", wraps[2 - wrap + w], names[k]),
            );
        }
    }
    let bytes = skp_export::export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    m.dictionaries.clear();
    let def_of = |m: &Model, name: &str| {
        m.definitions
            .iter()
            .find(|d| d.name == name)
            .unwrap()
            .map_index
            .unwrap() as u32
    };
    let pid_of = |m: &Model, def: u32| {
        m.geometry
            .iter()
            .flat_map(|r| r.placed.iter())
            .find(|p| p.defref == def)
            .unwrap()
            .pid
    };
    let pids: Vec<u32> = (0..n)
        .map(|k| pid_of(&m, def_of(&m, &format!("I{}", names[k]))))
        .collect();
    let guid0 = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .find(|p| p.pid == pids[0])
        .unwrap()
        .guid
        .clone();
    for r in &mut m.geometry {
        for p in &mut r.placed {
            if let Some(k) = pids.iter().position(|&x| x == p.pid) {
                p.pid = PIDS[k];
                if k > 0 {
                    p.guid = guid0.clone();
                }
            }
        }
    }
    let mut out = skpwright::StreamDocument::from_model_with(&m, skpwright::Release::R2017, env())
        .unwrap()
        .write();
    for &pid in PIDS.iter().take(n).skip(1) {
        let (from, to) = (pid.to_le_bytes(), PIDS[0].to_le_bytes());
        for i in 0..out.len().saturating_sub(3) {
            if out[i..i + 4] == from {
                out[i..i + 4].copy_from_slice(&to);
            }
        }
    }
    let again = Model::parse(&out).unwrap();
    assert_eq!(
        again
            .geometry
            .iter()
            .flat_map(|r| r.placed.iter())
            .filter(|p| p.pid == PIDS[0])
            .count(),
        n
    );
    out
}

fn scenario_wrap(bytes: Vec<u8>, delete: Option<&str>, edits: &[&str]) {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let (mut doc, src) = open(&bytes);
        if let Some(g) = delete {
            doc.delete_node(top(&doc, g)).unwrap();
        }
        let want = world(&doc);
        let mut saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            world(&open(&saved.export.bytes).0),
            want,
            "{target:?} save 1"
        );
        for (i, e) in edits.iter().enumerate() {
            add_box_inside(&mut doc, e, 20.0 + 4.0 * i as f64, &format!("E{i}"));
            saved = save(&doc, target, env(), Some(&saved.source)).unwrap();
            assert_eq!(
                world(&open(&saved.export.bytes).0),
                world(&doc),
                "{target:?} save {} after editing {e}",
                i + 2
            );
        }
    }
}

#[test]
fn nested_depth2_edit_pb_pa() {
    scenario_wrap(fixture_wrap(2, 2), None, &["PB", "PA"]);
}
#[test]
fn nested_depth2_edit_pa_pb() {
    scenario_wrap(fixture_wrap(2, 2), None, &["PA", "PB"]);
}
#[test]
fn three_delete_pa_edit_pc_pb() {
    scenario_wrap(fixture_wrap(3, 1), Some("PA"), &["PC", "PB"]);
}
#[test]
fn three_delete_pb_edit_pc_pa() {
    scenario_wrap(fixture_wrap(3, 1), Some("PB"), &["PC", "PA"]);
}
#[test]
fn three_delete_pb_edit_pa_pc() {
    scenario_wrap(fixture_wrap(3, 1), Some("PB"), &["PA", "PC"]);
}
#[test]
fn root_shared_edit_ib_ia() {
    scenario_wrap(fixture_wrap(2, 0), None, &["IB", "IA"]);
}
#[test]
fn root_shared_three_delete_ia() {
    scenario_wrap(fixture_wrap(3, 0), Some("IA"), &["IC", "IB"]);
}

// ======================================================================
// Part 2: five specs for the shared-pid case, on the 2017 stream and the 2026
// container.
// ======================================================================

const TARGETS: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

/// Every placement's pid in the parsed file, over every run.
fn placement_pids(bytes: &[u8]) -> Vec<u32> {
    Model::parse(bytes)
        .unwrap()
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .map(|p| p.pid)
        .collect()
}

/// The pid a node origin names, for the origins that name a placement.
fn origin_pid(o: &skp_import::Origin) -> Option<u32> {
    use skp_import::Origin::*;
    match *o {
        Group { pid } | GroupGeometry { pid } | Instance { pid } => Some(pid),
        _ => None,
    }
}

/// The document's heights by box name: every box must reopen with its own.
fn heights(doc: &Document) -> Vec<(String, i64)> {
    world(doc).into_iter().map(|(n, b)| (n, b[3])).collect()
}

fn origins(src: &SkpSource) -> Vec<(u64, skp_import::Origin)> {
    src.nodes.iter().map(|(k, n)| (*k, n.origin)).collect()
}

/// After the first save of the two-carrier fixture no pid is on two
/// placements, and for every document node the returned source holds, exactly
/// one placement in the parsed file carries the source's pid for it.
#[test]
fn after_a_save_no_pid_is_on_two_placements_and_every_source_pid_names_one() {
    let bytes = fixture(2, false);
    for target in TARGETS {
        let (doc, src) = open(&bytes);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let pids = placement_pids(&saved.export.bytes);
        let mut seen = std::collections::BTreeSet::new();
        for &p in pids.iter().filter(|&&p| p != 0) {
            assert!(
                seen.insert(p),
                "{target:?}: pid {p:#x} is on two placements: {pids:x?}"
            );
        }
        let mut checked = 0;
        for (key, n) in &saved.source.nodes {
            let Some(pid) = origin_pid(&n.origin) else {
                continue;
            };
            let carriers = pids.iter().filter(|&&p| p == pid).count();
            assert_eq!(
                carriers, 1,
                "{target:?}: node {key} names pid {pid:#x}, carried by {carriers} placements"
            );
            checked += 1;
        }
        assert!(
            checked >= 4,
            "{target:?}: the source names the groups ({checked})"
        );
    }
}

/// A second unchanged save of that file returns a source with the
/// same pids as the first.
#[test]
fn a_second_unchanged_save_returns_the_same_pids() {
    let bytes = fixture(2, false);
    for target in TARGETS {
        let (doc, src) = open(&bytes);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        assert_eq!(
            origins(&first.source),
            origins(&second.source),
            "{target:?}: the node pids moved between two saves"
        );
        let mut a = placement_pids(&first.export.bytes);
        let mut b = placement_pids(&second.export.bytes);
        a.sort();
        b.sort();
        assert_eq!(a, b, "{target:?}: the written placements' pids moved");
    }
}

/// A source whose nodes have no `at`, saved after an edit inside one
/// parent: every box reopens with its own height.
#[test]
fn a_source_with_no_sites_saved_after_an_edit_keeps_every_box() {
    for (n, g0_first, parents) in [(2usize, false, ["PA", "PB"]), (2, true, ["PB", "PA"])] {
        let bytes = fixture(n, g0_first);
        for target in TARGETS {
            for parent in parents {
                let (mut doc, mut src) = open(&bytes);
                for node in src.nodes.values_mut() {
                    node.at = None;
                }
                add_box_inside(&mut doc, parent, 20.0, "E0");
                let want = heights(&doc);
                let saved = save(&doc, target, env(), Some(&src)).unwrap();
                let (back, _) = open(&saved.export.bytes);
                assert_eq!(
                    heights(&back),
                    want,
                    "{target:?}: g0_first={g0_first}, edited {parent}, no sites"
                );
                assert_eq!(world(&back), world(&doc), "{target:?}: {parent} world");
            }
        }
    }
}

/// The groups named `name`, wherever they sit.
fn groups_named(doc: &Document, name: &str) -> Vec<kernel::GroupId> {
    fn walk(doc: &Document, n: NodeId, name: &str, out: &mut Vec<kernel::GroupId>) {
        if let NodeId::Group(g) = n {
            if doc.group_name(g) == Some(name) {
                out.push(g);
            }
            for m in doc.group_members(g).unwrap() {
                walk(doc, m, name, out);
            }
        }
    }
    let mut out = Vec::new();
    for n in doc.top_level_nodes() {
        walk(doc, n, name, &mut out);
    }
    out
}

fn hidden_in_first_scene(doc: &Document, name: &str) -> bool {
    let hidden = doc.scenes()[0]
        .hidden_nodes
        .clone()
        .unwrap_or_else(|| panic!("the scene saves its hidden set"));
    let gs = groups_named(doc, name);
    assert_eq!(gs.len(), 1, "one group {name}");
    let sid = doc.sid_of(&kernel::EntityRef::Group(gs[0])).unwrap();
    hidden.contains(&sid)
}

/// A scene that hides the shared pid. After a save and a reopen both
/// carriers are hidden in that scene, and the parsed file's scene lists both
/// pids.
#[test]
fn a_scene_that_hides_the_shared_pid_hides_both_carriers_after_a_save() {
    let bytes = fixture_with(2, false, Extra::HideShared);
    let m = Model::parse(&bytes).unwrap();
    assert_eq!(m.scenes.len(), 1, "the fixture has its scene");
    assert_eq!(
        m.scenes[0].hidden_entities,
        vec![PIDS[0]],
        "the fixture's scene hides the shared pid"
    );
    let (doc0, _) = open(&bytes);
    assert!(
        hidden_in_first_scene(&doc0, "IA") && hidden_in_first_scene(&doc0, "IB"),
        "the open hides both carriers"
    );
    for target in TARGETS {
        let (doc, src) = open(&bytes);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        assert!(
            hidden_in_first_scene(&back, "IA"),
            "{target:?}: IA hidden after reopen"
        );
        assert!(
            hidden_in_first_scene(&back, "IB"),
            "{target:?}: IB hidden after reopen"
        );
        let parsed = Model::parse(&saved.export.bytes).unwrap();
        let carriers: Vec<u32> = ["IA", "IB"]
            .iter()
            .map(|n| {
                let def = parsed
                    .definitions
                    .iter()
                    .find(|d| d.name == *n)
                    .unwrap()
                    .map_index
                    .unwrap() as u32;
                parsed
                    .geometry
                    .iter()
                    .flat_map(|r| r.placed.iter())
                    .find(|p| p.defref == def)
                    .unwrap()
                    .pid
            })
            .collect();
        assert_ne!(
            carriers[0], carriers[1],
            "{target:?}: the carriers have pids of their own"
        );
        let mut listed = parsed.scenes[0].hidden_entities.clone();
        listed.sort();
        let mut want = carriers.clone();
        want.sort();
        assert_eq!(
            listed, want,
            "{target:?}: the file's scene lists both carriers' pids"
        );
    }
}

/// A named node's name, for an anchor's node.
fn node_name(doc: &Document, n: NodeId) -> String {
    match n {
        NodeId::Object(o) => doc.object_name(o).unwrap_or("").to_string(),
        NodeId::Group(g) => doc.group_name(g).unwrap_or("").to_string(),
        NodeId::Instance(_) => "<instance>".into(),
    }
}

/// Each dimension: the world points of its two ends in mm, and the names of
/// the nodes its ends are on.
fn dimensions(doc: &Document) -> Vec<([i64; 6], [Option<String>; 2])> {
    let mm = |x: f64| (x * 1000.0).round() as i64;
    let mut out: Vec<_> = doc
        .annotation_ids()
        .into_iter()
        .filter_map(|id| match doc.annotation(id)? {
            kernel::Annotation::LinearDimension { a, b, .. } => Some((
                [
                    a.point.x, a.point.y, a.point.z, b.point.x, b.point.y, b.point.z,
                ]
                .map(mm),
                [a.node, b.node].map(|n| n.map(|n| node_name(doc, n))),
            )),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

/// A dimension anchored through the second carrier. After a save and
/// a reopen it is still there and still on its own geometry (box B, not A).
#[test]
fn a_dimension_anchored_through_the_second_carrier_survives_a_save() {
    let bytes = fixture_with(2, false, Extra::DimThroughSecond);
    let (doc0, _) = open(&bytes);
    let want = dimensions(&doc0);
    assert_eq!(want.len(), 1, "the fixture's dimension opens: {want:?}");
    // B is the box 4 m along: the dimension is on B's corners.
    assert!(
        want[0].0[0] >= 4000 && want[0].0[3] >= 4000,
        "the fixture's dimension is on B: {want:?}"
    );
    for target in TARGETS {
        let (doc, src) = open(&bytes);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        assert_eq!(dimensions(&back), want, "{target:?}: after one save");
        // And again, with an edit inside the first parent in between.
        let (mut doc, src) = open(&bytes);
        add_box_inside(&mut doc, "PA", 20.0, "E0");
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        assert_eq!(dimensions(&back), want, "{target:?}: after an edit in PA");
        assert_eq!(
            world(&back),
            world(&doc),
            "{target:?}: world after the edit"
        );
    }
}
