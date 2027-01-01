//! PDFium (Chrome's PDF engine) text extraction of embedded Arabic text.
//!
//! Defect D1 of the pdf-fonts playtest: for a text item with Noto Sans
//! Arabic, PDFium returns raw CID numbers as control characters (U+0001,
//! U+000E, ...), splits words with spaces and line breaks, reorders the
//! pieces, and cannot find the string by search, while poppler's
//! `pdftotext` reads the same file correctly. Cause (see the diagnosis
//! report): the writer shows the zero-advance mark glyphs (dots, hamza,
//! vowel signs) as text characters, jumped out and back with `TJ`
//! adjustments and a text rise. They have no ToUnicode entry, so PDFium
//! prints their CIDs, and they sit out of sequence in the line, which
//! breaks PDFium's word and line grouping.
//!
//! The oracle: write the strings through the real writer, extract the page
//! with pypdfium2, and require every source string back with the same
//! letters in the same order (spaces, line breaks, bidi controls and the
//! other control characters U+0001 to U+001F ignored), no control
//! character inside the text, and a working PDFium text search.
//!
//! Needs Python with pypdfium2: `$HEW_PDFIUM_PYTHON` names the interpreter
//! (default `python3`). Without it the tests print a notice and pass, and
//! with `HEW_REQUIRE_PDF_ORACLE=1` they panic instead.
//!
//! `pdfium_mixed_date_has_every_piece` is separate and does not assert order:
//! the writer lays a mixed Arabic and digit string out in a left-to-right
//! paragraph (`Level::ltr()` in `embed.rs`), the same as the preview, and
//! PDFium reads the visual line right to left. Design answers 4 accept that
//! for this effort (a separate change would fix direction everywhere). What
//! stays required is that no control character leaks and that the day, the
//! month and the year are each found by search.

mod support;

use std::process::Command;

use pdfwrite::{Align, Face, FontRef, Item, PageSpec, PdfSpec, build};

fn pdf_font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/assets/pdf-fonts")
}

const SCRIPT: &str = r#"
import sys
import pypdfium2 as p
d = p.PdfDocument(sys.argv[1])
tp = d[0].get_textpage()
print(tp.get_text_range().encode("utf-8").hex())
for s in sys.argv[2:]:
    r = tp.search(s)
    n = 0
    while r.get_next():
        n += 1
    print(n)
"#;

fn build_pdf(strings: &[&str]) -> Vec<u8> {
    let files = [
        "noto-sans/NotoSans-Regular.ttf",
        "noto-sans/NotoSans-Bold.ttf",
        "noto-sans-arabic/NotoSansArabic-Regular.ttf",
        "noto-sans-arabic/NotoSansArabic-Bold.ttf",
    ];
    let owned: Vec<Vec<u8>> = files
        .iter()
        .map(|f| std::fs::read(pdf_font_dir().join(f)).unwrap())
        .collect();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let fonts = (0..4)
        .map(|i| FontRef {
            face: if i < 2 { Face::Sans } else { Face::Arabic },
            bold: i % 2 == 1,
            blob: i,
        })
        .collect();
    let items = strings
        .iter()
        .enumerate()
        .map(|(i, s)| Item::Text {
            x: 30.0,
            y: 40.0 + 30.0 * i as f64,
            size_mm: 8.0,
            bold: false,
            text: (*s).into(),
            gray: 0.0,
            align: Align::Left,
            rotate_deg: 0.0,
            builtin: false,
        })
        .collect();
    let spec = PdfSpec {
        title: "pdfium".into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items,
        }],
        fonts,
    };
    build(&spec, &blobs).expect("build")
}

/// (text, search counts per string), or `None` when the oracle is absent.
fn pdfium_extract(test: &str, pdf: &[u8], strings: &[&str]) -> Option<(String, Vec<usize>)> {
    let py = std::env::var("HEW_PDFIUM_PYTHON").unwrap_or_else(|_| "python3".into());
    // (Beside the running test program: `env!("CARGO_TARGET_TMPDIR")` would name
    // another worktree's folder when the build folder was cloned.)
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap();
    let pdf_path = dir.join(format!("{test}-{}.pdf", std::process::id()));
    std::fs::write(&pdf_path, pdf).unwrap();
    let out = Command::new(&py)
        .arg("-I")
        .arg("-c")
        .arg(SCRIPT)
        .arg(&pdf_path)
        .args(strings)
        .output();
    let _ = std::fs::remove_file(&pdf_path);
    let out = match out {
        Ok(o) if o.status.success() => o,
        other => {
            let msg = format!(
                "{test}: pypdfium2 not usable through `{py}` ({other:?}); set HEW_PDFIUM_PYTHON"
            );
            if std::env::var("HEW_REQUIRE_PDF_ORACLE").as_deref() == Ok("1") {
                panic!("HEW_REQUIRE_PDF_ORACLE=1 but {msg}");
            }
            eprintln!("SKIPPED: {msg}");
            return None;
        }
    };
    let s = String::from_utf8(out.stdout).unwrap();
    let mut lines = s.lines();
    let hex = lines.next().unwrap_or("");
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    let text = String::from_utf8(bytes).unwrap();
    let counts = lines.map(|l| l.trim().parse().unwrap()).collect();
    Some((text, counts))
}

