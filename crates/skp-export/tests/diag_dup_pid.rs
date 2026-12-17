// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Two groups, one in the root and one inside a definition, that carry the same persistent
//! id (SketchUp's copies of a group's parent leave exactly this) must each
//! come back as their own geometry on a save back over the file. The save
//! keeps the file's placements in a map by pid, so the second group is
//! written against the first one's definition: a document with a 1 m cube
//! and a 2 m tall box reopens with two 2 m boxes.
//!
//! The second test is the same shape for attributes: two placements of one
//! component with different attributes and one pid. The importer addresses
//! a placement's attributes by pid, so both copies read the same ones.

use kernel::{AttrTarget, AttrValue, Document, EntityRef, NodeId, Point3, Transform, Vec3};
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

/// PA { IA { A } } and IB { B } at the top level, with the root's IB given
/// the pid of the IA inside PA.
fn file_with_a_shared_pid() -> Vec<u8> {
    let mut d = Document::new();
    let a = boxed(&mut d, 0.0, 1.0, "A");
    let b = boxed(&mut d, 4.0, 2.0, "B");
    let ia = group(&mut d, &[a], "IA");
    group(&mut d, &[ia], "PA");
    group(&mut d, &[b], "IB");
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
    // The writer numbers a pid only once, so the two are given pids no
    // other record has, and the second is rewritten to the first in the
    // bytes: the shape a SketchUp copy of a group's parent leaves.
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

#[test]
fn two_groups_sharing_a_pid_keep_their_own_geometry_on_an_unchanged_save() {
    let bytes = file_with_a_shared_pid();
    let (doc, src) = open(&bytes);
    let want = world(&doc);
    assert_eq!(want.len(), 2, "{want:?}");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (again, _) = open(&saved.export.bytes);
        assert_eq!(world(&again), want, "{target:?}");
    }
}

/// Both placements of one component, one at the root and one inside the
/// group PA, with different attributes, carrying the same pid.
fn file_with_two_copies_sharing_a_pid() -> Vec<u8> {
    let mut d = Document::new();
    let c = boxed(&mut d, 0.0, 1.0, "C");
    let (comp, first, _) = d.make_component(&[c]).unwrap();
    let (second, _) = d
        .place_instance(comp, Transform::translation(Vec3::new(4.0, 0.0, 0.0)))
        .unwrap();
    group(&mut d, &[NodeId::Instance(second)], "PA");
    for (i, state) in [(first, 0), (second, 1)] {
        d.attr_set(
            AttrTarget::Entity(EntityRef::Instance(i)),
            "dynamic_attributes",
            "state",
            AttrValue::Int(state),
        )
        .unwrap();
    }
    let bytes = skp_export::export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    m.dictionaries.retain(|a| {
        !matches!(a.owner, skpwright::Owner::Instance(..))
            || a.dictionaries
                .iter()
                .any(|d| d.name == "dynamic_attributes")
    });
    // The component's own placements: the root's and the one in PA's list.
    let comp_def = m
        .definitions
        .iter()
        .find(|d| d.kind == skpwright::DefinitionKind::Component)
        .unwrap()
        .map_index
        .unwrap() as u32;
    let mut at: Vec<(usize, usize)> = Vec::new();
    for (ri, r) in m.geometry.iter().enumerate() {
        for (pi, p) in r.placed.iter().enumerate() {
            if p.defref == comp_def {
                at.push((ri, pi));
            }
        }
    }
    assert_eq!(at.len(), 2, "two placements of the component");
    const A: u32 = 0x00A1_B2C3;
    const B: u32 = 0x00D4_E5F6;
    m.geometry[at[0].0].placed[at[0].1].pid = A;
    m.geometry[at[1].0].placed[at[1].1].pid = B;
    let mut out = skpwright::StreamDocument::from_model_with(&m, skpwright::Release::R2017, env())
        .unwrap()
        .write();
    let (from, to) = (B.to_le_bytes(), A.to_le_bytes());
    let hits: Vec<usize> = (0..out.len().saturating_sub(3))
        .filter(|&i| out[i..i + 4] == from)
        .collect();
    assert_eq!(hits.len(), 1, "the pid is in the file once");
    out[hits[0]..hits[0] + 4].copy_from_slice(&to);
    let again = Model::parse(&out).unwrap();
    let carriers = again
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| p.pid == A)
        .count();
    assert_eq!(carriers, 2, "two placements carry one pid");
    out
}

/// The `state` attribute of every instance in the document, sorted.
fn states(doc: &Document) -> Vec<i64> {
    fn walk(doc: &Document, n: NodeId, out: &mut Vec<i64>) {
        match n {
            NodeId::Instance(i) => {
                let a = doc
                    .attr_get(&AttrTarget::Entity(EntityRef::Instance(i)))
                    .unwrap();
                let s = format!("{a:?}");
                out.push(if s.contains("Int(1)") {
                    1
                } else if s.contains("Int(0)") {
                    0
                } else {
                    -1
                });
            }
            NodeId::Group(g) => {
                for m in doc.group_members(g).unwrap() {
                    walk(doc, m, out);
                }
            }
            NodeId::Object(_) => {}
        }
    }
    let mut out = Vec::new();
    for n in doc.top_level_nodes() {
        walk(doc, n, &mut out);
    }
    out.sort();
    out
}

#[test]
fn two_copies_sharing_a_pid_keep_their_own_attributes_after_an_edit() {
    let bytes = file_with_two_copies_sharing_a_pid();
    let (mut doc, src) = open(&bytes);
    assert_eq!(states(&doc), vec![0, 1]);
    let root_copy = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .unwrap();
    doc.transform_instance(root_copy, &Transform::translation(Vec3::new(0.0, 2.0, 0.0)))
        .unwrap();
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (again, _) = open(&saved.export.bytes);
        assert_eq!(states(&again), vec![0, 1], "{target:?}");
    }
}
