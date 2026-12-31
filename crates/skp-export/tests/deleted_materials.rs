// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no transcendentals are used to build a kept document).
#![allow(clippy::disallowed_methods)]

//! A material deleted in Hew stays deleted in the `.skp` it is saved to:
//! neither a fresh export nor a save back over the file it came from writes
//! it, so reopening the file does not bring it back into the palette. A
//! material renamed in Hew is saved under its new name only.

use kernel::{Document, Material, NodeId, Plane, Point3, Rgba8, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, export, save};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn targets() -> [Target; 2] {
    [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ]
}

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

fn house() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/house.skp"),
    )
    .unwrap()
}

/// A file holding one box painted "Brick", written to `target`.
fn brick_file(target: Target) -> Vec<u8> {
    let mut d = Document::new();
    let s =
        d.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    d.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        d.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    d.end_sketch_gesture(s).unwrap();
    let r = d.extrudable_regions(s).unwrap()[0];
    d.extrude_region(s, r, 1.0).unwrap();
    let o = *d.live_object_ids().last().unwrap();
    d.set_node_name(NodeId::Object(o), Some("A".into()))
        .unwrap();
    let brick = d.add_material(Material::solid("Brick", Rgba8::rgb(200, 0, 0)));
    d.set_object_material(o, Some(brick)).unwrap();
    export(&d, target, env()).unwrap().bytes
}

/// The live palette's material names.
fn names(doc: &Document) -> Vec<String> {
    doc.material_ids()
        .into_iter()
        .map(|id| doc.material(id).unwrap().name.clone())
        .collect()
}

fn delete_named(doc: &mut Document, name: &str) {
    let id = doc
        .material_ids()
        .into_iter()
        .find(|&id| doc.material(id).unwrap().name == name)
        .unwrap_or_else(|| panic!("{name:?} in the palette"));
    doc.delete_material(id).unwrap();
    assert!(!names(doc).iter().any(|n| n == name));
}

#[test]
fn a_material_deleted_from_an_opened_file_stays_deleted_on_save_back() {
    for target in targets() {
        let (mut doc, src) = open(&brick_file(target));
        delete_named(&mut doc, "Brick");
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let back = names(&open(&saved.export.bytes).0);
        assert!(!back.iter().any(|n| n == "Brick"), "{target:?}: {back:?}");
    }
}

/// A SketchUp-authored file: its first palette material, deleted.
#[test]
fn a_material_deleted_from_a_sketchup_file_stays_deleted_on_save_back() {
    for target in targets() {
        let (mut doc, src) = open(&house());
        let name = names(&doc)[0].clone();
        delete_named(&mut doc, &name);
        let want = names(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let back = names(&open(&saved.export.bytes).0);
        assert!(
            !back.contains(&name),
            "{target:?}: deleted {name:?} came back: {back:?}"
        );
        assert_eq!(back, want, "{target:?}");
    }
}

#[test]
fn a_material_deleted_from_an_opened_file_stays_deleted_on_fresh_export() {
    for target in targets() {
        let (mut doc, _) = open(&brick_file(target));
        delete_named(&mut doc, "Brick");
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let back = names(&open(&bytes).0);
        assert!(!back.iter().any(|n| n == "Brick"), "{target:?}: {back:?}");
    }
}

/// No source file at all: a material added and deleted in Hew.
#[test]
fn a_material_added_and_deleted_in_hew_is_not_exported() {
    for target in targets() {
        let mut doc = Document::new();
        let m = doc.add_material(Material::solid("Ghost", Rgba8::rgb(0, 9, 0)));
        doc.delete_material(m).unwrap();
        let out = export(&doc, target, env()).unwrap();
        let model = skpwright::Model::parse(&out.bytes).unwrap();
        assert!(
            model.materials.is_empty(),
            "{target:?}: wrote {} material records",
            model.materials.len()
        );
        assert!(names(&open(&out.bytes).0).is_empty(), "{target:?}");
    }
}

/// A material renamed in Hew is the file's material under a new name: the
/// save back does not also keep the old name as a material of its own.
#[test]
fn a_renamed_material_does_not_leave_its_old_name_behind_on_save_back() {
    for target in targets() {
        let (mut doc, src) = open(&brick_file(target));
        let id = doc
            .material_ids()
            .into_iter()
            .find(|&id| doc.material(id).unwrap().name == "Brick")
            .unwrap();
        doc.set_material_name(id, "Clay".into()).unwrap();
        let want = names(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let back = names(&open(&saved.export.bytes).0);
        assert_eq!(back, want, "{target:?}");
    }
}
