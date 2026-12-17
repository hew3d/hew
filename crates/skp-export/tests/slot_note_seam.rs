// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! The save note for a slot remainder, checked fast through a seam: a
//! public `skp_export::export_with_slot_limit(doc, target, env, limit)`
//! that behaves as `export` but with the slot ceiling replaced by
//! `limit` (usize). The real 65,536-entry specs are the `#[ignore]` ones in
//! `slot_limits.rs`.

use kernel::{
    Document, ImportNode, ImportScene, ImportTag, Material, MeshRecipe, NO_MATERIAL, Point3, Rgba8,
};
use skp_export::{Target, WriteEnv, export_with_slot_limit};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn quad(name: &str, mat: u32, tag: Option<&str>) -> MeshRecipe {
    let p = Point3::new;
    MeshRecipe {
        name: name.to_string(),
        positions: vec![p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![mat],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NO_MATERIAL,
        tags: vec![
            tag.map(|t| vec![t.to_string()])
                .into_iter()
                .flatten()
                .collect(),
        ],
        extra: Default::default(),
    }
}

fn doc(materials: Vec<Material>, tags: Vec<ImportTag>, roots: Vec<MeshRecipe>) -> Document {
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials,
            defs: Vec::new(),
            roots: roots.into_iter().map(ImportNode::Mesh).collect(),
            guides: Vec::new(),
            tags,
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    d
}

/// Limit 3, five distinct used materials: saves, two are left out, and the
/// note names the limit and the count.
#[test]
fn the_material_remainder_note_names_the_count() {
    let mats = (0..5u32)
        .map(|i| Material::solid(format!("m{i}"), Rgba8::rgba(i as u8 + 1, 0, 0, 255)))
        .collect();
    let roots = (0..5).map(|i| quad(&format!("o{i}"), i, None)).collect();
    let d = doc(mats, Vec::new(), roots);
    let out = export_with_slot_limit(&d, Target::Release(skpwright::Release::R2017), env(), 3)
        .expect("must save, not refuse");
    assert!(
        out.simplified
            .iter()
            .any(|n| n.contains("2") && n.contains("material") && n.contains("3")),
        "{:?}",
        out.simplified
    );
}

/// Limit 3 (Layer0 plus two tags), five tags used: saves, the rest go to
/// Layer0, and the note names the count.
#[test]
fn the_tag_remainder_note_names_the_count() {
    let tags = (0..5)
        .map(|i| ImportTag {
            path: vec![format!("t{i}")],
            hidden: false,
        })
        .collect();
    let roots = (0..5)
        .map(|i| quad(&format!("o{i}"), NO_MATERIAL, Some(&format!("t{i}"))))
        .collect();
    let d = doc(Vec::new(), tags, roots);
    let out = export_with_slot_limit(&d, Target::Release(skpwright::Release::R2017), env(), 3)
        .expect("must save, not refuse");
    assert!(
        out.simplified
            .iter()
            .any(|n| n.contains("tag") && n.contains("3")),
        "{:?}",
        out.simplified
    );
}
