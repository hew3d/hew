//! `hew.component.import_definition {path}`: the headless host reads the
//! file, and `--live` reads it in `hew-cli` and sends the app its bytes.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use serde_json::{Value, json};
use std::path::PathBuf;

const IMPORT: &str = "hew.component.import_definition";
const MIB: usize = 1 << 20;
const DAE: &[u8] = include_bytes!("../../dae-import/tests/fixtures/material_texture.dae");

/// A closed 10 mm cube as ASCII STL, grown to at least `pad` bytes with
/// blank lines so a file of a given size still imports.
fn cube_stl(pad: usize) -> Vec<u8> {
    let c = |i: usize| {
        let v = [
            [0, 0, 0],
            [10, 0, 0],
            [10, 10, 0],
            [0, 10, 0],
            [0, 0, 10],
            [10, 0, 10],
            [10, 10, 10],
            [0, 10, 10],
        ][i];
        format!("      vertex {} {} {}\n", v[0], v[1], v[2])
    };
    let mut s = String::from("solid cube\n");
    for q in [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ] {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            s.push_str("  facet normal 0 0 0\n    outer loop\n");
            for i in t {
                s.push_str(&c(i));
            }
            s.push_str("    endloop\n  endfacet\n");
        }
    }
    let mut bytes = s.into_bytes();
    bytes.resize(bytes.len().max(pad), b'\n');
    bytes.extend_from_slice(b"endsolid cube\n");
    bytes
}

fn cube_hew() -> Vec<u8> {
    let mut doc = kernel::Document::new();
    let commands = draw_and_extrude();
    let mut conn = api::Connection::new(api::Grant::core(), "seed");
    let registry = api::Registry::protocol_1();
    for (method, params) in [
        ("hew.meta.hello", json!({ "protocol": 1 })),
        ("hew.doc.attach", json!({})),
        ("hew.doc.transact", json!({ "commands": commands })),
    ] {
        let request: api::Request = serde_json::from_value(
            json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
        )
        .unwrap();
        let outcome = conn.dispatch(&registry, &mut doc, &mut api::NoHost, request);
        let api::DispatchOutcome::Reply(reply) = outcome else {
            panic!("{method} replies");
        };
        assert!(reply.error.is_none(), "{method}: {:?}", reply.error);
    }
    assert_eq!(doc.live_object_ids().len(), 1, "the seed solid");
    doc.save()
}

fn write(sb: &Sandbox, name: &str, bytes: &[u8]) -> PathBuf {
    let path = sb.root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

fn b64(bytes: &[u8]) -> String {
    api::commands::doc::encode_base64(bytes)
}

fn text(path: &std::path::Path) -> &str {
    path.to_str().unwrap()
}

fn import_cmd(label: &str, params: Value) -> Value {
    json!({ "method": IMPORT, "as": label, "params": params })
}

fn place_cmd(label: &str, of: &str) -> Value {
    json!({ "method": "hew.component.place", "as": label,
            "params": { "component": { "$ref": format!("{of}#/definition") } } })
}

/// Runs `requests` as one headless script, after the handshake; answers the
/// replies to them, in order (the script stops at the first error).
fn run_script(sb: &Sandbox, requests: &[(&str, Value)]) -> Vec<Value> {
    let mut frames = vec![
        json!({ "jsonrpc": "2.0", "id": 0, "method": "hew.meta.hello", "params": { "protocol": 1 } }),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "hew.doc.attach", "params": {} }),
    ];
    for (i, (method, params)) in requests.iter().enumerate() {
        frames.push(json!({ "jsonrpc": "2.0", "id": i + 2, "method": method, "params": params }));
    }
    let script = write(sb, "script.json", &serde_json::to_vec(&frames).unwrap());
    let out = sb.cli(&["run", text(&script)]);
    let replies: Vec<Value> = stdout(&out)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert!(
        replies.len() > 2,
        "no reply to the script's commands: {}",
        brief(&out)
    );
    replies[2..].to_vec()
}

