//! Work package F5 of docs/design/pdf-fonts.md: `hew.print.pdf` headless.
//!
//! The headless writer embeds the four Noto files and follows decision 24:
//! a plain Western document is byte for byte what it was before embedded
//! fonts, text that needs a font is drawn in embedded mode, and a string no
//! font can draw is drawn as boxes and named in `warnings` (decision 25).
//! Both result shapes (`path` and `pdf_base64`) are checked, the CLI's
//! one-shot path prints one stderr line, and the MCP and attached callers
//! see the same field.
//!
//! The PDF reader and the hash are F0's test support in `pdfwrite`, shared
//! here by path so the original is never copied or edited.
//!
//! Japanese text (docs/design/japanese-pdf-font.md D15, D16) is drawn from an
//! installed font. Every test whose text could reach the Japanese face runs
//! `hew-cli` with `HEW_PDF_FONT_DIR` set to a scratch directory, so the answer
//! does not depend on the fonts of the machine.

#[path = "common/broken_font.rs"]
mod broken_font;
#[path = "../../pdfwrite/tests/support/pdf.rs"]
#[allow(dead_code)]
mod pdf;
#[path = "../../pdfwrite/tests/support/sha256.rs"]
#[allow(dead_code)]
mod sha256;

use broken_font::{break_glyph, ttc_face};
use pdf::{Pdf, Type0Font};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// SHA-256 of the plain document below, built by `hew-cli` on main before
/// embedded fonts (`ed26d8b7`).
const PLAIN_PINNED: &str = "2da496497f1673c14ea01396a643abcac1a55f27d4d5960c9ee60b977e141fd5";

fn base64_decode(s: &str) -> Vec<u8> {
    fn val(c: u8) -> u32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|&b| b != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4 + 3);
    for chunk in bytes.chunks(4) {
        let n = chunk.iter().fold(0u32, |acc, &c| (acc << 6) | val(c));
        let n = n << (6 * (4 - chunk.len()));
        let produced = match chunk.len() {
            2 => 1,
            3 => 2,
            _ => 3,
        };
        for i in 0..produced {
            out.push(((n >> (16 - 8 * i)) & 0xFF) as u8);
        }
    }
    out
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-printfonts-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("scratch dir creates");
    dir
}

fn cube_commands() -> Value {
    json!({ "commands": [
        { "method": "hew.sketch.draw_rect", "as": "rect", "params": {
            "plane": { "ground": true },
            "corner_a": [0.0, 0.0, 0.0], "corner_b": [0.1, 0.1, 0.0] } },
        { "method": "hew.solid.extrude", "params": {
            "region": { "$ref": "rect#/region_id" }, "distance": 0.1 } },
    ] })
}

fn script_for(print_params: Value) -> Value {
    json!([
        { "jsonrpc": "2.0", "id": 1, "method": "hew.meta.hello", "params": { "protocol": 1 } },
        { "jsonrpc": "2.0", "id": 2, "method": "hew.doc.new", "params": {} },
        { "jsonrpc": "2.0", "id": 3, "method": "hew.doc.transact", "params": cube_commands() },
        { "jsonrpc": "2.0", "id": 4, "method": "hew.print.pdf", "params": print_params },
    ])
}

/// The result object of one `hew.print.pdf` run through the script runner.
fn run_print(dir: &Path, print_params: Value) -> Value {
    let script_path = dir.join("script.json");
    std::fs::write(
        &script_path,
        serde_json::to_vec(&script_for(print_params)).unwrap(),
    )
    .unwrap();
    let outcome = hew_cli::run::run_script(&script_path, None, None);
    let r = &outcome.responses[3];
    assert!(r.get("error").is_none(), "print refused: {r}");
    r["result"].clone()
}

