//! `hew.component.import_definition {path}`: the pictures beside a `.dae`
//! are read once each, and `--live` holds a transaction to the envelope's
//! 64 MiB, leaves a rehearsal's files unread and treats a `null` source as
//! absent.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const IMPORT: &str = "hew.component.import_definition";
const MIB: usize = 1 << 20;
const DAE: &[u8] = include_bytes!("../../dae-import/tests/fixtures/material_texture.dae");
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

fn write(sb: &Sandbox, name: &str, bytes: &[u8]) -> PathBuf {
    let path = sb.root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn said(out: &std::process::Output) -> String {
    format!("{}{}", stdout(out), String::from_utf8_lossy(&out.stderr))
        .chars()
        .take(1200)
        .collect()
}

/// The `params` of each import the app was sent, bare or in a transaction.
fn imports_sent(app: &FakeApp) -> Vec<Value> {
    let mut found = Vec::new();
    for frame in app.seen.lock().unwrap().iter() {
        if frame["method"] == IMPORT {
            found.push(frame["params"].clone());
        }
        for command in frame["params"]["commands"].as_array().into_iter().flatten() {
            if command["method"] == IMPORT {
                found.push(command["params"].clone());
            }
        }
    }
    found
}

/// The picture keys sent for a `.dae` whose one picture sits in `folder`.
fn picture_keys(folder: &str) -> Vec<String> {
    let sb = Sandbox::new(&format!("w6-keys-{folder}"));
    let dae = write(&sb, "model/part.dae", DAE);
    write(&sb, &format!("model/{folder}/wood.png"), PNG);
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    sb.dispatch_live(IMPORT, json!({ "path": text(&dae), "format": "dae" }));
    let sent = imports_sent(&app);
    assert_eq!(sent.len(), 1);
    let mut keys: Vec<String> = sent[0]["images"]
        .as_object()
        .expect("images sent")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

/// The keys follow the folder's name on disk, whether or not the file system
/// ignores case, so one file has one reuse key everywhere.
#[test]
fn a_texture_folder_is_walked_once_under_its_own_name() {
    assert_eq!(picture_keys("textures"), ["textures/wood.png", "wood.png"]);
    assert_eq!(picture_keys("Textures"), ["Textures/wood.png", "wood.png"]);
}

#[test]
fn a_texture_folder_under_the_cap_imports() {
    let sb = Sandbox::new("w6-walk");
    let dae = write(&sb, "model/part.dae", DAE);
    let mut picture = PNG.to_vec();
    picture.resize(17 * MIB, 0);
    write(&sb, "model/textures/big.png", &picture);
    let script = write(
        &sb,
        "script.json",
        &serde_json::to_vec(&json!([
            { "jsonrpc": "2.0", "id": 0, "method": "hew.meta.hello", "params": { "protocol": 1 } },
            { "jsonrpc": "2.0", "id": 1, "method": "hew.doc.attach", "params": {} },
            { "jsonrpc": "2.0", "id": 2, "method": IMPORT,
              "params": { "path": text(&dae), "format": "dae" } },
        ]))
        .unwrap(),
    );
    let out = sb.cli(&["run", text(&script)]);
    assert!(out.status.success(), "{}", said(&out));
    assert!(!said(&out).contains("import_too_large"), "{}", said(&out));
}

/// The app is sent nothing once the files and inline bytes of a transaction
/// pass 64 MiB, and the command that crosses it is named.
#[test]
fn live_holds_a_transaction_to_the_envelope_cap() {
    let sb = Sandbox::new("w6-cap");
    let file = |name: &str, len: usize| write(&sb, name, &vec![b'\n'; len]);
    let big = file("big.stl", 40 * MIB);
    let other = file("other.stl", 30 * MIB);
    let full = file("full.stl", 64 * MIB);
    let by_path = |f: &PathBuf| json!({ "path": text(f), "format": "stl", "units": "mm" });
    let inline = json!({ "bytes_base64": "AAAA", "format": "stl", "units": "mm" });
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    for (first, second) in [
        (by_path(&big), by_path(&other)),
        (inline.clone(), by_path(&full)),
        (by_path(&full), inline.clone()),
    ] {
        let out = sb.dispatch_live(
            "hew.doc.transact",
            json!({ "commands": [
                { "method": IMPORT, "params": first },
                { "method": IMPORT, "params": second },
            ] }),
        );
        let said = said(&out);
        assert!(!out.status.success(), "{said}");
        assert!(said.contains("import_too_large"), "{said}");
        assert!(
            said.contains("\"failed_index\":1") || said.contains("\"failed_index\": 1"),
            "{said}"
        );
    }
    assert!(imports_sent(&app).is_empty(), "nothing reached the app");
}

#[test]
fn live_rehearsal_leaves_the_file_to_the_app_to_refuse() {
    let sb = Sandbox::new("w6-dry");
    let gone = sb.root.join("nope.hew");
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    let out = sb.dispatch_live(
        "hew.doc.transact",
        json!({ "dry_run": true, "commands": [
            { "method": IMPORT, "params": { "path": text(&gone), "format": "hew" } },
        ] }),
    );
    let said = said(&out);
    assert!(said.contains("dry_run_host_command"), "{said}");
    assert!(imports_sent(&app)[0].get("bytes_base64").is_none());
}

#[test]
fn live_reads_the_path_beside_a_null_source() {
    let sb = Sandbox::new("w6-null");
    let file = write(&sb, "part.hew", &kernel::Document::new().save());
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    for null in ["images", "bytes_base64"] {
        let mut params = json!({ "path": text(&file), "format": "hew" });
        params[null] = Value::Null;
        sb.dispatch_live(IMPORT, params);
        let sent = imports_sent(&app).pop().expect("sent");
        assert!(sent.get("path").is_none(), "{null}: the app gets no path");
        assert!(sent["bytes_base64"].is_string(), "{null}");
    }
}

/// A file system that ignores case, or that reads a composed name and a
/// decomposed one as the same file, opens a folder under the spelling asked
/// for. Its pictures are keyed by that spelling.
#[cfg(target_os = "macos")]
#[test]
fn a_texture_folder_opens_under_the_spelling_asked_for() {
    // An NFC file name beside an NFD folder name, and a folder that differs
    // from the file name in case.
    for (file, folder, asked) in [
        ("K\u{fc}che", "Ku\u{308}che", "K\u{fc}che"),
        ("chair", "Chair", "chair"),
    ] {
        let sb = Sandbox::new(&format!("w6-spelling-{asked}"));
        let dae = write(&sb, &format!("model/{file}.dae"), DAE);
        write(&sb, &format!("model/{folder}/wood.png"), PNG);
        let app = fake_app(&sb, kernel::Document::new(), |_| None);
        sb.dispatch_live(IMPORT, json!({ "path": text(&dae), "format": "dae" }));
        let sent = imports_sent(&app);
        assert_eq!(sent.len(), 1);
        let images = sent[0]["images"].as_object().expect("images sent");
        let mut keys: Vec<&str> = images.keys().map(String::as_str).collect();
        keys.sort();
        let mut want = vec![format!("{asked}/wood.png"), "wood.png".to_string()];
        want.sort();
        assert_eq!(keys, want, "{file} beside {folder}/");
    }
}
