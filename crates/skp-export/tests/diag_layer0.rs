//! An entity whose layer slot is not 0 but links to layer 0 (the default
//! layer) is on the default layer, which Hew reads as untagged. Today
//! `layer_tags` in `skp-import` (convert.rs) tests the slot number against
//! 0, while the declared tag list skips layer index 0 (and says it does so
//! "exactly as `layer_tags` treats slot 0"). A file that has several slots
//! linked to layer 0 (all three corpus files that show it do: slots 25, 28,
//! 33, 116 ...)
//! therefore opens with a tag named "Layer0" (or "Layer0 ") on the nodes,
//! which no tag list holds; the export has no layer for it and the nodes
//! come back untagged.
#![allow(clippy::disallowed_methods)]

use kernel::{
    Document, ImportNode, ImportScene, ImportSceneExtra, MeshRecipe, NO_MATERIAL, Point3,
};
use skp_export::{Target, WriteEnv, save};
use skpwright::Model;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn tagged_box(tag: &str) -> MeshRecipe {
    let (a, b) = (p(0., 0., 0.), p(1., 1., 1.));
    MeshRecipe {
        name: "box".into(),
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
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: vec![vec![tag.to_string()]],
        extra: Default::default(),
    }
}

fn doc_with_tagged_box(tag: &str) -> Document {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(tagged_box(tag))],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra::default(),
    };
    doc.ingest(scene, Vec::new()).unwrap();
    doc.set_tag_hidden(vec![tag.to_string()], false);
    doc
}

fn top_tags(doc: &Document) -> Vec<Vec<Vec<String>>> {
    doc.top_level_nodes()
        .into_iter()
        .map(|n| doc.node_tags(n).to_vec())
        .collect()
}

/// Rockstand.skp, the smallest of the group (a stream-container file). Its
/// layer list holds one layer, the default one, named "Layer0 " (with a
/// trailing space); the entities sit on slot 25, which `layer_links` maps to
/// layer index 0 (the file's per-definition copies of the default layer
/// link by name). Read from the corpus: skpwright's writer sends a link to
/// index 0 to "no layer", so a file like this cannot be built in code. The
/// test is skipped where the corpus is absent.
#[test]
fn an_entity_on_a_slot_linked_to_layer_zero_opens_untagged() {
    let Some(root) = std::env::var_os("HEW_SKP_CORPUS") else {
        eprintln!("HEW_SKP_CORPUS unset: skipped");
        return;
    };
    let path = std::path::Path::new(&root).join(
        "ia-thingiverse/thingiverse-122168/Guitar_stand_122168.zip/Guitar_stand/Rockstand.skp",
    );
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("corpus file absent: skipped");
        return;
    };
    let m = Model::parse(&bytes).unwrap();
    assert_eq!(m.layers.len(), 1);
    assert!(m.layer_links.iter().any(|l| l.0 != 0 && l.1 == 0));
    let out = skp_import::import(&bytes).unwrap();
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing).unwrap();
    let tagged: Vec<_> = doc
        .top_level_nodes()
        .into_iter()
        .filter(|&n| !doc.node_tags(n).is_empty())
        .map(|n| doc.node_tags(n).to_vec())
        .collect();
    assert!(
        tagged.is_empty(),
        "{} nodes carry a tag the file never declared, first {:?}",
        tagged.len(),
        tagged.first()
    );
}

/// Control: a tag a person named "Layer0" in Hew
/// keeps its path through a whole export and reopen. (The file's layer is
/// "Layer0#1" because the default layer owns the name; the reader maps it
/// back through the path the file records.)
#[test]
fn a_tag_named_layer0_in_hew_keeps_its_path_through_export() {
    let doc = doc_with_tagged_box("Layer0");
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let out = skp_import::import(&saved.export.bytes).unwrap();
    let mut again = Document::new();
    again.ingest(out.scene, out.textures_missing).unwrap();
    assert_eq!(top_tags(&again), top_tags(&doc));
}
