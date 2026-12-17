// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Placements that carry one persistent id, beyond the two shapes of
//! `diag_dup_pid.rs`.
//!
//! A placement is addressed by where it is (its list and its position in
//! that list); its pid is data it carries. So:
//!
//! * (a) two placements with one pid in the SAME list keep their own
//!   geometry and attributes through an unchanged save and through an edit;
//! * (b) every placement of a file whose pids repeat gets a node key of its
//!   own, and two opens of one file give the same keys;
//! * (c) a placement whose pid is unique in the file keeps the pid as its
//!   node key (guard: nothing changes for ordinary files).
//!
//! The import scene's node keys (`ImportNode::{Group, Instance}::key`) are
//! the surface for (b) and (c); attribute targets name those keys.

use kernel::{
    AttrTarget, AttrValue, Document, EntityRef, ImportNode, ImportScene, NodeId, Point3, Transform,
    Vec3,
};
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

const A: u32 = 0x00A1_B2C3;
const B: u32 = 0x00D4_E5F6;

/// Where a placement sits in a parsed model: (run, position in its list).
type At = (usize, usize);

fn placements_of(m: &Model, def: u32) -> Vec<At> {
    let mut at = Vec::new();
    for (ri, r) in m.geometry.iter().enumerate() {
        for (pi, p) in r.placed.iter().enumerate() {
            if p.defref == def {
                at.push((ri, pi));
            }
        }
    }
    at
}

fn def_index(m: &Model, name: &str) -> u32 {
    m.definitions
        .iter()
        .find(|d| d.name == name)
        .unwrap()
        .map_index
        .unwrap() as u32
}

/// Writes `m` with the placement `first` numbered A and `second` numbered B,
/// then rewrites B to A in the bytes (skpwright renumbers a repeated pid, so
/// a model-level edit cannot make the shape SketchUp's copies leave).
fn share_a_pid(mut m: Model, first: At, second: At) -> Vec<u8> {
    m.geometry[first.0].placed[first.1].pid = A;
    m.geometry[second.0].placed[second.1].pid = B;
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
    let carriers = again
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| p.pid == A)
        .count();
    assert_eq!(carriers, 2, "two placements carry one pid");
    out
}

fn exported(d: &Document) -> Model {
    let bytes = skp_export::export(
        d,
        skp_export::Target::Release(skpwright::Release::R2017),
        env(),
    )
    .unwrap()
    .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    // Dictionaries Hew writes for its own bookkeeping are not under test;
    // only the dynamic attributes stay.
    m.dictionaries.retain(|a| {
        !matches!(a.owner, skpwright::Owner::Instance(..))
            || a.dictionaries
                .iter()
                .any(|d| d.name == "dynamic_attributes")
    });
    m
}

// ---------------------------------------------------------------- (a) ----

/// Two groups at the root, 1 m and 2 m tall, in one list, one pid.
fn two_groups_one_list() -> Vec<u8> {
    let mut d = Document::new();
    let a = boxed(&mut d, 0.0, 1.0, "A");
    let b = boxed(&mut d, 4.0, 2.0, "B");
    group(&mut d, &[a], "GA");
    group(&mut d, &[b], "GB");
    let m = exported(&d);
    let (ga, gb) = (
        placements_of(&m, def_index(&m, "GA")),
        placements_of(&m, def_index(&m, "GB")),
    );
    assert_eq!((ga.len(), gb.len()), (1, 1));
    assert_eq!(ga[0].0, gb[0].0, "both are in one list");
    share_a_pid(m, ga[0], gb[0])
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
fn two_groups_sharing_a_pid_in_one_list_keep_their_geometry_on_an_unchanged_save() {
    let bytes = two_groups_one_list();
    let (doc, src) = open(&bytes);
    let want = world(&doc);
    assert_eq!(want.len(), 2, "{want:?}");
    assert_ne!(want[0].1[3], want[1].1[3], "the two boxes differ in height");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (again, _) = open(&saved.export.bytes);
        assert_eq!(world(&again), want, "{target:?}");
    }
}

/// Two components, 1 m and 2 m tall, placed once each in the root list with
/// one pid, with different attributes.
fn two_components_one_list() -> Vec<u8> {
    let mut d = Document::new();
    let a = boxed(&mut d, 0.0, 1.0, "A");
    let b = boxed(&mut d, 0.0, 2.0, "B");
    let (ca, ia, _) = d.make_component(&[a]).unwrap();
    let (cb, ib, _) = d.make_component(&[b]).unwrap();
    d.set_component_name(ca, Some("CA".into())).ok();
    d.set_component_name(cb, Some("CB".into())).ok();
    for (i, state) in [(ia, 0), (ib, 1)] {
        d.attr_set(
            AttrTarget::Entity(EntityRef::Instance(i)),
            "dynamic_attributes",
            "state",
            AttrValue::Int(state),
        )
        .unwrap();
    }
    d.transform_instance(ib, &Transform::translation(Vec3::new(4.0, 0.0, 0.0)))
        .unwrap();
    let m = exported(&d);
    let mut at: Vec<At> = Vec::new();
    for def in m
        .definitions
        .iter()
        .filter(|d| d.kind == skpwright::DefinitionKind::Component)
    {
        at.extend(placements_of(&m, def.map_index.unwrap() as u32));
    }
    assert_eq!(at.len(), 2, "one placement per component");
    assert_eq!(at[0].0, at[1].0, "both are in one list");
    share_a_pid(m, at[0], at[1])
}

