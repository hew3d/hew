//! The writer with Japanese fonts (docs/design/japanese-pdf-font.md D5 to
//! D9 and D18), written before the implementation: CFF as `CIDFontType0`,
//! CFF2 instanced to TrueType.

mod support;

use std::collections::BTreeMap;

use pdfwrite::{Face, FontRef, PdfError, shape_pieces};
use support::japanese::{self as jp, PROBE, build_lines};
use support::pdf::{Pdf, Type0Font, content_items, glyf_range, parse_cff};

fn parse(bytes: &[u8]) -> Pdf {
    Pdf::parse(bytes).expect("a readable PDF")
}

/// Lines with the Japanese fonts given (see `jp::fonts`).
fn draw(lines: &[(&str, bool)], regular: Vec<u8>, bold: Option<Vec<u8>>) -> Vec<u8> {
    let (fonts, blobs) = jp::fonts(regular, bold);
    build_lines(lines, &fonts, &blobs).expect("build")
}

/// Per text item: every (font, CID) shown.
fn codes(pdf: &Pdf) -> Vec<Vec<(Type0Font, u32)>> {
    let page = pdf.pages()[0].1;
    let fonts = pdf.font_resources(page);
    content_items(&pdf.page_content(page).unwrap())
        .iter()
        .map(|item| {
            item.shown
                .iter()
                .flat_map(|(res, bytes)| {
                    let f = fonts.get(res).unwrap_or_else(|| panic!("font {res}"));
                    bytes
                        .chunks(2)
                        .map(|p| (f.clone(), u32::from(u16::from_be_bytes([p[0], p[1]]))))
                })
                .collect()
        })
        .collect()
}

/// Each item's text as ToUnicode spells it.
fn extracted(pdf: &Pdf) -> Vec<String> {
    codes(pdf)
        .iter()
        .map(|item| {
            item.iter()
                .map(|(f, c)| {
                    f.to_unicode
                        .get(c)
                        .unwrap_or_else(|| panic!("CID {c} of {} has no text", f.base_font))
                        .as_str()
                })
                .collect()
        })
        .collect()
}

fn cid_of(f: &Type0Font, text: &str) -> u32 {
    *f.to_unicode
        .iter()
        .find(|(_, t)| t.as_str() == text)
        .unwrap_or_else(|| panic!("no CID copies as {text:?} in {}", f.base_font))
        .0
}

fn one_font(pdf: &Pdf) -> Type0Font {
    let mut fonts = pdf.type0_fonts().unwrap();
    assert_eq!(fonts.len(), 1);
    fonts.remove(0)
}

/// Object numbers run 1..=n, the xref table points at each, and `/Size` is
/// n + 1. Returns n.
fn check_xref(a: &[u8], pdf: &Pdf) -> usize {
    let n = pdf.objs.len();
    let numbers: Vec<usize> = pdf.objs.keys().map(|&k| k as usize).collect();
    assert_eq!(numbers, (1..=n).collect::<Vec<_>>(), "no gap in numbering");
    let tail = String::from_utf8_lossy(&a[a.len() - 64..]).into_owned();
    let at: usize = tail
        .rsplit("startxref\n")
        .next()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let table = String::from_utf8_lossy(&a[at..]).into_owned();
    let mut lines = table.lines().skip(1);
    assert_eq!(lines.next(), Some(format!("0 {}", n + 1).as_str()));
    lines.next();
    for (i, line) in lines.take(n).enumerate() {
        let off: usize = line[..10].parse().unwrap();
        assert!(
            a[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()),
            "object {}",
            i + 1
        );
    }
    assert!(table.contains(&format!("/Size {} ", n + 1)));
    n
}

// ------------------------------------------------------------------- CFF