/// Letters only: drops spaces, bidi marks and control characters.
fn letters(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !('\u{1}'..='\u{1f}').contains(c)
                && !matches!(*c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}')
        })
        .collect()
}

fn check(test: &str, strings: &[&str]) {
    let pdf = build_pdf(strings);
    let Some((text, counts)) = pdfium_extract(test, &pdf, strings) else {
        return;
    };
    let mut problems = Vec::new();
    // No raw glyph or CID numbers anywhere in the text.
    let stray: Vec<String> = text
        .chars()
        .filter(|c| ('\u{1}'..='\u{1f}').contains(c) && !matches!(*c, '\r' | '\n' | '\t'))
        .map(|c| format!("U+{:04X}", c as u32))
        .collect();
    if !stray.is_empty() {
        problems.push(format!("control characters in the text: {stray:?}"));
    }
    // Each source string comes back whole, in order, as one line.
    let lines: Vec<String> = text.split(['\r', '\n']).map(letters).collect();
    for (i, s) in strings.iter().enumerate() {
        let want = letters(s);
        if !lines.contains(&want) {
            problems.push(format!(
                "no extracted line has the letters of {s:?} in order"
            ));
        }
        if counts.get(i).copied().unwrap_or(0) == 0 {
            problems.push(format!("PDFium search for {s:?} finds nothing"));
        }
    }
    assert!(
        problems.is_empty(),
        "PDFium extraction {text:?}\n{}",
        problems.join("\n")
    );
}

#[test]
fn pdfium_arabic_names_extract_in_order_and_are_searchable() {
    check("pdfium_names", &["تحقق", "قائمة القطع", "صفحة 1 من 2"]);
}

#[test]
fn pdfium_mixed_date_has_every_piece() {
    // The order the pieces come out in is not asserted (design answers 4,
    // decision 12): the layout is the preview's.
    let pieces = ["7", "ديسمبر", "2026"];
    let pdf = build_pdf(&["7 ديسمبر 2026"]);
    let Some((text, counts)) = pdfium_extract("pdfium_date", &pdf, &pieces) else {
        return;
    };
    let mut problems = Vec::new();
    let stray: Vec<String> = text
        .chars()
        .filter(|c| ('\u{1}'..='\u{1f}').contains(c) && !matches!(*c, '\r' | '\n' | '\t'))
        .map(|c| format!("U+{:04X}", c as u32))
        .collect();
    if !stray.is_empty() {
        problems.push(format!("control characters in the text: {stray:?}"));
    }
    for (i, p) in pieces.iter().enumerate() {
        if counts.get(i).copied().unwrap_or(0) == 0 {
            problems.push(format!("PDFium search for {p:?} finds nothing"));
        }
    }
    assert!(
        problems.is_empty(),
        "PDFium extraction {text:?}\n{}",
        problems.join("\n")
    );
}

/// Japanese from the CFF and CFF2 fixtures: PDFium returns each line exactly,
/// and finds it by search (docs/design/japanese-pdf-font.md D6, D9).
fn check_japanese(test: &str, regular: Vec<u8>, bold: Option<Vec<u8>>) {
    let strings = [support::japanese::PROBE, "（日本）の図面・3", "0123456789"];
    let lines = [(strings[0], false), (strings[1], true), (strings[2], false)];
    let (fonts, blobs) = support::japanese::fonts(regular, bold);
    let pdf = support::japanese::build_lines(&lines, &fonts, &blobs).expect("build");
    let Some((text, counts)) = pdfium_extract(test, &pdf, &strings) else {
        return;
    };
    let got: Vec<&str> = text.split(['\r', '\n']).filter(|l| !l.is_empty()).collect();
    assert_eq!(got, strings, "PDFium extraction {text:?}");
    assert!(counts.iter().all(|&c| c > 0), "search counts {counts:?}");
}

#[test]
fn pdfium_japanese_from_static_cff_is_exact() {
    use support::japanese::ttc_face;
    check_japanese("pdfium_cff", ttc_face(0), Some(ttc_face(1)));
}

#[test]
fn pdfium_japanese_from_cff2_is_exact() {
    check_japanese("pdfium_cff2", support::japanese::cff2(), None);
}
