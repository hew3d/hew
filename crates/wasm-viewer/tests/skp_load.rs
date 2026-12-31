//! Specs for the viewer kernel's stepped `.skp` load
//! (docs/design/skpwright-site-support.md D2 to D5, package V1).
//!
//! Run with `cargo test -p wasm-viewer --features skp --test skp_load`.
//!
//! # The native API these specs call (implemented in `src/skp.rs`)
//!
//! ```text
//! // Inherent methods of wasm_viewer::Scene, #[cfg(feature = "skp")]. They are
//! // the same methods the wasm wrappers expose: they return a JSON String, so
//! // they run natively with no JsValue.
//! pub fn load_skp_begin(&mut self, bytes: Vec<u8>) -> String;
//! pub fn load_skp_step(&mut self) -> String;
//! pub fn load_skp_cancel(&mut self);
//!
//! // Free functions at the crate root, #[cfg(feature = "skp")], the D4 mapping
//! // as data so the reasons no fixture reaches (empty, too-large) are still
//! // pinned. Both return one of the five reason strings of SkpLoadProgress.
//! pub fn skp_import_reason(e: &skp_import::SkpError) -> &'static str;
//! pub fn skp_ingest_reason(e: &kernel::DocumentError) -> &'static str;
//!
//! // pub struct PendingSkpLoad (crate-visible is enough; the specs never name
//! // it).
//!
//! // In crates/skp-import (D5):
//! pub fn version_name(bytes: &[u8]) -> Option<String>;
//! ```
//!
//! The Cargo side: feature `skp = ["dep:skp-import"]` with `skp-import` an
//! optional dependency of `wasm-viewer` (already declared, V1).
//!
//! # How the oracle is built
//!
//! For each fixture the expectation is built through public APIs only:
//! `skp_import::import(bytes)`, then `Document::new().ingest(..)` (D3 says the
//! staged document starts from `Document::new()`), then `forget_history()`,
//! then `save_for_persistence()`. Those `.hew` bytes are loaded into
//! `wasm_api::Scene` (the oracle of parity.rs) and into `Document::load` (the
//! `truth` field), and `parity.rs`'s own `Twin::compare_reads` then compares
//! that oracle against the viewer scene that got the SAME file through
//! `load_skp_begin` / `load_skp_step`. So every shared getter, mesh, pick and
//! filter that parity.rs compares for `.hew` files is compared here. One
//! viewer is reused across the fixtures, and hidden state and a pick scope
//! are left behind between them, so a finished load must clear both (D3).
//! A fixture the importer refuses must instead come out as `failed` with the
//! reason D4 names for that error, and leave the previous document readable.

#![cfg(feature = "skp")]
#![allow(clippy::disallowed_methods)]

#[allow(dead_code, unused_imports)]
#[path = "parity.rs"]
mod parity;

use std::path::{Path, PathBuf};

use kernel::{Document, DocumentError};
use serde_json::Value;
use skp_import::SkpError;
use wasm_viewer::Scene as Viewer;

const REASONS: &[&str] = &["not-skp", "version", "damaged", "empty", "too-large"];
const PHASES: &[&str] = &["idle", "shapes", "objects", "finishing", "done", "failed"];
/// A stepped load of the biggest fixture takes far fewer calls than this.
const STEP_CAP: usize = 5_000_000;

fn root() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("../..")
}

/// Every `.skp` the specs know: the importer's fixtures (and its `2026/` and
/// `2027/` folders) and the web app's E2E fixtures.
fn fixtures() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd {
            let p = e.expect("entry").path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "skp") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root().join("crates/skp-import/tests/fixtures"), &mut out);
    walk(&root().join("app/e2e/fixtures/skp"), &mut out);
    out.sort();
    out
}

fn fixture(rel: &str) -> Vec<u8> {
    std::fs::read(root().join("crates/skp-import/tests/fixtures").join(rel)).expect(rel)
}

/// One parsed SkpLoadProgress (D2).
#[derive(Debug, Clone)]
struct Progress {
    phase: String,
    done: u64,
    total: u64,
    reason: Option<String>,
    version: Option<String>,
    raw: String,
}

