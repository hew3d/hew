//! `sysfont` (docs/design/japanese-pdf-font.md D10 to D12): the collection
//! split, the native check, the candidate order, and, where the machine has
//! them, the real system fonts. Written before the implementation.
//!
//! A check that must reject a font first asserts that the unchanged fixture
//! passes, so it can only be rejected for the change under test.

mod support;

use std::panic::catch_unwind;

use pdfwrite::sysfont::{
    Candidate, FaceEntry, JAPANESE_PROBE, Os, check_japanese_face, extract_ttc_face, has_wght_axis,
    japanese_candidates,
};
use support::japanese::{self as jp, PROBE, build_lines};
use support::pdf::Pdf;

#[test]
fn the_probe_string() {
    assert_eq!(JAPANESE_PROBE, PROBE);
}

// ------------------------------------------------------- collection split

fn weight(font: &[u8]) -> u16 {
    let at = jp::table_offset(font, b"OS/2") + 4;
    u16::from_be_bytes([font[at], font[at + 1]])
}

#[test]
fn each_face_of_a_collection_splits_into_a_font() {
    let ttc = jp::ttc();
    for (index, want) in [(0, 400), (1, 700)] {
        let face = extract_ttc_face(&ttc, index).expect("splits");
        assert_eq!(&face[..4], b"OTTO");
        assert_eq!(weight(&face), want);
        assert_eq!(
            jp::gid(&face, '日'),
            jp::gid(&jp::ttc_face(index as usize), '日')
        );
        check_japanese_face(&face, None).expect("a usable font");
    }
}

#[test]
fn bad_collections_are_errors_not_panics() {
    let ttc = jp::ttc();
    extract_ttc_face(&ttc, 0).expect("the fixture splits");
    assert!(extract_ttc_face(&ttc, 2).is_err(), "out of range");
    assert!(extract_ttc_face(&jp::cff(), 0).is_err(), "not a collection");
    assert!(extract_ttc_face(&[], 0).is_err());
    for cut in [4, 11, 15, 20, 40, ttc.len() / 2] {
        assert!(extract_ttc_face(&ttc[..cut], 1).is_err(), "cut at {cut}");
    }
    let dir = u32::from_be_bytes(ttc[12..16].try_into().unwrap()) as usize;
    let mut no_tables = ttc.clone();
    no_tables[dir + 4..dir + 6].fill(0);
    assert!(extract_ttc_face(&no_tables, 0).is_err(), "no tables");
    // Every record naming the first record's bytes.
    let mut aliased = ttc.clone();
    let first: [u8; 8] = aliased[dir + 20..dir + 28].try_into().unwrap();
    aliased[dir + 36..dir + 44].copy_from_slice(&first);
    assert!(
        extract_ttc_face(&aliased, 0).is_err(),
        "overlapping records"
    );
}

#[test]
fn only_a_wght_axis_counts() {
    let variable = jp::cff2();
    assert!(has_wght_axis(&variable));
    assert!(!has_wght_axis(&jp::cff()));
    assert!(!has_wght_axis(&jp::ttc_face(1)));
    let fvar = jp::table_offset(&variable, b"fvar");
    let axis = fvar + usize::from(u16::from_be_bytes([variable[fvar + 4], variable[fvar + 5]]));
    let mut other = variable.clone();
    other[axis..axis + 4].copy_from_slice(b"wdth");
    assert!(!has_wght_axis(&other));
    for cut in (0..variable.len()).step_by(97) {
        let _ = has_wght_axis(&variable[..cut]);
    }
    assert!(!has_wght_axis(&[]));
    assert!(!has_wght_axis(&[0xAB; 4000]));
}

// ------------------------------------------------------------ the check

fn good() -> Vec<u8> {
    let font = jp::cff();
    check_japanese_face(&font, None).expect("the unchanged fixture passes");
    font
}

#[test]
fn the_fixtures_pass() {
    good();
    check_japanese_face(&jp::cff2(), None).expect("variable");
    check_japanese_face(&jp::ttc_face(0), Some(&jp::ttc_face(1))).expect("two weights");
}

