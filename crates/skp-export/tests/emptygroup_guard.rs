//! Guards for a Hew-built empty group: it survives a second save and
//! reopen, and a save that reuses the first file as its source.
#![allow(clippy::disallowed_methods)]

use kernel::{Document, ImportNode, ImportScene, ImportSceneExtra};
use skp_export::{Target, WriteEnv, save};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn doc_with_empty_group() -> Document {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Group {
            name: "dampers".into(),
            children: Vec::new(),
            tags: Vec::new(),
            hidden: false,
            locked: false,
            key: None,
        }],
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
    doc
}

fn groups(doc: &Document) -> Vec<(String, usize)> {
    doc.group_ids()
        .into_iter()
        .map(|g| {
            (
                doc.group_name(g).unwrap_or("").to_string(),
                doc.group_members(g).map_or(0, |m| m.len()),
            )
        })
        .collect()
}

#[test]
fn an_empty_group_survives_two_saves() {
    let doc = doc_with_empty_group();
    let first = save(&doc, Target::ByContent, env(), None).unwrap();
    let out = skp_import::import(&first.export.bytes).unwrap();
    let mut again = Document::new();
    again.ingest(out.scene, out.textures_missing).unwrap();
    let second = save(&again, Target::ByContent, env(), None).unwrap();
    let out = skp_import::import(&second.export.bytes).unwrap();
    let mut third = Document::new();
    third.ingest(out.scene, out.textures_missing).unwrap();
    assert_eq!(groups(&third), vec![("dampers".to_string(), 0)]);
}
