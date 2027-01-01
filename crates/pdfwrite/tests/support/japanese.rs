//! The Japanese fixture fonts (docs/design/japanese-pdf-font.md D19, see
//! `fixtures/japanese/README.md`), the bundled faces beside them, and small
//! edits to font bytes for the specs.

use std::path::PathBuf;

use pdfwrite::{Align, Face, FontRef, Item, PageSpec, PdfSpec};

/// The probe string of D10, written out so the specs do not depend on the
/// constant under test.
pub const PROBE: &str = "日本語の図面 カタカナ ひらがな 、。（）ー";

fn manifest() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
}

fn read(path: PathBuf) -> Vec<u8> {
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn fixture(name: &str) -> Vec<u8> {
    read(manifest().join("tests/fixtures/japanese").join(name))
}

/// Static CFF, weight 400.
pub fn cff() -> Vec<u8> {
    fixture("noto-sans-jp-cff.otf")
}

/// CFF2 with a `wght` axis, 100 to 900, default 100.
pub fn cff2() -> Vec<u8> {
    fixture("noto-sans-jp-cff2-wght.otf")
}

/// Two CFF faces, weights 400 and 700.
pub fn ttc() -> Vec<u8> {
    fixture("noto-sans-jp-cff.ttc")
}

/// Face `index` of the collection as a standalone font, cut out here so that
/// the writer's specs do not lean on `sysfont::extract_ttc_face`.
pub fn ttc_face(index: usize) -> Vec<u8> {
    let d = ttc();
    let u32at = |o: usize| u32::from_be_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    let dir = u32at(12 + 4 * index);
    let n = u16::from_be_bytes([d[dir + 4], d[dir + 5]]) as usize;
    let mut out = d[dir..dir + 12].to_vec();
    let mut tables = Vec::new();
    let mut at = 12 + n * 16;
    for i in 0..n {
        let r = dir + 12 + i * 16;
        let (off, len) = (u32at(r + 8), u32at(r + 12));
        out.extend_from_slice(&d[r..r + 8]);
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(len as u32).to_be_bytes());
        tables.extend_from_slice(&d[off..off + len]);
        tables.resize(tables.len().next_multiple_of(4), 0);
        at = 12 + n * 16 + tables.len();
    }
    out.extend(tables);
    out
}

/// The bundled faces: sans regular, sans bold, arabic regular, arabic bold.
pub fn bundled() -> Vec<Vec<u8>> {
    [
        "noto-sans/NotoSans-Regular.ttf",
        "noto-sans/NotoSans-Bold.ttf",
        "noto-sans-arabic/NotoSansArabic-Regular.ttf",
        "noto-sans-arabic/NotoSansArabic-Bold.ttf",
    ]
    .iter()
    .map(|r| read(manifest().join("../../app/src/assets/pdf-fonts").join(r)))
    .collect()
}

/// Blobs: the four bundled files, then `regular`, then `bold` when given.
/// Without `bold`, both Japanese `FontRef`s point at the one blob, as a host
/// does for a variable font or a one-weight family (D14).
pub fn fonts(regular: Vec<u8>, bold: Option<Vec<u8>>) -> (Vec<FontRef>, Vec<Vec<u8>>) {
    let mut blobs = bundled();
    let mut refs: Vec<FontRef> = (0..4)
        .map(|i| FontRef {
            face: if i < 2 { Face::Sans } else { Face::Arabic },
            bold: i % 2 == 1,
            blob: i,
        })
        .collect();
    blobs.push(regular);
    let bold_blob = match bold {
        Some(b) => {
            blobs.push(b);
            5
        }
        None => 4,
    };
    for (bold, blob) in [(false, 4), (true, bold_blob)] {
        refs.push(FontRef {
            face: Face::Japanese,
            bold,
            blob,
        });
    }
    (refs, blobs)
}

pub fn text_item(y: f64, s: &str, bold: bool) -> Item {
    Item::Text {
        x: 10.0,
        y,
        size_mm: 5.0,
        bold,
        text: s.to_string(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin: false,
    }
}

/// One A4 page of `(string, bold)` lines.
pub fn page_spec(lines: &[(&str, bool)], fonts: Vec<FontRef>) -> PdfSpec {
    PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: lines
                .iter()
                .enumerate()
                .map(|(i, (s, b))| text_item(20.0 + 10.0 * i as f64, s, *b))
                .collect(),
        }],
        fonts,
    }
}

/// Build one page of lines with the given blobs.
pub fn build_lines(
    lines: &[(&str, bool)],
    fonts: &[FontRef],
    blobs: &[Vec<u8>],
) -> Result<Vec<u8>, pdfwrite::PdfError> {
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    pdfwrite::build(&page_spec(lines, fonts.to_vec()), &refs)
}

// ------------------------------------------------------------- font bytes

fn u16at(d: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([d[o], d[o + 1]])
}

fn u32at(d: &[u8], o: usize) -> usize {
    u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize
}

/// Offset of table `tag` in a single-face font.
pub fn table_offset(d: &[u8], tag: &[u8; 4]) -> usize {
    (0..u16at(d, 4) as usize)
        .map(|i| 12 + i * 16)
        .find(|&r| &d[r..r + 4] == tag)
        .map(|r| u32at(d, r + 8))
        .unwrap_or_else(|| panic!("no table {}", String::from_utf8_lossy(tag)))
}

/// The font with a table's directory tag changed, which hides the table.
pub fn rename_table(mut d: Vec<u8>, tag: &[u8; 4], to: &[u8; 4]) -> Vec<u8> {
    let r = (0..u16at(&d, 4) as usize)
        .map(|i| 12 + i * 16)
        .find(|&r| &d[r..r + 4] == tag)
        .expect("table");
    d[r..r + 4].copy_from_slice(to);
    d
}

