//! A `--live` export to a path keeps what the app reported about the file.
#![cfg(unix)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

/// A fake desktop instance: answers an export with bytes and the two lists
/// of what the chosen SketchUp version could not hold.
fn serve(listener: UnixListener) {
    let (stream, _) = listener.accept().expect("accept");
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut line = String::new();
    while reader.read_line(&mut line).expect("read") != 0 {
        let frame: Value = serde_json::from_str(line.trim_end()).unwrap();
        line.clear();
        let export = json!({
            "format": "skp", "bytes_base64": "aGV3IQ==",
            "simplified": ["a simplification"], "writer_notes": ["a writer note"],
        });
        let result = match frame["method"].as_str().unwrap_or("") {
            "hew.meta.hello" => json!({
                "protocol": 1, "app": { "name": "hew", "version": "0.5.0" },
                "profile": "app", "encoding": "json", "documents": [],
            }),
            "hew.doc.export" => export,
            "hew.doc.transact" => json!({ "label": "t", "results": [export] }),
            _ => json!({}),
        };
        let reply = json!({ "jsonrpc": "2.0", "id": frame["id"], "result": result });
        writeln!(writer, "{reply}").unwrap();
    }
}

// MSH-9
#[test]
fn a_live_export_to_a_path_reports_what_was_left_out() {
    // AF_UNIX paths are short, so bind directly under /tmp.
    let dir = std::path::PathBuf::from(format!("/tmp/hew-live-export-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("hew")).unwrap();
    let socket = dir.join("s.sock");
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).expect("bind");
    let server = std::thread::spawn(move || serve(listener));
    std::fs::write(
        dir.join("hew")
            .join(format!("instance-{}.json", std::process::id())),
        json!({ "socket": socket, "token": "t", "pid": std::process::id(), "version": "0.5.0" })
            .to_string(),
    )
    .unwrap();
    // SAFETY: the only test in this binary; the server thread reads no env.
    unsafe { std::env::set_var("HEW_RUNTIME_DIR", &dir) };

    let mut mcp = hew_cli::mcp::McpServer::new_live(&hew_cli::live::LiveOptions {
        launch: false,
        instance: Some(std::process::id()),
        document: None,
    })
    .expect("connect");
    let target = dir.join("model.skp");
    let call = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "hew_transact", "arguments": { "commands": [
            { "method": "hew.doc.export", "params": { "format": "skp", "path": target } }
        ] } },
    });
    let line = mcp.handle_line(&call.to_string()).expect("reply");
    drop(mcp);
    server.join().expect("fake instance");
    let written = std::fs::read(&target);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(written.expect("the client wrote the file"), b"hew!");
    assert!(
        line.contains("a simplification") && line.contains("a writer note"),
        "the reply dropped both lists: {line}"
    );
}
