//! A lock on an Object that is a member of a component definition, through
//! a `.skp`. Hew locks a shape; the file holds a lock on each placement. A
//! definition's lone member is written as the definition's own geometry,
//! which has no placement to carry a lock.
#![allow(clippy::disallowed_methods)]

mod common;

use common::digest;
use kernel::{Document, NodeId, ObjectId, Plane, Point3, Transform, Vec3};
use skp_export::{Target, WriteEnv, export};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn board(doc: &mut Document, x: f64) -> ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    let c = [
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 1.0, 0.0, 0.0),
        Point3::new(x + 1.0, 1.0, 0.0),
        Point3::new(x, 1.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, 1.0).unwrap().0
}

fn targets() -> Vec<Target> {
    vec![
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
        Target::Release(skpwright::Release::R2017),
    ]
}

fn roundtrip_same(doc: &Document, what: &str) {
    let before = digest(doc);
    for t in targets() {
        let out = export(doc, t, env()).unwrap();
        let o = skp_import::import(&out.bytes).unwrap();
        let mut back = Document::new();
        back.ingest(o.scene, o.textures_missing).unwrap();
        assert_eq!(before.roots, digest(&back).roots, "{what}: {t:?}");
    }
}

#[test]
fn a_locked_member_of_a_two_member_definition_stays_locked() {
    let mut doc = Document::new();
    let a = NodeId::Object(board(&mut doc, 0.0));
    let b = NodeId::Object(board(&mut doc, 2.0));
    let (def, _i, _) = doc.make_component(&[a, b]).unwrap();
    let _ = doc.place_instance(def, Transform::translation(Vec3::new(5.0, 0.0, 0.0)));
    let members = doc.def_member_nodes(def).unwrap();
    doc.set_nodes_locked(&members[..1], true).unwrap();
    roundtrip_same(&doc, "two-member definition");
}

#[test]
fn a_locked_lone_member_of_a_definition_stays_locked() {
    let mut doc = Document::new();
    let a = NodeId::Object(board(&mut doc, 0.0));
    let (def, _i, _) = doc.make_component(&[a]).unwrap();
    let _ = doc.place_instance(def, Transform::translation(Vec3::new(5.0, 0.0, 0.0)));
    let members = doc.def_member_nodes(def).unwrap();
    doc.set_nodes_locked(&members, true).unwrap();
    roundtrip_same(&doc, "one-member definition");
}
