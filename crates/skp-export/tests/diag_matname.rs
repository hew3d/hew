// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! Two materials with one name come back from a whole export as "name" and
//! "name#1". The `.skp` format holds same-named materials (the corpus file
//! `SWTrophy-Pillar.skp` holds four of each of thirteen names, and the
//! reader keeps them as read), and every container Hew writes reads them
//! back apart, so the `#n` suffix of `unique_name` in `Author::materials`
//! is Hew's choice, not the format's. Whether a person should see the
//! suffix is a decision made for this case.

use kernel::{Document, Material, ObjectId, Plane, Point3, Rgba8, Vec3};
use skp_export::{Target, WriteEnv, export};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn cube(doc: &mut Document, x: f64) -> ObjectId {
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
    *doc.live_object_ids().last().unwrap()
}

fn names(doc: &Document) -> Vec<String> {
    let mut v: Vec<String> = doc
        .material_ids()
        .iter()
        .map(|i| doc.material(*i).unwrap().name.clone())
        .collect();
    v.sort();
    v
}

#[test]
fn same_named_materials_keep_their_names_through_a_whole_export() {
    let mut d = Document::new();
    let red = d.add_material(Material::solid("Brick", Rgba8::rgba(200, 0, 0, 255)));
    let blue = d.add_material(Material::solid("Brick", Rgba8::rgba(0, 0, 200, 255)));
    let a = cube(&mut d, 0.0);
    d.set_object_material(a, Some(red)).unwrap();
    let b = cube(&mut d, 3.0);
    d.set_object_material(b, Some(blue)).unwrap();
    let want = names(&d);
    assert_eq!(want, ["Brick", "Brick"]);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let out = export(&d, target, env()).unwrap();
        let back = skp_import::import(&out.bytes).unwrap();
        let mut d2 = Document::new();
        d2.ingest(back.scene, back.textures_missing).unwrap();
        assert_eq!(names(&d2), want, "{target:?}");
    }
}

/// Evidence that the format allows the names: the same two materials,
/// renamed to one name inside the written file's model and written again
/// for each container, read back as two materials of that name. Passes on
/// main; it is the proof for the class, not the defect.
#[test]
fn every_container_holds_two_materials_with_one_name() {
    let mut d = Document::new();
    let red = d.add_material(Material::solid("Brick", Rgba8::rgba(200, 0, 0, 255)));
    let blue = d.add_material(Material::solid("Brick#1", Rgba8::rgba(0, 0, 200, 255)));
    let a = cube(&mut d, 0.0);
    d.set_object_material(a, Some(red)).unwrap();
    let b = cube(&mut d, 3.0);
    d.set_object_material(b, Some(blue)).unwrap();
    for t in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
        Target::Release(skpwright::Release::R8),
    ] {
        let bytes = export(&d, t, env()).unwrap().bytes;
        let mut m = skpwright::Model::parse(&bytes).unwrap();
        for mm in m.materials.iter_mut() {
            match mm {
                skpwright::Material::Solid { name, .. }
                | skpwright::Material::Textured { name, .. } => *name = "Brick".into(),
            }
        }
        let out: Vec<u8> = match t {
            Target::ByContent => skpwright::Document::from_model_with(&m, env())
                .unwrap()
                .write()
                .unwrap(),
            Target::Release(skpwright::Release::R2021) => {
                m.to_archive_with(
                    skpwright::ArchiveTarget::Revision(skpwright::Revision::R17),
                    env(),
                )
                .unwrap()
                .0
            }
            s => skpwright::StreamDocument::from_model_with(&m, s.release().unwrap(), env())
                .unwrap()
                .write(),
        };
        let back = skp_import::import(&out).unwrap();
        let mut d2 = Document::new();
        d2.ingest(back.scene, back.textures_missing).unwrap();
        assert_eq!(names(&d2), ["Brick", "Brick"], "{t:?}");
    }
}