#[track_caller]
fn parse(raw: &str) -> Progress {
    let v: Value = serde_json::from_str(raw).unwrap_or_else(|e| panic!("not JSON ({e}): {raw}"));
    let o = v.as_object().expect("a JSON object");
    let phase = o["phase"].as_str().expect("phase is a string").to_string();
    assert!(PHASES.contains(&phase.as_str()), "unknown phase: {raw}");
    for k in o.keys() {
        assert!(
            ["phase", "done", "total", "reason", "version"].contains(&k.as_str()),
            "unexpected key {k}: {raw}"
        );
    }
    let done = o["done"].as_u64().expect("done is a number");
    let total = o["total"].as_u64().expect("total is a number");
    assert!(done <= total || total == 0, "done > total: {raw}");
    let reason = o
        .get("reason")
        .map(|r| r.as_str().expect("string").to_string());
    let version = o
        .get("version")
        .map(|r| r.as_str().expect("string").to_string());
    if let Some(r) = &reason {
        assert!(REASONS.contains(&r.as_str()), "unknown reason: {raw}");
        assert_eq!(phase, "failed", "reason only with failed: {raw}");
    } else {
        assert_ne!(phase, "failed", "failed needs a reason: {raw}");
    }
    if version.is_some() {
        assert_eq!(phase, "done", "version only with done: {raw}");
    }
    Progress {
        phase,
        done,
        total,
        reason,
        version,
        raw: raw.to_string(),
    }
}

fn rank(phase: &str) -> u8 {
    match phase {
        "shapes" => 1,
        "objects" => 2,
        "finishing" => 3,
        _ => 4,
    }
}

/// Begins a load and steps it to its end. Returns every answer, begin's first.
/// Asserts the phases only move forward and the sequence ends in `done` or
/// `failed`.
#[track_caller]
fn drive(scene: &mut Viewer, bytes: Vec<u8>) -> Vec<Progress> {
    let mut seen = vec![parse(&scene.load_skp_begin(bytes))];
    let mut calls = 0;
    while !matches!(seen.last().unwrap().phase.as_str(), "done" | "failed") {
        calls += 1;
        assert!(calls < STEP_CAP, "a stepped load never finished");
        let p = parse(&scene.load_skp_step());
        let prev = seen.last().unwrap();
        assert_ne!(p.phase, "idle", "idle in the middle of a load: {}", p.raw);
        assert!(
            rank(&p.phase) >= rank(&prev.phase),
            "phase went backwards: {} then {}",
            prev.raw,
            p.raw
        );
        seen.push(p);
    }
    seen
}

/// What a reader sees of the scene's document, cheap and telling.
fn digest(s: &Viewer) -> String {
    let cam = s.camera_state().map(|c| {
        format!(
            "{:?}",
            (
                c.eye_x(),
                c.eye_y(),
                c.eye_z(),
                c.target_x(),
                c.target_y(),
                c.target_z()
            )
        )
    });
    format!(
        "{:?}",
        (
            s.object_ids(),
            s.instance_ids(),
            s.component_ids(),
            s.sketch_ids(),
            s.group_ids(),
            cam
        )
    )
}

/// A scene that holds a real, non-empty previous document.
fn previous() -> Viewer {
    let bytes = std::fs::read(root().join("app/e2e/fixtures/viewer-parts.hew")).unwrap();
    let mut s = Viewer::new();
    s.load(&bytes).expect("viewer-parts.hew loads");
    assert!(!s.object_ids().is_empty(), "the previous document is empty");
    s
}

