// Outside the determinism-critical kernel scope (kernel / inference /
// tessellate / mesh-heal). Transcendentals here only place rotated text in
// the written PDF; nothing computed here reaches a document. The workspace
// clippy.toml ban is suppressed here deliberately.
#![allow(clippy::disallowed_methods)]

//! A small, dependency-light PDF 1.4 writer (docs/design/printing.md §9b).
//!
//! Scope is exactly what a Hew page needs: images (JPEG passthrough, raw
//! RGB Flate), stroked line paths with optional dashes and a clip rectangle,
//! filled/stroked rectangles, and text. Text is written in one of two modes
//! per document (docs/design/pdf-fonts.md). With no fonts in the spec, it is
//! Helvetica / Helvetica-Bold (standard-14, WinAnsi, no embedding), with
//! Symbol and ZapfDingbats for arrows and scissors and `?` for anything
//! else. With fonts in the spec (embedded mode), every text item except a
//! `builtin` one is shaped from the bundled faces handed in as blobs and
//! written as subset Type0 fonts, left to right on the page with bidi
//! resolved under a left-to-right base. Coordinates in the spec are
//! **millimetres from the page's
//! top-left corner** — the print layout's own frame — and are converted to
//! PDF points (bottom-left origin) here, so callers never think about PDF.
//!
//! Output is deterministic for a given spec: objects are numbered in a fixed
//! order, the xref table is built from real byte offsets, and no timestamps
//! or ids are written.

use std::fmt::Write as _;

mod embed;
mod fonts;
mod outline;
mod plan;

pub use fonts::{
    Face, FontRef, Step, builtin_encodable, resolve_context_faces, step_for, string_needs_font,
};

pub use plan::{FaceNeed, TextPlan, Uncovered, plan};

#[doc(hidden)]
pub use embed::ShapedPiece;

/// Embedded-mode layout of one string, in visual order, before subsetting
/// (for tests against the shaping fixtures).
#[doc(hidden)]
pub fn shape_pieces(
    text: &str,
    bold: bool,
    fonts: &[FontRef],
    blobs: &[&[u8]],
) -> Result<Vec<ShapedPiece>, PdfError> {
    Ok(embed::Embedder::new(fonts, blobs)?.shaped_pieces(text, bold))
}

/// While `true`, every mark (a shaped glyph that carries no text) is
/// written as a text glyph, as when its outline cannot be read, instead of a
/// filled path (docs/design/pdf-fonts.md decision 14). Process-global; for
/// the raster oracle that compares the two.
#[doc(hidden)]
pub fn set_force_mark_text_fallback(on: bool) {
    embed::set_force_mark_text(on);
}

pub const PT_PER_MM: f64 = 72.0 / 25.4;

/// A rectangle in mm from the top-left of the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A baseline JPEG, drawn into `rect` (blob index into `build`'s `blobs`).
    Jpeg {
        data: usize,
        w: u32,
        h: u32,
        rect: Rect,
    },
    /// Raw 8-bit RGB rows, top row first, `w*h*3` bytes.
    Rgb {
        data: usize,
        w: u32,
        h: u32,
        rect: Rect,
    },
    /// Raw 8-bit RGB rows exactly as for [`Item::Rgb`], but the blob is
    /// already the output of [`compress_rgb`], so a caller can hold the
    /// compressed bytes instead of the raw pixels until `build`. The PDF
    /// bytes equal those of the same pixels given as `Item::Rgb`.
    RgbFlate {
        data: usize,
        w: u32,
        h: u32,
        rect: Rect,
    },
    /// Stroked line segments `[ax, ay, bx, by]` (mm), optional dash pattern
    /// (mm), optional clip rectangle.
    Path {
        segs: Vec<[f64; 4]>,
        width_mm: f64,
        dash: Option<Vec<f64>>,
        gray: f64,
        clip: Option<Rect>,
    },
    /// Text at (x, baseline y) mm. `rotate_deg` turns the run clockwise on
    /// the page about the anchor (90 = reads top-to-bottom, glyph tops to
    /// the right — CSS `writing-mode: vertical-rl`); 0 for ordinary text.
    /// A `builtin` item is always written in the standard-14 fonts, also in
    /// embedded mode (the "HEW" mark).
    Text {
        x: f64,
        y: f64,
        size_mm: f64,
        bold: bool,
        text: String,
        gray: f64,
        align: Align,
        rotate_deg: f64,
        builtin: bool,
    },
    /// A string drawn as an image (decision 20): a box `w_mm` wide that runs
    /// `ascent_mm` above the baseline to `descent_mm` below it, anchored on
    /// the baseline at (`x_mm`, `y_mm`) per `align` and turned clockwise
    /// about the anchor by `rotate_deg`, exactly as `Text` is. It is filled
    /// with `gray` under an 8-bit alpha `/SMask` made from blob `blob`, which
    /// is `px_w * px_h` bytes, top row first. Empty alpha draws nothing.
    Mask {
        x_mm: f64,
        y_mm: f64,
        align: Align,
        rotate_deg: f64,
        w_mm: f64,
        ascent_mm: f64,
        descent_mm: f64,
        blob: usize,
        px_w: u32,
        px_h: u32,
        gray: f64,
    },
    /// A filled and/or stroked outline in mm from the page's top-left
    /// (docs/design/plugins/impl/M5-PLAN.md D21). `fill` and `stroke` are
    /// gray levels; `None` leaves that paint off. With neither paint the
    /// item draws nothing, and so does an empty `ops`.
    Shape {
        ops: Vec<ShapeOp>,
        fill: Option<f64>,
        stroke: Option<f64>,
        width_mm: f64,
    },
    /// A rectangle: stroked (`stroke_mm`), filled (`fill_gray`), or both.
    Rect {
        rect: Rect,
        stroke_mm: Option<f64>,
        fill_gray: Option<f64>,
        gray: f64,
    },
}

