//! Face table, stepping and the text plan for Japanese
//! (docs/design/japanese-pdf-font.md D3 and D4), written before the
//! implementation, and the East Asian amendment to D3: a full-width or
//! enclosed Common character that no context face draws comes from the
//! Japanese face.

mod support;

use pdfwrite::{Face, FaceNeed, Step, plan, resolve_context_faces, step_for, string_needs_font};
use support::japanese::{self as jp, PROBE};

fn step(ch: char, ctx: Face) -> Step {
    let (fonts, blobs) = jp::fonts(jp::cff(), None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    step_for(ch, ctx, &fonts, &refs)
}

const JA: Step = Step::Face(Face::Japanese);
const SANS: Step = Step::Face(Face::Sans);

#[test]
fn the_japanese_face_is_last_and_named() {
    assert_eq!(Face::ALL, [Face::Sans, Face::Arabic, Face::Japanese]);
    assert_eq!(Face::Japanese.name(), "japanese");
    assert_eq!(Face::from_name("japanese"), Some(Face::Japanese));
}

#[test]
fn han_hiragana_and_katakana_draw_from_japanese_in_any_context() {
    for ch in ['日', '図', '面', 'ひ', 'が', 'カ', 'ナ'] {
        for ctx in Face::ALL {
            assert_eq!(step(ch, ctx), JA, "{ch} {ctx:?}");
        }
    }
}

#[test]
fn latin_stays_on_sans_in_japanese_context() {
    for ch in ['A', 'z', 'Ж', 'α'] {
        assert_eq!(step(ch, Face::Japanese), SANS, "{ch}");
    }
}

#[test]
fn common_characters_follow_the_japanese_context() {
    for ch in ['3', ' ', '・', 'ー', '、', '。', '（', '）'] {
        assert_eq!(step(ch, Face::Japanese), JA, "{ch:?}");
    }
    // A digit after Latin text stays on Sans.
    assert_eq!(step('3', Face::Sans), SANS);
    // The fixture lacks '!', so Sans draws it even between kana.
    assert_eq!(step('!', Face::Japanese), SANS);
}

#[test]
fn a_han_character_the_font_lacks_is_uncovered() {
    assert_eq!(step('猫', Face::Japanese), Step::Uncovered);
}

#[test]
fn common_characters_take_the_surrounding_japanese_context() {
    use Face::{Japanese as Ja, Sans as Sa};
    assert_eq!(resolve_context_faces("日3・本"), vec![Ja; 4]);
    // Nothing mapped earlier: the next mapped face, at the start of a string.
    assert_eq!(resolve_context_faces("（日）"), vec![Ja; 3]);
    assert_eq!(resolve_context_faces("12 ひ"), vec![Ja; 4]);
    assert_eq!(resolve_context_faces("ー A"), vec![Sa; 3]);
    assert_eq!(resolve_context_faces("A 日 3"), vec![Sa, Sa, Ja, Ja, Ja]);
}

#[test]
fn a_japanese_string_needs_a_font() {
    for s in ["日本", "ひ", "カ", "Part 日本語"] {
        assert!(string_needs_font(s), "{s}");
    }
}

#[test]
fn the_plan_names_the_japanese_face_in_each_weight_used() {
    let (fonts, blobs) = jp::fonts(jp::cff(), None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    let p = plan(
        &jp::page_spec(&[(PROBE, false), ("寸 1", true), ("日本", true)], fonts),
        &refs,
    );
    let mut faces = p.faces.clone();
    faces.sort_by_key(|n| (n.face, n.bold));
    let need = |face, bold| FaceNeed { face, bold };
    assert_eq!(
        faces,
        vec![
            need(Face::Sans, false),
            need(Face::Sans, true),
            need(Face::Japanese, false),
            need(Face::Japanese, true),
        ]
    );
    // '寸' is not in the fixture: that item alone is uncovered.
    let bad: Vec<usize> = p.uncovered.iter().map(|u| u.item).collect();
    assert_eq!(bad, vec![1]);
}

#[test]
fn the_probe_is_covered_and_chinese_text_goes_to_japanese() {
    let (fonts, blobs) = jp::fonts(jp::cff(), None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    let p = plan(&jp::page_spec(&[(PROBE, false)], fonts), &refs);
    assert!(p.uncovered.is_empty(), "{:?}", p.uncovered);
    // D4: Han used in Chinese is the Japanese face too.
    assert_eq!(resolve_context_faces("图纸"), vec![Face::Japanese; 2]);
}

// ------------------------------------------------- the East Asian set (D3)

/// Common characters of the set, its range ends among them: U+2460 to
/// U+24FF, U+3000 to U+30FF, U+3200 to U+33FF, U+FE30 to U+FE4F and U+FF00
/// to U+FFEF. The fixture lacks these, so `aliased` adds them.
const ADDED: [char; 11] = [
    '\u{2460}', '\u{24FF}', '\u{3000}', '\u{3003}', '\u{3220}', '\u{339C}', '\u{33FF}', '\u{FE30}',
    '\u{FE4F}', '\u{FF01}', '\u{FFE6}',
];
/// Characters of the set the fixture holds.
const HELD: [char; 6] = ['（', '）', '、', '。', '・', 'ー'];
/// Common characters outside the set that the bundled Sans lacks.
const OUTSIDE: [char; 3] = ['✓', '\u{2500}', '\u{FE50}'];

fn aliased() -> Vec<u8> {
    let list: Vec<(char, char)> = ADDED.iter().chain(&OUTSIDE).map(|&c| (c, '語')).collect();
    jp::alias(jp::cff(), &list)
}

fn step_in(font: Vec<u8>, ch: char, ctx: Face) -> Step {
    let (fonts, blobs) = jp::fonts(font, None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    step_for(ch, ctx, &fonts, &refs)
}

#[test]
fn an_east_asian_character_no_context_face_draws_comes_from_japanese() {
    let font = aliased();
    for ch in HELD.into_iter().chain(ADDED) {
        for ctx in Face::ALL {
            assert_eq!(step_in(font.clone(), ch, ctx), JA, "{ch:?} {ctx:?}");
        }
    }
}

#[test]
fn a_character_outside_the_set_does_not_try_the_japanese_face() {
    let font = aliased();
    for ch in OUTSIDE {
        // The font has it: the unchanged context rule still draws it.
        assert_eq!(step_in(font.clone(), ch, Face::Japanese), JA, "{ch:?}");
        for ctx in [Face::Sans, Face::Arabic] {
            assert_eq!(step_in(font.clone(), ch, ctx), Step::Uncovered, "{ch:?}");
        }
    }
}

#[test]
fn a_character_sans_draws_stays_on_sans() {
    let font = jp::alias(jp::cff(), &[('%', '語'), ('\u{2014}', '図')]);
    for ch in ['%', '\u{2014}', '3', ' '] {
        assert_eq!(step_in(font.clone(), ch, Face::Sans), SANS, "{ch:?}");
    }
}

#[test]
fn an_east_asian_character_no_loaded_font_has_is_uncovered() {
    let refs_of = jp::bundled();
    let bundled: Vec<&[u8]> = refs_of.iter().map(|v| v.as_slice()).collect();
    let fonts = [pdfwrite::FontRef {
        face: Face::Sans,
        bold: false,
        blob: 0,
    }];
    for ch in ['（', '①'] {
        // No Japanese font, then one without the character.
        assert_eq!(
            step_for(ch, Face::Sans, &fonts, &bundled),
            Step::Uncovered,
            "{ch}"
        );
    }
    assert_eq!(step_in(jp::cff(), '①', Face::Sans), Step::Uncovered);
}

fn faces_of(text: &str, bold: bool) -> Vec<FaceNeed> {
    let (fonts, blobs) = jp::fonts(jp::cff(), None);
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    plan(&jp::page_spec(&[(text, bold)], fonts), &refs).faces
}

#[test]
fn the_plan_lists_japanese_for_an_east_asian_character_with_no_kana_near() {
    for bold in [false, true] {
        let need = FaceNeed {
            face: Face::Japanese,
            bold,
        };
        for ch in HELD.into_iter().chain(ADDED) {
            for text in [ch.to_string(), format!("A{ch}B")] {
                let faces = faces_of(&text, bold);
                assert!(faces.contains(&need), "{text:?} {bold}: {faces:?}");
                let other = FaceNeed {
                    bold: !bold,
                    ..need
                };
                assert!(!faces.contains(&other), "{text:?} {bold}: {faces:?}");
            }
        }
    }
}

#[test]
fn the_plan_does_not_list_japanese_for_other_characters() {
    for text in [
        "Table Leg",
        "✓",
        "A\u{2500}B",
        "\u{FE50}",
        "Ω → 12",
        "سلام ✓",
    ] {
        let faces = faces_of(text, false);
        assert!(
            faces.iter().all(|f| f.face != Face::Japanese),
            "{text:?}: {faces:?}"
        );
    }
}

// ------------------------------------------- fullwidth Latin (D3, amended)

#[test]
fn a_fullwidth_latin_letter_the_sans_face_lacks_is_planned_for_japanese() {
    // U+FF21 and U+FF22 sit in the set (U+FF00 to U+FFEF) and Sans does not
    // draw them. The plan always lists the sans face (plan_specs.rs), so
    // this test asserts only that Japanese is listed, and that the
    // full-width letters are not reported uncovered when the fixture draws
    // them from the Japanese face.
    for text in ["Ａ日", "ＡＢ"] {
        let (fonts, blobs) = jp::fonts(jp::cff(), None);
        let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
        let p = plan(&jp::page_spec(&[(text, false)], fonts), &refs);
        let ja = FaceNeed {
            face: Face::Japanese,
            bold: false,
        };
        assert!(p.faces.contains(&ja), "{text}: {:?}", p.faces);
        let fixture_draws_all = text
            .chars()
            .filter(|c| ('\u{FF00}'..='\u{FFEF}').contains(c))
            .all(|c| step(c, Face::Sans) == JA);
        if fixture_draws_all {
            assert!(p.uncovered.is_empty(), "{text}: {:?}", p.uncovered);
        }
    }
}
