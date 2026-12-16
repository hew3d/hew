//! The strict checker reads a face's paint as the face's own, else its
//! Object's base paint, else the paint of the placement that holds it. A
//! paint that moves between an Object's base and the placement still reads
//! equal; a face that really lost its paint does not.
#![allow(clippy::disallowed_methods)]
mod common;

use kernel::*;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255])
            .unwrap();
    }
    out
}

fn wood() -> Material {
    Material::textured(
        "Wood".to_string(),
        Rgba8::rgba(255, 255, 255, 255),
        Texture {
            image: png_bytes(),
            format: ImageFormat::Png,
            world_size: [0.5, 0.5],
        },
    )
}

/// One box, placed once. `base` paints the Object, `lent` paints the
/// placement.
fn doc(base: bool, lent: bool) -> Document {
    let mut d = Document::new();
    let mesh = MeshRecipe {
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
        base_material: if base { 0 } else { NO_MATERIAL },
        tags: Vec::new(),
        extra: Default::default(),
    };
    d.ingest(
        ImportScene {
            materials: vec![wood()],
            defs: vec![DefRecipe::from_meshes(Some("PanelDef".into()), vec![mesh])],
            roots: vec![ImportNode::Instance {
                def: 0,
                pose: Transform::translation(Vec3::new(0.0, 0.0, 0.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: lent.then_some(0),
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
fn a_paint_moved_from_the_object_to_the_placement_reads_equal() {
    let diffs = common::sweep::compare(&doc(true, false), &doc(false, true));
    assert!(diffs.is_empty(), "{diffs:#?}");
}

#[test]
fn a_face_that_really_lost_its_paint_still_differs() {
    let diffs = common::sweep::compare(&doc(true, false), &doc(false, false));
    assert!(!diffs.is_empty(), "a lost face paint went unreported");
    let diffs = common::sweep::compare(&doc(false, true), &doc(false, false));
    assert!(!diffs.is_empty(), "a lost placement paint went unreported");
}