/// One drawing operation of an `Item::Shape`, in mm from the page's top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShapeOp {
    /// Start a subpath.
    Move(f64, f64),
    /// Straight line to a point.
    Line(f64, f64),
    /// Cubic curve: two control points, then the end point.
    Cubic(f64, f64, f64, f64, f64, f64),
    /// Close the subpath.
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageSpec {
    pub w_mm: f64,
    pub h_mm: f64,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PdfSpec {
    pub title: String,
    pub pages: Vec<PageSpec>,
    /// Embedded font files, indexing `build`'s `blobs`. Empty: today's
    /// standard-14 output, byte for byte. Not empty: embedded mode.
    pub fonts: Vec<FontRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    /// A blob index that `blobs` does not have.
    MissingBlob(usize),
    /// An RGB image whose blob length is not `w*h*3`.
    BadRgbLength {
        index: usize,
        expected: usize,
        actual: usize,
    },
    /// A mask whose blob length is not `px_w*px_h`.
    BadMaskLength {
        index: usize,
        expected: usize,
        actual: usize,
    },
    NoPages,
    /// A font blob that is not a usable TrueType font.
    BadFont(usize),
}

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PdfError::MissingBlob(i) => write!(f, "pdf: blob {i} is missing"),
            PdfError::BadRgbLength {
                index,
                expected,
                actual,
            } => write!(
                f,
                "pdf: rgb blob {index} has {actual} bytes, expected {expected}"
            ),
            PdfError::BadMaskLength {
                index,
                expected,
                actual,
            } => write!(
                f,
                "pdf: mask blob {index} has {actual} bytes, expected {expected}"
            ),
            PdfError::NoPages => write!(f, "pdf: no pages"),
            PdfError::BadFont(i) => write!(f, "pdf: font blob {i} is not a usable TrueType font"),
        }
    }
}

impl std::error::Error for PdfError {}

// ------------------------------------------------------------ helpers

/// The largest coordinate or length the writer puts on a page, in mm. A
/// value past it is clamped (a far point is still far, and the page box
/// clips it as the preview does); NaN is 0. Every producer's numbers pass
/// through this, so no `inf` or `NaN` reaches a content stream.
const LIMIT_MM: f64 = 1e6;

fn clamp_mm(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-LIMIT_MM, LIMIT_MM)
    }
}

/// A dash entry shorter than this (`tol::MAKING`, 0.01 mm) is no length.
const DASH_MIN_MM: f64 = 0.01;

fn fmt(v: f64) -> String {
    // A number that is not finite is never written: PDF has no inf or NaN.
    let v = if v.is_finite() { v } else { 0.0 };
    // PDF has no exponent notation; four decimals of a point is 3.5 µm.
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s
    }
}

/// A number with up to nine decimals, for a `cm` in font units, where a
/// unit is a small fraction of a point.
fn fine(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{v:.9}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn gray_str(g: f64) -> String {
    fmt(g.clamp(0.0, 1.0))
}

/// WinAnsi encoding of one char, or None when it has no code.
fn winansi(c: char) -> Option<u8> {
    let u = c as u32;
    if (0x20..0x7F).contains(&u) {
        return Some(u as u8);
    }
    if (0xA0..=0xFF).contains(&u) {
        return Some(u as u8);
    }
    Some(match c {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        _ => return None,
    })
}

/// Common typographic characters that WinAnsi lacks, mapped to a readable
/// stand-in rather than `?` (arrows and primes are the print title block's).
fn substitute(c: char) -> Option<&'static str> {
    Some(match c {
        '→' => "->",
        '←' => "<-",
        '↑' => "^",
        '↓' => "v",
        '″' => "\"",
        '′' => "'",
        '≈' => "~",
        '≤' => "<=",
        '≥' => ">=",
        '−' => "-",
        _ => return None,
    })
}

/// Encode a string to WinAnsi bytes with substitutions; unknowns become `?`.
/// (Used for the document title, where only one font applies.)
fn encode_text(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    // Default-ignorable characters draw nothing and take no width.
    for c in text.chars().filter(|&c| !fonts::is_ignorable(c)) {
        if let Some(b) = winansi(c) {
            out.push(b);
        } else if let Some(s) = substitute(c) {
            out.extend(s.bytes());
        } else {
            out.push(b'?');
        }
    }
    out
}

/// Decision 17: an info string as today's WinAnsi bytes when every
/// character has a WinAnsi code, else UTF-16BE with a byte-order mark.
fn encode_info(text: &str) -> Vec<u8> {
    if text.chars().all(|c| winansi(c).is_some()) {
        return encode_text(text);
    }
    let mut out = vec![0xFE, 0xFF];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out
}

/// The core-14 fonts a text run can use. Symbol carries the arrows and
/// primes WinAnsi lacks; ZapfDingbats carries the scissors ("✂ trim").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Font {
    Regular,
    Bold,
    Symbol,
    Dingbats,
}

impl Font {
    fn resource(self) -> &'static str {
        match self {
            Font::Regular => "F1",
            Font::Bold => "F2",
            Font::Symbol => "F3",
            Font::Dingbats => "F4",
        }
    }
}