fn rejects_fs_type(bit: u16) {
    let font = jp::with_fs_type(good(), 1 << bit);
    assert!(check_japanese_face(&font, None).is_err(), "bit {bit}");
    let variable = jp::cff2();
    check_japanese_face(&variable, None).expect("the unchanged variable fixture passes");
    let variable = jp::with_fs_type(variable, 1 << bit);
    assert!(check_japanese_face(&variable, None).is_err(), "bit {bit}");
}

#[test]
fn a_restricted_license_font_is_rejected() {
    rejects_fs_type(1);
}

#[test]
fn a_no_subsetting_font_is_rejected() {
    rejects_fs_type(8);
}

#[test]
fn a_bitmap_only_font_is_rejected() {
    rejects_fs_type(9);
}

#[test]
fn a_font_with_both_cff_and_cff2_is_rejected() {
    let both = jp::rename_table(good(), b"GPOS", b"CFF2");
    assert!(check_japanese_face(&both, None).is_err());
}

#[test]
fn the_other_fs_type_bits_allow_embedding() {
    // Preview and print (2), editable (3).
    for bit in [2, 3] {
        let font = jp::with_fs_type(good(), 1 << bit);
        check_japanese_face(&font, None).unwrap_or_else(|e| panic!("bit {bit}: {e}"));
    }
}

#[test]
fn a_font_missing_a_probe_character_is_rejected() {
    let font = jp::repoint(good(), '図', 0);
    assert!(check_japanese_face(&font, None).is_err());
}

/// Two weights in two files, with the fault in the bold one only.
fn rejects_bold(fault: impl Fn(Vec<u8>) -> Vec<u8>) {
    let (regular, bold) = (jp::ttc_face(0), jp::ttc_face(1));
    check_japanese_face(&regular, Some(&bold)).expect("the unchanged pair passes");
    assert!(check_japanese_face(&regular, Some(&fault(bold))).is_err());
}

#[test]
fn a_bold_file_that_forbids_embedding_is_rejected() {
    for bit in [1, 8, 9] {
        rejects_bold(|bold| jp::with_fs_type(bold, 1 << bit));
    }
}

#[test]
fn a_bold_file_missing_a_probe_character_is_rejected() {
    rejects_bold(|bold| jp::repoint(bold, '図', 0));
}

/// The check's answer, having failed the test if it panicked.
fn no_panic(regular: &[u8], bold: Option<&[u8]>) -> Result<(), String> {
    catch_unwind(|| check_japanese_face(regular, bold))
        .unwrap_or_else(|_| panic!("panicked on {} bytes", regular.len()))
}

#[test]
fn truncated_and_garbage_fonts_are_rejected_without_a_panic() {
    let font = good();
    for cut in (0..font.len()).step_by(101) {
        let answer = no_panic(&font[..cut], None);
        if cut < font.len() / 2 {
            assert!(answer.is_err(), "cut at {cut}");
        }
    }
    for garbage in [
        &[][..],
        &[0xAB; 5000],
        b"OTTO",
        &[0, 1, 0, 0, 0, 1],
        b"ttcf",
    ] {
        assert!(no_panic(garbage, None).is_err());
    }
    assert!(
        no_panic(&font, Some(&[0xAB; 5000])).is_err(),
        "a bad bold file"
    );
    let mut scrambled = font.clone();
    let at = jp::table_offset(&scrambled, b"CFF ");
    scrambled[at..at + 500].fill(0xFF);
    assert!(no_panic(&scrambled, None).is_err(), "the embed path is run");
    let no_outlines = jp::rename_table(font, b"CFF ", b"XXXX");
    assert!(no_panic(&no_outlines, None).is_err());
}

// ------------------------------------------------------------ candidates

fn face(id: usize, families: &[&str], weight: u16) -> FaceEntry {
    FaceEntry {
        id,
        families: families.iter().map(|s| s.to_string()).collect(),
        weight,
        italic: false,
    }
}

fn one(regular: usize, bold: Option<usize>) -> Candidate {
    Candidate { regular, bold }
}

