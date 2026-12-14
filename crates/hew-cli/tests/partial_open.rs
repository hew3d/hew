//! A SketchUp file that opened only in part (cut short or damaged inside)
//! is never saved over by a bare save: the document is not bound to it.

use api::Host;
use hew_cli::host::CliHost;
use kernel::Document;
use std::path::PathBuf;

/// The 2017 `box.skp` fixture, cut short late enough that the box still
/// reads: it opens, flagged incomplete.
fn cut_short_skp(tag: &str) -> (PathBuf, Vec<u8>) {
    let full = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../skp-import/tests/fixtures/box.skp"
    ))
    .unwrap();
    let cut = full[..full.len() * 9 / 10].to_vec();
    let path = scratch_dir(tag).join("cut.skp");
    std::fs::write(&path, &cut).unwrap();
    (path, cut)
}

/// `feature-pack.skp` with 64 bytes zeroed inside: its whole length is
/// there, the reader resyncs over the damage and much of the model reads.
fn damaged_inside_skp(tag: &str) -> (PathBuf, Vec<u8>) {
    let mut bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../skp-import/tests/fixtures/feature-pack.skp"
    ))
    .unwrap();
    bytes[125_002..125_066].fill(0);
    let path = scratch_dir(tag).join("damaged.skp");
    std::fs::write(&path, &bytes).unwrap();
    (path, bytes)
}

#[test]
fn a_file_damaged_inside_is_not_saved_over_but_saves_to_a_named_path() {
    let (path, original) = damaged_inside_skp("inside");
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, path.to_str().unwrap())
        .unwrap();

    let refusal = host
        .save_document(&doc, None, None, None, false)
        .expect_err("a bare save has nowhere safe to write");
    assert_eq!(refusal.name, "path_required");
    assert!(
        refusal.explanation.contains("could not read all"),
        "the refusal says why: {}",
        refusal.explanation
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);

    let copy = path.with_file_name("recovered.skp");
    host.save_document(&doc, copy.to_str(), None, None, false)
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(skp_import::import(&std::fs::read(&copy).unwrap()).is_ok());
}

/// `box.skp` with one corner of the box moved onto the opposite corner
/// (across the body diagonal, a metre along each axis): the reader reads
/// it all without complaint, but the faces that corner leaves share an
/// edge twice. A warped face would now be split and open, so this damage
/// is one the split cannot take: the kernel takes none of the only mesh
/// and the document comes up empty.
fn rejected_mesh_skp(tag: &str) -> (PathBuf, Vec<u8>) {
    let mut bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../skp-import/tests/fixtures/box.skp"
    ))
    .unwrap();
    let inch_metre = 39.37007874015748_f64;
    for (k, v) in [inch_metre, 0.0, inch_metre].iter().enumerate() {
        bytes[73_390 + 8 * k..73_398 + 8 * k].copy_from_slice(&v.to_le_bytes());
    }
    let parsed = skp_import::import(&bytes).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let mut doc = Document::new();
    let (report, _) = doc.ingest(parsed.scene, parsed.textures_missing).unwrap();
    assert_eq!((report.objects_created, report.skipped.len()), (0, 1));
    let path = scratch_dir(tag).join("rejected.skp");
    std::fs::write(&path, &bytes).unwrap();
    (path, bytes)
}

#[test]
fn a_file_whose_content_the_document_could_not_take_is_not_saved_over() {
    let (path, original) = rejected_mesh_skp("rejected");
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, path.to_str().unwrap())
        .unwrap();

    let refusal = host
        .save_document(&doc, None, None, None, false)
        .expect_err("a bare save would replace the box with nothing");
    assert_eq!(refusal.name, "path_required");
    assert!(
        refusal.explanation.contains("could not read all"),
        "the refusal says why: {}",
        refusal.explanation
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-partial-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_bare_save_never_writes_over_a_file_that_opened_in_part() {
    let (path, original) = cut_short_skp("bare");
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, path.to_str().unwrap())
        .unwrap();

    let refusal = host
        .save_document(&doc, None, None, None, false)
        .expect_err("a bare save has nowhere safe to write");
    assert_eq!(refusal.name, "path_required");
    assert!(
        refusal.explanation.contains("could not read all"),
        "the refusal says why: {}",
        refusal.explanation
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(host.working_document_path(), None);
}

#[test]
fn what_was_read_saves_to_a_named_path_and_binds_there() {
    let (path, original) = cut_short_skp("named");
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, path.to_str().unwrap())
        .unwrap();

    // No format named: a `.skp` path still takes the opened file's own.
    let copy = path.with_file_name("recovered.skp");
    host.save_document(&doc, copy.to_str(), None, None, false)
        .unwrap();
    host.save_document(&doc, None, None, None, false).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(skp_import::import(&std::fs::read(&copy).unwrap()).is_ok());
    assert_eq!(host.working_document_path(), copy.to_str());
}

