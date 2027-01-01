//! Executable specs for `step_for` and its neighbors, written before any
//! implementation (docs/design/pdf-fonts.md decisions 6 to 9).
//!
//! Contract the specs assume (all exported from the crate root):
//!
//! ```text
//! pub enum Face { Sans, Arabic, Japanese }             // Debug, Clone, Copy, PartialEq
//! pub enum Step { Face(Face), Symbol, Dingbats, Ignored, Uncovered }  // Debug, Clone, Copy, PartialEq
//! pub struct FontRef { pub face: Face, pub bold: bool, pub blob: usize }
//! pub fn step_for(ch: char, context_face: Face, fonts: &[FontRef], blobs: &[&[u8]]) -> Step
//! pub fn builtin_encodable(ch: char) -> bool
//! pub fn string_needs_font(text: &str) -> bool
//! pub fn resolve_context_faces(text: &str) -> Vec<Face>   // one per char, logical order
//! ```
//!
//! `fonts[i].blob` indexes `blobs`; a face "is in `fonts`" when some
//! `FontRef` names it. "Has the glyph" is a cmap lookup in that face's
//! font bytes. The real bundled Noto files are used throughout; a premise
//! test checks the coverage facts the other specs lean on.

use pdfwrite::{
    Face, FontRef, Step, builtin_encodable, resolve_context_faces, step_for, string_needs_font,
};

fn pdf_font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/assets/pdf-fonts")
}

