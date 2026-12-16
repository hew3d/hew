// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! The circle claims an open adopts must be a fixed point of an unchanged
//! save and a reopen: every Object keeps exactly the claims it had.
//!
//! They are not. The importer hands a run's circle claims to every piece
//! of the run whose vertices lie within `IMPORT_PLANE_DIST` (1 mm) of the
//! claim's end points (`RunClaims::narrow` in `skp-import`), and the kernel
//! matches each end to the nearest vertex within the Object's planarity
//! tolerance (also 1 mm, `Object::adopt_import_claims`). A claim on one
//! circle therefore reaches the edges of a concentric circle 1 mm away, or
//! the spoke from the center of a circle of radius 1 mm, and those edges'
//! vertices sit exactly at the tolerance from the claimed circle. Whether
//! the claim is adopted there is decided by the provenance margin: a
//! foreign file's claim must hold within `tol - POINT_MERGE`, a file Hew
//! wrote within `tol`. The first open (foreign) drops it; the unchanged
//! save writes the same run back, now marked as Hew's, and the reopen
//! adopts it. AquaFeedingRing gains one claim (a spoke of a 1 mm circle),
//! CutieBot fourteen (chords of a 4 mm circle on a 5 mm one).
//!
//! The files come from the local `.skp` corpus; each test skips when its
//! file is absent.

#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use common::sweep::open;
use kernel::Document;
use skp_export::{WriteEnv, save};

const ENV: WriteEnv = WriteEnv {
    unix_time: 1_800_000_000,
    seed: 5,
};

/// Each Object name's circle-claimed edge counts, one per Object, sorted.
fn claims(doc: &Document) -> BTreeMap<String, Vec<usize>> {
    let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for id in doc.live_object_ids() {
        let o = doc.object(id).unwrap();
        let n = o.edges().iter().filter(|(_, e)| e.curve.is_some()).count();
        out.entry(doc.object_name(id).unwrap_or("").to_string())
            .or_default()
            .push(n);
    }
    for v in out.values_mut() {
        v.sort_unstable();
    }
    out
}

fn unchanged_save_keeps_claims(rel: &str) {
    let Some(root) = std::env::var_os("HEW_SKP_CORPUS") else {
        eprintln!("HEW_SKP_CORPUS unset: skipped");
        return;
    };
    let path = std::path::Path::new(&root).join("ia-thingiverse").join(rel);
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("corpus file absent: skipped");
        return;
    };
    let (doc, src, _) = open(&bytes).unwrap();
    let target = skp_export::target_of(&bytes);
    let saved = save(&doc, target, ENV, Some(&src)).unwrap();
    let back = skp_import::import(&saved.export.bytes).unwrap();
    let mut reopened = Document::new();
    reopened.ingest(back.scene, back.textures_missing).unwrap();
    let (want, got) = (claims(&doc), claims(&reopened));
    let differ: Vec<String> = want
        .iter()
        .filter(|(k, v)| got.get(*k) != Some(*v))
        .map(|(k, v)| format!("{k}: first open {v:?}, reopen {:?}", got.get(k)))
        .collect();
    assert!(
        differ.is_empty(),
        "circle claims changed across an unchanged save:\n{}",
        differ.join("\n")
    );
}

/// A spoke from the center of a 1 mm circle gains the circle's claim.
#[test]
fn aqua_feeding_ring_keeps_its_claims_through_an_unchanged_save() {
    unchanged_save_keeps_claims(
        "thingiverse-2705686/Aquarium_Feeding_Ring_2705686.zip/files/AquaFeedingRing.skp",
    );
}

/// Chords of a 5 mm circle gain the claims of the 4 mm circle inside it.
#[test]
fn cutie_bot_keeps_its_claims_through_an_unchanged_save() {
    unchanged_save_keeps_claims("thingiverse-4151336/Cutie_Bot_4151336.zip/files/CutieBot.skp");
}