/// Symbol-font code and advance width (1/1000 em) for the glyphs the page
/// furniture uses (Adobe Symbol AFM).
fn symbol_glyph(c: char) -> Option<(u8, u16)> {
    Some(match c {
        '←' => (0xAC, 987),
        '↑' => (0xAD, 603),
        '→' => (0xAE, 987),
        '↓' => (0xAF, 603),
        '′' => (0xA2, 247),
        '″' => (0xB2, 411),
        '≈' => (0xBB, 549),
        '≤' => (0xA3, 549),
        '≥' => (0xB3, 549),
        _ => return None,
    })
}

/// ZapfDingbats code and advance width for the glyphs the furniture uses.
fn dingbat_glyph(c: char) -> Option<(u8, u16)> {
    Some(match c {
        '✂' => (0x22, 961),
        '✁' => (0x21, 974),
        '✃' => (0x23, 974),
        '✄' => (0x24, 980),
        _ => return None,
    })
}

/// A run of same-font bytes with its advance width in 1/1000 em.
struct Run {
    font: Font,
    bytes: Vec<u8>,
    width_units: f64,
}

/// Split text into font runs: WinAnsi in Helvetica(-Bold), arrows/primes in
/// Symbol, scissors in ZapfDingbats, readable ASCII stand-ins for anything
/// else those three lack, `?` last. Default-ignorable characters are dropped.
fn encode_runs(text: &str, bold: bool) -> Vec<Run> {
    let base = if bold { Font::Bold } else { Font::Regular };
    let table = if bold {
        &HELVETICA_BOLD_WIDTHS
    } else {
        &HELVETICA_WIDTHS
    };
    let base_width = |b: u8| -> f64 {
        if (32..=126).contains(&b) {
            table[(b - 32) as usize] as f64
        } else {
            556.0
        }
    };
    let mut runs: Vec<Run> = Vec::new();
    let mut push = |font: Font, bytes: &[u8], width: f64| {
        if let Some(last) = runs.last_mut().filter(|last| last.font == font) {
            last.bytes.extend_from_slice(bytes);
            last.width_units += width;
            return;
        }
        runs.push(Run {
            font,
            bytes: bytes.to_vec(),
            width_units: width,
        });
    };
    // Default-ignorable characters draw nothing and take no width.
    for c in text.chars().filter(|&c| !fonts::is_ignorable(c)) {
        if let Some(b) = winansi(c) {
            push(base, &[b], base_width(b));
        } else if let Some((code, w)) = symbol_glyph(c) {
            push(Font::Symbol, &[code], w as f64);
        } else if let Some((code, w)) = dingbat_glyph(c) {
            push(Font::Dingbats, &[code], w as f64);
        } else if let Some(sub) = substitute(c) {
            let w: f64 = sub.bytes().map(base_width).sum();
            push(base, sub.as_bytes(), w);
        } else {
            push(base, b"?", base_width(b'?'));
        }
    }
    runs
}

/// Helvetica / Helvetica-Bold advance widths (1/1000 em) for codes 32..=126,
/// from the Adobe core-14 AFMs.
const HELVETICA_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
const HELVETICA_BOLD_WIDTHS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];

/// Width of a string in mm at a font size (mm).
pub fn text_width_mm(text: &str, size_mm: f64, bold: bool) -> f64 {
    encode_runs(text, bold)
        .iter()
        .map(|r| r.width_units)
        .sum::<f64>()
        / 1000.0
        * size_mm
}

/// A text item's string as both writers and `plan` read it: U+0009 to
/// U+000D, U+0085, U+2028 and U+2029 become a space, and every other
/// control character (Cc) is removed. Runs of spaces stay.
pub(crate) fn clean_text(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(char::is_control) && !text.contains(['\u{2028}', '\u{2029}']) {
        return std::borrow::Cow::Borrowed(text);
    }
    text.chars()
        .filter_map(|c| match c {
            '\u{9}'..='\u{D}' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect::<String>()
        .into()
}

fn pdf_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() + 2);
    s.push('(');
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(b as char);
            }
            0x20..=0x7E => s.push(b as char),
            _ => {
                let _ = write!(s, "\\{b:03o}");
            }
        }
    }
    s.push(')');
    s
}

fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// The Flate (zlib) encoding `build` applies to an [`Item::Rgb`] blob. Give
/// the result to [`Item::RgbFlate`] to keep a large image compressed until
/// the PDF is built.
pub fn compress_rgb(rgb: &[u8]) -> Vec<u8> {
    deflate(rgb)
}

// -------------------------------------------------------- content stream

struct PageBuild {
    content: String,
    /// XObject names → object numbers, in order.
    xobjects: Vec<(String, usize)>,
}

/// Image objects already written, by (blob, width, height, JPEG,
/// precompressed) → object number.
type SharedImages = std::collections::BTreeMap<(usize, u32, u32, bool, bool), usize>;

