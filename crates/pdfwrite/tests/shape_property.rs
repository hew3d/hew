//! Property test for embedded text (work package F6 of
//! docs/design/pdf-fonts.md): random strings over an alphabet of Arabic
//! letters, marks and digits, Latin, Polish, fractions, ligature triggers,
//! bidi marks and CJK (which no embedded face covers) go through both faces
//! at both weights, rotated and not. Whatever the text, `build` succeeds and
//! the CID and ToUnicode invariants of `cid_specs.rs` hold at the level a
//! random string allows: no oracle row exists for it, so the exact per-glyph
//! rules stay in that file and this one checks the structure and that every
//! character of the input is findable in some ToUnicode map.
//!
//! Deterministic: a fixed-seed generator (no new crate). `HEW_PDF_PROPERTY_CASES`
//! sets the case count (default 200); `HEW_PDF_PROPERTY_SEED` the first seed.
//! The nightly fuzz workflow runs it with a large count.

mod support;

use std::collections::BTreeSet;

use pdfwrite::{Align, Face, FontRef, Item, PageSpec, PdfSpec, build};
use support::pdf::Pdf;

fn pdf_font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/assets/pdf-fonts")
}

/// SplitMix64: small, fixed, good enough for test input.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn alphabet() -> Vec<char> {
    let mut a: Vec<char> = Vec::new();
    a.extend('\u{0627}'..='\u{064A}'); // Arabic letters
    a.extend('\u{064B}'..='\u{0652}'); // harakat, shadda
    a.extend('\u{0660}'..='\u{0669}'); // Arabic-Indic digits
    a.extend(['\u{0644}', '\u{0627}', '\u{0644}', '\u{0623}']); // lam-alef bias
    a.extend('a'..='z');
    a.extend('A'..='Z');
    a.extend('0'..='9');
    a.extend("ąćęłńóśźżĄĆĘŁŃÓŚŹŻüöäßÉ".chars());
    a.extend("⅜½¼⅝".chars());
    a.extend("fiffifl".chars()); // ligature triggers
    a.extend(" .,:;-/()×".chars());
    a.extend(['\u{200E}', '\u{200F}', '\u{202B}', '\u{202C}', '\u{061C}']); // bidi marks
    a.extend("日本語图纸한".chars()); // no embedded face covers these
    a
}

fn random_string(rng: &mut Rng, alpha: &[char]) -> String {
    let n = 1 + rng.below(24);
    let mut s = String::new();
    // Runs of one script make real joining and bidi cases more often than
    // a uniform draw over the whole alphabet would.
    while s.chars().count() < n {
        let run = 1 + rng.below(6);
        let lo = rng.below(alpha.len());
        for k in 0..run {
            let c = if rng.below(4) == 0 {
                alpha[rng.below(alpha.len())]
            } else {
                alpha[(lo + k) % alpha.len()]
            };
            s.push(c);
        }
    }
    s
}