/// One family per table row, listed in reverse, each with one face.
fn in_order(os: Os, families: &[&str]) {
    let faces: Vec<FaceEntry> = families
        .iter()
        .enumerate()
        .rev()
        .map(|(i, f)| face(i, &[f], 400))
        .collect();
    let want: Vec<Candidate> = (0..families.len()).map(|i| one(i, None)).collect();
    assert_eq!(japanese_candidates(os, &faces), want, "{os:?}");
}

const MAC: [&str; 3] = [
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Arial Unicode MS",
];
const WINDOWS: [&str; 4] = ["Yu Gothic", "Meiryo", "MS PGothic", "MS Gothic"];
const LINUX: [&str; 8] = [
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "IPAexGothic",
    "IPAGothic",
    "VL Gothic",
    "TakaoGothic",
    "Droid Sans Japanese",
    "Droid Sans Fallback",
];

#[test]
fn macos_families_in_order() {
    in_order(Os::Mac, &MAC);
}

#[test]
fn windows_families_in_order() {
    in_order(Os::Windows, &WINDOWS);
}

#[test]
fn linux_families_in_order() {
    in_order(Os::Linux, &LINUX);
}

#[test]
fn macos_hiragino_takes_w4_and_w7() {
    // As fontdb reports them: face 0 of each file, both family names.
    let names = ["Hiragino Sans", "ヒラギノ角ゴシック"];
    let faces = [
        face(0, &names, 300),
        face(1, &names, 400),
        face(2, &names, 600),
        face(3, &names, 700),
    ];
    assert_eq!(japanese_candidates(Os::Mac, &faces), [one(1, Some(3))]);
}

#[test]
fn fedora_variable_noto_is_one_face() {
    // One entry at weight 100; the host finds the axis in its bytes.
    let faces = [face(7, &["Noto Sans CJK JP"], 100)];
    assert_eq!(japanese_candidates(Os::Linux, &faces), [one(7, None)]);
}

#[test]
fn mint_noto_has_regular_and_bold() {
    let faces = [
        face(1, &["Noto Sans CJK JP"], 700),
        face(2, &["Noto Sans CJK JP"], 400),
    ];
    assert_eq!(japanese_candidates(Os::Linux, &faces), [one(2, Some(1))]);
}

#[test]
fn any_family_name_matches_whatever_its_case() {
    let faces = [face(3, &["游ゴシック", "yu gothic"], 400)];
    assert_eq!(japanese_candidates(Os::Windows, &faces), [one(3, None)]);
    let faces = [face(4, &["HIRAGINO SANS"], 400)];
    assert_eq!(japanese_candidates(Os::Mac, &faces), [one(4, None)]);
}

#[test]
fn another_systems_families_and_unknown_ones_do_not_match() {
    let faces = [
        face(0, &["Hiragino Sans"], 400),
        face(1, &["Helvetica"], 400),
    ];
    assert_eq!(japanese_candidates(Os::Windows, &faces), []);
    assert_eq!(japanese_candidates(Os::Linux, &faces), []);
    assert_eq!(japanese_candidates(Os::Mac, &[]), []);
    // The positive control.
    assert_eq!(japanese_candidates(Os::Mac, &faces), [one(0, None)]);
}

fn weights(list: &[u16]) -> Vec<Candidate> {
    let faces: Vec<FaceEntry> = list
        .iter()
        .enumerate()
        .map(|(i, &w)| face(i, &["Meiryo"], w))
        .collect();
    japanese_candidates(Os::Windows, &faces)
}

#[test]
fn regular_is_nearest_400_and_a_tie_goes_to_the_lighter() {
    assert_eq!(weights(&[100, 350, 900]), [one(1, Some(2))]);
    assert_eq!(weights(&[500, 300]), [one(1, None)]);
    assert_eq!(weights(&[300, 500]), [one(0, None)]);
}