fn build_page(
    page: &PageSpec,
    blobs: &[&[u8]],
    image_objects: &mut Vec<(usize, Vec<u8>, String)>,
    shared_images: &mut SharedImages,
    next_obj: &mut usize,
    mut emb: Option<&mut embed::Embedder<'_>>,
) -> Result<PageBuild, PdfError> {
    let h = page.h_mm * PT_PER_MM;
    let pt = |mm: f64| clamp_mm(mm) * PT_PER_MM;
    // top-left mm → PDF pt (bottom-left origin)
    let px = |x_mm: f64| pt(x_mm);
    let py = |y_mm: f64| h - pt(y_mm);
    let mut c = String::new();
    let mut xobjects: Vec<(String, usize)> = Vec::new();
    for item in &page.items {
        match item {
            Item::Jpeg {
                data,
                w,
                h: ih,
                rect,
            }
            | Item::Rgb {
                data,
                w,
                h: ih,
                rect,
            }
            | Item::RgbFlate {
                data,
                w,
                h: ih,
                rect,
            } => {
                let bytes = *blobs.get(*data).ok_or(PdfError::MissingBlob(*data))?;
                let is_jpeg = matches!(item, Item::Jpeg { .. });
                let precompressed = matches!(item, Item::RgbFlate { .. });
                if !is_jpeg && !precompressed {
                    let expected = (*w as usize) * (*ih as usize) * 3;
                    if bytes.len() != expected {
                        return Err(PdfError::BadRgbLength {
                            index: *data,
                            expected,
                            actual: bytes.len(),
                        });
                    }
                }
                // One image object for every item drawing the same blob the
                // same way, on this page or another.
                let key = (*data, *w, *ih, is_jpeg, precompressed);
                let draw = |c: &mut String, name: &str| {
                    let _ = writeln!(
                        c,
                        "q {} 0 0 {} {} {} cm /{} Do Q",
                        fmt(pt(rect.w)),
                        fmt(pt(rect.h)),
                        fmt(px(rect.x)),
                        fmt(py(rect.y + rect.h)),
                        name
                    );
                };
                if let Some(&obj) = shared_images.get(&key) {
                    let name = format!("Im{obj}");
                    if !xobjects.iter().any(|(_, n)| *n == obj) {
                        xobjects.push((name.clone(), obj));
                    }
                    draw(&mut c, &name);
                    continue;
                }
                let obj = *next_obj;
                *next_obj += 1;
                shared_images.insert(key, obj);
                let name = format!("Im{obj}");
                let (stream, dict) = if is_jpeg {
                    (
                        bytes.to_vec(),
                        format!(
                            "/Type /XObject /Subtype /Image /Width {w} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"
                        ),
                    )
                } else {
                    (
                        if precompressed {
                            bytes.to_vec()
                        } else {
                            deflate(bytes)
                        },
                        format!(
                            "/Type /XObject /Subtype /Image /Width {w} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode"
                        ),
                    )
                };
                image_objects.push((obj, stream, dict));
                xobjects.push((name.clone(), obj));
                draw(&mut c, &name);
            }
            Item::Mask {
                x_mm,
                y_mm,
                align,
                rotate_deg,
                w_mm,
                ascent_mm,
                descent_mm,
                blob,
                px_w,
                px_h,
                gray,
            } => {
                let alpha = *blobs.get(*blob).ok_or(PdfError::MissingBlob(*blob))?;
                let expected = (*px_w as u64)
                    .checked_mul(*px_h as u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(usize::MAX);
                if alpha.len() != expected {
                    return Err(PdfError::BadMaskLength {
                        index: *blob,
                        expected,
                        actual: alpha.len(),
                    });
                }
                if expected == 0 {
                    continue;
                }
                // Object numbers: the gray image, then its alpha image.
                let img_obj = *next_obj;
                let mask_obj = img_obj + 1;
                *next_obj += 2;
                let name = format!("Im{img_obj}");
                let level = (gray.clamp(0.0, 1.0) * 255.0).round() as u8;
                let fill = vec![level; expected];
                let dict = |extra: &str| {
                    format!(
                        "/Type /XObject /Subtype /Image /Width {px_w} /Height {px_h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode{extra}"
                    )
                };
                image_objects.push((
                    img_obj,
                    deflate(&fill),
                    dict(&format!(" /SMask {mask_obj} 0 R")),
                ));
                image_objects.push((mask_obj, deflate(alpha), dict("")));
                xobjects.push((name.clone(), img_obj));
                let shift = match align {
                    Align::Left => 0.0,
                    Align::Center => w_mm / 2.0,
                    Align::Right => *w_mm,
                };
                // Same screen-space rotation as Text: baseline direction
                // (cos r, -sin r) in PDF space, glyph-up (sin r, cos r).
                let (sr, cr) = rotate_deg.to_radians().sin_cos();
                let x0 = x_mm - shift * cr;
                let y0 = y_mm - shift * sr;
                let (w_pt, h_pt) = (pt(*w_mm), pt(ascent_mm + descent_mm));
                let d_pt = pt(*descent_mm);
                let _ = writeln!(
                    c,
                    "q {} {} {} {} {} {} cm /{} Do Q",
                    fmt(w_pt * cr),
                    fmt(-w_pt * sr),
                    fmt(h_pt * sr),
                    fmt(h_pt * cr),
                    fmt(px(x0) - d_pt * sr),
                    fmt(py(y0) - d_pt * cr),
                    name
                );
            }
            Item::Path {
                segs,
                width_mm,
                dash,
                gray,
                clip,
            } => {
                if segs.is_empty() {
                    continue;
                }
                let _ = write!(c, "q ");
                if let Some(r) = clip {
                    let _ = write!(
                        c,
                        "{} {} {} {} re W n ",
                        fmt(px(r.x)),
                        fmt(py(r.y + r.h)),
                        fmt(pt(r.w)),
                        fmt(pt(r.h))
                    );
                }
                let _ = write!(c, "{} G {} w 1 J 1 j ", gray_str(*gray), fmt(pt(*width_mm)));
                // A dash with no entry of a real length is a solid line: a
                // PDF dash array of zeros is an error.
                match dash {
                    Some(d) if d.iter().any(|v| clamp_mm(*v) >= DASH_MIN_MM) => {
                        let arr: Vec<String> = d.iter().map(|v| fmt(pt(v.max(0.0)))).collect();
                        let _ = write!(c, "[{}] 0 d ", arr.join(" "));
                    }
                    _ => {
                        let _ = write!(c, "[] 0 d ");
                    }
                }
                for s in segs {
                    let _ = write!(
                        c,
                        "{} {} m {} {} l ",
                        fmt(px(s[0])),
                        fmt(py(s[1])),
                        fmt(px(s[2])),
                        fmt(py(s[3]))
                    );
                }
                let _ = writeln!(c, "S Q");
            }
            Item::Shape {
                ops,
                fill,
                stroke,
                width_mm,
            } => {
                // Nothing to paint: write no path at all (no dangling
                // construction before a Q).
                if ops.is_empty() || (fill.is_none() && stroke.is_none()) {
                    continue;
                }
                // The host checks every number before it gets here. Here a
                // coordinate past the limit is clamped to it (so it still
                // runs off the page, as in the preview) and NaN is 0, so no
                // NaN or inf reaches the content stream.
                let fin = clamp_mm;
                let _ = write!(c, "q ");
                if let Some(f) = fill {
                    let _ = write!(c, "{} g ", gray_str(fin(*f)));
                }
                if let Some(s) = stroke {
                    let _ = write!(c, "{} G {} w ", gray_str(fin(*s)), fmt(pt(fin(*width_mm))));
                }
                for op in ops {
                    match *op {
                        ShapeOp::Move(x, y) => {
                            let _ = write!(c, "{} {} m ", fmt(px(fin(x))), fmt(py(fin(y))));
                        }
                        ShapeOp::Line(x, y) => {
                            let _ = write!(c, "{} {} l ", fmt(px(fin(x))), fmt(py(fin(y))));
                        }
                        ShapeOp::Cubic(x1, y1, x2, y2, x, y) => {
                            let _ = write!(
                                c,
                                "{} {} {} {} {} {} c ",
                                fmt(px(fin(x1))),
                                fmt(py(fin(y1))),
                                fmt(px(fin(x2))),
                                fmt(py(fin(y2))),
                                fmt(px(fin(x))),
                                fmt(py(fin(y)))
                            );
                        }
                        ShapeOp::Close => {
                            let _ = write!(c, "h ");
                        }
                    }
                }
                let paint = match (fill.is_some(), stroke.is_some()) {
                    (true, true) => "B",
                    (true, false) => "f",
                    _ => "S",
                };
                let _ = writeln!(c, "{paint} Q");
            }
            Item::Rect {
                rect,
                stroke_mm,
                fill_gray,
                gray,
            } => {
                let _ = write!(c, "q ");
                let op = match (stroke_mm, fill_gray) {
                    (Some(sw), Some(fg)) => {
                        let _ = write!(
                            c,
                            "{} G {} g {} w ",
                            gray_str(*gray),
                            gray_str(*fg),
                            fmt(pt(*sw))
                        );
                        "B"
                    }
                    (Some(sw), None) => {
                        let _ = write!(c, "{} G {} w ", gray_str(*gray), fmt(pt(*sw)));
                        "S"
                    }
                    (None, Some(fg)) => {
                        let _ = write!(c, "{} g ", gray_str(*fg));
                        "f"
                    }
                    (None, None) => "n",
                };
                let _ = writeln!(
                    c,
                    "{} {} {} {} re {} Q",
                    fmt(px(rect.x)),
                    fmt(py(rect.y + rect.h)),
                    fmt(pt(rect.w)),
                    fmt(pt(rect.h)),
                    op
                );
            }
            Item::Text {
                x,
                y,
                size_mm,
                bold,
                text,
                gray,
                align,
                rotate_deg,
                builtin,
            } => {
                let text = &*clean_text(text);
                let embedded = emb.as_deref_mut().filter(|_| !*builtin);
                // Decision 14: marks drawn as paths, and their font units.
                let mut marks = (String::new(), 1000.0);
                let (shown, width_mm) = if let Some(e) = embedded {
                    // Decision 12: shaped, in visual order, advances summed.
                    let Some(laid) = e.layout(text, pt(*size_mm), *bold) else {
                        continue;
                    };
                    marks = (laid.marks, laid.units_per_em);
                    (laid.shown, laid.width_mm)
                } else {
                    let runs = encode_runs(text, *bold);
                    if runs.iter().all(|r| r.bytes.is_empty()) {
                        continue;
                    }
                    let width_mm =
                        runs.iter().map(|r| r.width_units).sum::<f64>() / 1000.0 * size_mm;
                    let size_pt = fmt(pt(*size_mm));
                    let mut shown = String::new();
                    for r in &runs {
                        let _ = write!(
                            shown,
                            " /{} {} Tf {} Tj",
                            r.font.resource(),
                            size_pt,
                            pdf_string(&r.bytes)
                        );
                    }
                    (shown, width_mm)
                };
                let shift = match align {
                    Align::Left => 0.0,
                    Align::Center => width_mm / 2.0,
                    Align::Right => width_mm,
                };
                // The text matrix's linear part and origin, for the marks.
                let k = pt(*size_mm) / marks.1;
                let (linear, origin) = if rotate_deg.abs() < 1e-9 {
                    let origin = format!("{} {}", fmt(px(x - shift)), fmt(py(*y)));
                    let _ = writeln!(c, "BT {} g {origin} Td{} ET", gray_str(*gray), shown);
                    ([1.0, 0.0, 0.0, 1.0], origin)
                } else {
                    // Screen-space rotation (y down, clockwise positive) →
                    // PDF text matrix (y up): baseline direction (cos r,
                    // -sin r), glyph-up direction (sin r, cos r). The align
                    // shift moves the start back along the baseline.
                    let r = rotate_deg.to_radians();
                    let (sr, cr) = r.sin_cos();
                    let x0 = x - shift * cr;
                    let y0 = y - shift * sr;
                    let origin = format!("{} {}", fmt(px(x0)), fmt(py(y0)));
                    let _ = writeln!(
                        c,
                        "BT {} g {} {} {} {} {origin} Tm{} ET",
                        gray_str(*gray),
                        fmt(cr),
                        fmt(-sr),
                        fmt(sr),
                        fmt(cr),
                        shown
                    );
                    ([cr, -sr, sr, cr], origin)
                };
                if !marks.0.is_empty() {
                    // After the item's `ET`: one block in font units.
                    let _ = write!(c, "q {} g", gray_str(*gray));
                    for v in linear {
                        let _ = write!(c, " {}", fine(v * k));
                    }
                    let _ = write!(c, " {origin} cm\n{}Q\n", marks.0);
                }
            }
        }
    }
    Ok(PageBuild {
        content: c,
        xobjects,
    })
}

/// Build the PDF bytes. `blobs[i]` backs `Item::Jpeg`/`Item::Rgb` with
/// `data == i`, and the font files `spec.fonts` names.
pub fn build(spec: &PdfSpec, blobs: &[&[u8]]) -> Result<Vec<u8>, PdfError> {
    if spec.pages.is_empty() {
        return Err(PdfError::NoPages);
    }
    // Object numbering: 1 catalog, 2 pages, 3 info, 4 Helvetica, 5 Helvetica-Bold,
    // 6 Symbol, 7 ZapfDingbats, then per page: page object, content stream,
    // then image objects; in embedded mode, the font objects last.
    let mut objects: Vec<(usize, Vec<u8>)> = Vec::new(); // (obj number, full body incl. "N 0 obj ... endobj")
    let mut next_obj = 8usize;
    let mut page_obj_numbers: Vec<usize> = Vec::new();

    // Embedded mode (decision 15) lays out every page first, so the fonts
    // can be subset and numbered before any page dictionary is written.
    let mut emb = if spec.fonts.is_empty() {
        None
    } else {
        Some(embed::Embedder::new(&spec.fonts, blobs)?)
    };
    let mut built_pages = Vec::with_capacity(spec.pages.len());
    let mut shared_images = SharedImages::new();
    for page in &spec.pages {
        let page_obj = next_obj;
        next_obj += 1;
        let content_obj = next_obj;
        next_obj += 1;
        let mut image_objects: Vec<(usize, Vec<u8>, String)> = Vec::new();
        let built = build_page(
            page,
            blobs,
            &mut image_objects,
            &mut shared_images,
            &mut next_obj,
            emb.as_mut(),
        )?;
        built_pages.push((page, page_obj, content_obj, built, image_objects));
    }
    let (embedded_fonts, font_bodies) = match emb {
        Some(e) => e.finish(&mut next_obj)?,
        None => (String::new(), Vec::new()),
    };

    let mut page_bodies: Vec<(usize, Vec<u8>)> = Vec::new();
    for (page, page_obj, content_obj, built, image_objects) in built_pages {
        let compressed = deflate(built.content.as_bytes());
        let mut xo = String::new();
        for (name, num) in &built.xobjects {
            let _ = write!(xo, "/{name} {num} 0 R ");
        }
        let w_pt = fmt(page.w_mm * PT_PER_MM);
        let h_pt = fmt(page.h_mm * PT_PER_MM);
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt} {h_pt}] /Contents {content_obj} 0 R /Resources << /Font << /F1 4 0 R /F2 5 0 R /F3 6 0 R /F4 7 0 R{embedded_fonts} >> /XObject << {xo}>> /ProcSet [/PDF /Text /ImageC] >> >>"
        );
        page_bodies.push((page_obj, obj_body(page_obj, page_dict.as_bytes(), None)));
        page_bodies.push((
            content_obj,
            obj_body(
                content_obj,
                format!("<< /Length {} /Filter /FlateDecode >>", compressed.len()).as_bytes(),
                Some(&compressed),
            ),
        ));
        for (num, stream, dict) in image_objects {
            page_bodies.push((
                num,
                obj_body(
                    num,
                    format!("<< {dict} /Length {} >>", stream.len()).as_bytes(),
                    Some(&stream),
                ),
            ));
        }
        page_obj_numbers.push(page_obj);
    }
    page_bodies.extend(font_bodies);

    let kids: Vec<String> = page_obj_numbers
        .iter()
        .map(|n| format!("{n} 0 R"))
        .collect();
    objects.push((1, obj_body(1, b"<< /Type /Catalog /Pages 2 0 R >>", None)));
    objects.push((
        2,
        obj_body(
            2,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                kids.len()
            )
            .as_bytes(),
            None,
        ),
    ));
    let title = pdf_string(&encode_info(&clean_text(&spec.title)));
    objects.push((
        3,
        obj_body(
            3,
            format!("<< /Title {title} /Producer (Hew) /Creator (Hew) >>").as_bytes(),
            None,
        ),
    ));
    objects.push((
        4,
        obj_body(
            4,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            None,
        ),
    ));
    objects.push((5, obj_body(5, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>", None)));
    // Symbol and ZapfDingbats use their built-in encodings (no /Encoding).
    objects.push((
        6,
        obj_body(
            6,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>",
            None,
        ),
    ));
    objects.push((
        7,
        obj_body(
            7,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>",
            None,
        ),
    ));
    objects.extend(page_bodies);
    objects.sort_by_key(|(n, _)| *n);

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let count = objects.len() + 1;
    let mut offsets = vec![0usize; count];
    for (n, body) in &objects {
        offsets[*n] = out.len();
        out.extend_from_slice(body);
    }
    let xref_at = out.len();
    let mut xref = format!("xref\n0 {count}\n0000000000 65535 f \n");
    for off in offsets.iter().skip(1) {
        let _ = writeln!(xref, "{off:010} 00000 n ");
    }
    // Trailing space + newline per entry: exactly 20 bytes ("nnnnnnnnnn ggggg n \n").
    xref = xref.replace(" \n", " \r\n").replace(" \r\n", " \n");
    out.extend_from_slice(xref.as_bytes());
    let trailer = format!(
        "trailer\n<< /Size {count} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref_at}\n%%EOF\n"
    );
    out.extend_from_slice(trailer.as_bytes());
    Ok(out)
}

fn obj_body(num: usize, dict: &[u8], stream: Option<&[u8]>) -> Vec<u8> {
    let mut b = Vec::with_capacity(dict.len() + stream.map_or(0, |s| s.len()) + 32);
    b.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
    b.extend_from_slice(dict);
    b.push(b'\n');
    if let Some(s) = stream {
        b.extend_from_slice(b"stream\n");
        b.extend_from_slice(s);
        b.extend_from_slice(b"\nendstream\n");
    }
    b.extend_from_slice(b"endobj\n");
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_page(items: Vec<Item>) -> PdfSpec {
        PdfSpec {
            title: "Test — “quotes” → arrows".into(),
            pages: vec![PageSpec {
                w_mm: 215.9,
                h_mm: 279.4,
                items,
            }],
            fonts: Vec::new(),
        }
    }

    #[test]
    fn structure_is_well_formed_and_deterministic() {
        let spec = one_page(vec![
            Item::Rect {
                rect: Rect {
                    x: 10.0,
                    y: 10.0,
                    w: 100.0,
                    h: 100.0,
                },
                stroke_mm: Some(0.35),
                fill_gray: None,
                gray: 0.0,
            },
            Item::Path {
                segs: vec![[0.0, 0.0, 10.0, 10.0]],
                width_mm: 0.2,
                dash: Some(vec![1.5, 1.0]),
                gray: 0.35,
                clip: Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 50.0,
                    h: 50.0,
                }),
            },
            Item::Text {
                x: 100.0,
                y: 200.0,
                size_mm: 3.0,
                bold: true,
                text: "Page 1 of 6 · Tile B2".into(),
                gray: 0.0,
                align: Align::Center,
                rotate_deg: 0.0,
                builtin: false,
            },
        ]);
        let a = build(&spec, &[]).unwrap();
        let b = build(&spec, &[]).unwrap();
        assert_eq!(a, b);
        let text = String::from_utf8_lossy(&a);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/MediaBox [0 0 612 792]"));
        assert!(text.contains("/Count 1"));
        // The title holds → , so it is UTF-16BE with a byte-order mark
        // (decision 17), escaped as octal by `pdf_string`.
        assert!(text.contains("/Title (\\376\\377\\000T\\000e"), "title");
        assert!(text.ends_with("%%EOF\n"));
        // xref offsets are BYTE offsets that land on "N 0 obj" (the lossy
        // string above is only for the ASCII checks — streams are binary).
        let tail = String::from_utf8_lossy(&a[a.len() - 64..]).to_string();
        let xref_at: usize = tail
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .trim_end_matches("\n%%EOF\n")
            .trim()
            .parse()
            .unwrap();
        assert!(a[xref_at..].starts_with(b"xref"));
        let table = String::from_utf8_lossy(&a[xref_at..]).to_string();
        for (i, line) in table.lines().skip(2).enumerate() {
            if line.starts_with("trailer") {
                break;
            }
            if i == 0 {
                continue; // the free entry
            }
            let off: usize = line[..10].parse().unwrap();
            let head = format!("{i} 0 obj");
            assert!(a[off..].starts_with(head.as_bytes()), "object {i} at {off}");
        }
    }

    #[test]
    fn a_precompressed_image_builds_the_same_pdf_as_raw_pixels() {
        let (w, h) = (4u32, 3u32);
        let px: Vec<u8> = (0..w * h * 3).map(|i| (i * 7 % 251) as u8).collect();
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        let raw = one_page(vec![Item::Rgb {
            data: 0,
            w,
            h,
            rect,
        }]);
        let flat = one_page(vec![Item::RgbFlate {
            data: 0,
            w,
            h,
            rect,
        }]);
        let z = compress_rgb(&px);
        assert_eq!(build(&raw, &[&px]).unwrap(), build(&flat, &[&z]).unwrap());
        assert_eq!(
            miniz_oxide::inflate::decompress_to_vec_zlib(&z).unwrap(),
            px
        );
        assert_eq!(build(&flat, &[]).unwrap_err(), PdfError::MissingBlob(0));
    }

    #[test]
    fn images_need_matching_blobs() {
        let spec = one_page(vec![Item::Rgb {
            data: 0,
            w: 2,
            h: 2,
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
        }]);
        assert_eq!(build(&spec, &[]).unwrap_err(), PdfError::MissingBlob(0));
        assert!(matches!(
            build(&spec, &[&[0u8; 5]]).unwrap_err(),
            PdfError::BadRgbLength { .. }
        ));
        let ok = build(&spec, &[&[255u8; 12]]).unwrap();
        assert!(String::from_utf8_lossy(&ok).contains("/Filter /FlateDecode"));
        let jpeg = one_page(vec![Item::Jpeg {
            data: 0,
            w: 2,
            h: 2,
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
        }]);
        let ok = build(&jpeg, &[b"\xFF\xD8fake"]).unwrap();
        assert!(String::from_utf8_lossy(&ok).contains("/Filter /DCTDecode"));
    }

    #[test]
    fn text_encodes_winansi_with_substitutions() {
        assert_eq!(encode_text("½ × é"), vec![0xBD, b' ', 0xD7, b' ', 0xE9]);
        // Decision 17: an info string with a character WinAnsi lacks is
        // UTF-16BE with a byte-order mark; an all-WinAnsi one is as before.
        assert_eq!(
            encode_info("→ B3"),
            vec![0xFE, 0xFF, 0x21, 0x92, 0, b' ', 0, b'B', 0, b'3']
        );
        assert_eq!(
            encode_info("日本"),
            vec![0xFE, 0xFF, 0x65, 0xE5, 0x67, 0x2C]
        );
        assert_eq!(encode_info("½ × é"), encode_text("½ × é"));
        // Furniture runs: arrows go to Symbol, scissors to ZapfDingbats,
        // the rest stays Helvetica; adjacent same-font chars merge.
        let runs = encode_runs("→ B3", false);
        assert_eq!(runs.len(), 2);
        assert_eq!(
            (runs[0].font, runs[0].bytes.as_slice()),
            (Font::Symbol, &[0xAEu8][..])
        );
        assert_eq!(
            (runs[1].font, runs[1].bytes.as_slice()),
            (Font::Regular, &b" B3"[..])
        );
        let runs = encode_runs("✂ trim", true);
        assert_eq!(runs[0].font, Font::Dingbats);
        assert_eq!(runs[0].bytes, vec![0x22]);
        assert_eq!(runs[1].font, Font::Bold);
        // 1′-0″ keeps its primes as Symbol glyphs, and the width counts them.
        let w = text_width_mm("1′", 1.0, false);
        assert!((w - (556.0 + 247.0) / 1000.0).abs() < 1e-9);
        assert_eq!(pdf_string(b"a(b)\\"), "(a\\(b\\)\\\\)");
        // Helvetica "Hew" = H 722 + e 556 + w 722 = 2000 units → 2 mm at 1 mm.
        assert!((text_width_mm("Hew", 1.0, false) - 2.0).abs() < 1e-9);
    }

    /// `PDFWRITE_DUMP=/path/out.pdf cargo test -p pdfwrite -- --ignored` writes
    /// a sample for an external validator (`qpdf --check`, a viewer).
    #[test]
    #[ignore]
    fn dump_sample() {
        let Ok(path) = std::env::var("PDFWRITE_DUMP") else {
            return;
        };
        let mut rgb = Vec::new();
        for y in 0..64u32 {
            for x in 0..64u32 {
                let v = if (x / 8 + y / 8) % 2 == 0 {
                    40u8
                } else {
                    220u8
                };
                rgb.extend_from_slice(&[v, v, v]);
            }
        }
        let spec = PdfSpec {
            title: "pdfwrite sample".into(),
            pages: vec![
                PageSpec {
                    w_mm: 215.9,
                    h_mm: 279.4,
                    items: vec![
                        Item::Rgb {
                            data: 0,
                            w: 64,
                            h: 64,
                            rect: Rect {
                                x: 20.0,
                                y: 20.0,
                                w: 60.0,
                                h: 60.0,
                            },
                        },
                        Item::Rect {
                            rect: Rect {
                                x: 12.7,
                                y: 12.7,
                                w: 190.5,
                                h: 241.0,
                            },
                            stroke_mm: Some(0.2),
                            fill_gray: None,
                            gray: 0.35,
                        },
                        Item::Path {
                            segs: vec![[57.95, 100.0, 157.95, 100.0], [57.95, 100.0, 57.95, 200.0]],
                            width_mm: 0.35,
                            dash: None,
                            gray: 0.0,
                            clip: None,
                        },
                        Item::Path {
                            segs: vec![[57.95, 200.0, 157.95, 200.0]],
                            width_mm: 0.25,
                            dash: Some(vec![1.5, 1.0]),
                            gray: 0.0,
                            clip: None,
                        },
                        Item::Text {
                            x: 107.95,
                            y: 260.0,
                            size_mm: 3.0,
                            bold: true,
                            text: "1:1 — 100 mm square, → arrows, ½ in".into(),
                            gray: 0.0,
                            align: Align::Center,
                            rotate_deg: 0.0,
                            builtin: false,
                        },
                        Item::Text {
                            x: 12.7,
                            y: 270.0,
                            size_mm: 2.4,
                            bold: false,
                            text: "Page 1 of 1 · Hew".into(),
                            gray: 0.35,
                            align: Align::Left,
                            rotate_deg: 0.0,
                            builtin: false,
                        },
                    ],
                },
                PageSpec {
                    w_mm: 210.0,
                    h_mm: 297.0,
                    items: vec![Item::Text {
                        x: 105.0,
                        y: 148.5,
                        size_mm: 5.0,
                        bold: false,
                        text: "A4 second page".into(),
                        gray: 0.0,
                        align: Align::Center,
                        rotate_deg: 0.0,
                        builtin: false,
                    }],
                },
            ],
            fonts: Vec::new(),
        };
        std::fs::write(path, build(&spec, &[&rgb]).unwrap()).unwrap();
    }

    #[test]
    fn no_pages_is_an_error() {
        assert_eq!(
            build(&PdfSpec::default(), &[]).unwrap_err(),
            PdfError::NoPages
        );
    }
}
