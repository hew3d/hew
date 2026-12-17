//! A save back with a source keeps the tag of a sketch with no edge of its
//! own (see `sketch_tag_all_shared_key.rs`): unchanged, after an edit that
//! adds a root sketch, and after a second unchanged save, on every
//! container.

use kernel::{Document, ImportSketch, ImportTag, Plane, Point3, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, export, save};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn p(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 0.0)
}

type Seg = ((f64, f64), (f64, f64));

fn lines(tags: Vec<Vec<String>>, segs: &[Seg]) -> ImportSketch {
    ImportSketch {
        plane: Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        def: None,
        group: None,
        segments: segs
            .iter()
            .map(|&((a, b), (c, d))| [p(a, b), p(c, d)])
            .collect(),
        curves: Vec::new(),
        filled: Vec::new(),
        tags,
        imported: false,
    }
}

fn site() -> Vec<String> {
    vec!["Site".to_string()]
}

fn doc_of(sketches: Vec<ImportSketch>) -> Document {
    let scene = kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: ["Site", "Other"]
            .iter()
            .map(|n| ImportTag {
                path: vec![n.to_string()],
                hidden: false,
            })
            .collect(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra {
            sketches,
            ..Default::default()
        },
    };
    let mut d = Document::new();
    d.ingest(scene, Vec::new()).unwrap();
    d
}

/// Untagged A (two lines), tagged B wholly on A's first line.
fn wholly_shared() -> Document {
    let a = lines(
        Vec::new(),
        &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))],
    );
    let b = lines(vec![site()], &[((0.0, 0.0), (2.0, 0.0))]);
    doc_of(vec![a, b])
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

fn tags_of(doc: &Document) -> Vec<Vec<Vec<String>>> {
    let mut tags: Vec<_> = doc
        .sketch_ids()
        .into_iter()
        .map(|s| doc.sketch_tags(s).to_vec())
        .collect();
    tags.sort();
    tags
}

fn reopened(bytes: &[u8]) -> Vec<Vec<Vec<String>>> {
    let out = skp_import::import(bytes).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    tags_of(&back)
}

fn tagged(tags: &[Vec<Vec<String>>]) -> usize {
    tags.iter().filter(|t| !t.is_empty()).count()
}

#[test]
fn a_save_back_with_a_source_keeps_the_shared_sketch_tag() {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
    ] {
        let first = export(&wholly_shared(), target, env()).unwrap().bytes;
        let (mut doc, src) = open(&first);
        assert_eq!(tagged(&tags_of(&doc)), 1, "{target:?}: open");

        // Unchanged.
        let again = save(&doc, target, env(), Some(&src)).unwrap().export.bytes;
        assert_eq!(tagged(&reopened(&again)), 1, "{target:?}: unchanged");

        // After an edit that adds a root sketch.
        let s = doc.add_sketch(
            Plane::from_point_normal(Point3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        );
        doc.begin_sketch_gesture(s).unwrap();
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(7.0, 7.0, 5.0), Point3::new(8.0, 7.0, 5.0))
            .unwrap();
        doc.end_sketch_gesture(s).unwrap();
        let edited = save(&doc, target, env(), Some(&src)).unwrap().export.bytes;
        let back = reopened(&edited);
        assert_eq!(tagged(&back), 1, "{target:?}: edited");
        assert_eq!(back.len(), 3, "{target:?}: edited sketches");

        // A second unchanged save, from the reopened edit.
        let (doc2, src2) = open(&edited);
        let twice = save(&doc2, target, env(), Some(&src2))
            .unwrap()
            .export
            .bytes;
        assert_eq!(tagged(&reopened(&twice)), 1, "{target:?}: second");
    }
}
