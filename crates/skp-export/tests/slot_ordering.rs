// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! Past the slot ceiling, the materials something is painted with get the
//! slots, before the unused ones, and the note counts every material left
//! unpainted: a save back does as a fresh save does. The ceiling is
//! replaced by a small limit.

use kernel::{Document, Material, NodeId, Plane, Point3, Rgba8, Vec3};
use skp_export::{SkpSource, WriteEnv, export_with_slot_limit, save_with_slot_limit, target_of};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn open(bytes: &[u8]) -> (Document, Option<SkpSource>) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, Some(src))
}

fn box_skp() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/box.skp"),
    )
    .unwrap()
}

/// How many faces of the document resolve to a material.
fn painted(doc: &Document) -> usize {
    let mut n = 0;
    for o in doc.live_object_ids() {
        for (f, _) in doc.object(o).unwrap().faces().iter() {
            let (own, base) = doc.face_material_pair(o, f).unwrap();
            n += usize::from(own.or(base).is_some());
        }
    }
    n
}

/// Five materials added to the box's document, the last one on the box:
/// four are unused, one is in use. The used one gets a slot.
#[test]
fn a_save_back_gives_the_slots_to_the_used_materials_first() {
    let bytes = box_skp();
    let (mut doc, src) = open(&bytes);
    let mut last = None;
    for i in 0..5u8 {
        last = Some(doc.add_material(Material::solid(
            format!("extra{i}"),
            Rgba8::rgba(i + 1, 9, 9, 255),
        )));
    }
    let o = doc.live_object_ids()[0];
    doc.set_object_material(o, last).unwrap();

    // The file's own materials hold the low slots: two more fit.
    let top = skpwright::Model::parse(&bytes)
        .unwrap()
        .material_links
        .iter()
        .map(|l| usize::from(l.0))
        .max()
        .unwrap_or(0);
    let limit = top + 2;
    let fresh = export_with_slot_limit(&doc, target_of(&bytes), env(), limit).unwrap();
    let fresh_painted = painted(&open(&fresh.bytes).0);
    assert!(fresh_painted > 0);

    let saved = save_with_slot_limit(&doc, target_of(&bytes), env(), src.as_ref(), limit).unwrap();
    assert_eq!(painted(&open(&saved.export.bytes).0), fresh_painted);
}

/// A tall unit cube at x, painted with `m`.
fn painted_cube(doc: &mut Document, x: f64, m: kernel::MaterialId) {
    let s =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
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
    doc.set_object_material(o, Some(m)).unwrap();
    let _ = NodeId::Object(o);
}

/// X, Y and Z are all in use, and Z looks like Y, so Z rides on Y's slot.
/// With one slot, Y is cut: Z goes unpainted with it, and the note counts
/// all three.
#[test]
fn a_twin_of_a_material_cut_by_the_limit_is_counted() {
    let mut doc = Document::new();
    let x = doc.add_material(Material::solid("X", Rgba8::rgba(200, 0, 0, 255)));
    let y = doc.add_material(Material::solid("Y", Rgba8::rgba(0, 200, 0, 255)));
    let z = doc.add_material(Material::solid("Z", Rgba8::rgba(0, 200, 0, 255)));
    painted_cube(&mut doc, 0.0, x);
    painted_cube(&mut doc, 2.0, y);
    painted_cube(&mut doc, 4.0, z);
    let out = export_with_slot_limit(&doc, skp_export::Target::ByContent, env(), 1).unwrap();
    let note = out
        .simplified
        .iter()
        .find(|n| n.contains("materials"))
        .unwrap_or_else(|| panic!("a note: {:?}", out.simplified));
    assert!(
        note.contains("of the 3 in use") && note.contains("the other 2 "),
        "{note}"
    );
}

/// A, a twin of A, and B: all in use, one cube each. A fresh save lets the
/// twin ride on A's slot, so B gets one; a save back does the same.
#[test]
fn a_save_back_lets_a_twin_ride_so_a_distinct_material_keeps_its_slot() {
    let bytes = box_skp();
    let (mut doc, src) = open(&bytes);
    let a = doc.add_material(Material::solid("A", Rgba8::rgba(200, 0, 0, 255)));
    let a2 = doc.add_material(Material::solid("A2", Rgba8::rgba(200, 0, 0, 255)));
    let b = doc.add_material(Material::solid("B", Rgba8::rgba(0, 0, 200, 255)));
    painted_cube(&mut doc, 10.0, a);
    painted_cube(&mut doc, 12.0, a2);
    painted_cube(&mut doc, 14.0, b);
    let top = skpwright::Model::parse(&bytes)
        .unwrap()
        .material_links
        .iter()
        .map(|l| usize::from(l.0))
        .max()
        .unwrap_or(0);
    let limit = top + 2;
    let fresh = export_with_slot_limit(&doc, target_of(&bytes), env(), limit).unwrap();
    let saved = save_with_slot_limit(&doc, target_of(&bytes), env(), src.as_ref(), limit).unwrap();
    assert_eq!(
        painted(&open(&saved.export.bytes).0),
        painted(&open(&fresh.bytes).0)
    );
}
