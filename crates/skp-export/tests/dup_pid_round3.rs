// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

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

fn file_with_two_parents_sharing_a_child_pid() -> Vec<u8> {
    let mut d = Document::new();
    let a = boxed(&mut d, 0.0, 1.0, "A");
    let b = boxed(&mut d, 4.0, 2.0, "B");
    let ia = group(&mut d, &[a], "IA");
    let ib = group(&mut d, &[b], "IB");
    group(&mut d, &[ia], "PA");
    group(&mut d, &[ib], "PB");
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
    let (ia_def, ib_def) = (def_of(&m, "IA"), def_of(&m, "IB"));
    let pid_of = |m: &Model, def: u32| {
        m.geometry
            .iter()
            .flat_map(|r| r.placed.iter())
            .find(|p| p.defref == def)
            .unwrap()
            .pid
    };
    let (pid_a, pid_b) = (pid_of(&m, ia_def), pid_of(&m, ib_def));
    assert_ne!(pid_a, pid_b);
    let guid_a = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .find(|p| p.pid == pid_a)
        .unwrap()
        .guid
        .clone();
    const A: u32 = 0x00A1_B2C3;
    const B: u32 = 0x00D4_E5F6;
    for r in &mut m.geometry {
        for p in &mut r.placed {
            if p.pid == pid_a {
                p.pid = A;
            } else if p.pid == pid_b {
                p.pid = B;
                p.guid = guid_a.clone();
            }
        }
    }
    let mut out = skpwright::StreamDocument::from_model_with(&m, skpwright::Release::R2017, env())
        .unwrap()
        .write();
    let (from, to) = (B.to_le_bytes(), A.to_le_bytes());
    let mut n = 0;
    for i in 0..out.len().saturating_sub(3) {
        if out[i..i + 4] == from {
            out[i..i + 4].copy_from_slice(&to);
            n += 1;
        }
    }
    assert!(n > 0, "the pid is not in the file");
    let again = Model::parse(&out).unwrap();
    let count = again
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| p.pid == A)
        .count();
    assert_eq!(count, 2, "two placements carry one pid");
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

fn run(edit_first: &str, edit_second: &str) {
    let bytes = file_with_two_parents_sharing_a_child_pid();
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let (mut doc, src) = open(&bytes);
        let mut want = world(&doc);
        assert_eq!(want.len(), 2, "{want:?}");
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            world(&open(&saved.export.bytes).0),
            want,
            "{target:?} save 1"
        );

        add_box_inside(&mut doc, edit_first, 8.0, "D");
        let saved = save(&doc, target, env(), Some(&saved.source)).unwrap();
        let mut want2 = world(&doc);
        want2.sort();
        assert_eq!(
            world(&open(&saved.export.bytes).0),
            want2,
            "{target:?} save 2"
        );

        add_box_inside(&mut doc, edit_second, 12.0, "E");
        let saved = save(&doc, target, env(), Some(&saved.source)).unwrap();
        let mut want3 = world(&doc);
        want3.sort();
        assert_eq!(
            world(&open(&saved.export.bytes).0),
            want3,
            "{target:?} save 3"
        );
        want.clear();
    }
}

#[test]
fn a_second_save_after_editing_the_later_parent_keeps_both_boxes() {
    run("PB", "PB");
}

#[test]
fn a_second_save_after_editing_the_earlier_parent_keeps_both_boxes() {
    run("PA", "PA");
}

#[test]
fn a_third_save_after_editing_each_parent_in_turn_keeps_both_boxes() {
    run("PB", "PA");
    run("PA", "PB");
}
