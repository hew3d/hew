//! A group with no members, built in Hew, is written by the exporter (its
//! definition and a placement are in the file) and then dropped by the
//! reader, so it is gone after a save and reopen. The reader's rule
//! (`skp-import` convert.rs, a group with no children and no sketches
//! returns nothing) is meant for foreign files; a file Hew wrote records
//! that it did.
#![allow(clippy::disallowed_methods)]

use kernel::{Document, ImportNode, ImportScene, ImportSceneExtra};
use skp_export::{Target, WriteEnv, save};
use skpwright::Release;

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
fn an_empty_group_hew_built_survives_an_export_and_reopen() {
    let doc = doc_with_empty_group();
    assert_eq!(groups(&doc), vec![("dampers".to_string(), 0)]);
    for target in [
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
        Target::Release(Release::R2020),
    ] {
        let saved = save(&doc, target, env(), None).unwrap();
        // The writer did write it.
        let m = skpwright::Model::parse(&saved.export.bytes).unwrap();
        assert!(
            m.definitions.iter().any(|d| d.name == "dampers"),
            "{target:?}: the group's definition is in the file"
        );
        let out = skp_import::import(&saved.export.bytes).unwrap();
        let mut again = Document::new();
        again.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(groups(&again), groups(&doc), "{target:?}");
    }
}