/// [`describe`], cut short: a failure must not print megabytes.
fn brief(out: &std::process::Output) -> String {
    describe(out).chars().take(1200).collect()
}

fn one(sb: &Sandbox, method: &str, params: Value) -> Value {
    run_script(sb, &[(method, params)]).remove(0)
}

fn ok(r: &Value) -> Value {
    assert!(r.get("error").is_none(), "{r}");
    r["result"].clone()
}

fn refusal(r: &Value) -> String {
    let e = r
        .get("error")
        .unwrap_or_else(|| panic!("should refuse: {r}"));
    if e["code"] == json!(-32602) {
        return "invalid_params".into();
    }
    e["data"]["refusal"]
        .as_str()
        .unwrap_or_else(|| panic!("no refusal name: {r}"))
        .to_string()
}

// ---------------------------------------------------------------- headless

#[test]
fn a_path_imports_the_file_and_matches_the_same_bytes() {
    let sb = Sandbox::new("p-same");
    let bytes = cube_hew();
    let file = write(&sb, "part.hew", &bytes);
    let replies = run_script(
        &sb,
        &[
            (IMPORT, json!({ "path": text(&file), "format": "hew" })),
            (
                IMPORT,
                json!({ "bytes_base64": b64(&bytes), "format": "hew" }),
            ),
        ],
    );
    let first = ok(&replies[0]);
    assert_eq!(first["reused"], json!(false));
    assert_eq!(first["report"]["objects"], json!(1));
    let second = ok(&replies[1]);
    assert_eq!(
        second["reused"],
        json!(true),
        "one reuse key for both forms"
    );
    assert_eq!(second["definition"], first["definition"]);
}

#[test]
fn a_relative_path_is_read_from_the_working_directory() {
    let sb = Sandbox::new("p-rel");
    write(&sb, "part.stl", &cube_stl(0));
    let r = one(
        &sb,
        IMPORT,
        json!({ "path": "part.stl", "format": "stl", "units": "mm" }),
    );
    assert_eq!(ok(&r)["report"]["objects"], json!(1));
}

#[test]
fn paths_import_and_place_in_one_transaction() {
    let sb = Sandbox::new("p-tx");
    let hew = write(&sb, "part.hew", &cube_hew());
    let stl = write(&sb, "part.stl", &cube_stl(0));
    let replies = run_script(
        &sb,
        &[
            (
                "hew.doc.transact",
                json!({ "commands": [
                    import_cmd("a", json!({ "path": text(&hew), "format": "hew" })),
                    import_cmd("b", json!({ "path": text(&stl), "format": "stl", "units": "mm" })),
                    place_cmd("pa", "a"),
                    place_cmd("pb", "b"),
                ] }),
            ),
            ("hew.history.status", json!({})),
        ],
    );
    ok(&replies[0]);
    assert_eq!(ok(&replies[1])["undo_depth"], json!(1));
}

#[test]
fn a_file_that_cannot_be_read_is_load_failed() {
    let sb = Sandbox::new("p-missing");
    let gone = sb.root.join("nope.hew");
    let r = one(&sb, IMPORT, json!({ "path": text(&gone), "format": "hew" }));
    assert_eq!(refusal(&r), "load_failed");
    let r = one(
        &sb,
        IMPORT,
        json!({ "path": text(&sb.root), "format": "hew" }),
    );
    assert_eq!(refusal(&r), "load_failed", "a folder is not a file");

    let here = write(&sb, "part.hew", &cube_hew());
    let r = one(
        &sb,
        "hew.doc.transact",
        json!({ "commands": [
            import_cmd("a", json!({ "path": text(&here), "format": "hew" })),
            import_cmd("b", json!({ "path": text(&gone), "format": "hew" })),
        ] }),
    );
    assert_eq!(refusal(&r), "load_failed");
    assert_eq!(r["error"]["data"]["failed_index"], json!(1), "{r}");
}