#[test]
fn a_cff_font_is_cid_font_type_0() {
    let pdf = parse(&draw(&[(PROBE, false)], jp::cff(), None));
    let f = one_font(&pdf);
    assert_eq!(f.encoding, "Identity-H");
    assert_eq!(f.cid_subtype, "CIDFontType0");
    assert_eq!(f.font_file3_subtype.as_deref(), Some("CIDFontType0C"));
    assert!(f.font_file2.is_none(), "no FontFile2");
    assert!(!f.has_cid_to_gid_entry, "no CIDToGIDMap at all");
    assert_eq!(
        f.cid_system_info,
        Some(("Adobe".to_string(), "Identity".to_string(), 0))
    );
    assert_eq!(&f.base_font[6..7], "+");
    let cff = parse_cff(f.font_file3.as_deref().expect("FontFile3")).expect("a bare CFF table");
    assert!(cff.cid_keyed);
    assert_eq!(cff.charstrings.len(), cff.num_glyphs);
    let identity: Vec<u16> = (0..cff.num_glyphs as u16).collect();
    assert_eq!(cff.charset, identity, "each CID is its subset glyph id");
}

#[test]
fn a_cff_subset_holds_the_glyphs_used_and_cids_name_them() {
    let pdf = parse(&draw(&[("日本日", false)], jp::cff(), None));
    let items = codes(&pdf);
    let f = items[0][0].0.clone();
    let cff = parse_cff(f.font_file3.as_deref().expect("FontFile3")).unwrap();
    // .notdef and the two characters.
    assert_eq!(cff.num_glyphs, 3);
    let cids: Vec<u32> = items[0].iter().map(|(_, c)| *c).collect();
    assert_eq!(
        cids,
        [1, 2, 1],
        "CID = subset glyph id, in order of first use"
    );
}

#[test]
fn a_cff_width_array_holds_the_fonts_advances_by_cid() {
    let font = jp::cff();
    let s = "日 0123・（ひ）";
    let pdf = parse(&draw(&[(s, false)], font.clone(), None));
    let f = one_font(&pdf);
    for ch in s.chars() {
        let cid = cid_of(&f, &ch.to_string());
        assert_eq!(f.width(cid), f64::from(jp::advance(&font, ch)), "{ch:?}");
        assert!(f.widths.contains_key(&cid), "{ch:?} is in /W");
    }
}

#[test]
fn text_extracts_exactly_from_cff_fonts() {
    let lines = [
        (PROBE, false),
        ("日0123456789・", false),
        ("（日本）の図面 3", true),
    ];
    let pdf = parse(&draw(&lines, jp::ttc_face(0), Some(jp::ttc_face(1))));
    assert_eq!(extracted(&pdf), lines.map(|l| l.0.to_string()));
    let mut names: Vec<String> = pdf
        .type0_fonts()
        .unwrap()
        .iter()
        .map(|f| f.base_font[7..].to_string())
        .collect();
    names.sort();
    assert_eq!(names.len(), 2);
    assert_ne!(names[0], names[1]);
    assert!(
        !names.iter().any(|n| n.ends_with("-Bold-Bold")),
        "{names:?}"
    );
}

#[test]
fn builds_with_cff_are_deterministic_and_the_subset_is_small() {
    let a = draw(&[(PROBE, false)], jp::cff(), None);
    assert_eq!(a, draw(&[(PROBE, false)], jp::cff(), None));
    assert!(a.len() < 20_000, "{}", a.len());
}

#[test]
fn a_cff_font_takes_one_object_fewer_than_a_truetype_one() {
    // Seven fixed objects, one page and its content stream, then the font.
    for (what, font, font_objects) in [("CFF", jp::cff(), 5), ("CFF2", jp::cff2(), 6)] {
        let a = draw(&[("日本", false)], font, None);
        assert_eq!(check_xref(&a, &parse(&a)), 9 + font_objects, "{what}");
    }
}

