//! Picking and checking an installed Japanese font, shared by the hosts
//! (docs/design/japanese-pdf-font.md D10 to D12). Each host finds the fonts
//! itself; nothing here reads the machine.

use crate::fonts::{self, Cmap, Face, FontRef, rd16, rd32};
use crate::{Align, Item, PageSpec, PdfSpec};

/// Hard ceiling on how many table records a single face's sfnt directory may
/// declare. Real-world fonts — including large CJK OpenType/CFF2 collections
/// (empirically: the macOS system `.ttc`s this module's own doc comment
/// cites top out well under 30 tables per face) — never come close to this;
/// the format's own field is a `u16`, technically allowing up to 65,535, but
/// nothing legitimate needs anywhere near that. A directory claiming more is
/// refused outright rather than trusted — see `extract_ttc_face`'s doc
/// comment for the memory-amplification story this guards against.
const MAX_TABLE_RECORDS: usize = 128;

/// Extracts face `face_index` out of a TrueType/OpenType COLLECTION
/// (`ttcf`) buffer into a standalone, freestanding sfnt buffer that a
/// normal single-face parser (opentype.js included) can read directly.
///
/// Why this exists, and why it is safe to ship (docs/design/3d-text-fonts.md's
/// ".ttc problem" investigation): opentype.js 1.3.4, this app's pinned
/// parser, cannot read a `ttcf` buffer AT ALL — empirically confirmed
/// against three real macOS system collections (Menlo.ttc,
/// AppleSDGothicNeo.ttc, Hiragino Sans GB.ttc): it throws "Unsupported
/// OpenType signature ttcf" regardless of face index, since its signature
/// switch only recognizes plain TrueType/CFF/WOFF. A naive byte-slice
/// starting at face N's own table directory does NOT work either
/// (empirically confirmed on the same three files: "cmap table version
/// should be 0" / "No valid cmap sub-tables found") — an sfnt table
/// directory's table offsets are absolute from the START OF THE WHOLE
/// FILE, not from the face's own directory, so slicing without rewriting
/// those offsets hands the parser tables at the wrong addresses. What DOES
/// work, confirmed empirically (all 26 faces across those same three
/// collections round-tripped through exactly this algorithm and re-parsed
/// with correct, renderable glyph outlines — checked by rendering a glyph
/// path from each result, not just a successful header parse), is this
/// mechanical repack: read face N's table directory, copy each table's
/// OPAQUE bytes (glyf/cmap/etc. contents are never reinterpreted or
/// modified) to fresh, contiguous, 4-byte-aligned offsets in a new buffer,
/// and write a fresh sfnt header + table directory pointing at those new
/// offsets. This is the standard "extract one face from a .ttc" operation
/// — what font tools call TTC splitting — not glyph-level font surgery, and
/// is exactly the "table-directory rewrite" the design doc's decision tree
/// called for over silently dropping every collection from the list.
pub fn extract_ttc_face(data: &[u8], face_index: u32) -> Result<Vec<u8>, String> {
    if data.len() < 4 || &data[0..4] != b"ttcf" {
        return Err("extract_ttc_face: not a ttcf buffer".into());
    }
    let num_fonts = rd32(data, 8).ok_or("extract_ttc_face: truncated ttcf header")?;
    if face_index >= num_fonts {
        return Err(format!(
            "extract_ttc_face: face index {face_index} out of range (numFonts={num_fonts})"
        ));
    }
    // Offsets come from the file, so no sum of them may overflow a 32-bit
    // `usize`.
    let dir_offset = (face_index as usize)
        .checked_mul(4)
        .and_then(|at| rd32(data.get(12..)?, at))
        .ok_or("extract_ttc_face: truncated offset table")? as usize;
    let dir = data
        .get(dir_offset..)
        .ok_or("extract_ttc_face: truncated sfnt header")?;

    let sfnt_version = dir
        .get(..4)
        .ok_or("extract_ttc_face: truncated sfnt header")?;
    let num_tables = rd16(dir, 4).ok_or("extract_ttc_face: truncated sfnt header")?;

    // A face with no tables at all is not a usable font (nothing downstream
    // — glyf/cmap/etc — could ever be found), and letting `num_tables == 0`
    // through would underflow the `range_shift` computation below (whose
    // minimum `search_range` is 16, but 0 tables' "occupied" span is
    // `0 * 16 = 0`) and panic in a debug/test build (adversarial-review
    // finding 2). Reject up front rather than let the arithmetic discover it.
    if num_tables == 0 {
        return Err("extract_ttc_face: sfnt directory declares zero tables".into());
    }
    // See `MAX_TABLE_RECORDS`'s doc comment: an absurd `numTables` is refused
    // outright, both because no legitimate font needs one and because it
    // bounds the padding-overhead term in the aggregate-size sanity check
    // below.
    if num_tables as usize > MAX_TABLE_RECORDS {
        return Err(format!(
            "extract_ttc_face: sfnt directory declares {num_tables} tables (max {MAX_TABLE_RECORDS})"
        ));
    }

    struct TableRecord<'d> {
        bytes: &'d [u8],
        tag: [u8; 4],
        checksum: u32,
        offset: u32,
        length: u32,
    }
    let mut records: Vec<TableRecord> = Vec::with_capacity(num_tables as usize);
    for i in 0..num_tables as usize {
        let rec = 12 + i * 16;
        let tag_bytes = dir
            .get(rec..rec + 4)
            .ok_or("extract_ttc_face: truncated table record")?;
        let mut tag = [0u8; 4];
        tag.copy_from_slice(tag_bytes);
        let checksum = rd32(dir, rec + 4).ok_or("extract_ttc_face: truncated table record")?;
        let offset = rd32(dir, rec + 8).ok_or("extract_ttc_face: truncated table record")?;
        let length = rd32(dir, rec + 12).ok_or("extract_ttc_face: truncated table record")?;
        // Bounds-check the referenced table data up front so the copy loop
        // below can slice without re-checking (and so a malformed/truncated
        // font fails typed here rather than panicking on a copy).
        let bytes = data
            .get(offset as usize..)
            .and_then(|d| d.get(..length as usize))
            .ok_or("extract_ttc_face: table data out of bounds")?;
        // Reject a record whose byte range overlaps any record already
        // accepted for this face (adversarial-review finding 1). Without
        // this, nothing stops multiple distinct records citing the SAME (or
        // overlapping) source range — each individually bounds-checked
        // above, but with no cap on how many can share one payload, so
        // `cursor` below (which sums every accepted record's length
        // unconditionally) can be driven arbitrarily far past `data.len()`.
        // With this guard, every ACCEPTED record's range is (a) fully
        // inside `data` and (b) disjoint from every other accepted record's
        // range, so the SUM of their lengths can never exceed `data.len()`
        // — that structural fact, not a chosen multiplier, is what bounds
        // the aggregate allocation below.
        for prior in &records {
            let (po, pl) = (u64::from(prior.offset), u64::from(prior.length));
            let (no, nl) = (u64::from(offset), u64::from(length));
            if no < po + pl && po < no + nl {
                return Err(format!(
                    "extract_ttc_face: table record {i} (tag {:?}) overlaps an earlier record's byte range",
                    String::from_utf8_lossy(&tag)
                ));
            }
        }
        records.push(TableRecord {
            bytes,
            tag,
            checksum,
            offset,
            length,
        });
    }

    // Standard sfnt binary-search header fields, recomputed for the new
    // (same) table count — copying the originals would also be valid since
    // numTables is unchanged, but deriving them keeps this function correct
    // even if a future caller ever drops/adds tables.
    let mut entry_selector: u16 = 0;
    while (1u32 << (entry_selector + 1)) <= num_tables as u32 {
        entry_selector += 1;
    }
    let search_range = (1u32 << entry_selector) * 16;
    let range_shift = num_tables as u32 * 16 - search_range;

    let header_size = 12 + num_tables as usize * 16;
    let mut cursor = header_size;
    let mut layout = Vec::with_capacity(records.len());
    for r in &records {
        let new_offset = cursor;
        cursor += r.length as usize;
        cursor = (cursor + 3) & !3; // pad to 4-byte boundary
        layout.push(new_offset);
    }

    // Defense-in-depth on top of the overlap rejection above: since every
    // accepted table record's range is disjoint and fully inside `data`,
    // the output can never legitimately need to be much bigger than the
    // input it was extracted from (the new header + the non-overlapping
    // table bytes it references + up to 3 padding bytes per table,
    // `MAX_TABLE_RECORDS`-bounded). If it somehow is, refuse rather than
    // allocate — this is the explicit belt to the overlap check's
    // suspenders, not the primary guard.
    let max_reasonable = data.len() + header_size + MAX_TABLE_RECORDS * 4;
    if cursor > max_reasonable {
        return Err(format!(
            "extract_ttc_face: computed output size {cursor} exceeds the sane bound {max_reasonable} for a {}-byte input",
            data.len()
        ));
    }

    let mut out = vec![0u8; cursor];
    out[0..4].copy_from_slice(sfnt_version);
    out[4..6].copy_from_slice(&num_tables.to_be_bytes());
    out[6..8].copy_from_slice(&(search_range as u16).to_be_bytes());
    out[8..10].copy_from_slice(&entry_selector.to_be_bytes());
    out[10..12].copy_from_slice(&(range_shift as u16).to_be_bytes());

    for (i, r) in records.iter().enumerate() {
        let rec = 12 + i * 16;
        let new_offset = layout[i];
        out[rec..rec + 4].copy_from_slice(&r.tag);
        out[rec + 4..rec + 8].copy_from_slice(&r.checksum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&(new_offset as u32).to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&r.length.to_be_bytes());
        out[new_offset..new_offset + r.length as usize].copy_from_slice(r.bytes);
    }

    Ok(out)
}

