//! A tag the sweep's checker reports as dropped by a whole export. In every
//! file of the group the tag is a visible folder with tags under it
//! ("Assets" over "Assets|Tiles"). The first open registers the folder as a
//! tag of its own; the file the export writes holds it as a layer folder,
//! and the reopen reads a visible folder that holds layers as implied by
//! their paths, so the registry no longer lists it. The tag tree, and so
//! everything a person sees, is the same. The checker compares the raw
//! registry and calls the difference a lost tag.
#![allow(clippy::disallowed_methods)]

mod common;

use std::sync::{Mutex, MutexGuard, PoisonError};

use common::sweep::{compare, open};
use kernel::Document;
use skp_export::{Target, WriteEnv, save};

fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn path(segs: &[&str]) -> Vec<String> {
    segs.iter().map(|s| s.to_string()).collect()
}

fn tags(doc: &Document) -> Vec<(Vec<String>, bool)> {
    doc.tag_meta().map(|(p, h)| (p.to_vec(), h)).collect()
}

fn fixture() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/2027/f-layer-folder.skp"),
    )
    .unwrap()
}

/// The checker's own rule: a visible tag that only has tags under it is the
/// same document as the tags under it alone (the tags panel builds the
/// parents from the paths).
#[test]
fn the_checker_does_not_call_an_implied_visible_parent_tag_a_difference() {
    let _one = serial();
    let mut declared = Document::new();
    declared.set_tag_hidden(path(&["A"]), false);
    declared.set_tag_hidden(path(&["A", "x"]), false);
    let mut implied = Document::new();
    implied.set_tag_hidden(path(&["A", "x"]), false);
    let d = compare(&declared, &implied);
    assert!(d.is_empty(), "reported as different: {d:#?}");
}

/// The same thing through the real flow: the folder file opened, exported
/// whole, opened again. Fails on the registry line "Folder A=false".
#[test]
fn a_whole_export_of_a_file_with_a_visible_folder_compares_equal_after_reopen() {
    let _one = serial();
    let (doc, _, _) = open(&fixture()).unwrap();
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let (again, _, _) = open(&saved.export.bytes).unwrap();
    // The folder is kept in the file, and the tags under it are all there.
    let m = skpwright::Model::parse(&saved.export.bytes).unwrap();
    assert!(
        m.features
            .layer_folders
            .iter()
            .any(|f| f.name == "Folder A")
    );
    let under: Vec<_> = tags(&again)
        .into_iter()
        .filter(|(p, _)| p.len() > 1)
        .collect();
    let before: Vec<_> = tags(&doc)
        .into_iter()
        .filter(|(p, _)| p.len() > 1)
        .collect();
    assert_eq!(under, before);
    let d = compare(&doc, &again);
    assert!(d.is_empty(), "reported as different: {d:#?}");
}

/// Control: a tag nothing is on and nothing is under is not dropped.
#[test]
fn an_unused_leaf_tag_survives_a_whole_export() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["Unused"]), false);
    doc.set_tag_hidden(path(&["Hidden unused"]), true);
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let (again, _, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(tags(&again), tags(&doc));
}