#[test]
fn fonts_after_a_cff_one_are_numbered_without_a_gap() {
    let a = draw(
        &[("A 日", false), ("B 本", true), ("قائمة", false)],
        jp::ttc_face(0),
        Some(jp::ttc_face(1)),
    );
    let pdf = parse(&a);
    // Sans twice and Arabic once (6 each), Japanese twice (5 each).
    assert_eq!(check_xref(&a, &pdf), 9 + 3 * 6 + 2 * 5);
    let page = pdf.pages()[0].1;
    let fonts = pdf.font_resources(page);
    let by_resource: Vec<(&str, &str, u32)> = fonts
        .iter()
        .map(|(r, f)| (r.as_str(), f.cid_subtype.as_str(), f.obj))
        .collect();
    let names: Vec<(&str, &str)> = by_resource.iter().map(|f| (f.0, f.1)).collect();
    // Resources are listed by name, so F10 comes first.
    assert_eq!(
        names,
        [
            ("F10", "CIDFontType0"),
            ("F5", "CIDFontType2"),
            ("F6", "CIDFontType2"),
            ("F7", "CIDFontType2"),
            ("F9", "CIDFontType0"),
        ]
    );
    let obj = |name: &str| fonts[name].obj;
    assert!(obj("F5") < obj("F6") && obj("F6") < obj("F7"));
    assert!(obj("F7") < obj("F9") && obj("F9") < obj("F10"));
}

#[test]
fn unused_japanese_fonts_leave_an_existing_document_alone() {
    let lines = [("Zażółć ⅜", false), ("قائمة القطع", true)];
    let with = draw(&lines, jp::cff(), None);
    let blobs = jp::bundled();
    let (fonts, _) = jp::fonts(Vec::new(), None);
    let without = build_lines(&lines, &fonts[..4], &blobs).unwrap();
    assert_eq!(with, without);
}

#[test]
fn one_cff_glyph_with_two_texts_copies_as_the_first() {
    // '図' repointed to the glyph of '本': one glyph, two texts (D7).
    let font = jp::cff();
    let shared = jp::repoint(font.clone(), '図', jp::gid(&font, '本'));
    for (first, second) in [("本", "図"), ("図", "本")] {
        let pdf = parse(&draw(
            &[(first, false), (second, false)],
            shared.clone(),
            None,
        ));
        let items = codes(&pdf);
        assert_eq!(items[0][0].1, items[1][0].1, "one CID for one glyph");
        let f = &items[0][0].0;
        assert_eq!(f.to_unicode.len(), 1);
        assert_eq!(f.to_unicode[&items[0][0].1], first);
    }
}

#[test]
fn one_cff2_glyph_with_two_texts_keeps_a_cid_for_each() {
    let font = jp::cff2();
    let shared = jp::repoint(font.clone(), '図', jp::gid(&font, '本'));
    let pdf = parse(&draw(&[("本図", false)], shared, None));
    assert_eq!(extracted(&pdf), ["本図"]);
    let items = codes(&pdf);
    assert_ne!(items[0][0].1, items[0][1].1);
    let f = &items[0][0].0;
    assert_eq!(f.gid(items[0][0].1), f.gid(items[0][1].1));
}

// ------------------------------------------------------------------ CFF2

/// Both weights from one variable file: (regular, bold).
fn variable(lines: &[(&str, bool)], font: Vec<u8>) -> (Type0Font, Type0Font) {
    let pdf = parse(&draw(lines, font, None));
    let page = pdf.pages()[0].1;
    let fonts = pdf.font_resources(page);
    assert_eq!(fonts.len(), 2, "regular and bold");
    let mut it = fonts.into_values();
    let (a, b) = (it.next().unwrap(), it.next().unwrap());
    // F10 (bold) sorts before F9 (regular).
    (b, a)
}

/// The `glyf` entry that draws `text`.
fn outline_of(f: &Type0Font, text: &str) -> Vec<u8> {
    let file = f.font_file2.as_deref().expect("FontFile2");
    let gid = f.gid(cid_of(f, text)).expect("gid");
    let (a, b) = glyf_range(file, gid).expect("glyf entry");
    file[a..b].to_vec()
}