/// Print with both result shapes; asserts they agree and returns the bytes
/// and the (path-shape) result.
fn print_both(tag: &str, params: Value) -> (Vec<u8>, Value) {
    let dir = scratch_dir(tag);
    let inline = run_print(&dir, params.clone());
    assert!(inline.get("path").is_none(), "{inline}");
    let inline_bytes = base64_decode(inline["pdf_base64"].as_str().expect("inline bytes"));

    let pdf_path = dir.join("out.pdf");
    let mut with_path = params;
    with_path["path"] = json!(pdf_path);
    let written = run_print(&dir, with_path);
    assert!(written.get("pdf_base64").is_none(), "{written}");
    let file_bytes = std::fs::read(&pdf_path).expect("the PDF was written");
    assert_eq!(inline_bytes, file_bytes, "the two shapes differ");
    assert_eq!(
        inline.get("warnings"),
        written.get("warnings"),
        "the shapes disagree on warnings"
    );
    let _ = std::fs::remove_dir_all(&dir);
    (file_bytes, written)
}

fn plain_params() -> Value {
    json!({ "view": "top", "paper": "a4", "title": "Table Leg \u{2013} \u{dc}bersicht" })
}

fn type0(bytes: &[u8]) -> Vec<Type0Font> {
    Pdf::parse(bytes)
        .expect("parse")
        .type0_fonts()
        .expect("type0 fonts")
}

#[test]
fn plain_document_is_byte_identical_to_main() {
    let (bytes, result) = print_both("plain", plain_params());
    assert_eq!(
        sha256::sha256_hex(&bytes),
        PLAIN_PINNED,
        "plain Western output changed"
    );
    assert!(result.get("warnings").is_none(), "{result}");
    assert!(type0(&bytes).is_empty(), "no embedded font on plain text");
    let pdf = Pdf::parse(&bytes).unwrap();
    let mut names = pdf.simple_font_names();
    names.sort();
    assert!(
        names
            .iter()
            .all(|n| n.starts_with("Helvetica") || n == "Symbol" || n == "ZapfDingbats"),
        "{names:?}"
    );
}

#[test]
fn arabic_title_embeds_a_font_and_has_no_warnings() {
    let title = "\u{062a}\u{062d}\u{0642}\u{0642}"; // تحقق
    let mut params = plain_params();
    params["title"] = json!(title);
    params["title_block"] = json!(true);
    let (bytes, result) = print_both("arabic", params);
    assert!(result.get("warnings").is_none(), "{result}");
    let fonts = type0(&bytes);
    assert!(!fonts.is_empty(), "an Arabic title needs a Type0 font");
    assert!(
        fonts.iter().all(|f| f.encoding == "Identity-H"),
        "{:?}",
        fonts.iter().map(|f| &f.encoding).collect::<Vec<_>>()
    );
    let mapped: String = fonts
        .iter()
        .flat_map(|f| f.to_unicode.values().cloned())
        .collect();
    for ch in title.chars() {
        assert!(mapped.contains(ch), "ToUnicode lacks U+{:04X}", ch as u32);
    }
    // The Arabic face is one of them, and no glyph of the title is a box:
    // every CID whose text is an Arabic letter draws a real glyph.
    for f in &fonts {
        for (&cid, text) in &f.to_unicode {
            if text.chars().any(|c| title.contains(c)) {
                assert_ne!(f.gid(cid), Some(0), "U+ {text:?} is drawn as a box");
            }
        }
    }
}

/// The fixture collection (two CFF faces, weights 400 and 700, reporting a
/// candidate family of every OS).
const JAPANESE_TTC: &[u8] =
    include_bytes!("../../pdfwrite/tests/fixtures/japanese/noto-sans-jp-cff.ttc");

/// A font directory holding `files`, and nothing else.
fn font_dir(tag: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = scratch_dir(tag);
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    dir
}

/// One `hew-cli dispatch hew.print.pdf` with a title block titled `title` and
/// only `fonts` to search for Japanese: the PDF, the result and stderr. The
/// run must succeed.
fn print_japanese(fonts: &Path, title: &str) -> (Vec<u8>, Value, String) {
    let dir = scratch_dir("japanese");
    let file = make_hew_file(&dir);
    let pdf_path = dir.join("out.pdf");
    let mut params = plain_params();
    params["title"] = json!(title);
    params["title_block"] = json!(true);
    params["path"] = json!(pdf_path);
    let (stdout, stderr) = dispatch_stderr(fonts, &file, &params);
    let reply: Value = serde_json::from_str(&stdout).expect("one JSON reply");
    let bytes = std::fs::read(&pdf_path).expect("the PDF was written");
    let _ = std::fs::remove_dir_all(&dir);
    (bytes, reply["result"].clone(), stderr)
}