#[test]
fn a_path_still_needs_a_format_and_takes_no_images_or_bytes() {
    let sb = Sandbox::new("p-params");
    let file = write(&sb, "part.hew", &cube_hew());
    // The control: this path is good.
    ok(&one(
        &sb,
        IMPORT,
        json!({ "path": text(&file), "format": "hew" }),
    ));
    for params in [
        json!({ "path": text(&file) }),
        json!({ "path": text(&file), "format": "hew", "bytes_base64": "AAAA" }),
        json!({ "path": text(&file), "format": "hew",
                "images": { "a.png": { "bytes_base64": "AAAA", "format": "png" } } }),
    ] {
        let r = one(&sb, IMPORT, params.clone());
        assert_eq!(refusal(&r), "invalid_params", "{params}");
    }
}

/// The pictures beside a `.dae` are part of what it imports, so they are
/// part of the definition's identity.
#[test]
fn pictures_beside_a_dae_are_read_with_it() {
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0,
        0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xde, 0, 0, 0, 0x0c, b'I', b'D',
        b'A', b'T', 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0, 0, 0x03, 0x01, 0x01, 0, 0x18, 0xdd,
        0x8d, 0xb0, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    let sb = Sandbox::new("p-dae");
    let dae = write(&sb, "model/part.dae", DAE);
    write(&sb, "model/textures/wood.png", PNG);
    let params = json!({ "path": text(&dae), "format": "dae" });
    let replies = run_script(&sb, &[(IMPORT, params.clone()), (IMPORT, params.clone())]);
    assert_eq!(ok(&replies[0])["reused"], json!(false));
    assert_eq!(ok(&replies[1])["reused"], json!(true));

    // The same file beside a different picture is a different definition.
    let other = write(&sb, "other/part.dae", DAE);
    let mut changed = PNG.to_vec();
    changed.push(0);
    write(&sb, "other/textures/wood.png", &changed);
    let replies = run_script(
        &sb,
        &[
            (IMPORT, params),
            (IMPORT, json!({ "path": text(&other), "format": "dae" })),
        ],
    );
    assert_eq!(ok(&replies[1])["reused"], json!(false));
}

/// Bytes read from a path count toward the envelope's 64 MiB, with each
/// other and with bytes sent inline.
#[test]
fn path_and_inline_bytes_share_the_envelope_cap() {
    let sb = Sandbox::new("p-cap");
    let big = cube_stl(40 * MIB);
    let small = cube_stl(30 * MIB);
    let big_file = write(&sb, "big.stl", &big);
    let small_file = write(&sb, "small.stl", &small);
    let by_path = |f: &PathBuf| json!({ "path": text(f), "format": "stl", "units": "mm" });
    let inline = |b: &[u8]| json!({ "bytes_base64": b64(b), "format": "stl", "units": "mm" });

    // The control: each file imports on its own.
    ok(&one(&sb, IMPORT, by_path(&big_file)));

    for (first, second) in [
        (by_path(&big_file), by_path(&small_file)),
        (inline(&big), by_path(&small_file)),
        (by_path(&big_file), inline(&small)),
    ] {
        let r = one(
            &sb,
            "hew.doc.transact",
            json!({ "commands": [import_cmd("a", first), import_cmd("b", second)] }),
        );
        assert_eq!(refusal(&r), "import_too_large");
        assert_eq!(r["error"]["data"]["failed_index"], json!(1));
    }
}

#[test]
fn one_file_over_the_cap_is_refused() {
    let sb = Sandbox::new("p-huge");
    let file = write(&sb, "huge.stl", &cube_stl(65 * MIB));
    let r = one(
        &sb,
        IMPORT,
        json!({ "path": text(&file), "format": "stl", "units": "mm" }),
    );
    // The design leaves open whether the bounded read or the cap answers.
    let name = refusal(&r);
    assert!(
        name == "import_too_large" || name == "load_failed",
        "{name}"
    );
}

// -------------------------------------------------------------------- live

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