fn is_ignorable(c: char) -> bool {
    matches!(c, '\u{034F}' | '\u{061C}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

fn item(y: f64, text: &str, bold: bool, rotate: f64, align: Align) -> Item {
    Item::Text {
        x: 100.0,
        y,
        size_mm: 3.0,
        bold,
        text: text.to_string(),
        gray: 0.0,
        align,
        rotate_deg: rotate,
        builtin: false,
    }
}

#[test]
fn random_strings_build_and_keep_the_cid_invariants() {
    let owned: Vec<Vec<u8>> = [
        "noto-sans/NotoSans-Regular.ttf",
        "noto-sans/NotoSans-Bold.ttf",
        "noto-sans-arabic/NotoSansArabic-Regular.ttf",
        "noto-sans-arabic/NotoSansArabic-Bold.ttf",
    ]
    .iter()
    .map(|r| std::fs::read(pdf_font_dir().join(r)).unwrap())
    .collect();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let fonts = vec![
        FontRef {
            face: Face::Sans,
            bold: false,
            blob: 0,
        },
        FontRef {
            face: Face::Sans,
            bold: true,
            blob: 1,
        },
        FontRef {
            face: Face::Arabic,
            bold: false,
            blob: 2,
        },
        FontRef {
            face: Face::Arabic,
            bold: true,
            blob: 3,
        },
    ];
    let cases: u64 = std::env::var("HEW_PDF_PROPERTY_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let first: u64 = std::env::var("HEW_PDF_PROPERTY_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x4845_5750_4446);
    let alpha = alphabet();

    for case in 0..cases {
        let seed = first.wrapping_add(case);
        let mut rng = Rng(seed);
        let strings: Vec<String> = (0..1 + rng.below(6))
            .map(|_| random_string(&mut rng, &alpha))
            .collect();
        let items: Vec<Item> = strings
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let align = [Align::Left, Align::Center, Align::Right][rng.below(3)];
                let rotate = [0.0, 90.0, 37.5][rng.below(3)];
                item(20.0 + i as f64 * 8.0, s, rng.below(2) == 1, rotate, align)
            })
            .collect();
        let spec = PdfSpec {
            title: format!("property {seed}"),
            pages: vec![PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items,
            }],
            fonts: fonts.clone(),
        };
        let ctx = format!(
            "seed {seed} (HEW_PDF_PROPERTY_SEED={seed} HEW_PDF_PROPERTY_CASES=1) strings {strings:?}"
        );
        let bytes = build(&spec, &blobs).unwrap_or_else(|e| panic!("{ctx}: build failed: {e:?}"));
        assert_eq!(
            bytes,
            build(&spec, &blobs).unwrap(),
            "{ctx}: not deterministic"
        );
        let pdf = Pdf::parse(&bytes).unwrap_or_else(|e| panic!("{ctx}: unreadable: {e}"));
        let type0 = pdf
            .type0_fonts()
            .unwrap_or_else(|e| panic!("{ctx}: fonts: {e}"));

        let mut mapped: BTreeSet<char> = BTreeSet::new();
        for f in &type0 {
            let map = f
                .cid_to_gid
                .as_ref()
                .unwrap_or_else(|| panic!("{ctx}: {} has no /CIDToGIDMap stream", f.base_font));
            assert!(!f.cid_to_gid_identity, "{ctx}: identity map");
            assert_eq!(map.first(), Some(&0), "{ctx}: CID 0 is not glyph 0");
            assert!(map.len() <= 65_536, "{ctx}: more than 65536 CIDs");
            assert!(
                !f.to_unicode.contains_key(&0),
                "{ctx}: CID 0 has a ToUnicode entry"
            );
            for (&cid, text) in &f.to_unicode {
                assert!(
                    (cid as usize) < map.len(),
                    "{ctx}: ToUnicode CID {cid} past the map"
                );
                assert!(
                    !text.is_empty(),
                    "{ctx}: empty ToUnicode text for CID {cid}"
                );
                mapped.extend(text.chars());
            }
            for &cid in f.widths.keys() {
                assert!(
                    (cid as usize) < map.len(),
                    "{ctx}: /W CID {cid} past the map"
                );
            }
            let subset = f.font_file2.as_deref().unwrap_or(&[]);
            assert!(
                subset.starts_with(&[0, 1, 0, 0]),
                "{ctx}: font program is not TrueType"
            );
            // every mapped subset glyph exists in the subset: maxp numGlyphs
            let n_glyphs = maxp_glyphs(subset);
            for (cid, &g) in map.iter().enumerate() {
                assert!(
                    (g as usize) < n_glyphs,
                    "{ctx}: CID {cid} -> glyph {g} of {n_glyphs}"
                );
            }
        }
        // Every character of every string is findable in a ToUnicode text.
        for s in &strings {
            for c in s
                .chars()
                .filter(|&c| !is_ignorable(c) && !c.is_whitespace())
            {
                assert!(
                    mapped.contains(&c),
                    "{ctx}: {c:?} (U+{:04X}) is in no ToUnicode text",
                    c as u32
                );
            }
        }
    }
}

fn maxp_glyphs(font: &[u8]) -> usize {
    let u16at = |o: usize| u16::from_be_bytes([font[o], font[o + 1]]) as usize;
    let u32at =
        |o: usize| u32::from_be_bytes([font[o], font[o + 1], font[o + 2], font[o + 3]]) as usize;
    let rec = (0..u16at(4))
        .map(|i| 12 + i * 16)
        .find(|&r| &font[r..r + 4] == b"maxp")
        .expect("maxp table");
    u16at(u32at(rec + 8) + 4)
}
