//! The strict checker and `compare` read a face's back paint: a back paint
//! that is dropped or swapped differs, one that is unchanged does not.
#![allow(clippy::disallowed_methods)]
mod common;

use kernel::*;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A box whose top face is painted on its back with material `back` (an
/// index into the two solids below), or not at all.
fn doc(back: Option<u32>) -> Document {
    let mut d = Document::new();
    let mut m = MeshRecipe {
        name: "Panel".to_string(),
        positions: vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let mut backs = vec![NO_MATERIAL; 6];
    backs[1] = back.unwrap_or(NO_MATERIAL);
    m.extra.face_back_materials = backs;
    d.ingest(
        ImportScene {
            materials: vec![
                Material::solid("Red".to_string(), Rgba8::rgba(200, 10, 10, 255)),
                Material::solid("Green".to_string(), Rgba8::rgba(10, 200, 10, 255)),
            ],
            defs: vec![DefRecipe::from_meshes(Some("PanelDef".into()), vec![m])],
            roots: vec![ImportNode::Instance {
                def: 0,
                pose: Transform::translation(Vec3::new(0.0, 0.0, 0.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            }],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            geo: None,
            extra: Default::default(),
        },
        Vec::new(),
    )
    .unwrap();
    d.forget_history().unwrap();
    d
}

#[test]
fn an_unchanged_back_paint_reads_equal() {
    let diffs = common::sweep::compare(&doc(Some(0)), &doc(Some(0)));
    assert!(diffs.is_empty(), "{diffs:#?}");
}

#[test]
fn a_dropped_back_paint_differs() {
    let diffs = common::sweep::compare(&doc(Some(0)), &doc(None));
    assert!(!diffs.is_empty(), "a dropped back paint went unreported");
}

#[test]
fn a_swapped_back_paint_differs() {
    let diffs = common::sweep::compare(&doc(Some(0)), &doc(Some(1)));
    assert!(!diffs.is_empty(), "a swapped back paint went unreported");
}