/// The operating system whose family table applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

/// An installed face as the host's font scan reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceEntry {
    pub id: usize,
    pub families: Vec<String>,
    pub weight: u16,
    pub italic: bool,
}

/// The faces of one family to try, by `FaceEntry::id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub regular: usize,
    pub bold: Option<usize>,
}

/// The families each system draws Japanese with, then the others tested
/// (D11).
fn families(os: Os) -> &'static [&'static str] {
    match os {
        Os::Mac => &[
            "Hiragino Sans",
            "Hiragino Kaku Gothic ProN",
            "Arial Unicode MS",
        ],
        Os::Windows => &["Yu Gothic", "Meiryo", "MS PGothic", "MS Gothic"],
        Os::Linux => &[
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "IPAexGothic",
            "IPAGothic",
            "VL Gothic",
            "TakaoGothic",
            "Droid Sans Japanese",
            "Droid Sans Fallback",
        ],
    }
}

/// The candidates in the order to try them (D11): one for each listed family
/// that has an upright face. Regular is the weight nearest 400, bold the
/// weight nearest 700 from 600 up, a tie going to the lighter. Of two faces
/// with the same families and weight, the first listed stands for both.
pub fn japanese_candidates(os: Os, faces: &[FaceEntry]) -> Vec<Candidate> {
    let usable = |f: &&FaceEntry| !f.italic && !f.families.iter().any(|n| n.starts_with('.'));
    families(os)
        .iter()
        .filter_map(|family| {
            let mut members: Vec<&FaceEntry> = Vec::new();
            for face in faces.iter().filter(usable) {
                let named = face.families.iter().any(|n| n.eq_ignore_ascii_case(family));
                let duplicate = members
                    .iter()
                    .any(|m| m.weight == face.weight && m.families == face.families);
                if named && !duplicate {
                    members.push(face);
                }
            }
            let regular = members
                .iter()
                .min_by_key(|f| (f.weight.abs_diff(400), f.weight))?
                .id;
            let bold = members
                .iter()
                .filter(|f| f.weight >= 600 && f.id != regular)
                .min_by_key(|f| (f.weight.abs_diff(700), f.weight))
                .map(|f| f.id);
            Some(Candidate { regular, bold })
        })
        .collect()
}

