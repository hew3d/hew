//! Binary + ASCII STL parsing: bytes → raw (unwelded) triangle soup.
//!
//! Hand-written on `std` (DESIGN §1 — no external STL crate). Every STL
//! triangle owns three private vertices (the format never shares an index
//! buffer), so [`Soup`] is deliberately "soup": every three positions
//! are one triangle, and no two triangles share a slot.
//! Welding (deduplicating coincident vertices) is [`crate::build`]'s job, not
//! this module's — that keeps detection/parsing format-only and geometry-free.
//!
//! Facet normals are read for binary files (they are fixed-width and free to
//! skip over) but never trusted or returned: STL normals are frequently
//! zero, unnormalized, or simply wrong, so orientation is always recovered
//! from topology downstream (`mesh_heal::orient_outward`), never from the
//! file (DEVELOPMENT.md rule 4 — we do not trust foreign normals).

use kernel::Point3;
use mesh_heal::F32_PRECISION;

use crate::StlError;

/// Byte length of the binary STL header (an 80-byte free-form comment).
const BINARY_HEADER_LEN: usize = 80;
/// Byte length of the little-endian `u32` triangle count that follows the header.
const BINARY_COUNT_LEN: usize = 4;
/// Byte offset where the triangle-count `u32` begins.
const BINARY_COUNT_OFFSET: usize = BINARY_HEADER_LEN;
/// Byte offset where the first triangle record begins.
const BINARY_BODY_OFFSET: usize = BINARY_HEADER_LEN + BINARY_COUNT_LEN;
/// Byte length of one binary triangle record: a normal (3×f32) + three
/// vertices (3×3×f32) + a `u16` attribute byte count, all little-endian.
const BINARY_RECORD_LEN: usize = 50;
/// Byte length of one `f32` LE coordinate.
const F32_LEN: usize = 4;

/// Unwelded triangle soup: triangle `i` owns `positions[3 * i..3 * i + 3]`.
pub(crate) struct Soup {
    pub positions: Vec<Point3>,
    /// How finely the file gives its coordinates, relative to the largest.
    pub precision: f64,
}

impl Soup {
    fn with_capacity(n: usize) -> Self {
        Soup {
            positions: Vec::with_capacity(3 * n),
            precision: F32_PRECISION,
        }
    }

    /// Whether the file held no triangle.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    fn push_triangle(&mut self, corners: [Point3; 3]) {
        self.positions.extend(corners);
    }
}

/// Triangles as an indexed list, for a caller that wants to look at them or
/// brings its own ([`crate::build::build_scene`]).
pub struct RawTriangles {
    pub positions: Vec<Point3>,
    pub faces: Vec<Vec<usize>>,
}

impl From<RawTriangles> for Soup {
    fn from(raw: RawTriangles) -> Self {
        let corners = raw.faces.iter().flat_map(|f| &f[..3]);
        Soup {
            positions: corners.map(|&i| raw.positions[i]).collect(),
            precision: F32_PRECISION,
        }
    }
}

/// How finely text gives a coordinate, relative to the largest, when none is
/// written with more than `digits` significant digits. Half a unit in the
/// last place on every axis moves a corner, and the plane through its face,
/// by less than twice that.
fn text_precision(digits: usize) -> f64 {
    let last_place = (1..digits).fold(1.0_f64, |unit, _| unit / 10.0);
    (2.0 * last_place).max(F32_PRECISION)
}

/// The significant digits `number` is written with.
fn significant_digits(number: &str) -> usize {
    let mantissa = number.split(['e', 'E']).next().unwrap_or(number);
    mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .skip_while(|&d| d == b'0')
        .count()
}