#[test]
fn bold_is_nearest_700_among_600_and_more() {
    assert_eq!(weights(&[400, 600, 900]), [one(0, Some(1))]);
    assert_eq!(weights(&[400, 900, 700]), [one(0, Some(2))]);
    assert_eq!(weights(&[400, 550]), [one(0, None)], "550 is not bold");
    assert_eq!(weights(&[400, 600]), [one(0, Some(1))]);
}

#[test]
fn bold_is_never_the_regular_face() {
    assert_eq!(weights(&[700]), [one(0, None)]);
    assert_eq!(weights(&[600]), [one(0, None)]);
}

#[test]
fn italic_and_dot_prefixed_faces_are_never_candidates() {
    let mut italic = face(0, &["Meiryo"], 400);
    italic.italic = true;
    let hidden = face(1, &["Meiryo", ".Meiryo UI"], 400);
    // A family with only such faces is not present.
    let gothic = face(2, &["MS Gothic"], 400);
    let faces = [italic.clone(), hidden.clone(), gothic.clone()];
    assert_eq!(japanese_candidates(Os::Windows, &faces), [one(2, None)]);
    let mut italic_bold = face(3, &["MS Gothic"], 700);
    italic_bold.italic = true;
    let faces = [gothic, italic_bold, face(4, &["MS Gothic", ".x"], 700)];
    assert_eq!(japanese_candidates(Os::Windows, &faces), [one(2, None)]);
}

#[test]
fn a_duplicate_face_keeps_the_first_listed() {
    let faces = [
        face(5, &["VL Gothic"], 400),
        face(6, &["VL Gothic"], 400),
        face(8, &["VL Gothic"], 700),
        face(9, &["VL Gothic"], 700),
    ];
    assert_eq!(japanese_candidates(Os::Linux, &faces), [one(5, Some(8))]);
}

// ----------------------------------------------------- real system fonts

/// Check and print with a font installed on this machine; skipped by name
/// when it is not there. `bold` is `None` for one file serving both weights.
fn system_font(name: &str, regular: &str, bold: Option<&str>, subtype: &str) {
    let paths: Vec<&str> = [Some(regular), bold].into_iter().flatten().collect();
    if let Some(missing) = paths.iter().find(|p| !std::path::Path::new(p).exists()) {
        eprintln!("SKIPPED: {name}: {missing} is not on this machine");
        return;
    }
    let load = |p: &str| {
        let data = std::fs::read(p).unwrap();
        extract_ttc_face(&data, 0).unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let regular = load(regular);
    let bold = bold.map(load);
    check_japanese_face(&regular, bold.as_deref()).unwrap_or_else(|e| panic!("{name}: {e}"));
    let (fonts, blobs) = jp::fonts(regular, bold);
    let lines = [("寸法 図面 カタカナ ひらがな", false), ("寸法 図面", true)];
    let bytes = build_lines(&lines, &fonts, &blobs).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(bytes.len() < 150_000, "{name}: {} bytes", bytes.len());
    let pdf = Pdf::parse(&bytes).unwrap();
    let found = pdf.type0_fonts().unwrap();
    assert_eq!(found.len(), 2, "{name}");
    for f in found {
        assert_eq!(f.cid_subtype, subtype, "{name}");
        assert!(f.to_unicode.values().any(|t| t == "寸"), "{name}");
    }
}

#[test]
fn system_hiragino_sans() {
    system_font(
        "Hiragino Sans",
        "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc",
        Some("/System/Library/Fonts/ヒラギノ角ゴシック W7.ttc"),
        "CIDFontType0",
    );
}

#[test]
fn system_noto_sans_cjk_static() {
    system_font(
        "static Noto Sans CJK",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        Some("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"),
        "CIDFontType0",
    );
}

#[test]
fn system_noto_sans_cjk_variable() {
    system_font(
        "variable Noto Sans CJK",
        "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
        None,
        "CIDFontType2",
    );
}

#[test]
fn system_yu_gothic() {
    system_font(
        "Yu Gothic",
        "C:\\Windows\\Fonts\\YuGothR.ttc",
        Some("C:\\Windows\\Fonts\\YuGothB.ttc"),
        "CIDFontType2",
    );
}
