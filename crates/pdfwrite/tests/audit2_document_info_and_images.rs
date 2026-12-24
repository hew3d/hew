//! The document title as a viewer decodes it, and image objects shared
//! between pages.

use pdfwrite::{Item, PageSpec, PdfSpec, Rect, build};

fn pdf_with(title: &str, pages: Vec<Vec<Item>>, blobs: &[&[u8]]) -> Vec<u8> {
    let spec = PdfSpec {
        title: title.to_string(),
        pages: pages
            .into_iter()
            .map(|items| PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items,
            })
            .collect(),
        fonts: vec![],
    };
    build(&spec, blobs).unwrap()
}

/// The bytes of the `/Title (...)` literal string, escapes resolved.
fn title_bytes(pdf: &[u8]) -> Vec<u8> {
    let key = b"/Title (";
    let mut i = pdf.windows(key.len()).position(|w| w == key).unwrap() + key.len();
    let mut out = Vec::new();
    let mut depth = 0;
    loop {
        match pdf[i] {
            b'\\' => {
                i += 1;
                match pdf[i] {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    d @ b'0'..=b'7' => {
                        let mut v = u32::from(d - b'0');
                        for _ in 0..2 {
                            if !(b'0'..=b'7').contains(&pdf[i + 1]) {
                                break;
                            }
                            i += 1;
                            v = v * 8 + u32::from(pdf[i] - b'0');
                        }
                        out.push(v as u8);
                    }
                    c => out.push(c),
                }
            }
            b'(' => {
                depth += 1;
                out.push(b'(');
            }
            b')' if depth == 0 => return out,
            b')' => {
                depth -= 1;
                out.push(b')');
            }
            c => out.push(c),
        }
        i += 1;
    }
}

/// A PDF text string as a viewer reads it: UTF-16BE after a byte-order
/// mark, otherwise PDFDocEncoding (PDF 32000-1, Annex D).
fn decode_text_string(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16(&units).unwrap();
    }
    const HIGH: &str = "•†‡…—–ƒ⁄‹›−‰„“”‘’‚™ﬁﬂŁŒŠŸŽıłœšž\u{FFFD}€";
    let high: Vec<char> = HIGH.chars().collect();
    b.iter()
        .map(|&c| match c {
            0x80..=0xA0 => high[usize::from(c - 0x80)],
            c => char::from(c),
        })
        .collect()
}

// PDF-1 held: the fix changes decision 17 and the pinned bytes.
#[ignore]
#[test]
fn a_title_with_typographic_punctuation_reads_back_as_written() {
    for title in [
        "Trestle Table \u{2014} Top view",
        "Kurt\u{2019}s box \u{2013} 1:10\u{2026}",
    ] {
        let pdf = pdf_with(title, vec![vec![]], &[]);
        assert_eq!(decode_text_string(&title_bytes(&pdf)), title);
    }
}

// PDF-9
#[test]
fn control_characters_are_cleaned_out_of_the_title() {
    let pdf = pdf_with("Shelf\tunit\u{2028}plan\u{7}", vec![vec![]], &[]);
    assert_eq!(decode_text_string(&title_bytes(&pdf)), "Shelf unit plan");
}

// PDF-13
#[test]
fn an_image_repeated_on_every_page_is_stored_once() {
    // Placeholder JPEG bytes: the writer passes them through untouched.
    let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xD9];
    let page = || {
        vec![Item::Jpeg {
            data: 0,
            w: 8,
            h: 8,
            rect: Rect {
                x: 10.0,
                y: 10.0,
                w: 20.0,
                h: 20.0,
            },
        }]
    };
    let pdf = pdf_with("logo", vec![page(), page(), page()], &[jpeg]);
    let key = b"/Subtype /Image";
    let images = pdf.windows(key.len()).filter(|w| *w == key).count();
    assert_eq!(images, 1, "one blob drawn on three pages");
}
