//! A headless export to a path naming one of hew-cli's own open files
//! (`/dev/stdout`, `/dev/fd/1`, `/dev/stderr` redirected to a file): it is
//! written through that descriptor, so what is written there afterwards
//! follows the export, and no JSON reply lands in the exported file.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};
use serde_json::json;
use std::fs::File;
use std::io::Write;
use std::process::{Command, Stdio};

fn bin_hew_cli() -> std::ffi::OsString {
    std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo")
}

/// A document holding one watertight unit box, so the STL has real bytes.
fn box_hew(sb: &Sandbox) -> std::path::PathBuf {
    let positions = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(1.0, 1.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let n = faces.len();
    let mesh = MeshRecipe {
        name: "Box".to_string(),
        positions,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let mut doc = Document::new();
    doc.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .expect("ingest a plain box");
    let path = sb.root.join("m.hew");
    std::fs::write(&path, doc.save()).unwrap();
    path
}

fn plain_export(sb: &Sandbox, hew: &std::path::Path) -> Vec<u8> {
    let good = sb.root.join("good.stl");
    let out = sb.dispatch_file(
        hew,
        "hew.doc.export",
        json!({ "format": "stl", "path": good.to_str().unwrap() }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    std::fs::read(&good).unwrap()
}

fn export_to(sb: &Sandbox, hew: &std::path::Path, dest: &str) -> Command {
    let mut cmd = Command::new(bin_hew_cli());
    cmd.args([
        "dispatch",
        "hew.doc.export",
        &json!({ "format": "stl", "path": dest }).to_string(),
        "--file",
        hew.to_str().unwrap(),
    ]);
    sb.isolate(&mut cmd);
    cmd.stdin(Stdio::null());
    cmd
}

#[test]
fn an_export_to_descriptor_one_is_exact_and_the_reply_goes_to_stderr() {
    let sb = Sandbox::new("fd-one");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let out = sb.root.join("out.stl");
    let got = export_to(&sb, &hew, "/dev/fd/1")
        .stdout(File::create(&out).unwrap())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(got.status.success(), "{}", describe(&got));
    assert_eq!(std::fs::read(&out).unwrap(), expected);
    assert!(
        String::from_utf8_lossy(&got.stderr).contains("\"result\""),
        "the reply is on stderr: {}",
        describe(&got)
    );
}

#[test]
fn later_writes_to_the_redirect_follow_the_export() {
    let sb = Sandbox::new("fd-later");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let out = sb.root.join("out.stl");
    // `{ hew-cli …; echo after; } > out.stl`
    let mut held = File::create(&out).unwrap();
    let status = export_to(&sb, &hew, "/dev/stdout")
        .stdout(held.try_clone().unwrap())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    held.write_all(b"after\n").unwrap();
    let mut want = expected;
    want.extend_from_slice(b"after\n");
    assert_eq!(std::fs::read(&out).unwrap(), want);
}

#[test]
fn stdout_and_stderr_on_one_file_hold_the_export_alone() {
    let sb = Sandbox::new("fd-both");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let out = sb.root.join("out.stl");
    // `> out.stl 2>&1`
    let file = File::create(&out).unwrap();
    let status = export_to(&sb, &hew, "/dev/stdout")
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(std::fs::read(&out).unwrap(), expected);
}

#[test]
fn an_export_to_redirected_stderr_is_exact() {
    let sb = Sandbox::new("fd-two");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let out = sb.root.join("out.stl");
    let got = export_to(&sb, &hew, "/dev/stderr")
        .stdout(Stdio::piped())
        .stderr(File::create(&out).unwrap())
        .output()
        .unwrap();
    assert!(got.status.success());
    assert_eq!(std::fs::read(&out).unwrap(), expected);
    assert!(String::from_utf8_lossy(&got.stdout).contains("\"result\""));
}

#[test]
fn an_export_to_stderr_on_the_stdout_file_holds_the_export_alone() {
    let sb = Sandbox::new("fd-two-both");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let out = sb.root.join("out.stl");
    // `/dev/stderr` with `> out.stl 2>&1`
    let file = File::create(&out).unwrap();
    let status = export_to(&sb, &hew, "/dev/stderr")
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(std::fs::read(&out).unwrap(), expected);
}

#[test]
fn a_script_export_to_redirected_stdout_is_exact() {
    let sb = Sandbox::new("fd-script");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let script = sb.root.join("s.jsonl");
    let frames = [
        json!({"jsonrpc":"2.0","id":1,"method":"hew.meta.hello","params":{"protocol":1}}),
        json!({"jsonrpc":"2.0","id":2,"method":"hew.doc.open","params":{"path":hew.to_str().unwrap()}}),
        json!({"jsonrpc":"2.0","id":3,"method":"hew.doc.export","params":{"format":"stl","path":"/dev/stdout"}}),
    ];
    std::fs::write(&script, frames.map(|f| f.to_string()).join("\n")).unwrap();
    let out = sb.root.join("out.stl");
    let mut cmd = Command::new(bin_hew_cli());
    cmd.args(["run", script.to_str().unwrap()]);
    sb.isolate(&mut cmd);
    let status = cmd
        .stdin(Stdio::null())
        .stdout(File::create(&out).unwrap())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(std::fs::read(&out).unwrap(), expected);
}

/// The export path named directly, with stdout redirected to that file and
/// the file under another name too, so it is written in place.
#[test]
fn an_export_over_a_hard_linked_redirect_is_exact() {
    let sb = Sandbox::new("fd-hard");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let out = sb.root.join("out.stl");
    let file = File::create(&out).unwrap();
    std::fs::hard_link(&out, sb.root.join("other.stl")).unwrap();
    let got = export_to(&sb, &hew, out.to_str().unwrap())
        .stdout(file)
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(got.status.success(), "{}", describe(&got));
    assert_eq!(std::fs::read(&out).unwrap(), expected);
    assert!(String::from_utf8_lossy(&got.stderr).contains("\"result\""));
}

#[test]
fn a_later_failure_stays_out_of_an_export_holding_stdout_and_stderr() {
    let sb = Sandbox::new("fd-warn");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let script = sb.root.join("s.jsonl");
    let frames = [
        json!({"jsonrpc":"2.0","id":1,"method":"hew.meta.hello","params":{"protocol":1}}),
        json!({"jsonrpc":"2.0","id":2,"method":"hew.doc.open","params":{"path":hew.to_str().unwrap()}}),
        json!({"jsonrpc":"2.0","id":3,"method":"hew.doc.export","params":{"format":"stl","path":"/dev/stdout"}}),
        json!({"jsonrpc":"2.0","id":4,"method":"hew.no.such","params":{}}),
    ];
    std::fs::write(&script, frames.map(|f| f.to_string()).join("\n")).unwrap();
    let out = sb.root.join("out.stl");
    let file = File::create(&out).unwrap();
    let mut cmd = Command::new(bin_hew_cli());
    cmd.args(["run", script.to_str().unwrap()]);
    sb.isolate(&mut cmd);
    let status = cmd
        .stdin(Stdio::null())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .status()
        .unwrap();
    assert!(!status.success());
    assert_eq!(std::fs::read(&out).unwrap(), expected);
}

#[test]
fn mcp_frames_after_an_export_to_redirected_stdout_stay_out_of_it() {
    let sb = Sandbox::new("fd-mcp");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let call = |id: u32, method: &str, params: serde_json::Value| {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
            "name":"hew_transact",
            "arguments":{"commands":[{"method":method,"params":params}]}}})
        .to_string()
    };
    let input = [
        call(1, "hew.doc.open", json!({ "path": hew.to_str().unwrap() })),
        call(
            2,
            "hew.doc.export",
            json!({ "format": "stl", "path": "/dev/stdout" }),
        ),
        json!({"jsonrpc":"2.0","id":3,"method":"ping"}).to_string(),
    ]
    .join("\n")
        + "\n";
    let out = sb.root.join("out.stl");
    let mut cmd = Command::new(bin_hew_cli());
    cmd.arg("mcp");
    sb.isolate(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(File::create(&out).unwrap())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let got = child.wait_with_output().unwrap();
    assert!(got.status.success(), "{}", describe(&got));
    assert_eq!(std::fs::read(&out).unwrap(), expected);
    assert!(
        String::from_utf8_lossy(&got.stderr).contains("\"id\":3"),
        "later frames are on stderr: {}",
        describe(&got)
    );
}

/// A second export to `/dev/stdout` still means the redirect, and replaces
/// the first one there.
#[test]
fn a_second_export_to_redirected_stdout_is_exact_too() {
    let sb = Sandbox::new("fd-twice");
    let hew = box_hew(&sb);
    let expected = plain_export(&sb, &hew);
    let script = sb.root.join("s.jsonl");
    let export = json!({"jsonrpc":"2.0","id":3,"method":"hew.doc.export","params":{"format":"stl","path":"/dev/stdout"}});
    let frames = [
        json!({"jsonrpc":"2.0","id":1,"method":"hew.meta.hello","params":{"protocol":1}}),
        json!({"jsonrpc":"2.0","id":2,"method":"hew.doc.open","params":{"path":hew.to_str().unwrap()}}),
        export.clone(),
        export,
    ];
    std::fs::write(&script, frames.map(|f| f.to_string()).join("\n")).unwrap();
    let out = sb.root.join("out.stl");
    let mut cmd = Command::new(bin_hew_cli());
    cmd.args(["run", script.to_str().unwrap()]);
    sb.isolate(&mut cmd);
    let got = cmd
        .stdin(Stdio::null())
        .stdout(File::create(&out).unwrap())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(got.status.success(), "{}", describe(&got));
    assert_eq!(std::fs::read(&out).unwrap(), expected);
}
