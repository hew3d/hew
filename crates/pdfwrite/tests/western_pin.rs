//! Work package F0 of docs/design/pdf-fonts.md: pins today's output.
//!
//! A plain Western document (a title with a dash, Helvetica text, the Symbol and
//! ZapfDingbats stand-ins, paths, rectangles, an RGB image) must keep
//! producing exactly the bytes the writer produced on main before embedded
//! fonts. Decision 10: with no fonts, the output is byte for byte what it
//! is today. If this fails after a change that is meant to leave Western
//! documents alone, the change is wrong; if the writer is meant to change,
//! the design session says so first.

mod support;

use pdfwrite::{Align, Item, PageSpec, PdfSpec, Rect, build};
use support::{pdf::Pdf, sha256::sha256_hex};

fn text(x: f64, y: f64, size_mm: f64, bold: bool, s: &str, align: Align, rotate_deg: f64) -> Item {
    Item::Text {
        x,
        y,
        size_mm,
        bold,
        text: s.to_string(),
        gray: 0.0,
        align,
        rotate_deg,
        builtin: false,
    }
}

/// The sample, built only through pdfwrite's public API.
pub fn western_sample() -> (PdfSpec, Vec<Vec<u8>>) {
    let rgb: Vec<u8> = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
    let page1 = PageSpec {
        w_mm: 210.0,
        h_mm: 297.0,
        items: vec![
            text(
                20.0,
                30.0,
                6.0,
                true,
                "Tabelle – Übersicht €",
                Align::Left,
                0.0,
            ),
            text(
                190.0,
                30.0,
                4.0,
                false,
                "Müller ½ Zoll • naïve",
                Align::Right,
                0.0,
            ),
            text(
                105.0,
                45.0,
                4.0,
                false,
                "Table Leg A12 → B3",
                Align::Center,
                0.0,
            ),
            text(
                20.0,
                60.0,
                3.5,
                false,
                "✂ trim here ≤ 3/8″ ≈ 1′",
                Align::Left,
                0.0,
            ),
            text(12.0, 100.0, 3.0, true, "Rotated Façade", Align::Left, 90.0),
            text(30.0, 80.0, 4.0, true, "HEW", Align::Left, 0.0),
            Item::Path {
                segs: vec![[20.0, 90.0, 190.0, 90.0], [20.0, 95.0, 190.0, 95.0]],
                width_mm: 0.25,
                dash: Some(vec![2.0, 1.0]),
                gray: 0.3,
                clip: None,
            },
            Item::Rect {
                rect: Rect {
                    x: 20.0,
                    y: 110.0,
                    w: 80.0,
                    h: 40.0,
                },
                stroke_mm: Some(0.35),
                fill_gray: Some(0.9),
                gray: 0.0,
            },
            Item::Rgb {
                data: 0,
                w: 2,
                h: 2,
                rect: Rect {
                    x: 110.0,
                    y: 110.0,
                    w: 30.0,
                    h: 30.0,
                },
            },
        ],
    };
    let page2 = PageSpec {
        w_mm: 297.0,
        h_mm: 210.0,
        items: vec![text(
            10.0,
            20.0,
            5.0,
            false,
            "Seite 2 – Größe (ÄÖÜ äöü ß)",
            Align::Left,
            0.0,
        )],
    };
    (
        PdfSpec {
            title: "Tabelle – Übersicht €".into(),
            pages: vec![page1, page2],
            fonts: Vec::new(),
        },
        vec![rgb],
    )
}

fn sample_bytes() -> Vec<u8> {
    let (spec, blobs) = western_sample();
    let refs: Vec<&[u8]> = blobs.iter().map(|b| b.as_slice()).collect();
    build(&spec, &refs).expect("build")
}

/// SHA-256 of the sample. Only its `/Title` (and the offsets after it) differs
/// from the writer before embedded fonts: it is UTF-16BE, not WinAnsi.
const PINNED: &str = "c6ff0a2d989373b51acff374fc1cdf17da46e97ff6b4290f07b60dc27bcbf010";

#[test]
fn western_sample_bytes_are_pinned() {
    let bytes = sample_bytes();
    assert_eq!(
        sha256_hex(&bytes),
        PINNED,
        "the Western writer's bytes changed"
    );
    assert_eq!(bytes, sample_bytes(), "output is not deterministic");
}

#[test]
fn western_sample_has_a_utf16_title_and_only_builtin_fonts() {
    let bytes = sample_bytes();
    // "Tabelle – Übersicht €" as UTF-16BE after its byte-order mark: the dash
    // and the euro sign have other codes in the encoding a viewer reads a
    // one-byte title in. Bytes that are not printable ASCII are octal escapes.
    let mut want = b"/Title (\\376\\377".to_vec();
    for u in "Tabelle – Übersicht €".encode_utf16() {
        for b in u.to_be_bytes() {
            match b {
                b' '..=b'~' => want.push(b),
                _ => want.extend(format!("\\{b:03o}").bytes()),
            }
        }
    }
    want.push(b')');
    assert!(
        bytes.windows(want.len()).any(|w| w == want),
        "title is not UTF-16BE bytes"
    );
    let pdf = Pdf::parse(&bytes).expect("parse");
    assert!(
        pdf.type0_fonts().unwrap().is_empty(),
        "no embedded font on a Western page"
    );
    let mut names = pdf.simple_font_names();
    names.sort();
    assert_eq!(
        names,
        ["Helvetica", "Helvetica-Bold", "Symbol", "ZapfDingbats"]
    );
    assert_eq!(pdf.pages().len(), 2);
}