/// Every character of `text` is extractable and draws a real glyph from a CFF
/// font.
fn assert_real_cff_text(bytes: &[u8], text: &str) {
    let fonts = type0(bytes);
    for ch in text.chars().filter(|c| !c.is_ascii()) {
        let want = ch.to_string();
        let found: Vec<(&Type0Font, u32)> = fonts
            .iter()
            .flat_map(|f| {
                f.to_unicode
                    .iter()
                    .filter(|(_, t)| **t == want)
                    .map(move |(&c, _)| (f, c))
            })
            .collect();
        assert!(!found.is_empty(), "no CID has ToUnicode {ch:?}");
        for (f, cid) in found {
            assert_eq!(f.cid_subtype, "CIDFontType0", "{ch:?}");
            assert_ne!(f.gid(cid), Some(0), "{ch:?} is drawn as a box");
        }
    }
}

/// The Japanese text of the PDF is boxes on glyph 0, from no installed font,
/// and the warning names the string.
fn assert_boxes_and_warning(bytes: &[u8], result: &Value, title: &str) {
    assert_eq!(
        result["warnings"],
        json!([{ "code": "pdf_text_not_drawn", "strings": [title] }]),
        "{result}"
    );
    let fonts = type0(bytes);
    assert!(
        fonts.iter().all(|f| f.cid_subtype != "CIDFontType0"),
        "an installed font was embedded"
    );
    for ch in title.chars().filter(|c| !c.is_ascii()) {
        let want = ch.to_string();
        let cids: Vec<(&Type0Font, u32)> = fonts
            .iter()
            .flat_map(|f| {
                f.to_unicode
                    .iter()
                    .filter(|(_, t)| **t == want)
                    .map(move |(&c, _)| (f, c))
            })
            .collect();
        assert!(!cids.is_empty(), "no CID has ToUnicode {ch:?}");
        for (f, cid) in cids {
            assert_eq!(f.gid(cid), Some(0), "{ch:?} is not on glyph 0");
            assert_ne!(cid, 0, "CID 0 carries no text");
        }
    }
}

#[test]
fn a_japanese_title_is_real_text_from_the_installed_font() {
    let fonts = font_dir("fixture", &[("japanese.ttc", JAPANESE_TTC)]);
    let title = "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{56f3}\u{9762} 12"; // 日本語の図面
    let (bytes, result, stderr) = print_japanese(&fonts, title);
    assert!(result.get("warnings").is_none(), "{result}");
    assert_eq!(stderr, "");
    assert_real_cff_text(&bytes, title);
    let _ = std::fs::remove_dir_all(&fonts);
}

#[test]
fn a_japanese_title_with_no_japanese_font_warns_and_draws_boxes() {
    let fonts = font_dir("empty", &[]);
    let title = "\u{65e5}\u{672c}\u{8a9e}"; // 日本語
    let (bytes, result, stderr) = print_japanese(&fonts, title);
    assert_boxes_and_warning(&bytes, &result, title);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{stderr:?}");
    assert!(lines[0].contains("pdf_text_not_drawn"), "{stderr:?}");
    assert!(lines[0].contains(title), "{stderr:?}");
    assert!(!lines[0].contains("bundled"), "{stderr:?}");
    let _ = std::fs::remove_dir_all(&fonts);
}

#[test]
fn a_character_the_installed_font_lacks_is_boxes_and_named() {
    let fonts = font_dir("lacks", &[("japanese.ttc", JAPANESE_TTC)]);
    let title = "\u{56fe}\u{7eb8}"; // 图纸, not in the fixture
    let (bytes, result, _) = print_japanese(&fonts, title);
    assert_eq!(
        result["warnings"],
        json!([{ "code": "pdf_text_not_drawn", "strings": [title] }]),
        "{result}"
    );
    assert!(!type0(&bytes).is_empty());
    let _ = std::fs::remove_dir_all(&fonts);
}