/// (top in mm, state, x in mm) of every instance, sorted: which copy is
/// where, with which attributes.
fn copies(doc: &Document) -> Vec<(i64, i64, i64)> {
    let mut out = Vec::new();
    for i in doc.instance_ids() {
        let def = doc.instance_def(i).unwrap();
        let mut top = f64::MIN;
        for o in doc.def_members(def).unwrap() {
            for (_, v) in doc.object(o).unwrap().vertices().iter() {
                top = top.max(v.position.z);
            }
        }
        let s = format!(
            "{:?}",
            doc.attr_get(&AttrTarget::Entity(EntityRef::Instance(i)))
                .unwrap()
        );
        let state = if s.contains("Int(1)") {
            1
        } else if s.contains("Int(0)") {
            0
        } else {
            -1
        };
        let x = doc.instance_pose(i).unwrap().apply_point(Point3::ORIGIN).x;
        out.push((
            (top * 1000.0).round() as i64,
            state,
            (x * 1000.0).round() as i64,
        ));
    }
    out.sort();
    out
}

#[test]
fn two_placements_sharing_a_pid_in_one_list_keep_geometry_and_attributes_unchanged() {
    let bytes = two_components_one_list();
    let (doc, src) = open(&bytes);
    let want = copies(&doc);
    assert_eq!(want, vec![(1000, 0, 0), (2000, 1, 4000)], "the read itself");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (again, _) = open(&saved.export.bytes);
        assert_eq!(copies(&again), want, "{target:?}");
    }
}

#[test]
fn two_placements_sharing_a_pid_in_one_list_keep_geometry_and_attributes_after_an_edit() {
    let bytes = two_components_one_list();
    let (mut doc, src) = open(&bytes);
    assert_eq!(
        copies(&doc),
        vec![(1000, 0, 0), (2000, 1, 4000)],
        "the read itself"
    );
    let first = doc
        .instance_ids()
        .into_iter()
        .find(|&i| {
            doc.instance_pose(i)
                .unwrap()
                .apply_point(Point3::ORIGIN)
                .x
                .abs()
                < 1e-9
        })
        .unwrap();
    doc.transform_instance(first, &Transform::translation(Vec3::new(0.0, 2.0, 0.0)))
        .unwrap();
    let want = copies(&doc);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (again, _) = open(&saved.export.bytes);
        assert_eq!(copies(&again), want, "{target:?}");
    }
}

// ---------------------------------------------------------------- (b) ----

/// Importer key of every Group and Instance in the scene, in tree order
/// (roots, then each definition's members).
fn node_keys(scene: &ImportScene) -> Vec<u64> {
    fn walk(nodes: &[ImportNode], out: &mut Vec<u64>) {
        for n in nodes {
            match n {
                ImportNode::Group { children, key, .. } => {
                    out.extend(*key);
                    walk(children, out);
                }
                ImportNode::Instance { key, .. } => out.extend(*key),
                ImportNode::Mesh(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&scene.roots, &mut out);
    for d in &scene.defs {
        walk(&d.children, &mut out);
    }
    out
}

fn keys_of_open(bytes: &[u8]) -> Vec<u64> {
    node_keys(&skp_import::import(bytes).unwrap().scene)
}

#[test]
fn placements_sharing_a_pid_each_get_a_node_key_of_their_own_and_two_opens_agree() {
    for bytes in [two_groups_one_list(), two_components_one_list()] {
        let first = keys_of_open(&bytes);
        let again = keys_of_open(&bytes);
        assert_eq!(first, again, "two opens give the same keys");
        let mut sorted = first.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            first.len(),
            "every placement has its own key: {first:?}"
        );
    }
}

// ---------------------------------------------------------------- (c) ----

/// Guard: a file whose pids are all unique keeps each placement's pid as
/// its node key.
#[test]
fn a_placement_with_a_unique_pid_keeps_the_pid_as_its_node_key() {
    let mut d = Document::new();
    let a = boxed(&mut d, 0.0, 1.0, "A");
    let b = boxed(&mut d, 4.0, 2.0, "B");
    group(&mut d, &[a], "GA");
    group(&mut d, &[b], "GB");
    let bytes = skp_export::export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    let m = Model::parse(&bytes).unwrap();
    let mut pids: Vec<u64> = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .map(|p| u64::from(p.pid))
        .collect();
    pids.sort();
    let mut uniq = pids.clone();
    uniq.dedup();
    assert_eq!(uniq, pids, "the fixture's pids are unique");
    let mut keys = keys_of_open(&bytes);
    keys.sort();
    assert!(keys.len() >= 2, "the groups are nodes: {keys:?}");
    for k in &keys {
        assert!(pids.contains(k), "key {k} is not a pid in {pids:?}");
    }
}