/// Parse STL bytes (binary or ASCII, auto-detected per DESIGN §2) into raw
/// triangle soup, plus any parse-level warnings (lenient-fallback /
/// truncation notices). Returns `Err(StlError::Parse)` when neither encoding
/// can make sense of the bytes. An empty-but-well-formed file (zero
/// triangles) is NOT an error here — [`crate::import`] maps that to
/// `StlError::Empty` once, in one place, covering both encodings.
pub fn parse(bytes: &[u8]) -> Result<(RawTriangles, Vec<String>), StlError> {
    let (Soup { positions, .. }, warnings) = parse_soup(bytes)?;
    let faces = (0..positions.len() / 3)
        .map(|i| vec![3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    Ok((RawTriangles { positions, faces }, warnings))
}

/// [`parse`], without the index lists.
pub(crate) fn parse_soup(bytes: &[u8]) -> Result<(Soup, Vec<String>), StlError> {
    let mut warnings = Vec::new();

    // Step 1: too short for even a binary header — the only chance is ASCII.
    if bytes.len() < BINARY_BODY_OFFSET {
        let raw = read_ascii(bytes, &mut warnings)?;
        return Ok((raw, warnings));
    }

    let declared_n = read_u32_le(bytes, BINARY_COUNT_OFFSET) as usize;

    // Step 2: the reliable discriminator — exact size identity. Deliberately
    // NOT gated on the header's leading bytes (some binary exporters write
    // the literal text "solid" into the 80-byte header, which would fool a
    // naive keyword check into misreading a binary file as ASCII).
    if let Some(expected_len) = exact_binary_len(declared_n)
        && bytes.len() == expected_len
    {
        return Ok((parse_binary(bytes, declared_n), warnings));
    }

    // Step 3: not an exact binary size — ASCII if it looks like text and
    // carries the `facet` token, or opens with `solid` in any case and has
    // no NUL byte (binary records are full of them), whatever encoding its
    // solid name is in.
    if std::str::from_utf8(bytes).is_ok_and(|text| text.contains("facet"))
        || is_ascii_stl_bytes(bytes)
    {
        let raw = read_ascii(bytes, &mut warnings)?;
        return Ok((raw, warnings));
    }

    // A writer that never went back to fill in the count leaves zero; the
    // file length then says how many records there are.
    let available_records = (bytes.len() - BINARY_BODY_OFFSET) / BINARY_RECORD_LEN;
    if declared_n == 0 && available_records > 0 {
        warnings.push(format!(
            "binary STL declares no triangles; read the {available_records} the file holds"
        ));
        return Ok((parse_binary(bytes, available_records), warnings));
    }

    // Step 4: lenient binary fallback — tolerate a size mismatch (trailing
    // junk, or a truncated file with fewer complete records than declared),
    // reading however many complete 50-byte records actually fit. Loud, per
    // DEVELOPMENT.md rule 4: the caller is told this file didn't match
    // cleanly.
    let used_n = declared_n.min(available_records);
    if used_n < declared_n {
        warnings.push(format!(
            "binary STL declares {declared_n} triangle{}, but only {used_n} complete record{} fit in the file; the file may be truncated",
            if declared_n == 1 { "" } else { "s" },
            if used_n == 1 { "" } else { "s" },
        ));
    } else {
        warnings.push(
            "file size did not exactly match the declared binary triangle count; \
             parsed as binary anyway, ignoring trailing bytes"
                .to_string(),
        );
    }
    Ok((parse_binary(bytes, used_n), warnings))
}

/// Whether `bytes` opens with `solid`, holds `facet` (both in any case) and
/// has no NUL byte.
fn is_ascii_stl_bytes(bytes: &[u8]) -> bool {
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let body = body.trim_ascii_start();
    body.get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"solid"))
        && !body.contains(&0)
        && body.windows(5).any(|w| w.eq_ignore_ascii_case(b"facet"))
}

fn unread_warning(unread: usize) -> Option<String> {
    (unread > 0).then(|| {
        format!(
            "{unread} triangle{} could not be read and {} left out, so a part may have gaps",
            if unread == 1 { "" } else { "s" },
            if unread == 1 { "was" } else { "were" },
        )
    })
}

