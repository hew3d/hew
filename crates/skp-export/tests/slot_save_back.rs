// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! A save back over a `.skp` past the slot ceiling saves, like a fresh
//! save: what has no slot is left out and the save says so. The ceiling is
//! replaced by a small limit through `save_with_slot_limit`; the real-size
//! specs for a fresh save are in `slot_limits.rs`.

use kernel::{Document, Material, Rgba8};
use skp_export::{SkpSource, WriteEnv, save_with_slot_limit, target_of};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}

#[test]
fn a_save_back_past_the_slot_limit_saves_and_names_the_count() {
    let bytes = std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/box.skp"),
    )
    .unwrap();
    let (mut doc, src) = open(&bytes);
    let mut last = None;
    for i in 0..5u8 {
        last = Some(doc.add_material(Material::solid(
            format!("extra{i}"),
            Rgba8::rgba(i + 1, 9, 9, 255),
        )));
    }
    // One of them is in use, and the file has no slot left for it: that is
    // what the note is for (the unused ones are dropped without a word, as
    // a fresh save drops them).
    let o = doc.live_object_ids()[0];
    doc.set_object_material(o, last).unwrap();
    let saved = save_with_slot_limit(&doc, target_of(&bytes), env(), Some(&src), 3)
        .expect("must save, not refuse");
    assert!(
        saved
            .export
            .simplified
            .iter()
            .any(|n| n.contains("materials") && n.contains('3')),
        "{:?}",
        saved.export.simplified
    );
    // What was written reopens.
    skp_import::import(&saved.export.bytes).unwrap();
}
