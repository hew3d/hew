//! Content a `.skp` holds that the open cannot keep is reported, never
//! dropped in silence: the open report's warnings name the loss.

use kernel::*;
use skp_export::{Target, WriteEnv, export};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

/// A unit box standing at `x`.
fn board(doc: &mut Document, x: f64) -> NodeId {
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(plane);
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
    let (o, _) = doc.extrude_region(s, region, 1.0).unwrap();
    NodeId::Object(o)
}

/// A box wrapped in `n` groups, and one loose box beside it.
fn nested(n: usize) -> Document {
    let mut d = Document::new();
    let mut top = board(&mut d, 0.0);
    for _ in 0..n {
        let (g, _) = d.group_nodes(&[top]).unwrap();
        top = NodeId::Group(g);
    }
    board(&mut d, 5.0);
    d
}

/// Groups nest without limit in a document, and its `.skp` writes every
/// level. Reading the file back keeps the deep box: the reader walks the
/// placements itself and has no depth cap, so nothing is left out and
/// nothing needs reporting.
#[test]
fn a_box_grouped_seventy_deep_survives_a_skp_round_trip() {
    let d = nested(70);
    assert_eq!(
        Document::load(&d.save()).unwrap().live_object_ids().len(),
        2,
        "the document itself holds both boxes"
    );
    for t in [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ] {
        let w = export(&d, t, env()).unwrap();
        // The file holds both boxes.
        let faces: usize = skpwright::Model::parse(&w.bytes)
            .unwrap()
            .geometry
            .iter()
            .map(|r| r.mesh.faces.len())
            .sum();
        assert_eq!(faces, 12, "{t:?}: the written file holds both boxes");
        let out = skp_import::import(&w.bytes).unwrap();
        let warnings = out.warnings.clone();
        let mut back = Document::new();
        back.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(
            back.live_object_ids().len(),
            2,
            "{t:?}: the deep box was lost (warnings: {warnings:?})"
        );
        assert!(
            warnings.iter().all(|w| !w.contains("deep")),
            "{t:?}: nothing was left out, so nothing is reported: {warnings:?}"
        );
    }
}

/// About a thousand levels survive too (no depth cap, no stack overflow).
#[test]
fn a_box_grouped_a_thousand_deep_survives_a_skp_round_trip() {
    let d = nested(1000);
    for t in [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ] {
        let w = export(&d, t, env()).unwrap();
        let out = skp_import::import(&w.bytes).unwrap();
        let mut back = Document::new();
        back.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(back.live_object_ids().len(), 2, "{t:?}");
    }
}

/// The same box under fewer levels than the reader's limit comes back:
/// the control for the case above.
#[test]
fn a_box_grouped_sixty_deep_survives_a_skp_round_trip() {
    let d = nested(60);
    for t in [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ] {
        let w = export(&d, t, env()).unwrap();
        let out = skp_import::import(&w.bytes).unwrap();
        let mut back = Document::new();
        back.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(back.live_object_ids().len(), 2, "{t:?}");
    }
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn textured_box() -> Document {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255])
            .unwrap();
    }
    let mut mat = Material::solid("T".to_string(), Rgba8::rgba(255, 255, 255, 255));
    mat.texture = Some(Texture {
        image: out,
        format: ImageFormat::Png,
        world_size: [1.0, 1.0],
    });
    let (a, b) = (p(0., 0., 0.), p(1., 1., 1.));
    let mesh = MeshRecipe {
        name: "A".to_string(),
        positions: vec![
            p(a.x, a.y, a.z),
            p(b.x, a.y, a.z),
            p(b.x, b.y, a.z),
            p(a.x, b.y, a.z),
            p(a.x, a.y, b.z),
            p(b.x, a.y, b.z),
            p(b.x, b.y, b.z),
            p(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![0; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![mat],
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut d = Document::new();
    d.ingest(scene, Vec::new()).unwrap();
    d
}

/// The textured box's file with every face's texture placement set to
/// `k` (a 3x3 by rows, as SketchUp stores it).
fn with_placement(k: [f64; 9]) -> Vec<u8> {
    let first = export(&textured_box(), Target::ByContent, env()).unwrap();
    let mut m = skpwright::Model::parse(&first.bytes).unwrap();
    for g in &mut m.geometry {
        for f in &mut g.mesh.faces {
            f.texture = Some(Box::new(skpwright::FaceTexture {
                front: k,
                back: k,
                front_extra: [0.0; 3],
                back_extra: [0.0; 3],
                front_pins: Vec::new(),
                back_pins: Vec::new(),
                flags: [0, 1],
            }));
        }
    }
    skpwright::Document::from_model_with(
        &m,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 3,
        },
    )
    .and_then(|d| d.write())
    .unwrap()
}

fn frames(n: &ImportNode) -> Vec<bool> {
    match n {
        ImportNode::Mesh(m) => m.face_uv_frames.iter().map(Option::is_some).collect(),
        ImportNode::Group { children, .. } => children.iter().flat_map(frames).collect(),
        _ => Vec::new(),
    }
}

/// Hew holds a texture placement as an affine frame. A distorted
/// (projective) SketchUp placement opens as the least-squares affine fit
/// of its corner UVs, and the open says the distortion was approximated.
/// (The fit itself is checked in `texture_placement_fit.rs`.)
#[test]
fn a_distorted_texture_placement_is_approximated_and_reported() {
    // Control: the same placement without its projective column fits a
    // frame on every face, with nothing to report.
    let affine = skp_import::import(&with_placement([
        10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 1.0,
    ]))
    .unwrap();
    let fitted: Vec<bool> = affine.scene.roots.iter().flat_map(frames).collect();
    assert!(
        !fitted.is_empty() && fitted.iter().all(|&b| b),
        "{fitted:?}"
    );
    assert!(affine.warnings.is_empty(), "{:?}", affine.warnings);

    let out = skp_import::import(&with_placement([
        10.0, 0.0, 0.01, 0.0, 10.0, 0.004, 0.0, 0.0, 1.0,
    ]))
    .unwrap();
    let fitted: Vec<bool> = out.scene.roots.iter().flat_map(frames).collect();
    assert!(
        fitted.iter().all(|&b| b),
        "{} of {} faces fell back to the default mapping",
        fitted.iter().filter(|&&b| !b).count(),
        fitted.len()
    );
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("texture distortion approximated") && w.contains("'A'")),
        "no 'texture distortion approximated' warning naming the mesh: {:?}",
        out.warnings
    );
}