#[test]
fn a_whole_file_still_saves_in_place_after_one_that_did_not() {
    let (cut, _) = cut_short_skp("then-whole");
    let whole = cut.with_file_name("whole.skp");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../skp-import/tests/fixtures/box.skp"
        ),
        &whole,
    )
    .unwrap();
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, cut.to_str().unwrap()).unwrap();
    host.open_document(&mut doc, whole.to_str().unwrap())
        .unwrap();
    host.save_document(&doc, None, None, None, false).unwrap();
    assert_eq!(host.working_document_path(), whole.to_str());
}

#[test]
fn dispatch_file_leaves_a_file_that_opened_in_part_alone() {
    let (path, original) = cut_short_skp("dispatch");
    let outcome = hew_cli::run::dispatch_file(
        &path,
        "hew.sketch.draw_rect",
        serde_json::json!({
            "plane": { "ground": true },
            "corner_a": [5.0, 5.0, 0.0],
            "corner_b": [6.0, 6.0, 0.0],
        }),
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the save back must not replace the file: {:?}",
        outcome.response
    );
    assert_eq!(outcome.exit_code, 1);
    // The open and the command itself succeeded: the save back refused.
    let response = outcome.response.expect("the command ran");
    assert!(response.get("error").is_none(), "{response}");
    assert!(response["result"].is_object(), "{response}");
    let refusal = outcome.save_refusal.expect("the save back refused");
    assert_eq!(refusal["refusal"], "path_required");
    // Worded for this command, which has no save path to pass.
    let why = refusal["explanation"].as_str().unwrap();
    assert!(why.contains("could not read all"), "{why}");
    assert!(!why.contains("Pass the path"), "{why}");
    assert!(why.contains("hew-cli run"), "{why}");
}

#[test]
fn a_file_that_opened_in_part_keeps_its_name_without_a_save_target() {
    let (path, _) = cut_short_skp("name");
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, path.to_str().unwrap())
        .unwrap();
    assert_eq!(host.working_document_path(), None);
    let docs = host.documents(&doc);
    assert_eq!(docs[0]["title"], "cut");
    assert!(docs[0]["path"].is_null(), "no save target: {}", docs[0]);
    // The file it came from is still where a library item was saved from.
    assert_eq!(host.document_source_path(), path.to_str());

    // A new document names nothing.
    host.new_document(&mut doc).unwrap();
    assert_eq!(host.documents(&doc)[0]["title"], "Untitled");
    assert_eq!(host.document_source_path(), None);
}

/// A `.skp` Hew wrote of a document holding nothing but one closed
/// rectangle of drawing on the ground.
fn drawing_only_skp(tag: &str) -> PathBuf {
    let mut doc = Document::new();
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap(),
    );
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let p = |x: f64, y: f64| kernel::Point3::new(x, y, 0.0);
        for (a, b) in [
            ((0.0, 0.0), (2.0, 0.0)),
            ((2.0, 0.0), (2.0, 1.0)),
            ((2.0, 1.0), (0.0, 1.0)),
            ((0.0, 1.0), (0.0, 0.0)),
        ] {
            sk.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let path = scratch_dir(tag).join("drawing.skp");
    CliHost::new()
        .save_document(&doc, path.to_str(), None, None, false)
        .unwrap();
    path
}

#[test]
fn a_whole_file_of_drawing_alone_is_the_documents_own() {
    let path = drawing_only_skp("drawing");
    let mut host = CliHost::new();
    let mut doc = Document::new();
    host.open_document(&mut doc, path.to_str().unwrap())
        .unwrap();
    assert_eq!(host.working_document_path(), path.to_str());
    host.save_document(&doc, None, None, None, false).unwrap();

    let before = std::fs::read(&path).unwrap();
    let outcome = hew_cli::run::dispatch_file(
        &path,
        "hew.sketch.draw_rect",
        serde_json::json!({
            "plane": { "ground": true },
            "corner_a": [5.0, 5.0, 0.0],
            "corner_b": [6.0, 6.0, 0.0],
        }),
    );
    assert_eq!(outcome.exit_code, 0, "{:?}", outcome.response);
    assert_ne!(std::fs::read(&path).unwrap(), before, "saved in place");
}
