// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! A group copied without Make Unique shares one file definition among its
//! placements: one at the top level and one inside a component. A group
//! nested in that definition is then shared too, though only one placement
//! names it. Moving the top-level group and saving must leave the copy
//! inside the component where the file had it; the nested group's definition
//! is rewritten in place for the moved copy, so the other copy moves with it.

mod common;

use kernel::{Document, NodeId, Point3, Transform, Vec3};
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

fn boxed(doc: &mut Document, x: f64, name: &str) -> NodeId {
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
    doc.extrude_region(s, r, 1.0).unwrap();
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

/// GA (a box at x = 0 and a group GN holding a box at x = 10) at the top
/// level; the component C holds GB (a box at x = 4 and a group GM holding a
/// box at x = 12). The file's GB placement is then pointed at GA's
/// definition and posed 4 m along x: two placements of one group
/// definition, and GN's definition, placed once, inside it.
fn file_with_a_copied_group() -> Vec<u8> {
    let mut d = Document::new();
    let a = boxed(&mut d, 0.0, "A");
    let n = boxed(&mut d, 10.0, "N");
    let gn = group(&mut d, &[n], "GN");
    group(&mut d, &[a, gn], "GA");
    let b = boxed(&mut d, 4.0, "B");
    let m2 = boxed(&mut d, 12.0, "M");
    let gm = group(&mut d, &[m2], "GM");
    let gb = group(&mut d, &[b, gm], "GB");
    d.make_component(&[gb]).unwrap();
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
    let (ga, gb) = (def_of(&m, "GA"), def_of(&m, "GB"));
    let mut hit = 0;
    for r in &mut m.geometry {
        for p in &mut r.placed {
            if p.defref == gb {
                p.defref = ga;
                p.transform[9] = 4.0 / 0.0254;
                p.transform[10] = 0.0;
                p.transform[11] = 0.0;
                hit += 1;
            }
        }
    }
    assert_eq!(hit, 1);
    skpwright::StreamDocument::from_model_with(&m, skpwright::Release::R2017, env())
        .unwrap()
        .write()
}

/// Every Object's low x corner in mm, by name, with how often it occurs;
/// where the instance of the component puts it is left out (its def's own
/// coordinates are what a save must keep).
fn lows(doc: &Document) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    for o in doc.live_object_ids() {
        let lo = doc
            .object(o)
            .unwrap()
            .vertices()
            .iter()
            .map(|(_, v)| v.position.x)
            .fold(f64::MAX, f64::min);
        out.push((
            doc.object_name(o).unwrap_or("").to_string(),
            (lo * 1000.0).round() as i64,
        ));
    }
    out.sort();
    out
}

#[test]
fn moving_a_group_whose_definition_is_copied_leaves_the_copy_alone() {
    let bytes = file_with_a_copied_group();
    let (mut doc, src) = open(&bytes);
    let g = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(g) if doc.group_name(g) == Some("GA") => Some(g),
            _ => None,
        })
        .expect("the top-level group");
    doc.transform_group(g, &Transform::translation(Vec3::new(0.3, 0.2, 0.5)))
        .unwrap();
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (again, _, _) = common::sweep::open(&saved.export.bytes).unwrap();
        let diffs = common::sweep::compare(&doc, &again);
        assert!(
            diffs.is_empty(),
            "{target:?}: {diffs:?}\nwant {:?}\ngot  {:?}",
            lows(&doc),
            lows(&again)
        );
    }
}