#[test]
fn a_cff2_font_is_written_as_truetype() {
    let (regular, bold) = variable(&[("日本", false), ("日本", true)], jp::cff2());
    for f in [&regular, &bold] {
        assert_eq!(f.cid_subtype, "CIDFontType2");
        assert!(f.font_file3.is_none());
        let file = f.font_file2.as_deref().expect("FontFile2");
        assert_eq!(&file[..4], &[0, 1, 0, 0]);
        assert!(f.cid_to_gid.is_some());
    }
}

#[test]
fn cff2_regular_and_bold_differ() {
    let (regular, bold) = variable(&[("日本", false), ("日本", true)], jp::cff2());
    assert_ne!(outline_of(&regular, "日"), outline_of(&bold, "日"));
}

#[test]
fn cff2_widths_are_the_instances_advances() {
    // The static faces of the same release are the instances at 400 and 700.
    // The default instance (100) has narrower digits (521).
    let s = " 0123456789日";
    let (regular, bold) = variable(&[(s, false), (s, true)], jp::cff2());
    for (f, reference) in [(&regular, jp::ttc_face(0)), (&bold, jp::ttc_face(1))] {
        for ch in s.chars() {
            let want = f64::from(jp::advance(&reference, ch));
            let got = f.width(cid_of(f, &ch.to_string()));
            assert!((got - want).abs() <= 1.0, "{ch:?}: /W {got}, want {want}");
        }
    }
}