fn read(rel: &str) -> Vec<u8> {
    std::fs::read(pdf_font_dir().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Blob order: 0 sans regular, 1 sans bold, 2 arabic regular, 3 arabic bold.
fn blobs_owned() -> Vec<Vec<u8>> {
    vec![
        read("noto-sans/NotoSans-Regular.ttf"),
        read("noto-sans/NotoSans-Bold.ttf"),
        read("noto-sans-arabic/NotoSansArabic-Regular.ttf"),
        read("noto-sans-arabic/NotoSansArabic-Bold.ttf"),
    ]
}

fn fr(face: Face, bold: bool, blob: usize) -> FontRef {
    FontRef { face, bold, blob }
}

fn all_fonts() -> Vec<FontRef> {
    vec![
        fr(Face::Sans, false, 0),
        fr(Face::Sans, true, 1),
        fr(Face::Arabic, false, 2),
        fr(Face::Arabic, true, 3),
    ]
}

/// Run `f` with the four blobs borrowed as the slice `step_for` takes.
fn with_blobs<R>(f: impl FnOnce(&[&[u8]]) -> R) -> R {
    let owned = blobs_owned();
    let refs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    f(&refs)
}

fn step(ch: char, ctx: Face, fonts: &[FontRef]) -> Step {
    with_blobs(|b| step_for(ch, ctx, fonts, b))
}

fn full(ch: char, ctx: Face) -> Step {
    step(ch, ctx, &all_fonts())
}

// A minimal cmap reader (formats 4 and 12), only to state premises.
fn u16be(b: &[u8], o: usize) -> usize {
    u16::from_be_bytes([b[o], b[o + 1]]) as usize
}
fn u32be(b: &[u8], o: usize) -> usize {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
}
fn has_glyph(font: &[u8], ch: char) -> bool {
    let c = ch as usize;
    let n = u16be(font, 4);
    let mut cmap = None;
    for i in 0..n {
        let r = 12 + i * 16;
        if &font[r..r + 4] == b"cmap" {
            cmap = Some(u32be(font, r + 8));
        }
    }
    let cm = cmap.expect("cmap table");
    let subs = u16be(font, cm + 2);
    let mut best: Option<usize> = None;
    for i in 0..subs {
        let r = cm + 4 + i * 8;
        let (pid, eid) = (u16be(font, r), u16be(font, r + 2));
        let off = cm + u32be(font, r + 4);
        let fmt = u16be(font, off);
        if (pid == 3 && eid == 10 && fmt == 12) || (best.is_none() && fmt == 4 && pid == 3) {
            best = Some(off);
        }
    }
    let off = best.expect("usable cmap subtable");
    match u16be(font, off) {
        12 => {
            let groups = u32be(font, off + 12);
            (0..groups).any(|g| {
                let p = off + 16 + g * 12;
                (u32be(font, p)..=u32be(font, p + 4)).contains(&c)
            })
        }
        _ => {
            if c > 0xFFFF {
                return false;
            }
            let segx2 = u16be(font, off + 6);
            let seg = segx2 / 2;
            let ends = off + 14;
            let starts = ends + segx2 + 2;
            let deltas = starts + segx2;
            let ranges = deltas + segx2;
            (0..seg).any(|s| {
                let (e, st) = (u16be(font, ends + 2 * s), u16be(font, starts + 2 * s));
                if c < st || c > e {
                    return false;
                }
                let ro = u16be(font, ranges + 2 * s);
                if ro == 0 {
                    return (c + u16be(font, deltas + 2 * s)) & 0xFFFF != 0;
                }
                let p = ranges + 2 * s + ro + 2 * (c - st);
                u16be(font, p) != 0
            })
        }
    }
}

// ---------------------------------------------------------------------
// Premises: the coverage facts the specs below rely on.
// ---------------------------------------------------------------------

#[test]
fn premise_bundled_font_coverage() {
    let b = blobs_owned();
    for (i, blob) in b.iter().enumerate() {
        let sans = i < 2;
        for (ch, in_sans, in_arabic) in [
            ('A', true, false),
            ('П', true, false),
            ('α', true, false),
            ('⅜', true, false),
            ('½', true, false),
            ('−', true, false),
            ('′', true, false),
            ('″', true, false),
            ('(', true, false),
            ('\u{0301}', true, false),
            ('3', true, true),
            (' ', true, true),
            ('ا', false, true),
            ('\u{0660}', false, true),
            ('\u{064E}', false, true),
            ('\u{0651}', false, true),
            ('→', false, false),
            ('≈', false, false),
            ('✂', false, false),
            ('✓', false, false),
            ('日', false, false),
            ('\u{A7CE}', false, false),
            ('\u{1EE00}', false, false),
        ] {
            let want = if sans { in_sans } else { in_arabic };
            assert_eq!(has_glyph(blob, ch), want, "blob {i} U+{:04X}", ch as u32);
        }
    }
}

// ---------------------------------------------------------------------
// Decision 6, bullet 1: default-ignorable characters are Ignored.
// ---------------------------------------------------------------------

const IGNORABLE: [char; 7] = [
    '\u{200E}', '\u{200F}', '\u{061C}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}',
];

#[test]
fn rule1_ignorables_are_ignored_with_all_fonts() {
    for ch in IGNORABLE {
        for ctx in [Face::Sans, Face::Arabic, Face::Japanese] {
            assert_eq!(full(ch, ctx), Step::Ignored, "U+{:04X} {ctx:?}", ch as u32);
        }
    }
}

#[test]
fn rule1_ignorables_are_ignored_even_with_no_fonts() {
    for ch in IGNORABLE {
        assert_eq!(
            step(ch, Face::Sans, &[]),
            Step::Ignored,
            "U+{:04X}",
            ch as u32
        );
    }
}

#[test]
fn rule1_ignorable_wins_even_when_a_face_has_the_glyph() {
    // Both bundled faces carry U+200E, U+200F, U+200B, U+200D and U+FEFF
    // (premise-checked below); the rule still says Ignored, not Face.
    let b = blobs_owned();
    for ch in ['\u{200E}', '\u{200F}', '\u{200B}', '\u{200D}', '\u{FEFF}'] {
        assert!(has_glyph(&b[0], ch) && has_glyph(&b[2], ch));
        assert_eq!(full(ch, Face::Arabic), Step::Ignored);
    }
}

#[test]
fn rule1_the_ignorable_list_is_exact() {
    // Neighbors of the listed ranges are not ignorable.
    assert_ne!(full('\u{200A}', Face::Sans), Step::Ignored); // hair space
    assert_ne!(full('\u{2010}', Face::Sans), Step::Ignored); // hyphen
    assert_ne!(full('\u{00A0}', Face::Sans), Step::Ignored); // no-break space
    assert_ne!(full('\u{200A}', Face::Arabic), Step::Ignored);
}

// ---------------------------------------------------------------------
// Decision 6, bullet 2: a script the table maps to a face, face in
// `fonts`, face has the glyph: that face (the context is not consulted).
// ---------------------------------------------------------------------

#[test]
fn rule2_latin_greek_cyrillic_draw_from_sans() {
    for ch in ['A', 'z', 'ü', 'Ł', 'İ', 'ı', 'П', 'ж', 'α', 'Ω'] {
        assert_eq!(full(ch, Face::Sans), Step::Face(Face::Sans), "{ch}");
    }
}

#[test]
fn rule2_script_beats_context() {
    // Latin, Greek and Cyrillic inside an Arabic context still use sans.
    for ch in ['B', 'П', 'α'] {
        assert_eq!(full(ch, Face::Arabic), Step::Face(Face::Sans), "{ch}");
    }
}

#[test]
fn rule2_arabic_letters_draw_from_arabic_in_any_context() {
    for ch in ['ا', 'ق', 'ك', 'ی', '\u{06A9}'] {
        for ctx in [Face::Sans, Face::Arabic, Face::Japanese] {
            assert_eq!(full(ch, ctx), Step::Face(Face::Arabic), "{ch} {ctx:?}");
        }
    }
}

#[test]
fn rule2_needs_the_face_to_be_in_fonts() {
    let sans_only = [fr(Face::Sans, false, 0), fr(Face::Sans, true, 1)];
    let arabic_only = [fr(Face::Arabic, false, 2), fr(Face::Arabic, true, 3)];
    assert_eq!(step('ا', Face::Arabic, &sans_only), Step::Uncovered);
    assert_eq!(step('A', Face::Sans, &arabic_only), Step::Uncovered);
    assert_eq!(step('A', Face::Sans, &[]), Step::Uncovered);
    assert_eq!(step('ا', Face::Arabic, &[]), Step::Uncovered);
    // With the face present they resolve.
    assert_eq!(step('A', Face::Sans, &sans_only), Step::Face(Face::Sans));
    assert_eq!(
        step('ا', Face::Arabic, &arabic_only),
        Step::Face(Face::Arabic)
    );
}

#[test]
fn rule2_a_single_weight_of_the_face_is_enough() {
    let regular_only = [fr(Face::Sans, false, 0), fr(Face::Arabic, false, 2)];
    assert_eq!(step('A', Face::Sans, &regular_only), Step::Face(Face::Sans));
    assert_eq!(
        step('ا', Face::Sans, &regular_only),
        Step::Face(Face::Arabic)
    );
}

#[test]
fn rule2_needs_the_glyph_in_the_face() {
    // Latin and Arabic characters the bundled fonts lack: no fallback to
    // the other face, no Symbol or Dingbats: Uncovered.
    for ctx in [Face::Sans, Face::Arabic, Face::Japanese] {
        assert_eq!(
            full('\u{A7CE}', ctx),
            Step::Uncovered,
            "latin lacking {ctx:?}"
        );
        assert_eq!(
            full('\u{1EE00}', ctx),
            Step::Uncovered,
            "arabic lacking {ctx:?}"
        );
    }
}

// ---------------------------------------------------------------------
// Decision 6, bullet 3: a Common or Inherited character: context_face if
// it has the glyph, else sans if it has the glyph.
// ---------------------------------------------------------------------

#[test]
fn rule3_common_uses_context_face_when_it_has_the_glyph() {
    // ASCII digits and space are in both faces.
    for ch in ['3', ' '] {
        assert_eq!(full(ch, Face::Arabic), Step::Face(Face::Arabic), "{ch:?}");
        assert_eq!(full(ch, Face::Sans), Step::Face(Face::Sans), "{ch:?}");
    }
}

#[test]
fn rule3_common_falls_to_sans_when_context_face_lacks_it() {
    for ch in ['(', '/', '·', '½', '⅜', '€', '–', '−'] {
        assert_eq!(full(ch, Face::Arabic), Step::Face(Face::Sans), "{ch}");
        assert_eq!(full(ch, Face::Sans), Step::Face(Face::Sans), "{ch}");
    }
}

#[test]
fn rule3_common_arabic_only_glyphs_need_arabic_context() {
    // U+061F (Arabic question mark), U+0640 (tatweel) and U+060C (Arabic
    // comma) are Common and live only in the Arabic face.
    for ch in ['\u{061F}', '\u{0640}', '\u{060C}'] {
        assert_eq!(
            full(ch, Face::Arabic),
            Step::Face(Face::Arabic),
            "U+{:04X}",
            ch as u32
        );
        assert_eq!(full(ch, Face::Sans), Step::Uncovered, "U+{:04X}", ch as u32);
    }
}

#[test]
fn rule3_inherited_marks_follow_the_same_rule() {
    // Arabic harakat and shadda are Inherited and only in the Arabic face.
    for ch in ['\u{064E}', '\u{0651}'] {
        assert_eq!(full(ch, Face::Arabic), Step::Face(Face::Arabic));
        assert_eq!(full(ch, Face::Sans), Step::Uncovered);
    }
    // A Latin-style combining mark: sans has it; Arabic does not, so an
    // Arabic context falls back to sans.
    assert_eq!(full('\u{0301}', Face::Sans), Step::Face(Face::Sans));
    assert_eq!(full('\u{0301}', Face::Arabic), Step::Face(Face::Sans));
}

#[test]
fn rule3_requires_faces_in_fonts() {
    let sans_only = [fr(Face::Sans, false, 0)];
    let arabic_only = [fr(Face::Arabic, false, 2)];
    // Context face not in fonts, sans is: sans.
    assert_eq!(step('3', Face::Arabic, &sans_only), Step::Face(Face::Sans));
    // Neither the context face (sans) nor sans is in fonts.
    assert_eq!(step('3', Face::Sans, &arabic_only), Step::Uncovered);
    assert_eq!(step('3', Face::Sans, &[]), Step::Uncovered);
    // Context Arabic, only Arabic loaded: Arabic has '3'.
    assert_eq!(
        step('3', Face::Arabic, &arabic_only),
        Step::Face(Face::Arabic)
    );
}

#[test]
fn rule3_sans_beats_symbol_when_sans_has_the_glyph() {
    // Symbol would also encode the prime and double prime, but the sans
    // face has them and the sans rule comes first.
    for ch in ['′', '″'] {
        assert_eq!(full(ch, Face::Sans), Step::Face(Face::Sans), "{ch}");
    }
}

// ---------------------------------------------------------------------
// Decision 6, bullet 4: else Symbol if today's table encodes it, else
// ZapfDingbats likewise.
// ---------------------------------------------------------------------

#[test]
fn rule4_symbol_for_arrows_and_math_sans_lacks() {
    for ch in ['←', '↑', '→', '↓', '≈', '≤', '≥'] {
        for ctx in [Face::Sans, Face::Arabic, Face::Japanese] {
            assert_eq!(full(ch, ctx), Step::Symbol, "{ch} {ctx:?}");
        }
    }
}

#[test]
fn rule4_dingbats_for_scissors() {
    for ch in ['✂', '✁', '✃', '✄'] {
        for ctx in [Face::Sans, Face::Arabic, Face::Japanese] {
            assert_eq!(full(ch, ctx), Step::Dingbats, "{ch} {ctx:?}");
        }
    }
}

#[test]
fn rule4_symbol_and_dingbats_work_with_no_fonts() {
    assert_eq!(step('→', Face::Sans, &[]), Step::Symbol);
    assert_eq!(step('✂', Face::Sans, &[]), Step::Dingbats);
}

// ---------------------------------------------------------------------
// Decision 6, bullet 5: else Uncovered.
// ---------------------------------------------------------------------

#[test]
fn rule5_everything_else_is_uncovered() {
    // No Japanese font is in `all_fonts`, so Han and kana are uncovered too.
    for ch in [
        '日', '本', '語', 'あ', '한', 'अ', '😀', '✓', '≠', '\u{A7CE}',
    ] {
        for ctx in [Face::Sans, Face::Arabic, Face::Japanese] {
            assert_eq!(full(ch, ctx), Step::Uncovered, "{ch} {ctx:?}");
        }
    }
}

#[test]
fn rule5_uncovered_with_empty_fonts_for_plain_text() {
    for ch in ['A', 'ا', '3', '⅜', '日'] {
        assert_eq!(step(ch, Face::Sans, &[]), Step::Uncovered, "{ch}");
    }
}

// ---------------------------------------------------------------------
// Decision 7: context_face resolved on the logical text.
// ---------------------------------------------------------------------

use Face::{Arabic as Ar, Japanese as Ja, Sans as Sa};

#[test]
fn d7_one_face_per_char_in_logical_order() {
    assert!(resolve_context_faces("").is_empty());
    for t in ["abc", "ابج", "a ا 3", "😀x", "e\u{0301}"] {
        assert_eq!(resolve_context_faces(t).len(), t.chars().count(), "{t:?}");
    }
}

#[test]
fn d7_pure_scripts() {
    assert_eq!(resolve_context_faces("abc"), vec![Sa, Sa, Sa]);
    assert_eq!(resolve_context_faces("ابج"), vec![Ar, Ar, Ar]);
    assert_eq!(resolve_context_faces("Привет α"), vec![Sa; 8]);
}

#[test]
fn d7_nearest_earlier_wins() {
    // digits and spaces after Arabic are Arabic; after Latin are Sans.
    assert_eq!(resolve_context_faces("ا 3 A"), vec![Ar, Ar, Ar, Ar, Sa]);
    assert_eq!(resolve_context_faces("A 3 ا"), vec![Sa, Sa, Sa, Sa, Ar]);
    assert_eq!(resolve_context_faces("ا12"), vec![Ar, Ar, Ar]);
}

#[test]
fn d7_nearest_later_when_nothing_earlier() {
    assert_eq!(resolve_context_faces("3 ا"), vec![Ar, Ar, Ar]);
    assert_eq!(resolve_context_faces("→ B4"), vec![Sa; 4]);
    assert_eq!(resolve_context_faces("\u{064E}\u{0651}ا"), vec![Ar, Ar, Ar]);
    assert_eq!(resolve_context_faces("12 ب"), vec![Ar, Ar, Ar, Ar]);
}

#[test]
fn d7_sans_when_no_char_has_a_face() {
    assert_eq!(resolve_context_faces("123"), vec![Sa; 3]);
    assert_eq!(resolve_context_faces("→ ⅜"), vec![Sa; 3]);
    assert_eq!(resolve_context_faces(" "), vec![Sa]);
}

#[test]
fn d7_unmapped_scripts_do_not_count() {
    // Emoji and Hangul map to no face: they neither supply nor block
    // context. Han and the kana map to the Japanese face.
    assert_eq!(resolve_context_faces("日ا"), vec![Ja, Ar]);
    assert_eq!(resolve_context_faces("A日"), vec![Sa, Ja]);
    assert_eq!(resolve_context_faces("日本語"), vec![Ja; 3]);
    assert_eq!(resolve_context_faces("한ا"), vec![Ar, Ar]);
    assert_eq!(resolve_context_faces("😀ا"), vec![Ar, Ar]);
}

#[test]
fn d7_marks_and_ignorables_are_not_script_chars() {
    // RLM is Common, so it takes the nearest earlier face.
    assert_eq!(resolve_context_faces("A\u{200F}ا"), vec![Sa, Sa, Ar]);
    // A mark inside Arabic text stays Arabic; one after Latin stays Sans.
    assert_eq!(resolve_context_faces("ب\u{064E}"), vec![Ar, Ar]);
    assert_eq!(resolve_context_faces("e\u{0301}"), vec![Sa, Sa]);
}

#[test]
fn d7_mixed_page_line() {
    // "صفحة 3 من 5 · بلاطة B3": everything up to B is Arabic (the middle
    // dot and digits follow Arabic), B is Sans, the trailing 3 follows B.
    let text = "صفحة 3 من 5 · بلاطة B3";
    let faces = resolve_context_faces(text);
    let chars: Vec<char> = text.chars().collect();
    let b = chars.iter().position(|&c| c == 'B').unwrap();
    for (i, f) in faces.iter().enumerate() {
        let want = if i >= b { Sa } else { Ar };
        assert_eq!(*f, want, "index {i} {:?}", chars[i]);
    }
}

#[test]
fn d7_context_resolution_is_logical_not_visual() {
    // Visual order of an RTL run would put the trailing digit first; the
    // rule uses logical order, so "ا1" and "1ا" agree.
    assert_eq!(resolve_context_faces("ا1"), vec![Ar, Ar]);
    assert_eq!(resolve_context_faces("1ا"), vec![Ar, Ar]);
}

// ---------------------------------------------------------------------
// Decision 8: built-in encodable (WinAnsi, Symbol, ZapfDingbats, no
// stand-in, no `?`).
// ---------------------------------------------------------------------

#[test]
fn d8_ascii_and_latin1_are_encodable() {
    for u in (0x20u32..=0x7E).chain(0xA0..=0xFF) {
        let ch = char::from_u32(u).unwrap();
        assert!(builtin_encodable(ch), "U+{u:04X}");
    }
}

#[test]
fn d8_winansi_extras_are_encodable() {
    for ch in "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ".chars() {
        assert!(builtin_encodable(ch), "{ch}");
    }
}

#[test]
fn d8_symbol_and_dingbats_are_encodable() {
    for ch in "←↑→↓′″≈≤≥✂✁✃✄".chars() {
        assert!(builtin_encodable(ch), "{ch}");
    }
}

#[test]
fn d8_stand_ins_do_not_count() {
    // These print as ASCII stand-ins today; they are not encodable.
    assert!(!builtin_encodable('−')); // U+2212, stand-in "-"
}

#[test]
fn d8_unencodable_characters() {
    for ch in "⅜⅓ŁłıİПαاا日あ✓≠😀\u{0301}\u{064E}".chars() {
        assert!(!builtin_encodable(ch), "{ch} U+{:04X}", ch as u32);
    }
}

#[test]
fn d8_control_characters_and_winansi_holes_are_not_encodable() {
    for u in [
        0x00u32, 0x09, 0x0A, 0x1F, 0x7F, 0x81, 0x8D, 0x8F, 0x90, 0x9D,
    ] {
        let ch = char::from_u32(u).unwrap();
        assert!(!builtin_encodable(ch), "U+{u:04X}");
    }
}

// ---------------------------------------------------------------------
// Decision 9: a string needs a font.
// ---------------------------------------------------------------------

#[test]
fn d9_the_named_cases() {
    assert!(
        string_needs_font("⅜"),
        "Common, not built-in encodable: sans"
    );
    assert!(!string_needs_font("→"), "built-in encodable");
    assert!(!string_needs_font("Müller"), "WinAnsi");
    assert!(string_needs_font("Привет"), "Cyrillic is sans");
    assert!(string_needs_font("日本語"), "Han is the Japanese face");
}

#[test]
fn d9_arabic_and_greek_and_latin_extended() {
    assert!(string_needs_font("قائمة القطع"));
    assert!(string_needs_font("Ελληνικά"));
    assert!(string_needs_font("Zażółć"));
    assert!(string_needs_font("İstanbul"));
}

#[test]
fn d9_one_needy_character_is_enough() {
    assert!(string_needs_font("3/8 ⅜ in"));
    assert!(string_needs_font("Table ł"));
    assert!(string_needs_font("صفحة 3 من 5 · بلاطة B3"));
}

#[test]
fn d9_uncovered_characters_do_not_make_a_string_need_a_font_alone() {
    assert!(!string_needs_font("Part 한"));
    assert!(!string_needs_font("한"));
}

#[test]
fn d9_built_in_encodable_strings_never_need_one() {
    for t in [
        "",
        "Table Leg",
        "→ B4",
        "✂ trim",
        "3/8″ = 1′",
        "Tabelle – Übersicht €",
        "a ≤ b ≈ c",
    ] {
        assert!(!string_needs_font(t), "{t:?}");
    }
}

#[test]
fn d9_common_and_inherited_count_as_sans() {
    // Not built-in encodable and Common/Inherited: needs sans, even where
    // sans itself lacks the glyph (that is Uncovered at layout time).
    assert!(string_needs_font("a − b"));
    assert!(string_needs_font("✓"));
    assert!(string_needs_font("e\u{0301}"));
}
