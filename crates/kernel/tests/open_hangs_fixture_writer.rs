//! Writes the large-face playtest files: one open object of one face, as
//! `.hew`, into the directory named by `HEW_OPEN_HANGS_FIXTURES`.
//!
//! ```text
//! HEW_OPEN_HANGS_FIXTURES=/some/dir cargo test -p kernel --test all \
//!     open_hangs_fixture_writer:: -- --ignored
//! ```

use crate::common::triangulate_shapes::{self as shapes, Face};
use kernel::{Document, ImportNode, ImportScene, MeshRecipe, NO_MATERIAL, Point3};
use std::path::Path;

/// One imported mesh of one face with holes.
fn document_of(name: &str, face: &Face) -> Document {
    let mut positions = Vec::with_capacity(face.vertex_count());
    let mut loop_of = |ring: &[[f64; 3]]| -> Vec<usize> {
        let first = positions.len();
        positions.extend(ring.iter().map(|p| Point3::new(p[0], p[1], p[2])));
        (first..positions.len()).collect()
    };
    let outer = loop_of(&face.outer);
    let holes: Vec<Vec<usize>> = face.holes.iter().map(|h| loop_of(h)).collect();
    let recipe = MeshRecipe {
        name: name.to_string(),
        positions,
        faces: vec![outer],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![holes],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(
            ImportScene {
                materials: Vec::new(),
                defs: Vec::new(),
                roots: vec![ImportNode::Mesh(recipe)],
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
        .expect("ingest");
    assert_eq!(
        (report.objects_created, report.skipped.len()),
        (1, 0),
        "{name}"
    );
    doc
}

/// The one object has one face with `want`'s outer vertex count, hole count
/// and vertices in every hole.
fn assert_shape(name: &str, doc: &Document, want: (usize, usize, usize)) {
    let (outer, holes, per_hole) = want;
    let id = doc.visible_object_ids()[0];
    let object = doc.object(id).expect("the object");
    assert_eq!(object.faces().len(), 1, "{name}: faces");
    let (_, face) = object.faces().iter().next().expect("the face");
    let length = |l| {
        let first = object.loops()[l].first_half_edge;
        let (mut at, mut n) = (first, 0usize);
        loop {
            n += 1;
            at = object.half_edges()[at].next;
            if at == first {
                break n;
            }
        }
    };
    assert_eq!(length(face.outer_loop), outer, "{name}: outer vertices");
    assert_eq!(face.inner_loops.len(), holes, "{name}: holes");
    assert!(
        face.inner_loops.iter().all(|&l| length(l) == per_hole),
        "{name}: hole vertices"
    );
}

#[test]
#[ignore = "writes the playtest files; set HEW_OPEN_HANGS_FIXTURES and run with --ignored"]
fn write_open_hangs_large_face_files() {
    let dir = std::env::var("HEW_OPEN_HANGS_FIXTURES").expect("HEW_OPEN_HANGS_FIXTURES");
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).expect("create the directory");
    // Each with its outer vertex count, hole count and vertices per hole.
    let files = [
        // A circle of radius 10 m with a hole of radius 5 m, 100,000
        // vertices each.
        (
            "face-100k-100k.hew",
            shapes::circle_with_hole(200_000, 10.0),
            (100_000, 1, 100_000),
        ),
        (
            "face-5000-holes.hew",
            shapes::wall_with_square_holes(5_000),
            (4, 5_000, 4),
        ),
        (
            "face-20000-holes.hew",
            shapes::wall_with_square_holes(20_000),
            (4, 20_000, 4),
        ),
    ];
    for (name, face, want) in &files {
        let bytes = document_of(name, face).save();
        let doc = Document::load(&bytes).expect("the file reopens");
        assert_eq!(doc.visible_object_ids().len(), 1);
        assert_shape(name, &doc, *want);
        std::fs::write(dir.join(name), &bytes).expect("write");
        println!("{name}: {} bytes", bytes.len());
    }
}