/// D15: a font that passes the probe and then fails the build costs only the
/// Japanese text. The font's digit 1 has a broken outline; the probe has no
/// digit, and a digit after kanji is drawn from the Japanese face.
#[test]
fn a_japanese_font_that_fails_the_build_costs_only_the_japanese_text() {
    let mut face = ttc_face(JAPANESE_TTC, 0);
    break_glyph(&mut face, '1');
    let fonts = font_dir("broken", &[("japanese.otf", &face)]);

    // The font is chosen and used when the broken glyph is not asked for.
    let good = "\u{56f3}\u{9762}2"; // 図面2
    let (bytes, result, _) = print_japanese(&fonts, good);
    assert!(result.get("warnings").is_none(), "{result}");
    assert_real_cff_text(&bytes, good);

    let bad = "\u{56f3}\u{9762}1"; // 図面1
    let (bytes, result, stderr) = print_japanese(&fonts, bad);
    assert_boxes_and_warning(&bytes, &result, bad);
    assert!(stderr.contains("pdf_text_not_drawn"), "{stderr:?}");
    let _ = std::fs::remove_dir_all(&fonts);
}

#[test]
fn a_title_hidden_by_the_title_block_cannot_warn() {
    // Only the drawn name can warn, and only with the title block on.
    let mut params = plain_params();
    params["title"] = json!("\u{56fe}\u{7eb8}");
    params["title_block"] = json!(false);
    let (_, result) = print_both("han-no-block", params);
    assert!(result.get("warnings").is_none(), "{result}");
}

// ---------------------------------------------------------------- stderr

fn make_hew_file(dir: &Path) -> PathBuf {
    let script_path = dir.join("make.json");
    let out = dir.join("doc.hew");
    let script = json!([
        { "jsonrpc": "2.0", "id": 1, "method": "hew.meta.hello", "params": { "protocol": 1 } },
        { "jsonrpc": "2.0", "id": 2, "method": "hew.doc.new", "params": {} },
        { "jsonrpc": "2.0", "id": 3, "method": "hew.doc.transact", "params": cube_commands() },
    ]);
    std::fs::write(&script_path, serde_json::to_vec(&script).unwrap()).unwrap();
    let outcome = hew_cli::run::run_script(&script_path, Some(&out), None);
    assert_eq!(outcome.exit_code, 0);
    out
}

fn dispatch_stderr(fonts: &Path, file: &Path, params: &Value) -> (String, String) {
    let out = std::process::Command::new(
        std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
    )
    .arg("dispatch")
    .arg("hew.print.pdf")
    .arg(params.to_string())
    .arg("--file")
    .arg(file)
    .env("HEW_PDF_FONT_DIR", fonts)
    .output()
    .expect("hew-cli runs");
    assert!(out.status.success(), "{out:?}");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn one_shot_dispatch_prints_one_stderr_line_for_a_warning() {
    let dir = scratch_dir("stderr");
    let file = make_hew_file(&dir);
    let fonts = font_dir("stderr-fonts", &[]);
    let mut params = plain_params();
    params["title"] = json!("\u{56fe}\u{7eb8}");
    params["path"] = json!(dir.join("han.pdf"));
    let (stdout, stderr) = dispatch_stderr(&fonts, &file, &params);
    assert!(stdout.contains("pdf_text_not_drawn"), "{stdout}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{stderr:?}");
    assert!(lines[0].contains("\u{56fe}\u{7eb8}"), "{stderr:?}");

    // Nothing to say: nothing on stderr.
    let mut quiet = plain_params();
    quiet["path"] = json!(dir.join("plain.pdf"));
    let (stdout, stderr) = dispatch_stderr(&fonts, &file, &quiet);
    assert!(!stdout.contains("warnings"), "{stdout}");
    assert_eq!(stderr, "", "plain output is silent");

    let mut arabic = plain_params();
    arabic["title"] = json!("\u{062a}\u{062d}\u{0642}\u{0642}");
    arabic["path"] = json!(dir.join("ar.pdf"));
    let (_, stderr) = dispatch_stderr(&fonts, &file, &arabic);
    assert_eq!(stderr, "", "a drawable title is silent");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&fonts);
}
