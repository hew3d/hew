//! A headless export to `/dev/stdout` with stdout redirected to a file
//! (`hew-cli dispatch hew.doc.export … > out`): the file holds the export,
//! whole, and the JSON reply printed after it does not land over its start.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};
use serde_json::json;
use std::process::{Command, Stdio};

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

#[test]
fn an_export_to_redirected_stdout_comes_out_intact() {
    let sb = Sandbox::new("stdout-redirect");
    let hew = box_hew(&sb);

    // The same export written to a plain path, for comparison.
    let good = sb.root.join("good.stl");
    let out = sb.dispatch_file(
        &hew,
        "hew.doc.export",
        json!({ "format": "stl", "path": good.to_str().unwrap() }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    let expected = std::fs::read(&good).unwrap();
    assert!(expected.len() > 84, "the box exports real STL bytes");

    // `> redirected.stl`: descriptor 1 is the file, opened at offset 0.
    let redirected = sb.root.join("redirected.stl");
    let mut cmd = Command::new(
        std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
    );
    cmd.args([
        "dispatch",
        "hew.doc.export",
        &json!({ "format": "stl", "path": "/dev/stdout" }).to_string(),
        "--file",
        hew.to_str().unwrap(),
    ]);
    sb.isolate(&mut cmd);
    let status = cmd
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&redirected).unwrap())
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "the export to /dev/stdout succeeds");

    let got = std::fs::read(&redirected).unwrap();
    assert!(
        !got.starts_with(b"{"),
        "the JSON reply overwrote the start of the export: {:?}",
        String::from_utf8_lossy(&got[..got.len().min(80)])
    );
    assert_eq!(
        got, expected,
        "the redirected export differs from a plain one"
    );
}