/// `84 + 50*n`, or `None` on overflow (a hostile/corrupt `n` must never wrap).
fn exact_binary_len(n: usize) -> Option<usize> {
    n.checked_mul(BINARY_RECORD_LEN)
        .and_then(|body| body.checked_add(BINARY_BODY_OFFSET))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_f32_le(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Read `n` complete triangle records starting at [`BINARY_BODY_OFFSET`].
/// Callers guarantee `bytes.len() >= BINARY_BODY_OFFSET + n * BINARY_RECORD_LEN`.
fn parse_binary(bytes: &[u8], n: usize) -> Soup {
    let mut raw = Soup::with_capacity(n);
    for i in 0..n {
        let record = BINARY_BODY_OFFSET + i * BINARY_RECORD_LEN;
        // Skip the 3×f32 facet normal (12 bytes) — untrusted, never read
        // (see module docs).
        let mut v = record + 3 * F32_LEN;
        let mut verts = [Point3::ORIGIN; 3];
        for vert in &mut verts {
            let x = read_f32_le(bytes, v) as f64;
            let y = read_f32_le(bytes, v + F32_LEN) as f64;
            let z = read_f32_le(bytes, v + 2 * F32_LEN) as f64;
            *vert = Point3::new(x, y, z);
            v += 3 * F32_LEN;
        }
        // The trailing u16 attribute byte count is skipped implicitly — the
        // next record starts at record + BINARY_RECORD_LEN regardless.
        raw.push_triangle(verts);
    }
    raw
}

/// ASCII entry point that distinguishes "not STL at all" from "recognizably
/// STL-shaped but empty": fails outright (`StlError::Parse`) only when the
/// bytes carry no sign of being STL (no `solid`/`facet`/`vertex` keyword
/// anywhere) — zero-triangle text that DOES carry that structure (e.g.
/// `"solid empty\nendsolid empty\n"`) comes back `Ok` with empty
/// [`Soup`], and `crate::import`'s single zero-triangle check turns that
/// into `StlError::Empty` uniformly for both encodings, rather than this
/// module guessing Empty-vs-Parse itself. Bytes that are not UTF-8 (a solid
/// name in another encoding) are decoded lossily. Facets that cannot be read
/// are counted in `warnings`.
fn read_ascii(bytes: &[u8], warnings: &mut Vec<String>) -> Result<Soup, StlError> {
    let text = String::from_utf8_lossy(bytes);
    let (raw, unread) = parse_ascii_tokens(&text);
    warnings.extend(unread_warning(unread));
    if raw.is_empty() && !looks_like_stl_ascii(&text) {
        return Err(StlError::Parse(
            "no STL structure (a `solid`/`facet` keyword or a `vertex` line) was found".to_string(),
        ));
    }
    Ok(raw)
}

#[cfg(test)]
fn parse_ascii_or_fail(bytes: &[u8]) -> Result<Soup, StlError> {
    read_ascii(bytes, &mut Vec::new())
}

/// Whether `text` carries any sign of being ASCII STL — the spec's own
/// keywords, checked loosely (matching [`parse_ascii_tokens`]'s tolerance of
/// the surrounding grammar).
fn looks_like_stl_ascii(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("solid") || text.contains("facet") || text.contains("vertex")
}

/// The facet the ASCII scan is in.
#[derive(Default)]
struct OpenFacet {
    pending: Vec<Point3>,
    /// A `facet` keyword opened it.
    opened: bool,
    saw_vertex: bool,
    made_triangle: bool,
}

impl OpenFacet {
    /// End the facet, counting it in `unread` if vertices are left over or
    /// it named vertices and yielded no triangle.
    fn close(&mut self, unread: &mut usize) {
        if !self.pending.is_empty() || (self.opened && self.saw_vertex && !self.made_triangle) {
            *unread += 1;
        }
        self.pending.clear();
        (self.opened, self.saw_vertex, self.made_triangle) = (false, false, false);
    }
}

/// Token-scan ASCII parser: tolerant of the `solid`/`facet normal`/`outer
/// loop`/`endloop`/`endfacet`/`endsolid` keyword structure rather than
/// requiring it verbatim, in any case — it looks for every `vertex x y z`
/// token run, and every three within one facet make one triangle. A facet
/// boundary drops what is left over, so one unreadable vertex costs its own
/// facet and no other.
/// Always returns (possibly with zero triangles), with the number of facets
/// it could not read; see [`read_ascii`] for the Empty-vs-Parse decision.
fn parse_ascii_tokens(text: &str) -> (Soup, usize) {
    let mut unread = 0;
    let mut tokens = text.split_ascii_whitespace().peekable();
    let mut raw = Soup::with_capacity(0);
    let mut digits = 0;
    let mut facet = OpenFacet::default();

    while let Some(tok) = tokens.next() {
        let is = |keyword: &str| tok.eq_ignore_ascii_case(keyword);
        if is("facet") {
            facet.close(&mut unread);
            facet.opened = true;
        } else if is("endloop") || is("endfacet") || is("endsolid") {
            facet.close(&mut unread);
        } else if is("vertex") {
            facet.saw_vertex = true;
            // Take only tokens that are numbers, so a short line does not
            // swallow the keyword after it.
            let mut xyz = [0.0; 3];
            let mut read = 0;
            while read < 3 {
                let Some(t) = tokens.next_if(|t| t.parse::<f64>().is_ok()) else {
                    break;
                };
                xyz[read] = t.parse().unwrap_or_default();
                digits = digits.max(significant_digits(t));
                read += 1;
            }
            if read < 3 {
                continue;
            }
            facet.pending.push(Point3::new(xyz[0], xyz[1], xyz[2]));
            if let [a, b, c] = facet.pending[..] {
                raw.push_triangle([a, b, c]);
                facet.pending.clear();
                facet.made_triangle = true;
            }
        }
    }
    facet.close(&mut unread);
    raw.precision = text_precision(digits);

    (raw, unread)
}

#[cfg(test)]
mod specs {
    use super::*;

    #[test]
    fn exact_binary_len_overflow_is_none() {
        assert_eq!(exact_binary_len(usize::MAX), None);
    }

    #[test]
    fn ascii_parses_simple_triangle() {
        let text = "solid t\n\
                     facet normal 0 0 1\n\
                       outer loop\n\
                         vertex 0 0 0\n\
                         vertex 1 0 0\n\
                         vertex 0 1 0\n\
                       endloop\n\
                     endfacet\n\
                     endsolid t\n";
        let (raw, warnings) = parse_soup(text.as_bytes()).unwrap();
        assert_eq!(raw.positions.len(), 3);
        assert!(warnings.is_empty());
    }

    #[test]
    fn ascii_recognized_but_empty_is_ok_with_zero_faces() {
        let raw = parse_ascii_or_fail(b"solid empty\nendsolid empty\n").expect("recognized as STL");
        assert!(raw.is_empty());
    }

    #[test]
    fn ascii_with_no_stl_structure_at_all_is_parse_error() {
        assert!(parse_ascii_or_fail(b"hello world, this is not STL at all").is_err());
    }

    #[test]
    fn a_binary_file_with_solid_and_facet_in_its_header_and_a_tail_stays_binary() {
        let mut bytes = vec![0u8; BINARY_BODY_OFFSET + BINARY_RECORD_LEN + 3];
        bytes[..11].copy_from_slice(b"SOLID facet");
        bytes[BINARY_COUNT_OFFSET] = 1;
        // A coordinate byte no UTF-8 text holds, as float data nearly always has.
        bytes[BINARY_BODY_OFFSET + 3 * F32_LEN] = 0xFF;
        let (raw, warnings) = parse_soup(&bytes).unwrap();
        assert_eq!(raw.positions.len(), 3);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_solid_name_that_says_vertex_is_not_an_unreadable_facet() {
        let text = "solid vertex test\nfacet normal 0 0 1\nouter loop\n\
                    vertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\n\
                    endloop\nendfacet\nendsolid vertex test\n";
        let (raw, warnings) = parse_soup(text.as_bytes()).unwrap();
        assert_eq!(raw.positions.len(), 3);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    /// Text says how finely it was written; a binary file is always `f32`.
    #[test]
    fn precision_follows_the_digits_the_file_gives() {
        let read = |x: &str| {
            let text = format!("solid\nfacet\nvertex 0 0 0\nvertex {x} 0 0\nvertex 0 1 0\n");
            parse_ascii_tokens(&text).0.precision
        };
        assert!((read("12.34") - 2e-3).abs() < 1e-12);
        assert!((read("-0.001234e2") - 2e-3).abs() < 1e-12);
        assert_eq!(read("12.345678901"), F32_PRECISION);
    }
}