/// The `.hew` bytes of the document `import` then `Document::new().ingest`
/// builds, or the first thing that refused.
enum Expected {
    Hew(Vec<u8>),
    Refused(&'static str),
}

fn expected(bytes: &[u8]) -> Expected {
    let out = match skp_import::import(bytes) {
        Ok(o) => o,
        Err(e) => return Expected::Refused(wasm_viewer::skp_import_reason(&e)),
    };
    let mut doc = Document::new();
    let job = match doc.ingest_begin(out.scene, out.textures_missing) {
        Ok(j) => j,
        Err(e) => return Expected::Refused(wasm_viewer::skp_ingest_reason(&e)),
    };
    let _ = doc.ingest_finish(job);
    doc.forget_history().expect("no session is open");
    Expected::Hew(doc.save_for_persistence())
}

// ---------------------------------------------------------------- (1) parity

#[test]
fn a_stepped_load_reads_like_import_then_ingest_for_every_fixture() {
    let files = fixtures();
    assert!(files.len() >= 60, "fixtures shrank: {}", files.len());

    let mut twin = parity::Twin::new();
    // The staged document is installed in memory, the oracle's is saved and
    // reloaded: vertex order differs, geometry does not (see Mesh::canonical).
    twin.canonical_meshes = true;
    let mut compared = 0;
    let mut refused = 0;
    for path in &files {
        let name = path.display().to_string();
        let bytes = std::fs::read(path).unwrap();
        twin.name = name.clone();

        let before = digest(&twin.viewer);
        let steps = drive(&mut twin.viewer, bytes.clone());
        let last = steps.last().unwrap();

        match expected(&bytes) {
            Expected::Refused(reason) => {
                assert_eq!(last.phase, "failed", "{name}: {}", last.raw);
                assert_eq!(last.reason.as_deref(), Some(reason), "{name}");
                assert_eq!(before, digest(&twin.viewer), "{name}: a failed load kept");
                refused += 1;
            }
            Expected::Hew(hew) => {
                assert_eq!(last.phase, "done", "{name}: {}", last.raw);
                assert_eq!(last.reason, None, "{name}");
                assert_eq!(
                    last.version,
                    skp_import::version_name(&bytes),
                    "{name}: version on done"
                );
                twin.oracle = wasm_api::Scene::new();
                assert!(twin.oracle.load(&hew).is_ok(), "{name}: wasm_api load");
                twin.truth = Document::load(&hew).expect("kernel load");
                twin.compare_reads();
                // Hidden content and a pick scope left behind must not
                // survive the next stepped load (D3: hidden set cleared).
                let scope = twin.compare_picks();
                twin.leave_state_behind(scope);
                compared += 1;
            }
        }
        // Nothing is pending after done or failed.
        assert_eq!(parse(&twin.viewer.load_skp_step()).phase, "idle", "{name}");
    }
    assert!(compared >= 50, "only {compared} fixtures compared");
    assert!(
        twin.coverage.comparisons > 1000,
        "{} comparisons",
        twin.coverage.comparisons
    );
    eprintln!(
        "{compared} fixtures compared, {refused} refused, {} boundary ties",
        twin.boundary_ties
    );
}

#[test]
fn the_phases_run_in_order_and_count_items() {
    let mut s = Viewer::new();
    let steps = drive(&mut s, fixture("box-component-two-instances.skp"));
    assert_eq!(
        steps[0].phase, "shapes",
        "begin answers shapes: {}",
        steps[0].raw
    );
    let phases: Vec<&str> = steps.iter().map(|p| p.phase.as_str()).collect();
    for want in ["shapes", "objects", "finishing", "done"] {
        assert!(phases.contains(&want), "no {want} answer in {phases:?}");
    }
    let last = steps.last().unwrap();
    assert_eq!(last.version.as_deref(), Some("SketchUp 2017"));
    // `objects` counts its items up to the total.
    let objects: Vec<&Progress> = steps.iter().filter(|p| p.phase == "objects").collect();
    assert!(objects.iter().all(|p| p.total > 0), "objects total");
    assert!(
        objects.windows(2).all(|w| w[0].done <= w[1].done),
        "monotone"
    );
}

// ------------------------------------------------------------ (2) the reasons

fn zeroed_2026_with_major(major: &str) -> Vec<u8> {
    // The 2026 box with everything after its header zeroed and the header's
    // version restamped; mirrors skp-import's own import_specs.
    let mut cut = fixture("2026/box.skp");
    cut.truncate(0x41 + 256);
    cut[0x41..].fill(0);
    cut[0x26] = major.as_bytes()[0];
    cut[0x28] = major.as_bytes()[1];
    cut
}

#[test]
fn not_a_sketchup_file_fails_not_skp() {
    let hew = std::fs::read(root().join("app/e2e/fixtures/viewer-parts.hew")).unwrap();
    assert_eq!(hew[..4], [0x50, 0x4B, 0x03, 0x04]);
    for (name, bytes) in [
        ("empty", Vec::new()),
        ("text", b"hello, this is not a model".to_vec()),
        ("a .hew file", hew),
        ("four header bytes", vec![0xFF, 0xFE, 0xFF, 0x0E]),
    ] {
        let mut s = previous();
        let was = digest(&s);
        let steps = drive(&mut s, bytes);
        let last = steps.last().unwrap();
        assert_eq!(last.phase, "failed", "{name}: {}", last.raw);
        assert_eq!(last.reason.as_deref(), Some("not-skp"), "{name}");
        assert_eq!(was, digest(&s), "{name}: the previous document is kept");
        assert_eq!(parse(&s.load_skp_step()).phase, "idle", "{name}");
    }
}

#[test]
fn a_version_the_reader_cannot_decode_fails_version() {
    // A header whose body is neither container and whose major names no
    // decodable release (11 and 12 are no SketchUp release).
    for major in ["11", "12"] {
        let mut s = previous();
        let was = digest(&s);
        let last = drive(&mut s, zeroed_2026_with_major(major)).pop().unwrap();
        assert_eq!(last.phase, "failed", "{major}: {}", last.raw);
        assert_eq!(last.reason.as_deref(), Some("version"), "{major}");
        assert_eq!(was, digest(&s), "{major}");
    }
}

#[test]
fn a_cut_short_file_fails_damaged() {
    let mut stream = fixture("box.skp");
    stream.truncate(1024);
    let mut zip = fixture("2026/box.skp");
    zip.truncate(zip.len() / 2);
    // An intact header of a decodable major over a zeroed body is damage too.
    let zeroed = zeroed_2026_with_major("26");
    for (name, bytes) in [
        ("stream", stream),
        ("2026 container", zip),
        ("zeroed", zeroed),
    ] {
        let mut s = previous();
        let was = digest(&s);
        let last = drive(&mut s, bytes).pop().unwrap();
        assert_eq!(last.phase, "failed", "{name}: {}", last.raw);
        assert_eq!(last.reason.as_deref(), Some("damaged"), "{name}");
        assert_eq!(was, digest(&s), "{name}");
    }
}

#[test]
fn the_importer_error_mapping_is_d4() {
    use wasm_viewer::skp_import_reason as r;
    assert_eq!(r(&SkpError::NotSkp), "not-skp");
    assert_eq!(
        r(&SkpError::UnsupportedVersion {
            version: "{12.0.0}".into()
        }),
        "version"
    );
    assert_eq!(r(&SkpError::Parse("x".into())), "damaged");
    assert_eq!(r(&SkpError::Damaged), "damaged");
    assert_eq!(r(&SkpError::Unreadable), "damaged");
    assert_eq!(r(&SkpError::EmptyScene { recovery_notes: 3 }), "empty");
    assert_eq!(r(&SkpError::TooManyPlacements), "too-large");
}

#[test]
fn the_ingest_error_mapping_is_d4() {
    use wasm_viewer::skp_ingest_reason as r;
    // Expansion size and nesting depth refuse as too-large; any other ingest
    // error is damage.
    assert_eq!(r(&DocumentError::ComponentExpansionExceeded), "too-large");
    assert_eq!(r(&DocumentError::ExplodeSessionScope), "damaged");
}

#[test]
fn an_empty_model_is_a_successful_empty_load_not_a_failure() {
    // skp-import trusts a clean parse that yields nothing (empty.skp): the
    // load is done, with no objects.
    for rel in ["empty.skp", "2026/empty.skp"] {
        let mut s = previous();
        let last = drive(&mut s, fixture(rel)).pop().unwrap();
        assert_eq!(last.phase, "done", "{rel}: {}", last.raw);
        assert!(
            s.object_ids().is_empty(),
            "{rel}: replaced the previous document"
        );
    }
}

// ------------------------------------------------------------------ (3) idle

#[test]
fn idle_when_nothing_is_pending() {
    let mut s = Viewer::new();
    for _ in 0..3 {
        let p = parse(&s.load_skp_step());
        assert_eq!(
            (p.phase.as_str(), p.done, p.total),
            ("idle", 0, 0),
            "{}",
            p.raw
        );
        assert_eq!((p.reason, p.version), (None, None));
    }
    // After done.
    let last = drive(&mut s, fixture("box.skp")).pop().unwrap();
    assert_eq!(last.phase, "done");
    assert_eq!(parse(&s.load_skp_step()).phase, "idle");
    assert_eq!(parse(&s.load_skp_step()).phase, "idle");
    // After failed.
    let last = drive(&mut s, b"nope".to_vec()).pop().unwrap();
    assert_eq!(last.phase, "failed");
    assert_eq!(parse(&s.load_skp_step()).phase, "idle");
    // Idle answers leave the document alone.
    let was = digest(&s);
    s.load_skp_step();
    assert_eq!(was, digest(&s));
}

// ---------------------------------------------------------------- (4) cancel

#[test]
fn getters_read_the_previous_document_until_done() {
    let mut s = previous();
    let was = digest(&s);
    let mut p = parse(&s.load_skp_begin(fixture("house.skp")));
    let mut steps = 0;
    while p.phase != "done" {
        assert_eq!(was, digest(&s), "changed before done ({})", p.raw);
        assert_ne!(p.phase, "failed", "{}", p.raw);
        p = parse(&s.load_skp_step());
        steps += 1;
        assert!(steps < STEP_CAP);
    }
    assert!(steps > 3, "house.skp finished in {steps} steps");
    assert_ne!(was, digest(&s), "done installed the new document");
}

#[test]
fn cancel_keeps_the_previous_document() {
    let mut s = previous();
    let was = digest(&s);
    let begin = parse(&s.load_skp_begin(fixture("box-component-two-instances.skp")));
    assert_eq!(begin.phase, "shapes");
    for _ in 0..3 {
        let p = parse(&s.load_skp_step());
        assert!(
            matches!(p.phase.as_str(), "shapes" | "objects" | "finishing"),
            "{}",
            p.raw
        );
    }
    s.load_skp_cancel();
    assert_eq!(was, digest(&s));
    assert_eq!(
        parse(&s.load_skp_step()).phase,
        "idle",
        "cancel left nothing pending"
    );
    // A second cancel, and one on a scene with nothing pending, are no-ops.
    s.load_skp_cancel();
    Viewer::new().load_skp_cancel();
    assert_eq!(was, digest(&s));
    // The scene still loads afterwards.
    let last = drive(&mut s, fixture("box.skp")).pop().unwrap();
    assert_eq!(last.phase, "done");
}

#[test]
fn cancel_right_after_begin_and_right_before_done() {
    let bytes = fixture("box.skp");
    // Right after begin.
    let mut s = previous();
    let was = digest(&s);
    s.load_skp_begin(bytes.clone());
    s.load_skp_cancel();
    assert_eq!(was, digest(&s));
    // On the step before the last one: count the steps first.
    let mut probe = Viewer::new();
    let n = drive(&mut probe, bytes.clone()).len();
    assert!(n >= 4, "a load takes {n} answers");
    let mut s = previous();
    s.load_skp_begin(bytes);
    for _ in 0..(n - 2) {
        let p = parse(&s.load_skp_step());
        assert_ne!(p.phase, "done");
    }
    s.load_skp_cancel();
    assert_eq!(was, digest(&s));
    assert_eq!(parse(&s.load_skp_step()).phase, "idle");
}

#[test]
fn a_second_begin_drops_the_first_import() {
    let mut s = previous();
    let was = digest(&s);
    s.load_skp_begin(fixture("house.skp"));
    s.load_skp_step();
    s.load_skp_step();
    let again = parse(&s.load_skp_begin(fixture("box.skp")));
    assert_eq!(again.phase, "shapes", "{}", again.raw);
    assert_eq!(was, digest(&s));
    // It runs to the end as the box, not the house.
    let mut last = again;
    while last.phase != "done" {
        last = parse(&s.load_skp_step());
        assert_ne!(last.phase, "failed", "{}", last.raw);
    }
    let mut fresh = Viewer::new();
    drive(&mut fresh, fixture("box.skp"));
    assert_eq!(digest(&fresh), digest(&s));
}

#[test]
fn a_failed_begin_drops_a_pending_import_too() {
    let mut s = previous();
    s.load_skp_begin(fixture("box.skp"));
    let failed = parse(&s.load_skp_begin(b"not a model".to_vec()));
    // The refusal arrives with begin or with its first step.
    let last = if failed.phase == "failed" {
        failed
    } else {
        parse(&s.load_skp_step())
    };
    assert_eq!(last.reason.as_deref(), Some("not-skp"), "{}", last.raw);
    assert_eq!(parse(&s.load_skp_step()).phase, "idle");
}

#[test]
fn a_failed_hew_load_drops_a_pending_import() {
    let mut s = previous();
    s.load_skp_begin(fixture("box.skp"));
    s.load_skp_step();
    assert!(s.load(b"not a hew file").is_err());
    let was = digest(&s);
    // The refused load must not leave the import alive to replace the document.
    assert_eq!(parse(&s.load_skp_step()).phase, "idle");
    assert_eq!(was, digest(&s));
}

// -------------------------------------------------------------- (5) versions

#[test]
fn version_name_gives_public_names() {
    let name = |b: &[u8]| skp_import::version_name(b);
    assert_eq!(name(&fixture("box.skp")).as_deref(), Some("SketchUp 2017"));
    assert_eq!(
        name(&fixture("box-v2013.skp")).as_deref(),
        Some("SketchUp 2013")
    );
    assert_eq!(
        name(&fixture("2026/box.skp")).as_deref(),
        Some("SketchUp 2026")
    );
    // A stamped header: 28 is a year later than any release listed; 12 and 10
    // are no release at all.
    let stamp = |major: &str| {
        let mut b = fixture("box.skp");
        b[38] = major.as_bytes()[0];
        b[40] = major.as_bytes()[1];
        b
    };
    assert_eq!(name(&stamp("21")).as_deref(), Some("SketchUp 2021"));
    assert_eq!(name(&stamp("14")).as_deref(), Some("SketchUp 2014"));
    assert_eq!(name(&stamp("12")), None);
    assert_eq!(name(&stamp("10")), None);
    // Not a SketchUp file.
    assert_eq!(name(b""), None);
    assert_eq!(name(b"hello"), None);
    assert_eq!(name(&[0xFF, 0xFE, 0xFF, 0x0E]), None);
}

#[test]
fn every_fixture_version_is_a_public_name_never_a_header_number() {
    let mut named = 0;
    for p in fixtures() {
        let bytes = std::fs::read(&p).unwrap();
        let Some(n) = skp_import::version_name(&bytes) else {
            continue;
        };
        named += 1;
        let year = n
            .strip_prefix("SketchUp ")
            .unwrap_or_else(|| panic!("{}: {n}", p.display()));
        let v: u32 = year
            .parse()
            .unwrap_or_else(|_| panic!("{}: {n}", p.display()));
        assert!(
            (3..=8).contains(&v) || (2013..=2099).contains(&v),
            "{}: {n} is no public release",
            p.display()
        );
        assert!(!n.contains('{') && !n.contains('.'), "{n}");
    }
    assert!(named >= 60, "only {named} fixtures named");
}

#[test]
fn done_carries_the_public_version_and_omits_it_when_unknown() {
    let mut s = Viewer::new();
    let last = drive(&mut s, fixture("box.skp")).pop().unwrap();
    assert_eq!(
        last.version.as_deref(),
        Some("SketchUp 2017"),
        "{}",
        last.raw
    );
    let last = drive(&mut s, fixture("2026/box.skp")).pop().unwrap();
    assert_eq!(
        last.version.as_deref(),
        Some("SketchUp 2026"),
        "{}",
        last.raw
    );
    // A stream file stamped with a header number that is no release is read
    // anyway, and says no version at all (the key is absent, not null).
    let mut b = fixture("box.skp");
    b[38] = b'1';
    b[40] = b'2';
    let last = drive(&mut s, b).pop().unwrap();
    assert_eq!(last.phase, "done", "{}", last.raw);
    assert_eq!(last.version, None);
    assert!(!last.raw.contains("version"), "{}", last.raw);
    // No answer before done carries a version, and none ever shows a brace.
    let steps = drive(&mut s, fixture("box.skp"));
    for p in &steps[..steps.len() - 1] {
        assert_eq!(p.version, None, "{}", p.raw);
    }
    // No version string anywhere shows a brace.
    let all = drive(&mut s, fixture("box.skp"));
    for p in steps.iter().chain(all.iter()) {
        assert!(
            p.version.as_deref().is_none_or(|v| !v.contains('{')),
            "{}",
            p.raw
        );
    }
}

// ------------------------------------------------------- (6) never panics

/// A small deterministic generator, so a failure replays.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// Runs one mutated file through a stepped load: it must end, in `done` or in
/// `failed` with a known reason, and the scene must stay readable.
fn survives(scene: &mut Viewer, bytes: Vec<u8>, what: &str) {
    let steps = drive(scene, bytes);
    let last = steps.last().unwrap();
    assert!(
        matches!(last.phase.as_str(), "done" | "failed"),
        "{what}: ended in {}",
        last.raw
    );
    // Every getter still answers (a read of whichever document is current).
    let _ = digest(scene);
    assert_eq!(parse(&scene.load_skp_step()).phase, "idle", "{what}");
}

#[test]
fn truncations_and_byte_flips_of_fixtures_never_panic() {
    let mut scene = Viewer::new();
    let mut rng = Lcg(0x5eed_5eed);
    for rel in [
        "box-group.skp",
        "box-two-materials.skp",
        "2026/box-component.skp",
        "curve.skp",
    ] {
        let base = fixture(rel);
        // Truncations: the empty file, the header cut anywhere, and cuts
        // through the body.
        let mut cuts: Vec<usize> = vec![0, 1, 3, 4, 8, 40, 64, 65, 66, 1024];
        for _ in 0..14 {
            cuts.push(rng.next() as usize % base.len());
        }
        for cut in cuts {
            survives(
                &mut scene,
                base[..cut.min(base.len())].to_vec(),
                &format!("{rel} cut at {cut}"),
            );
        }
        // Byte flips: a handful anywhere, and a handful in the header.
        for round in 0..14 {
            let mut b = base.clone();
            for _ in 0..(1 + rng.next() % 24) {
                let at = if round < 4 {
                    rng.next() as usize % 80
                } else {
                    rng.next() as usize % b.len()
                };
                b[at] = rng.next() as u8;
            }
            survives(&mut scene, b, &format!("{rel} flips, round {round}"));
        }
    }
}

#[test]
fn cancelling_at_every_point_of_a_mutated_load_never_panics() {
    let base = fixture("box-component.skp");
    let mut rng = Lcg(7);
    let mut scene = previous();
    for round in 0..6 {
        let mut b = base.clone();
        for _ in 0..8 {
            let at = rng.next() as usize % b.len();
            b[at] = rng.next() as u8;
        }
        scene.load_skp_begin(b);
        for _ in 0..(rng.next() % 6) {
            scene.load_skp_step();
        }
        scene.load_skp_cancel();
        assert_eq!(parse(&scene.load_skp_step()).phase, "idle", "round {round}");
        let _ = digest(&scene);
    }
}
