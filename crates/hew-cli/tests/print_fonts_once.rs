//! `hew-cli` searches the installed fonts for Japanese at most once per
//! process: a long-lived server does not scan again at every print.
//! Own test binary: it sets `HEW_PDF_FONT_DIR` for the whole process.

use hew_cli::mcp::McpServer;
use serde_json::{Value, json};
use std::path::Path;

const JAPANESE_TTC: &[u8] =
    include_bytes!("../../pdfwrite/tests/fixtures/japanese/noto-sans-jp-cff.ttc");

fn call(server: &mut McpServer, name: &str, arguments: Value) -> Value {
    let frame = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments } });
    let line = server.handle_line(&frame.to_string()).expect("a reply");
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert!(reply.get("error").is_none(), "{reply}");
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let inner: Value = serde_json::from_str(text).unwrap();
    assert!(inner.get("error").is_none(), "{inner}");
    inner
}

/// The warnings of a print, by a new server, of a box titled in Japanese.
fn warnings(dir: &Path) -> Value {
    let mut server = McpServer::new();
    call(
        &mut server,
        "hew_transact",
        json!({ "commands": [
            { "method": "hew.sketch.draw_rect", "as": "r", "params": {
                "plane": { "ground": true },
                "corner_a": [0.0, 0.0, 0.0], "corner_b": [0.1, 0.1, 0.0] } },
            { "method": "hew.solid.extrude", "params": {
                "region": { "$ref": "r#/region_id" }, "distance": 0.1 } },
        ] }),
    );
    let reply = call(
        &mut server,
        "hew_print_pdf",
        json!({ "view": "top", "paper": "a4", "title": "\u{65e5}\u{672c}",
            "path": dir.join("out.pdf") }),
    );
    reply["result"]["warnings"].clone()
}

#[test]
fn installed_fonts_are_scanned_at_most_once_per_process() {
    let dir = std::env::temp_dir().join(format!("hew-cli-scan-once-{}", std::process::id()));
    let fonts = dir.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    // SAFETY: this binary holds one test and nothing else reads the variable.
    unsafe {
        std::env::set_var("HEW_PDF_FONT_DIR", &fonts);
    }
    let boxes = json!([{ "code": "pdf_text_not_drawn", "strings": ["\u{65e5}\u{672c}"] }]);
    assert_eq!(warnings(&dir), boxes, "no font yet");
    // A font that a second scan would find.
    std::fs::write(fonts.join("japanese.ttc"), JAPANESE_TTC).unwrap();
    assert_eq!(warnings(&dir), boxes, "the first answer is kept");
    let _ = std::fs::remove_dir_all(&dir);
}
