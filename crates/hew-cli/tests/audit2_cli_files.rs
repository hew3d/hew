//! Headless file handling: saves, imports, indexes and discovery probes.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

fn bin_hew_cli() -> std::ffi::OsString {
    std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo")
}

const DAE: &[u8] = include_bytes!("../../dae-import/tests/fixtures/material_texture.dae");

/// Runs `hew-cli` with files limited to `blocks` blocks, so a longer write
/// fails partway (`File too large`) as a full disk would.
fn cli_with_file_limit(sb: &Sandbox, blocks: u32, args: &[&str]) -> Output {
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(format!(
            "trap '' XFSZ; ulimit -f {blocks}; exec \"$0\" \"$@\""
        ))
        .arg(bin_hew_cli())
        .args(args);
    sb.isolate(&mut cmd);
    cmd.output().unwrap()
}

fn draw() -> String {
    json!({ "plane": { "ground": true },
        "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] })
    .to_string()
}

fn empty_hew(sb: &Sandbox, name: &str) -> PathBuf {
    let path = sb.root.join(name);
    std::fs::write(&path, kernel::Document::new().save()).unwrap();
    path
}

fn mkfifo(path: &Path) {
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

/// Runs a `dispatch --file` that must end by itself, whatever it answers.
fn ends_by_itself(sb: &Sandbox, file: &Path, method: &str, params: Value) -> bool {
    let mut cmd = Command::new(bin_hew_cli());
    cmd.args([
        "dispatch",
        method,
        &params.to_string(),
        "--file",
        file.to_str().unwrap(),
    ]);
    sb.isolate(&mut cmd);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    finishes_within(&mut cmd.spawn().unwrap(), Duration::from_secs(20))
}

/// Finding B-02: a save that fails partway leaves the file as it was.
#[test]
fn a_failed_save_leaves_the_old_file_intact() {
    let sb = Sandbox::new("atomic");
    let file = empty_hew(&sb, "m.hew");
    // Enough content that the next save is well over the file limit.
    for i in 0..12 {
        let out = sb.dispatch_file(
            &file,
            "hew.tag.create",
            json!({ "path": [format!("a-rather-long-tag-name-number-{i}-{}", "x".repeat(400))] }),
        );
        assert!(out.status.success(), "{}", describe(&out));
    }
    let before = std::fs::read(&file).unwrap();
    assert!(before.len() > 2048, "{}", before.len());

    let out = cli_with_file_limit(
        &sb,
        1,
        &[
            "dispatch",
            "hew.sketch.draw_rect",
            &draw(),
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success(), "{}", describe(&out));
    let after = std::fs::read(&file).unwrap();
    assert!(
        after == before,
        "the file was damaged: {} bytes before, {} after\n{}",
        before.len(),
        after.len(),
        describe(&out)
    );
}

/// Finding B-04: saving back to a SketchUp file says what the file could not
/// hold.
#[test]
fn a_save_back_to_skp_reports_what_was_left_out() {
    let sb = Sandbox::new("saveback");
    let hew = empty_hew(&sb, "m.hew");
    let skp = sb.root.join("m.skp");
    let out = sb.dispatch_file(
        &hew,
        "hew.doc.export",
        json!({ "format": "skp2021", "path": skp.to_str().unwrap() }),
    );
    assert!(out.status.success(), "{}", describe(&out));

    let out = sb.dispatch_file(&skp, "hew.tag.create", json!({ "path": ["A", "Posts"] }));
    assert!(out.status.success(), "{}", describe(&out));
    let said = format!("{}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
    assert!(
        said.contains("nested tags"),
        "nothing says the saved file is lossy\n{}",
        describe(&out)
    );
}

/// Finding B-10: opening a path that is not a regular file ends with an
/// answer instead of blocking for ever.
#[test]
fn opening_a_pipe_does_not_hang() {
    let sb = Sandbox::new("fifo");
    let file = empty_hew(&sb, "m.hew");
    let pipe = sb.root.join("pipe.hew");
    mkfifo(&pipe);
    assert!(
        ends_by_itself(
            &sb,
            &file,
            "hew.doc.open",
            json!({ "path": pipe.to_str().unwrap() })
        ),
        "hew.doc.open of a pipe was still blocked after 20 s"
    );
}

/// Finding B-11: an odd entry among the pictures beside a COLLADA file does
/// not block the import.
#[test]
fn a_pipe_named_like_a_picture_does_not_hang_a_collada_import() {
    let sb = Sandbox::new("daefifo");
    let file = empty_hew(&sb, "m.hew");
    std::fs::write(sb.root.join("model.dae"), DAE).unwrap();
    mkfifo(&sb.root.join("unrelated.png"));
    let dae = sb.root.join("model.dae");
    assert!(
        ends_by_itself(
            &sb,
            &file,
            "hew.doc.import",
            json!({ "path": dae.to_str().unwrap() })
        ),
        "the import was still blocked on the pipe after 20 s"
    );
}

/// Finding B-20: a bare relative path finds the pictures beside the file.
#[test]
fn a_bare_relative_collada_path_finds_the_textures_beside_it() {
    let sb = Sandbox::new("daerel");
    let file = empty_hew(&sb, "m.hew");
    let text = String::from_utf8(DAE.to_vec())
        .unwrap()
        .replace("textures/wood.png", "wood.png");
    std::fs::write(sb.root.join("model.dae"), text).unwrap();
    // The importer keeps the bytes; a PNG signature is enough to be read.
    std::fs::write(sb.root.join("wood.png"), b"\x89PNG\r\n\x1a\n").unwrap();

    let out = sb.dispatch_file(&file, "hew.doc.import", json!({ "path": "model.dae" }));
    assert!(out.status.success(), "{}", describe(&out));
    let reply: Value = serde_json::from_str(stdout(&out).lines().next().unwrap()).unwrap();
    assert_eq!(
        reply["result"]["report"]["textures_missing"],
        json!([]),
        "the texture beside the file was not found: {reply}"
    );
}

/// A folder holding `count` Library items.
fn items_folder(sb: &Sandbox, count: usize) -> PathBuf {
    let folder = sb.root.join("parts");
    std::fs::create_dir_all(&folder).unwrap();
    for i in 0..count {
        std::fs::write(
            folder.join(format!("part-{i:02}.hew")),
            item_bytes(
                &format!("00000000-0000-4000-8000-{i:012}"),
                &format!("Part {i}"),
                "model",
            ),
        )
        .unwrap();
    }
    folder
}

/// Finding B-13: `--check` does not call the index up to date while a value
/// given on the same command line differs from it.
#[test]
fn index_check_does_not_ignore_a_differing_license() {
    let sb = Sandbox::new("check");
    let folder = items_folder(&sb, 1);
    let dir = folder.to_str().unwrap();
    let out = sb.cli(&[
        "library",
        "index",
        dir,
        "--name",
        "Parts",
        "--license",
        "CC0-1.0",
    ]);
    assert!(out.status.success(), "{}", describe(&out));

    let out = sb.cli(&["library", "index", dir, "--check", "--license", "MIT"]);
    assert!(
        !out.status.success(),
        "the check passed although the license differs\n{}",
        describe(&out)
    );
}

/// Finding B-18: re-indexing that fails partway leaves the previous
/// `hew.json` readable.
#[test]
fn a_failed_reindex_leaves_the_previous_index_intact() {
    let sb = Sandbox::new("reindex");
    let folder = items_folder(&sb, 30);
    let dir = folder.to_str().unwrap().to_string();
    let out = sb.cli(&["library", "index", &dir, "--name", "Parts"]);
    assert!(out.status.success(), "{}", describe(&out));
    let index = folder.join("hew.json");
    let before = std::fs::read(&index).unwrap();
    assert!(before.len() > 4096, "{}", before.len());

    let out = cli_with_file_limit(&sb, 1, &["library", "index", &dir, "--name", "Renamed"]);
    assert!(!out.status.success(), "{}", describe(&out));
    let after = std::fs::read(&index).unwrap();
    assert!(
        after == before,
        "hew.json was damaged: {} bytes before, {} after",
        before.len(),
        after.len()
    );
}

/// Finding B-22: the probe that learns this user's id never writes through
/// something already sitting at its guessable name in the temp folder.
#[test]
fn the_uid_probe_does_not_overwrite_what_is_already_at_its_name() {
    let sb = Sandbox::new("probe");
    let victim = sb.root.join("victim.txt");
    std::fs::write(&victim, b"precious").unwrap();
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);

    // `exec` keeps the shell's pid, so the link sits at the CLI's own name.
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg("ln -s \"$1\" \"$TMPDIR/hew-uid-probe-$$\" && shift && exec \"$0\" \"$@\"")
        .arg(bin_hew_cli())
        .arg(&victim)
        .args(["dispatch", "hew.query.scene", "{}", "--live"]);
    sb.isolate(&mut cmd);
    let out = cmd.output().unwrap();
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"precious",
        "the probe truncated another file\n{}",
        describe(&out)
    );
}

/// Finding C-01: hiding through `dispatch --file` is saved with the file.
#[test]
fn hiding_through_dispatch_file_is_saved() {
    let sb = Sandbox::new("hide");
    let file = empty_hew(&sb, "m.hew");
    let out = sb.dispatch_file(
        &file,
        "hew.doc.transact",
        json!({ "commands": draw_and_extrude() }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    let reply: Value = serde_json::from_str(stdout(&out).lines().next().unwrap()).unwrap();
    let id = reply["result"]["results"][1]["object_id"].clone();

    let out = sb.dispatch_file(&file, "hew.view.hide", json!({ "ids": [id] }));
    assert!(out.status.success(), "{}", describe(&out));
    let out = sb.dispatch_file(&file, "hew.view.hidden", json!({}));
    let reply: Value = serde_json::from_str(stdout(&out).lines().next().unwrap()).unwrap();
    assert_eq!(
        reply["result"]["hidden"],
        json!([id]),
        "the hide was lost: {reply}"
    );
}