#[test]
fn cff2_layout_uses_the_instances_advances() {
    let owned_font = jp::cff2();
    let (fonts, blobs) = jp::fonts(owned_font, None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    for (bold, face) in [(false, 0), (true, 1)] {
        let pieces = shape_pieces("日0", bold, &fonts, &refs).expect("fonts load");
        assert_eq!(pieces[0].face, "japanese");
        let reference = jp::ttc_face(face);
        let want =
            i32::from(jp::advance(&reference, '日')) + i32::from(jp::advance(&reference, '0'));
        let got: i32 = pieces.iter().flat_map(|p| p.advances.iter()).sum();
        assert!((got - want).abs() <= 2, "bold {bold}: {got} want {want}");
    }
}

#[test]
fn a_bold_instance_of_one_file_gets_a_bold_suffix() {
    let (regular, bold) = variable(&[("日", false), ("日", true)], jp::cff2());
    assert_eq!(
        bold.base_font[7..],
        format!("{}-Bold", &regular.base_font[7..])
    );
    assert_ne!(regular.base_font[..7], bold.base_font[..7], "subset tags");
}

#[test]
fn cff2_instances_are_clamped_to_the_axis() {
    // With the axis ending at 400, bold (700) clamps to where regular is.
    let mut font = jp::cff2();
    let fvar = jp::table_offset(&font, b"fvar");
    let axis = fvar + usize::from(u16::from_be_bytes([font[fvar + 4], font[fvar + 5]]));
    font[axis + 12..axis + 16].copy_from_slice(&(400u32 << 16).to_be_bytes());
    let (regular, bold) = variable(&[("日0", false), ("日0", true)], font);
    assert_eq!(outline_of(&regular, "日"), outline_of(&bold, "日"));
    assert_eq!(
        regular.width(cid_of(&regular, "0")),
        bold.width(cid_of(&bold, "0"))
    );
}

/// `/FontBBox`, `/Ascent` and `/Descent` of every descriptor.
fn descriptors(pdf: &Pdf) -> Vec<(Vec<i64>, i64, i64)> {
    pdf.objs
        .values()
        .filter_map(|o| o.val.as_dict())
        .filter(|d| d.contains_key("FontBBox"))
        .map(|d| {
            let n = |k: &str| d[k].as_f64().unwrap().round() as i64;
            let bbox = d["FontBBox"].as_array().unwrap();
            (
                bbox.iter()
                    .map(|v| v.as_f64().unwrap().round() as i64)
                    .collect(),
                n("Ascent"),
                n("Descent"),
            )
        })
        .collect()
}

#[test]
fn a_variable_faces_descriptors_are_the_default_instances() {
    let pdf = parse(&draw(&[("日", false), ("日", true)], jp::cff2(), None));
    let want = (vec![18, -120, 971, 880], 1160, -288);
    assert_eq!(descriptors(&pdf), vec![want.clone(), want]);
}

// -------------------------------------------------------------- bad fonts

#[test]
fn a_font_with_no_outlines_the_writer_reads_is_bad() {
    for (font, tag) in [(jp::cff(), b"CFF "), (jp::cff2(), b"CFF2")] {
        // The unchanged font builds, so the error below is for the table.
        draw(&[("日", false)], font.clone(), None);
        let (fonts, blobs) = jp::fonts(jp::rename_table(font, tag, b"XXXX"), None);
        assert_eq!(
            build_lines(&[("日", false)], &fonts, &blobs),
            Err(PdfError::BadFont(4))
        );
    }
}

#[test]
fn the_bad_font_message_does_not_say_truetype() {
    let s = PdfError::BadFont(4).to_string();
    assert!(s.contains("not a usable font"), "{s}");
}

#[test]
fn damaged_japanese_fonts_are_errors_not_panics() {
    for font in [jp::cff(), jp::cff2()] {
        draw(&[(PROBE, false), (PROBE, true)], font.clone(), None);
        let mut variants = Vec::new();
        for cut in (0..font.len()).step_by(211) {
            variants.push(font[..cut].to_vec());
        }
        for tag in [b"CFF ", b"CFF2", b"fvar", b"hmtx", b"cmap", b"HVAR"] {
            if !font.windows(4).take(400).any(|w| w == tag) {
                continue;
            }
            for fill in [0x00, 0xAB, 0xFF] {
                let mut f = font.clone();
                let at = jp::table_offset(&f, tag);
                let end = (at + 600).min(f.len());
                f[at..end].fill(fill);
                variants.push(f);
            }
        }
        for bad in variants {
            let (fonts, blobs) = jp::fonts(bad, None);
            match build_lines(&[(PROBE, false), (PROBE, true)], &fonts, &blobs) {
                Ok(bytes) => {
                    parse(&bytes);
                }
                Err(PdfError::BadFont(4)) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
    }
}

#[test]
fn a_missing_japanese_bold_prints_bold_in_regular() {
    let mut blobs = jp::bundled();
    blobs.push(jp::cff());
    let fonts = [
        FontRef {
            face: Face::Sans,
            bold: false,
            blob: 0,
        },
        FontRef {
            face: Face::Japanese,
            bold: false,
            blob: 4,
        },
    ];
    let pdf = parse(&build_lines(&[("日", true), ("日", false)], &fonts, &blobs).unwrap());
    let items = codes(&pdf);
    assert_eq!(items[0][0].0.obj, items[1][0].0.obj);
    assert_eq!(one_font(&pdf).cid_subtype, "CIDFontType0");
}

#[test]
fn many_strings_keep_one_cid_per_glyph() {
    let mut seen: BTreeMap<u32, String> = BTreeMap::new();
    let lines = [("日本語の図面", false), ("図面の日本語", false)];
    let pdf = parse(&draw(&lines, jp::cff(), None));
    for (f, cid) in codes(&pdf).into_iter().flatten() {
        let t = f.to_unicode[&cid].clone();
        assert_eq!(*seen.entry(cid).or_insert(t.clone()), t);
    }
    assert_eq!(seen.len(), 6);
}

// ------------------------------------- the East Asian set (D3, amended)

/// Full-width punctuation in Sans context, as Japanese labels write it.
const MIXED: [&str; 8] = [
    "A（日本）",
    "A、日本",
    "A・日",
    "日本（A）",
    "日本A（日）",
    "M6（ひらがな）",
    "（A）日",
    "A（B）",
];

fn uncovered(lines: &[(&str, bool)], fonts: Vec<FontRef>, blobs: &[Vec<u8>]) -> Vec<String> {
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    pdfwrite::plan(&jp::page_spec(lines, fonts), &refs)
        .uncovered
        .into_iter()
        .map(|u| u.text)
        .collect()
}

/// `lines` are all covered, extract exactly, and draw no box.
fn covered_and_exact(lines: &[&str], font: Vec<u8>) {
    for bold in [false, true] {
        let lines: Vec<(&str, bool)> = lines.iter().map(|&s| (s, bold)).collect();
        let (fonts, blobs) = jp::fonts(font.clone(), None);
        assert_eq!(uncovered(&lines, fonts, &blobs), Vec::<String>::new());
        let pdf = parse(&draw(&lines, font.clone(), None));
        let want: Vec<&str> = lines.iter().map(|l| l.0).collect();
        assert_eq!(extracted(&pdf), want, "bold {bold}");
        for (f, cid) in codes(&pdf).into_iter().flatten() {
            assert_ne!(f.gid(cid), Some(0), "a box in {}", f.base_font);
        }
    }
}

#[test]
fn full_width_punctuation_after_latin_is_drawn_and_extracts_exactly() {
    covered_and_exact(&MIXED, jp::cff());
}

#[test]
fn enclosed_and_squared_characters_alone_are_drawn_and_extract_exactly() {
    let font = jp::alias(jp::cff(), &[('①', '語'), ('㎜', '図')]);
    covered_and_exact(&["①", "㎜", "A ① 5㎜"], font);
}

#[test]
fn full_width_brackets_with_no_japanese_font_are_uncovered_as_before() {
    let (mut fonts, blobs) = jp::fonts(jp::cff(), None);
    fonts.retain(|f| f.face != Face::Japanese);
    assert_eq!(uncovered(&[("A（B）", false)], fonts, &blobs), ["A（B）"]);
}

#[test]
fn a_full_width_bracket_after_arabic_is_covered_and_keeps_its_place() {
    let (fonts, blobs) = jp::fonts(jp::cff(), None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    assert_eq!(
        uncovered(&[("سلام（", false)], fonts.clone(), &blobs),
        Vec::<String>::new()
    );
    let pieces = shape_pieces("سلام（", false, &fonts, &refs).expect("fonts load");
    let faces: Vec<&str> = pieces.iter().map(|p| p.face).collect();
    // Where the ASCII bracket goes: after the word, and facing as typed.
    let ascii = shape_pieces("سلام(", false, &fonts, &refs).expect("fonts load");
    let ascii: Vec<(&str, bool)> = ascii.iter().map(|p| (p.text.as_str(), p.rtl)).collect();
    assert_eq!(ascii, [("سلام", true), ("(", false)]);
    assert_eq!(faces, ["arabic", "japanese"]);
    assert_eq!(pieces[1].text, "（");
    assert!(!pieces[1].rtl);
    assert_eq!(pieces[1].gids, [jp::gid(&jp::cff(), '（')]);
}

// ---------------------------------------- output that draws today (D3)

/// The page's bytes hashed, with the four bundled fonts and, when
/// `japanese`, the CFF fixture as well.
fn hash(lines: &[(&str, bool)], japanese: bool) -> String {
    let (mut fonts, blobs) = jp::fonts(jp::cff(), None);
    fonts.retain(|f| japanese || f.face != Face::Japanese);
    support::sha256::sha256_hex(&build_lines(lines, &fonts, &blobs).expect("build"))
}

const LATIN_AND_ARABIC: [(&str, bool); 6] = [
    ("Table Leg \u{2013} \u{dc}bersicht", false),
    ("Ω Жук → ≤ ✓ ✂ é 12", false),
    ("Table Leg 12", true),
    ("تحقق 12 (A)", false),
    ("A سلام ✓", false),
    ("سلام", true),
];

/// East Asian characters where no Japanese font is loaded: boxes.
const NO_FONT: [(&str, bool); 3] = [("A（B） ① ㎜ 、", false), ("سلام（", false), ("（", true)];

/// Japanese strings that draw without the amendment.
const JAPANESE_TODAY: [(&str, bool); 5] = [
    (PROBE, false),
    (PROBE, true),
    ("（日本）の図面・3", false),
    ("Part 日本語 12", false),
    ("تحقق 日本", false),
];

/// Made by building these pages on main (3b7c4714).
const LATIN_AND_ARABIC_ON_MAIN: &str =
    "f854905f9c13362ae75c4356c0848313eb07c2c3c4e386fc3c87777d5fac6703";
const NO_FONT_ON_MAIN: &str = "2e9252fcefff4b6017676a8d666e2c73d33723ab58a1fd56ffcfc78604f707aa";
/// Made before the amendment (1678f250): main has no Japanese face.
const JAPANESE_BEFORE: &str = "c5700e560d8092e235792aaad9bb9b240b0b97669f2ab8cb8af84ac175efd89b";

#[test]
fn latin_and_arabic_without_the_set_give_the_bytes_of_main() {
    for japanese in [false, true] {
        assert_eq!(
            hash(&LATIN_AND_ARABIC, japanese),
            LATIN_AND_ARABIC_ON_MAIN,
            "japanese font loaded: {japanese}"
        );
    }
}

#[test]
fn east_asian_characters_with_no_japanese_font_give_the_bytes_of_main() {
    assert_eq!(hash(&NO_FONT, false), NO_FONT_ON_MAIN);
}

#[test]
fn japanese_text_that_drew_before_gives_the_same_bytes() {
    assert_eq!(hash(&JAPANESE_TODAY, true), JAPANESE_BEFORE);
}

// ------------------------------------------------------- follow-up fixes

/// The CFF fixture with a second CFF table: GPOS renamed `CFF2`. The writer
/// takes it for CFF2 and the subsetter returns an `OTTO` file, which is no
/// `FontFile2`.
#[test]
fn a_font_with_both_cff_and_cff2_is_bad() {
    let both = jp::rename_table(jp::cff(), b"GPOS", b"CFF2");
    let (fonts, blobs) = jp::fonts(both, None);
    assert_eq!(
        build_lines(&[("日", false)], &fonts, &blobs),
        Err(PdfError::BadFont(4))
    );
}

/// The one Japanese font of a page whose lines are all `bold`, with only the
/// `FontRef`s of the weights given.
fn only_weights(font: Vec<u8>, bold: bool, weights: &[bool]) -> Type0Font {
    let (mut fonts, blobs) = jp::fonts(font, None);
    fonts.retain(|f| f.face != Face::Japanese || weights.contains(&f.bold));
    one_font(&parse(
        &build_lines(&[("日", bold)], &fonts, &blobs).expect("build"),
    ))
}

#[test]
fn the_bold_instance_of_a_wght_face_is_named_bold_when_drawn_alone() {
    let regular = only_weights(jp::cff2(), false, &[false]);
    let want = format!("{}-Bold", &regular.base_font[7..]);
    assert!(!regular.base_font.ends_with("-Bold"));
    // Both weights passed, as the app does; then the bold one only, as
    // hew-cli does.
    for weights in [&[false, true][..], &[true]] {
        let bold = only_weights(jp::cff2(), true, weights);
        assert_eq!(bold.base_font[7..], want, "FontRefs {weights:?}");
    }
}

#[test]
fn a_static_font_passed_as_bold_alone_keeps_its_name() {
    let font = only_weights(jp::ttc_face(1), true, &[true]);
    assert!(
        !font.base_font.ends_with("-Bold-Bold"),
        "{}",
        font.base_font
    );
    let other = only_weights(jp::ttc_face(1), false, &[false]);
    assert_eq!(font.base_font[7..], other.base_font[7..]);
}

#[test]
fn a_bold_wght_face_without_a_name_table_gets_one_bold_suffix() {
    // Bold drawn alone from a CFF2 file that has no `name` table.
    let font = jp::rename_table(jp::cff2(), b"name", b"XXXX");
    let f = only_weights(font, true, &[true]);
    assert!(f.base_font.ends_with("-Bold"), "{}", f.base_font);
    assert_eq!(f.base_font.matches("-Bold").count(), 1, "{}", f.base_font);
}