#[test]
fn live_sends_the_app_bytes_in_place_of_a_path() {
    let sb = Sandbox::new("l-bare");
    let bytes = cube_hew();
    write(&sb, "part.hew", &bytes);
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    let out = sb.dispatch_live(IMPORT, json!({ "path": "part.hew", "format": "hew" }));
    assert!(out.status.success(), "{}", brief(&out));
    let sent = imports_sent(&app);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("path").is_none(), "the app gets no path");
    assert_eq!(sent[0]["bytes_base64"], json!(b64(&bytes)));
    assert!(sent[0].get("images").is_none());
}

#[test]
fn live_rewrites_each_command_inside_a_transaction() {
    let sb = Sandbox::new("l-tx");
    let bytes = cube_hew();
    let a = write(&sb, "a.hew", &bytes);
    let b = write(&sb, "b.hew", &bytes);
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    let out = sb.dispatch_live(
        "hew.doc.transact",
        json!({ "commands": [
            import_cmd("a", json!({ "path": text(&a), "format": "hew" })),
            import_cmd("b", json!({ "path": text(&b), "format": "hew" })),
            place_cmd("pa", "a"),
            place_cmd("pb", "b"),
        ] }),
    );
    assert!(out.status.success(), "{}", brief(&out));
    let sent = imports_sent(&app);
    assert_eq!(sent.len(), 2);
    for params in sent {
        assert!(params.get("path").is_none(), "the app gets no path");
        assert!(params["bytes_base64"].is_string());
    }
}

#[test]
fn live_sends_the_pictures_beside_a_dae() {
    let sb = Sandbox::new("l-dae");
    let dae = write(&sb, "model/part.dae", DAE);
    write(&sb, "model/textures/wood.png", b"\x89PNG\r\n\x1a\nrest");
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    // The fake app has no COLLADA importer; what it is sent is the spec.
    sb.dispatch_live(IMPORT, json!({ "path": text(&dae), "format": "dae" }));
    let sent = imports_sent(&app);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("path").is_none(), "the app gets no path");
    let images = sent[0]["images"].as_object().expect("images sent");
    assert!(images.contains_key("textures/wood.png"), "{images:?}");
}

#[test]
fn live_refuses_an_unreadable_file_without_sending_anything() {
    let sb = Sandbox::new("l-missing");
    let here = write(&sb, "a.hew", &cube_hew());
    let gone = sb.root.join("nope.hew");
    let app = fake_app(&sb, kernel::Document::new(), |_| None);
    let out = sb.dispatch_live(
        "hew.doc.transact",
        json!({ "commands": [
            import_cmd("a", json!({ "path": text(&here), "format": "hew" })),
            import_cmd("b", json!({ "path": text(&gone), "format": "hew" })),
        ] }),
    );
    assert!(!out.status.success(), "{}", brief(&out));
    let said = format!("{}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
    assert!(said.contains("load_failed"), "{}", brief(&out));
    assert!(
        said.contains("\"failed_index\":1") || said.contains("\"failed_index\": 1"),
        "{said}"
    );
    assert!(imports_sent(&app).is_empty(), "nothing reached the app");
}

/// `hew-cli` must not quietly replace what the caller sent: `images` beside
/// `path` stays invalid, as it is headless.
#[test]
fn live_leaves_an_invalid_mix_for_the_app_to_refuse() {
    let sb = Sandbox::new("l-mix");
    let dae = write(&sb, "model/part.dae", DAE);
    let hew = write(&sb, "a.hew", &cube_hew());
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    // The control: the path alone imports.
    let out = sb.dispatch_live(IMPORT, json!({ "path": text(&hew), "format": "hew" }));
    assert!(out.status.success(), "{}", brief(&out));
    for params in [
        json!({ "path": text(&hew), "format": "hew", "bytes_base64": "AAAA" }),
        json!({ "path": text(&dae), "format": "dae",
                "images": { "a.png": { "bytes_base64": "AAAA", "format": "png" } } }),
    ] {
        let out = sb.dispatch_live(IMPORT, params.clone());
        let said = format!("{}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "{}", brief(&out));
        assert!(said.contains("-32602"), "{params}: {}", brief(&out));
    }
}