/// Whether the font has a `wght` variation axis.
pub fn has_wght_axis(sfnt: &[u8]) -> bool {
    fonts::wght_range(sfnt).is_some()
}

/// `fsType` bits that rule a font out: restricted license (1), no
/// subsetting (8) and bitmap embedding only (9).
const FS_TYPE_REFUSED: u16 = (1 << 1) | (1 << 8) | (1 << 9);

/// The characters a candidate must cover.
pub const JAPANESE_PROBE: &str = "日本語の図面 カタカナ ひらがな 、。（）ー";

/// The native check of a candidate (D10): each file may be embedded and maps
/// every probe character, and a PDF of the probe builds in both weights.
/// `bold` is `None` when the regular file serves both.
///
/// The font libraries may panic on a damaged font, so a host calls this
/// inside `catch_unwind`.
pub fn check_japanese_face(regular: &[u8], bold: Option<&[u8]>) -> Result<(), String> {
    for font in std::iter::once(regular).chain(bold) {
        let fs_type = fonts::fs_type(font).unwrap_or(0);
        if fs_type & FS_TYPE_REFUSED != 0 {
            return Err(format!(
                "the font forbids embedding (fsType {fs_type:#06x})"
            ));
        }
        let cmap = Cmap::parse(font).ok_or("the font has no Unicode cmap")?;
        if let Some(c) = JAPANESE_PROBE
            .chars()
            .find(|&c| cmap.lookup(c as u32).is_none())
        {
            return Err(format!("the font has no glyph for U+{:04X}", c as u32));
        }
    }
    let blobs: Vec<&[u8]> = std::iter::once(regular).chain(bold).collect();
    let line = |y: f64, bold: bool| Item::Text {
        x: 10.0,
        y,
        size_mm: 5.0,
        bold,
        text: JAPANESE_PROBE.to_string(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin: false,
    };
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![line(20.0, false), line(30.0, true)],
        }],
        fonts: [false, true]
            .map(|is_bold| FontRef {
                face: Face::Japanese,
                bold: is_bold,
                blob: usize::from(is_bold && bold.is_some()),
            })
            .to_vec(),
    };
    crate::build(&spec, &blobs).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a minimal, syntactically valid `ttcf` buffer with `n` faces,
    /// each a tiny standalone sfnt containing one made-up table so
    /// `extract_ttc_face` has real (if fake) table bytes to relocate and
    /// verify. Not a real font — `extract_ttc_face` never interprets table
    /// contents, only relocates them by (offset, length) from the
    /// directory, so a fake table is exactly as valid a test fixture as a
    /// real `glyf` would be for exercising this function's own logic.
    fn build_fake_ttc(face_table_bytes: &[&[u8]]) -> Vec<u8> {
        let num_fonts = face_table_bytes.len() as u32;
        // Each face gets one table: a 12-byte sfnt header + one 16-byte
        // table record, followed by the table's own bytes.
        let mut faces_bytes: Vec<Vec<u8>> = Vec::new();
        for (i, table_data) in face_table_bytes.iter().enumerate() {
            let mut face = Vec::new();
            face.extend_from_slice(b"\x00\x01\x00\x00"); // sfnt version (TrueType)
            face.extend_from_slice(&1u16.to_be_bytes()); // numTables = 1
            face.extend_from_slice(&0u16.to_be_bytes()); // searchRange (unused by our reader)
            face.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
            face.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
            // Table record: tag "tst{i}", checksum 0, offset/length filled below.
            let tag = format!("tst{i}");
            face.extend_from_slice(tag.as_bytes()[..4.min(tag.len())].as_ref());
            while face.len() < 12 + 4 {
                face.push(b'X'); // pad tag to 4 bytes if the format! ran short (never does for i<10)
            }
            face.extend_from_slice(&0u32.to_be_bytes()); // checksum
            let table_offset_placeholder = face.len();
            face.extend_from_slice(&0u32.to_be_bytes()); // offset (patched below)
            face.extend_from_slice(&(table_data.len() as u32).to_be_bytes()); // length
            let table_start = face.len();
            face.extend_from_slice(table_data);
            let abs_table_offset = table_start; // filled in once we know the face's placement in the whole file
            face[table_offset_placeholder..table_offset_placeholder + 4]
                .copy_from_slice(&(abs_table_offset as u32).to_be_bytes());
            faces_bytes.push(face);
        }

        // ttcf header: tag(4) + version(4) + numFonts(4) + offsetTable(4*n).
        let header_len = 12 + 4 * num_fonts as usize;
        let mut out = Vec::new();
        out.extend_from_slice(b"ttcf");
        out.extend_from_slice(&0x00010000u32.to_be_bytes());
        out.extend_from_slice(&num_fonts.to_be_bytes());

        // Lay out faces back-to-back after the offset table, and patch each
        // face's internal table-offset (which was relative to ITS OWN start
        // above) to be absolute from the start of the whole file — mirroring
        // how a real .ttc's table offsets are always file-absolute.
        let mut cursor = header_len;
        let mut face_dir_offsets = Vec::new();
        let mut patched_faces = Vec::new();
        for face in &faces_bytes {
            face_dir_offsets.push(cursor as u32);
            let mut patched = face.clone();
            // The table record's offset field (bytes 20..24 of the face
            // buffer: tag@12..16, checksum@16..20, offset@20..24) currently
            // holds the table's offset RELATIVE to this face's own start;
            // rewrite it to be absolute in the final file.
            let rel_offset = u32::from_be_bytes(patched[20..24].try_into().unwrap());
            patched[20..24].copy_from_slice(&(rel_offset + cursor as u32).to_be_bytes());
            cursor += patched.len();
            patched_faces.push(patched);
        }
        for off in &face_dir_offsets {
            out.extend_from_slice(&off.to_be_bytes());
        }
        for patched in &patched_faces {
            out.extend_from_slice(patched);
        }
        out
    }

    #[test]
    fn extract_ttc_face_relocates_the_requested_faces_table_bytes() {
        let ttc = build_fake_ttc(&[b"face-zero-data", b"face-one-payload!!"]);

        let face0 = extract_ttc_face(&ttc, 0).expect("face 0 extracts");
        // A valid standalone sfnt: version + numTables=1 + one 16-byte
        // record + the table's own bytes, nothing more.
        assert_eq!(&face0[0..4], b"\x00\x01\x00\x00");
        assert_eq!(u16::from_be_bytes([face0[4], face0[5]]), 1);
        let table_offset =
            u32::from_be_bytes([face0[20], face0[21], face0[22], face0[23]]) as usize;
        let table_len = u32::from_be_bytes([face0[24], face0[25], face0[26], face0[27]]) as usize;
        assert_eq!(
            &face0[table_offset..table_offset + table_len],
            b"face-zero-data"
        );

        let face1 = extract_ttc_face(&ttc, 1).expect("face 1 extracts");
        let table_offset =
            u32::from_be_bytes([face1[20], face1[21], face1[22], face1[23]]) as usize;
        let table_len = u32::from_be_bytes([face1[24], face1[25], face1[26], face1[27]]) as usize;
        assert_eq!(
            &face1[table_offset..table_offset + table_len],
            b"face-one-payload!!"
        );
    }

    #[test]
    fn extract_ttc_face_rejects_a_non_ttcf_buffer() {
        let err = extract_ttc_face(b"\x00\x01\x00\x00not-a-collection", 0).unwrap_err();
        assert!(err.contains("not a ttcf buffer"));
    }

    #[test]
    fn extract_ttc_face_rejects_an_out_of_range_face_index() {
        let ttc = build_fake_ttc(&[b"only-face"]);
        let err = extract_ttc_face(&ttc, 5).unwrap_err();
        assert!(err.contains("out of range"));
    }

    #[test]
    fn extract_ttc_face_rejects_truncated_input_instead_of_panicking() {
        let ttc = build_fake_ttc(&[b"face-data"]);
        // Truncate mid-header: must fail typed, never panic/index-out-of-bounds.
        let truncated = &ttc[..ttc.len() / 2];
        assert!(extract_ttc_face(truncated, 0).is_err());
    }

    /// Builds a syntactically-valid single-face `ttcf` buffer whose sfnt
    /// directory declares `num_records` table records that all cite the
    /// SAME underlying byte range (`shared_len` bytes right after the
    /// directory) — the crafted shape the memory-amplification guard exists
    /// to refuse (adversarial-review finding 1). Each record individually
    /// passes the existing per-record bounds check (it genuinely IS
    /// `shared_len` bytes inside a valid range of `data`), so nothing
    /// before an aggregate/overlap guard would ever catch this: without one,
    /// `cursor` sums every record's length regardless of whether they
    /// overlap, so `num_records` copies of one `shared_len`-byte payload
    /// balloon the output allocation to `num_records * shared_len` bytes
    /// from an input barely larger than `shared_len` itself.
    fn build_aliased_ttc(num_records: usize, shared_len: usize) -> Vec<u8> {
        assert!(num_records < 1000, "test tag scheme needs i < 1000");
        let dir_offset = 12 + 4; // ttcf header (12 bytes) + one offset-table entry (4 bytes)
        let header_size = 12 + num_records * 16; // this face's own sfnt header + records
        let shared_offset = dir_offset + header_size; // one real payload right after the directory
        let mut out = vec![0u8; shared_offset + shared_len];
        out[0..4].copy_from_slice(b"ttcf");
        out[4..8].copy_from_slice(&0x00010000u32.to_be_bytes());
        out[8..12].copy_from_slice(&1u32.to_be_bytes()); // numFonts = 1
        out[12..16].copy_from_slice(&(dir_offset as u32).to_be_bytes());

        out[dir_offset..dir_offset + 4].copy_from_slice(b"\x00\x01\x00\x00"); // sfnt version
        out[dir_offset + 4..dir_offset + 6].copy_from_slice(&(num_records as u16).to_be_bytes());
        // searchRange/entrySelector/rangeShift (dir_offset+6..+12) are never
        // read by extract_ttc_face; leave zeroed.

        for i in 0..num_records {
            let rec = dir_offset + 12 + i * 16;
            let tag = format!("t{i:03}");
            out[rec..rec + 4].copy_from_slice(&tag.as_bytes()[..4]);
            out[rec + 4..rec + 8].copy_from_slice(&0u32.to_be_bytes()); // checksum
            out[rec + 8..rec + 12].copy_from_slice(&(shared_offset as u32).to_be_bytes());
            out[rec + 12..rec + 16].copy_from_slice(&(shared_len as u32).to_be_bytes());
        }
        out
    }

    /// THE reproduction for finding 1: 100 table records (under any
    /// plausible "too many tables" ceiling on their own) all alias the same
    /// 100,000-byte payload. A real input of ~200KB must not be allowed to
    /// balloon into a ~10MB (and, per the review, unboundedly larger for a
    /// larger shared payload or a `numTables` closer to the u16 ceiling)
    /// allocation. Must be refused with a typed error, never silently
    /// amplified.
    #[test]
    fn extract_ttc_face_rejects_aliased_table_records_instead_of_amplifying() {
        let ttc = build_aliased_ttc(100, 100_000);
        assert!(
            ttc.len() < 300_000,
            "sanity: the crafted input itself must stay small"
        );
        let result = extract_ttc_face(&ttc, 0);
        assert!(
            result.is_err(),
            "100 table records aliasing the same 100,000-byte payload (a ~{}x amplification from a {}-byte input) must be refused, not amplified into a ~{}-byte allocation",
            (100 * 100_000) / ttc.len().max(1),
            ttc.len(),
            100 * 100_000,
        );
    }

    /// A more realistic partial-overlap case (not exact duplicates): two
    /// records whose ranges overlap by a few bytes must also be refused —
    /// the guard must be a genuine overlap test, not merely an
    /// exact-duplicate-range check that a crafted file could dodge by
    /// shifting each record's offset by one byte.
    #[test]
    fn extract_ttc_face_rejects_partially_overlapping_table_records() {
        let dir_offset = 12 + 4;
        let header_size = 12 + 2 * 16;
        let payload_start = dir_offset + header_size;
        let mut out = vec![0u8; payload_start + 20];
        out[0..4].copy_from_slice(b"ttcf");
        out[4..8].copy_from_slice(&0x00010000u32.to_be_bytes());
        out[8..12].copy_from_slice(&1u32.to_be_bytes());
        out[12..16].copy_from_slice(&(dir_offset as u32).to_be_bytes());
        out[dir_offset..dir_offset + 4].copy_from_slice(b"\x00\x01\x00\x00");
        out[dir_offset + 4..dir_offset + 6].copy_from_slice(&2u16.to_be_bytes());

        // Record 0: [payload_start, payload_start+10)
        let rec0 = dir_offset + 12;
        out[rec0..rec0 + 4].copy_from_slice(b"tst0");
        out[rec0 + 8..rec0 + 12].copy_from_slice(&(payload_start as u32).to_be_bytes());
        out[rec0 + 12..rec0 + 16].copy_from_slice(&10u32.to_be_bytes());

        // Record 1: [payload_start+5, payload_start+15) — overlaps record 0
        // by 5 bytes (neither contained in nor identical to it).
        let rec1 = dir_offset + 12 + 16;
        out[rec1..rec1 + 4].copy_from_slice(b"tst1");
        out[rec1 + 8..rec1 + 12].copy_from_slice(&((payload_start + 5) as u32).to_be_bytes());
        out[rec1 + 12..rec1 + 16].copy_from_slice(&10u32.to_be_bytes());

        assert!(extract_ttc_face(&out, 0).is_err());
    }

    /// finding 2's exact reproduction: an sfnt directory declaring
    /// `numTables == 0`. Before the fix, `range_shift`'s computation
    /// (`num_tables as u32 * 16 - search_range`, with `search_range`'s
    /// minimum value of 16) underflows and panics in a debug/test build —
    /// a panic reachable from a Tauri command via a crafted font file must
    /// instead be a typed `Err`.
    #[test]
    fn extract_ttc_face_rejects_zero_tables_instead_of_panicking() {
        let dir_offset = 12 + 4;
        let mut out = vec![0u8; dir_offset + 12];
        out[0..4].copy_from_slice(b"ttcf");
        out[4..8].copy_from_slice(&0x00010000u32.to_be_bytes());
        out[8..12].copy_from_slice(&1u32.to_be_bytes());
        out[12..16].copy_from_slice(&(dir_offset as u32).to_be_bytes());
        out[dir_offset..dir_offset + 4].copy_from_slice(b"\x00\x01\x00\x00");
        out[dir_offset + 4..dir_offset + 6].copy_from_slice(&0u16.to_be_bytes()); // numTables = 0

        let err = extract_ttc_face(&out, 0).expect_err("zero tables must be refused, not panic");
        assert!(err.contains("zero tables") || err.contains("numTables"));
    }
}