/// The font with its OS/2 `fsType` replaced.
pub fn with_fs_type(mut d: Vec<u8>, fs_type: u16) -> Vec<u8> {
    let at = table_offset(&d, b"OS/2") + 8;
    d[at..at + 2].copy_from_slice(&fs_type.to_be_bytes());
    d
}

/// One format 4 `cmap` segment.
struct Segment {
    start: u16,
    end: u16,
    delta_at: usize,
    delta: u16,
    range_at: usize,
    range: u16,
}

/// Every segment of every subtable.
fn segments(d: &[u8]) -> Vec<Segment> {
    let cm = table_offset(d, b"cmap");
    let mut out = Vec::new();
    for i in 0..u16at(d, cm + 2) as usize {
        let s = cm + u32at(d, cm + 8 + i * 8);
        assert_eq!(u16at(d, s), 4, "the fixtures hold format 4 only");
        let n = u16at(d, s + 6) as usize / 2;
        for k in 0..n {
            let delta_at = s + 16 + 4 * n + 2 * k;
            let range_at = s + 16 + 6 * n + 2 * k;
            out.push(Segment {
                start: u16at(d, s + 16 + 2 * n + 2 * k),
                end: u16at(d, s + 14 + 2 * k),
                delta_at,
                delta: u16at(d, delta_at),
                range_at,
                range: u16at(d, range_at),
            });
        }
    }
    out
}

/// The glyph of a character in a single-face fixture; 0 for none.
pub fn gid(d: &[u8], ch: char) -> u16 {
    let c = ch as u16;
    let Some(s) = segments(d).into_iter().find(|s| s.start <= c && c <= s.end) else {
        return 0;
    };
    if s.range == 0 {
        return c.wrapping_add(s.delta);
    }
    // idRangeOffset counts from its own position.
    let g = u16at(
        d,
        s.range_at + s.range as usize + 2 * (c - s.start) as usize,
    );
    if g == 0 { 0 } else { g.wrapping_add(s.delta) }
}

/// The font with `ch`, which must have a segment of its own, drawn by
/// `glyph` (0: no glyph).
pub fn repoint(mut d: Vec<u8>, ch: char, glyph: u16) -> Vec<u8> {
    let c = ch as u16;
    let found: Vec<usize> = segments(&d)
        .into_iter()
        .filter(|s| s.start == c && s.end == c && s.range == 0)
        .map(|s| s.delta_at)
        .collect();
    assert!(!found.is_empty(), "{ch} has no segment of its own");
    for at in found {
        d[at..at + 2].copy_from_slice(&glyph.wrapping_sub(c).to_be_bytes());
    }
    assert_eq!(gid(&d, ch), glyph);
    d
}

/// The nominal advance of `ch` in font units (all fixtures: 1000 per em).
pub fn advance(d: &[u8], ch: char) -> u16 {
    let n = u16at(d, table_offset(d, b"hhea") + 34);
    let g = gid(d, ch).min(n - 1);
    u16at(d, table_offset(d, b"hmtx") + 4 * g as usize)
}

/// The font with its `cmap` rewritten so that each `(ch, like)` also maps
/// `ch` to the glyph of `like`. The fixtures hold few characters; this gives
/// one a character it lacks. Name a `like` the string under test does not
/// use, since a CFF font keeps one text per glyph.
pub fn alias(mut d: Vec<u8>, aliases: &[(char, char)]) -> Vec<u8> {
    let mut map = std::collections::BTreeMap::new();
    for s in segments(&d) {
        for c in s.start..=s.end.min(0xFFFE) {
            let g = gid(&d, char::from_u32(c.into()).expect("BMP"));
            if g != 0 {
                map.insert(c, g);
            }
        }
    }
    for &(ch, like) in aliases {
        let g = gid(&d, like);
        assert_ne!(g, 0, "the fixture lacks {like}");
        map.insert(u16::try_from(u32::from(ch)).expect("BMP"), g);
    }
    // One format 4 segment per character, then the closing one.
    let mut segs: Vec<(u16, u16)> = map.iter().map(|(&c, &g)| (c, g.wrapping_sub(c))).collect();
    segs.push((0xFFFF, 1));
    let n = segs.len() as u16;
    let mut sub = Vec::new();
    for v in [4, 16 + 8 * n, 0, 2 * n, 0, 0, 0] {
        sub.extend(u16::to_be_bytes(v));
    }
    sub.extend(segs.iter().flat_map(|s| s.0.to_be_bytes()));
    sub.extend([0, 0]);
    sub.extend(segs.iter().flat_map(|s| s.0.to_be_bytes()));
    sub.extend(segs.iter().flat_map(|s| s.1.to_be_bytes()));
    sub.extend(segs.iter().flat_map(|_| [0u8, 0]));
    let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 1, 0, 0, 0, 12];
    cmap.extend(sub);

    d.resize(d.len().next_multiple_of(4), 0);
    let record = (0..u16at(&d, 4) as usize)
        .map(|i| 12 + i * 16)
        .find(|&r| &d[r..r + 4] == b"cmap")
        .expect("cmap");
    let (at, len) = (d.len() as u32, cmap.len() as u32);
    d[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
    d[record + 12..record + 16].copy_from_slice(&len.to_be_bytes());
    d.extend(cmap);
    for &(ch, like) in aliases {
        assert_eq!(gid(&d, ch), gid(&d, like), "{ch}");
    }
    d
}
