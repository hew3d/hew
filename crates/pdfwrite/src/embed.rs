//! Embedded-mode text (docs/design/pdf-fonts.md decisions 12 to 16): bidi
//! with a left-to-right base, visual runs split by step, shaping per face
//! piece, `TJ`/`Ts` positioning, and one Type0 font per used face and
//! weight with a subset font file, `/W` and a ToUnicode CMap.
//!
//! A TrueType font is written as `CIDFontType2` with `FontFile2` and a
//! `/CIDToGIDMap` stream; a CFF2 font is instanced to TrueType and written
//! the same way. A CFF font is written as `CIDFontType0` with its subset
//! `CFF ` table as `FontFile3`, where a CID is the subset glyph id and each
//! glyph copies as the first text it was used for
//! (docs/design/japanese-pdf-font.md D5 to D9).
//!
//! In a TrueType font, content streams write CIDs, not glyph ids. Each
//! distinct pair of glyph
//! and copied text has its own CID, so a glyph that Noto Sans Arabic shares
//! between letters (a dotless body, a dot glyph) copies back as the right
//! letter each time. In a cluster, the first glyph with an advance carries
//! the cluster's whole text. The others carry none and are not text at all:
//! each is a filled path read from `glyf`, drawn after the item's `ET`
//! (decision 14), unless its outline cannot be read.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use harfrust::{Buffer, Direction, GlyphId, Language, Script, ShapeOptions, ShaperFont, Tag};
use subsetter::GlyphRemapper;
use unicode_bidi::{Level, ParagraphBidiInfo};

use crate::fonts::{self, Cmap, Face, FontRef, Step};
use crate::outline::{Glyf, Outline};
use crate::{PdfError, fine, fmt, obj_body, pdf_string};

/// Where a font's outlines are, which decides how it is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outlines {
    /// `glyf` and `loca`.
    TrueType,
    /// `CFF2`, which the subsetter turns into `glyf`.
    Cff2,
    /// `CFF `, written as it is.
    Cff,
}

impl Outlines {
    fn of(data: &[u8]) -> Option<Self> {
        let truetype = data.get(..4) == Some(&[0, 1, 0, 0][..]);
        if !truetype && data.get(..4) != Some(&b"OTTO"[..]) {
            return None;
        }
        if truetype
            && fonts::table(data, b"glyf").is_some()
            && fonts::table(data, b"loca").is_some()
        {
            Some(Outlines::TrueType)
        } else if fonts::table(data, b"CFF2").is_some() {
            Some(Outlines::Cff2)
        } else if fonts::table(data, b"CFF ").is_some() {
            Some(Outlines::Cff)
        } else {
            None
        }
    }
}

/// One loaded font file: a face in one weight.
struct Slot<'a> {
    face: Face,
    bold: bool,
    blob: usize,
    data: &'a [u8],
    font: harfrust::Font,
    cmap: Option<Cmap<'a>>,
    units_per_em: f64,
    /// `/F<n>` in page resources.
    resource: String,
    remap: GlyphRemapper,
    used: bool,
    cids: Cids,
    outline_kind: Outlines,
    /// The `wght` value this slot is instanced at, when the file has that
    /// axis. Shaping, `/W` and the subset all use it.
    wght: Option<f32>,
    /// `glyf` and `loca`, for marks drawn as paths (decision 14).
    glyf: Option<Glyf<'a>>,
    /// Outlines read so far, by original glyph id.
    outlines: BTreeMap<u16, Outline>,
}

/// Glyph `gid`'s outline, read once per font.
fn outline<'s>(
    cache: &'s mut BTreeMap<u16, Outline>,
    glyf: Option<Glyf<'_>>,
    gid: u16,
) -> &'s Outline {
    cache
        .entry(gid)
        .or_insert_with(|| glyf.map_or(Outline::Unreadable, |g| g.outline(gid)))
}

/// When set, every mark is written as a text glyph (decision 14's
/// fallback) instead of a path. For the raster oracle only.
static FORCE_MARK_TEXT: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_force_mark_text(on: bool) {
    FORCE_MARK_TEXT.store(on, Ordering::Relaxed);
}

/// Most CIDs a font can hold, CID 0 included (CIDs are two bytes).
const CID_LIMIT: usize = 0x1_0000;

/// The CIDs of one font (decision 16).
///
/// For a TrueType font, CID 0 is glyph 0 with no text and is never written;
/// from CID 1, one CID per distinct (glyph, text) pair in order of first
/// use. With `identity`, for a CFF font, a CID is the subset glyph id and
/// keeps the first text given to it.
struct Cids {
    identity: bool,
    /// CID → subset glyph id.
    subset_gid: Vec<u16>,
    /// CID → glyph id in the original font, for `/W`.
    gid: Vec<u16>,
    /// CID → the text it copies as.
    text: Vec<Option<String>>,
    pairs: BTreeMap<(u16, Option<String>), u16>,
    /// Original glyph id → the first CID given to it.
    first: BTreeMap<u16, u16>,
    /// Glyphs in the font: while a glyph has no CID yet, one place stays
    /// free for it, so every glyph can always be drawn.
    num_glyphs: usize,
    /// Most CIDs, CID 0 included.
    limit: usize,
}

impl Cids {
    fn new(num_glyphs: usize, limit: usize) -> Self {
        Cids {
            identity: false,
            subset_gid: vec![0],
            gid: vec![0],
            text: vec![None],
            pairs: BTreeMap::new(),
            first: BTreeMap::new(),
            num_glyphs: num_glyphs.min(limit - 1),
            limit,
        }
    }

    /// The CID for glyph `gid` (subset id `subset_gid`) copying as `text`.
    /// Past the limit, a new pair reuses the first CID given to its glyph.
    fn cid(&mut self, gid: u16, subset_gid: u16, text: Option<String>) -> u16 {
        if self.identity {
            return self.identity_cid(gid, subset_gid, text);
        }
        let key = (gid, text);
        if let Some(&c) = self.pairs.get(&key) {
            return c;
        }
        let unseen = self.num_glyphs.saturating_sub(self.first.len());
        match self.first.get(&gid) {
            Some(&c) if self.subset_gid.len() + unseen >= self.limit => return c,
            // Not reached: a place is kept for every glyph not yet seen.
            None if self.subset_gid.len() >= self.limit => return 1,
            _ => {}
        }
        let cid = self.subset_gid.len() as u16;
        self.subset_gid.push(subset_gid);
        self.gid.push(gid);
        self.text.push(key.1.clone());
        self.first.entry(gid).or_insert(cid);
        self.pairs.insert(key, cid);
        cid
    }
}

impl Cids {
    /// `cid` for a font whose CIDs are its subset glyph ids.
    fn identity_cid(&mut self, gid: u16, subset_gid: u16, text: Option<String>) -> u16 {
        let at = subset_gid as usize;
        if at >= self.subset_gid.len() {
            self.subset_gid.resize(at + 1, 0);
            self.gid.resize(at + 1, 0);
            self.text.resize(at + 1, None);
        }
        if let (Some(s), Some(g), Some(t)) = (
            self.subset_gid.get_mut(at),
            self.gid.get_mut(at),
            self.text.get_mut(at),
        ) {
            *s = subset_gid;
            *g = gid;
            if t.is_none() {
                *t = text;
            }
        }
        subset_gid
    }
}

/// A shaped glyph in font units.
struct Glyph {
    id: u16,
    advance: i32,
    x_offset: i32,
    y_offset: i32,
    cluster: usize,
}

/// A built-in font's code and width for a character.
type GlyphTable = fn(char) -> Option<(u8, u16)>;

/// An object number and its whole body.
type ObjBody = (usize, Vec<u8>);

/// What a piece of a visual run is drawn with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Shaped(Face),
    Symbol,
    Dingbats,
}

/// All embedded fonts of one document.
pub(crate) struct Embedder<'a> {
    slots: Vec<Slot<'a>>,
}

/// One shaped piece, for tests against the HarfBuzz fixtures: glyph ids in
/// the original font, in visual order, in font units; clusters are
/// character indices into `text`.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedPiece {
    pub text: String,
    /// `sans`, `arabic`, `japanese`, `symbol` or `dingbats`.
    pub face: &'static str,
    pub rtl: bool,
    pub gids: Vec<u16>,
    pub advances: Vec<i32>,
    pub x_offsets: Vec<i32>,
    pub y_offsets: Vec<i32>,
    pub clusters: Vec<usize>,
}

/// Text ready to place: the operators between the positioning operator and
/// `ET`, the advance width in mm, and the marks drawn as paths after `ET`.
pub(crate) struct Laid {
    pub shown: String,
    pub width_mm: f64,
    /// One `q 1 0 0 1 X Y cm <path> f Q` line per mark, in font units of
    /// `units_per_em`; empty when the item has no marks drawn as paths.
    pub marks: String,
    pub units_per_em: f64,
}

/// A mark drawn as a path: where it sits, in em from the item's origin, and
/// its outline in its font's units.
struct MarkPath {
    x_em: f64,
    y_em: f64,
    units_per_em: f64,
    path: String,
}

impl<'a> Embedder<'a> {
    /// Load every font in `fonts`. A missing blob or a file that is not a
    /// usable font is an error, so the caller can fall back to a
    /// build without fonts. The first `FontRef` for a face and weight wins.
    pub(crate) fn new(fonts: &[FontRef], blobs: &[&'a [u8]]) -> Result<Self, PdfError> {
        let mut order: Vec<FontRef> = Vec::new();
        for f in fonts {
            if !order.iter().any(|o| o.face == f.face && o.bold == f.bold) {
                order.push(*f);
            }
        }
        order.sort_by_key(|f| (f.face, f.bold));
        let mut slots = Vec::with_capacity(order.len());
        for (i, f) in order.iter().enumerate() {
            let data: &'a [u8] = blobs.get(f.blob).ok_or(PdfError::MissingBlob(f.blob))?;
            let outline_kind = Outlines::of(data);
            let metrics = fonts::descriptor_metrics(data);
            let font = harfrust::Font::new(data.to_vec(), 0);
            let num_glyphs = fonts::table(data, b"maxp")
                .and_then(|m| m.get(4..6))
                .map_or(CID_LIMIT, |b| u16::from_be_bytes([b[0], b[1]]) as usize);
            let (Some(font), Some(metrics), Some(outline_kind)) = (font, metrics, outline_kind)
            else {
                return Err(PdfError::BadFont(f.blob));
            };
            // Only a CFF table cannot vary.
            let wght = fonts::wght_range(data)
                .filter(|_| outline_kind != Outlines::Cff)
                .map(|(min, max)| {
                    let want: f32 = if f.bold { 700.0 } else { 400.0 };
                    want.max(min).min(max)
                });
            let font = match wght {
                Some(w) => font
                    .instance_builder()
                    .variations([(Tag::new(b"wght"), w)])
                    .build(),
                None => font,
            };
            let mut cids = Cids::new(num_glyphs, CID_LIMIT);
            cids.identity = outline_kind == Outlines::Cff;
            slots.push(Slot {
                face: f.face,
                bold: f.bold,
                blob: f.blob,
                data,
                font,
                cmap: Cmap::parse(data),
                // `glyf` holds the default instance's outlines only.
                glyf: Glyf::new(data).filter(|_| wght.is_none()),
                outlines: BTreeMap::new(),
                units_per_em: metrics.units_per_em as f64,
                resource: format!("F{}", 5 + i),
                remap: GlyphRemapper::new(),
                used: false,
                cids,
                outline_kind,
                wght,
            });
        }
        Ok(Embedder { slots })
    }

    fn has(&self, face: Face, ch: char) -> bool {
        self.slots
            .iter()
            .filter(|s| s.face == face)
            .any(|s| s.cmap.is_some_and(|c| c.lookup(ch as u32).is_some()))
    }

    /// The slot for a face in a weight: that weight, else the other one.
    /// An uncovered character is glyph 0 of `sans` (decision 13); with no
    /// `sans` loaded, of whatever font is.
    fn slot_for(&self, face: Face, bold: bool) -> Option<usize> {
        let find = |f: Face, b: bool| self.slots.iter().position(|s| s.face == f && s.bold == b);
        find(face, bold)
            .or_else(|| find(face, !bold))
            .or_else(|| find(Face::Sans, bold))
            .or_else(|| find(Face::Sans, !bold))
            .or_else(|| (!self.slots.is_empty()).then_some(0))
    }

    /// Decision 12's pieces in visual order: what draws them, whether
    /// their run is right to left, and their characters in logical order.
    /// Ignored characters are dropped, except ZWJ and ZWNJ, which join a
    /// shaped piece in their run; an uncovered one joins a `sans` piece,
    /// where it shapes to glyph 0 (decision 13).
    fn pieces(&self, text: &str) -> Vec<(Kind, bool, Vec<char>)> {
        if text.is_empty() {
            return Vec::new();
        }
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let contexts = fonts::resolve_context_faces(text);
        let kinds: Vec<Option<Kind>> = chars
            .iter()
            .zip(&contexts)
            .map(
                |(&(_, ch), &ctx)| match fonts::step_with(ch, ctx, &|f, c| self.has(f, c)) {
                    Step::Face(f) => Some(Kind::Shaped(f)),
                    Step::Symbol => Some(Kind::Symbol),
                    Step::Dingbats => Some(Kind::Dingbats),
                    Step::Ignored => None,
                    Step::Uncovered => Some(Kind::Shaped(Face::Sans)),
                },
            )
            .collect();
        let char_at = |byte: usize| chars.partition_point(|&(b, _)| b < byte);

        // Pieces in visual order: (kind, rtl, character indices in logical
        // order).
        let mut pieces: Vec<(Kind, bool, Vec<usize>)> = Vec::new();
        let bidi = ParagraphBidiInfo::new(text, Some(Level::ltr()));
        let (levels, runs) = bidi.visual_runs(0..text.len());
        for run in runs {
            let rtl = levels.get(run.start).is_some_and(|l| l.is_rtl());
            let mut run_pieces: Vec<(Kind, bool, Vec<usize>)> = Vec::new();
            for i in char_at(run.start)..char_at(run.end) {
                let Some(Some(kind)) = kinds.get(i) else {
                    continue;
                };
                match run_pieces.last_mut() {
                    Some(last) if last.0 == *kind => last.2.push(i),
                    _ => run_pieces.push((*kind, rtl, vec![i])),
                }
            }
            if rtl {
                run_pieces.reverse();
            }
            pieces.extend(run_pieces);
        }

        // ZWJ and ZWNJ draw nothing but change how their neighbors shape,
        // so they go to the shaper with a neighbor: the shaped piece of the
        // nearest drawn character before them, else after them. Bidi may
        // give a joiner a level of its own (at the end of a line, say), so
        // this goes by logical neighbor, not by run.
        // One pass each way, so a long run of joiners stays linear.
        let mut shaped_piece: Vec<Option<usize>> = vec![None; chars.len()];
        for (p, piece) in pieces.iter().enumerate() {
            if matches!(piece.0, Kind::Shaped(_)) {
                for &i in &piece.2 {
                    shaped_piece[i] = Some(p);
                }
            }
        }
        let drawn = |i: usize| kinds.get(i).is_some_and(|k| k.is_some());
        // For each character, the shaped piece of the nearest drawn
        // character after it (None if that one is not shaped).
        let mut after: Vec<Option<usize>> = vec![None; chars.len()];
        let mut next: Option<usize> = None;
        for i in (0..chars.len()).rev() {
            after[i] = next;
            if drawn(i) {
                next = shaped_piece[i];
            }
        }
        let mut joiners: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
        let mut before: Option<Option<usize>> = None;
        for (j, &(_, ch)) in chars.iter().enumerate() {
            if is_joiner(ch) {
                if let Some(p) = before.flatten().or(after[j]) {
                    joiners[p].push(j);
                }
            } else if drawn(j) {
                before = Some(shaped_piece[j]);
            }
        }
        for (piece, extra) in pieces.iter_mut().zip(joiners) {
            if !extra.is_empty() {
                // Both are in logical order: merge.
                let mut merged = Vec::with_capacity(piece.2.len() + extra.len());
                let (mut a, mut b) = (piece.2.iter().peekable(), extra.iter().peekable());
                while let (Some(&&x), Some(&&y)) = (a.peek(), b.peek()) {
                    if x < y {
                        merged.push(x);
                        a.next();
                    } else {
                        merged.push(y);
                        b.next();
                    }
                }
                merged.extend(a);
                merged.extend(b);
                piece.2 = merged;
            }
        }

        pieces
            .into_iter()
            .map(|(kind, rtl, idx)| (kind, rtl, idx.iter().map(|&i| chars[i].1).collect()))
            .collect()
    }

    /// The shaped pieces of a string, without recording glyph use.
    pub(crate) fn shaped_pieces(&self, text: &str, bold: bool) -> Vec<ShapedPiece> {
        self.pieces(text)
            .into_iter()
            .map(|(kind, rtl, piece)| {
                let face = match kind {
                    Kind::Shaped(f) => f.name(),
                    Kind::Symbol => "symbol",
                    Kind::Dingbats => "dingbats",
                };
                let mut out = ShapedPiece {
                    text: piece.iter().collect(),
                    face,
                    rtl,
                    gids: Vec::new(),
                    advances: Vec::new(),
                    x_offsets: Vec::new(),
                    y_offsets: Vec::new(),
                    clusters: Vec::new(),
                };
                let slot = match kind {
                    Kind::Shaped(f) => self.slot_for(f, bold),
                    _ => None,
                };
                if let Some(si) = slot {
                    for g in self.shape(si, &piece, rtl) {
                        out.gids.push(g.id);
                        out.advances.push(g.advance);
                        out.x_offsets.push(g.x_offset);
                        out.y_offsets.push(g.y_offset);
                        out.clusters.push(g.cluster);
                    }
                }
                out
            })
            .collect()
    }

    /// Lay out one text item (decision 12). `None` when nothing draws.
    pub(crate) fn layout(&mut self, text: &str, size_pt: f64, bold: bool) -> Option<Laid> {
        let pieces = self.pieces(text);
        if pieces.is_empty() {
            return None;
        }

        let size = fmt(size_pt);
        let mut shown = String::new();
        let mut width_em = 0.0;
        let mut marks: Vec<MarkPath> = Vec::new();
        for (kind, rtl, piece) in &pieces {
            match kind {
                Kind::Symbol | Kind::Dingbats => {
                    let (res, table): (&str, GlyphTable) = if *kind == Kind::Symbol {
                        ("F3", crate::symbol_glyph)
                    } else {
                        ("F4", crate::dingbat_glyph)
                    };
                    // Shaped pieces come back from the shaper in visual
                    // order and mirrored; these do it here (rules L2, L4).
                    let visual: Vec<char> = if *rtl {
                        piece.iter().rev().map(|&c| mirror(c)).collect()
                    } else {
                        piece.clone()
                    };
                    let mut bytes = Vec::new();
                    for ch in visual {
                        if let Some((code, w)) = table(ch) {
                            bytes.push(code);
                            width_em += w as f64 / 1000.0;
                        }
                    }
                    let _ = write!(shown, " /{res} {size} Tf {} Tj", pdf_string(&bytes));
                }
                Kind::Shaped(face) => {
                    let Some(si) = self.slot_for(*face, bold) else {
                        continue;
                    };
                    let glyphs = self.shape(si, piece, *rtl);
                    let slot = &mut self.slots[si];
                    slot.used = true;
                    let ops = emit_glyphs(slot, piece, &glyphs, size_pt, width_em, &mut marks);
                    width_em +=
                        glyphs.iter().map(|g| g.advance as f64).sum::<f64>() / slot.units_per_em;
                    let _ = write!(shown, " /{} {size} Tf{ops}", slot.resource);
                }
            }
        }
        if shown.is_empty() {
            return None;
        }
        // Decision 14: the block's coordinates are font units of the first
        // mark's font; a mark from a font with another unit size is scaled.
        let units_per_em = marks.first().map_or(1000.0, |m| m.units_per_em);
        let mut block = String::new();
        for m in &marks {
            let s = units_per_em / m.units_per_em;
            let s = if s == 1.0 { "1".to_string() } else { fine(s) };
            let _ = writeln!(
                block,
                "q {s} 0 0 {s} {} {} cm {} f Q",
                fmt((m.x_em * units_per_em).round()),
                fmt((m.y_em * units_per_em).round()),
                m.path
            );
        }
        Some(Laid {
            shown,
            width_mm: width_em * size_pt / crate::PT_PER_MM,
            marks: block,
            units_per_em,
        })
    }

    /// Shape one piece. Clusters are character indices into `piece`. If the
    /// shaper refuses, the nominal glyphs and advances stand in.
    fn shape(&self, si: usize, piece: &[char], rtl: bool) -> Vec<Glyph> {
        let slot = &self.slots[si];
        let shaper = ShaperFont::new(&slot.font);
        let mut buffer = Buffer::new();
        for (i, &ch) in piece.iter().enumerate() {
            buffer.push(ch as u32, i as u32);
        }
        buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        if let Some((script, lang)) = fonts::face_row(slot.face).and_then(|r| r.shaping) {
            buffer.set_script(Script::from_iso15924_tag(harfrust::Tag::new(script)));
            buffer.set_language(lang.parse::<Language>().ok());
        }
        buffer.guess_segment_properties();
        if harfrust::shape(&shaper, &mut buffer, ShapeOptions::new()).is_ok() {
            return buffer
                .glyph_infos()
                .iter()
                .zip(buffer.glyph_positions())
                .map(|(info, pos)| Glyph {
                    id: u16::try_from(info.glyph_id).unwrap_or(0),
                    advance: pos.x_advance,
                    x_offset: pos.x_offset,
                    y_offset: pos.y_offset,
                    cluster: info.cluster as usize,
                })
                .collect();
        }
        let mut out: Vec<Glyph> = piece
            .iter()
            .enumerate()
            .map(|(i, &ch)| {
                let id = slot.cmap.and_then(|c| c.lookup(ch as u32)).unwrap_or(0);
                Glyph {
                    id,
                    advance: shaper.glyph_h_advance(GlyphId::new(id as u32)),
                    x_offset: 0,
                    y_offset: 0,
                    cluster: i,
                }
            })
            .collect();
        if rtl {
            out.reverse();
        }
        out
    }

    /// `/F<n> R` entries for every used font, to append to a page's `/Font`
    /// dictionary, and the font objects numbered from `next_obj`.
    pub(crate) fn finish(self, next_obj: &mut usize) -> Result<(String, Vec<ObjBody>), PdfError> {
        let mut resources = String::new();
        let mut bodies = Vec::new();
        for slot in self.slots.into_iter().filter(|s| s.used) {
            let cff = slot.outline_kind == Outlines::Cff;
            // A CFF font has no `CIDToGIDMap`, the last of the six.
            let base = *next_obj;
            *next_obj += if cff { 5 } else { 6 };
            let (type0, cid, desc, file, tounicode, map) =
                (base, base + 1, base + 2, base + 3, base + 4, base + 5);
            let _ = write!(resources, " /{} {type0} 0 R", slot.resource);

            let coords: Vec<(subsetter::Tag, f32)> = slot
                .wght
                .map(|w| (subsetter::Tag::new(b"wght"), w))
                .into_iter()
                .collect();
            let sub = if coords.is_empty() && slot.outline_kind != Outlines::Cff2 {
                subsetter::subset(slot.data, 0, &slot.remap)
            } else {
                subsetter::subset_with_variations(slot.data, 0, &coords, &slot.remap)
            }
            .map_err(|_| PdfError::BadFont(slot.blob))?;
            // `FontFile2` holds TrueType only. A font with both `CFF ` and
            // `CFF2` comes out of the subsetter as `OTTO`.
            if !cff && !sub.starts_with(&[0, 1, 0, 0]) {
                return Err(PdfError::BadFont(slot.blob));
            }
            let metrics =
                fonts::descriptor_metrics(slot.data).ok_or(PdfError::BadFont(slot.blob))?;
            let old_ids: Vec<u16> = slot.remap.remapped_gids().collect();
            // The instances of one file share its name, and a document may
            // hold the bold one alone.
            let bold_instance = slot.bold && slot.wght.is_some();
            // `default_name` already says the weight.
            let base_name = match fonts::postscript_name(slot.data) {
                Some(n) if bold_instance => format!("{n}-Bold"),
                Some(n) => n,
                None => default_name(&slot),
            };
            let name = format!("{}+{base_name}", subset_tag(slot.face, slot.bold, &old_ids));
            let scale = 1000.0 / slot.units_per_em;
            let shaper = ShaperFont::new(&slot.font);
            // `/W` is indexed by CID: each CID's glyph's nominal advance.
            let widths: Vec<String> = slot
                .cids
                .gid
                .iter()
                .map(|&g| fmt(shaper.glyph_h_advance(GlyphId::new(g as u32)) as f64 * scale))
                .collect();
            let s = |v: i16| fmt(v as f64 * scale);

            bodies.push((
                type0,
                obj_body(
                    type0,
                    format!(
                        "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tounicode} 0 R >>"
                    )
                    .as_bytes(),
                    None,
                ),
            ));
            let (subtype, to_gid, file_key) = if cff {
                ("CIDFontType0", String::new(), "FontFile3")
            } else {
                (
                    "CIDFontType2",
                    format!(" /CIDToGIDMap {map} 0 R"),
                    "FontFile2",
                )
            };
            bodies.push((
                cid,
                obj_body(
                    cid,
                    format!(
                        "<< /Type /Font /Subtype /{subtype} /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc} 0 R /W [0 [{}]]{to_gid} >>",
                        widths.join(" ")
                    )
                    .as_bytes(),
                    None,
                ),
            ));
            bodies.push((
                desc,
                obj_body(
                    desc,
                    format!(
                        "<< /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV {} /{file_key} {file} 0 R >>",
                        s(metrics.bbox[0]),
                        s(metrics.bbox[1]),
                        s(metrics.bbox[2]),
                        s(metrics.bbox[3]),
                        s(metrics.ascent),
                        s(metrics.descent),
                        s(metrics.cap_height),
                        if slot.bold { 140 } else { 80 },
                    )
                    .as_bytes(),
                    None,
                ),
            ));
            // PDF 1.4 takes CID-keyed CFF as the bare table.
            let program = if cff {
                fonts::table(&sub, b"CFF ").ok_or(PdfError::BadFont(slot.blob))?
            } else {
                &sub[..]
            };
            let packed = crate::deflate(program);
            let kind = if cff {
                "/Subtype /CIDFontType0C".to_string()
            } else {
                format!("/Length1 {}", program.len())
            };
            bodies.push((
                file,
                obj_body(
                    file,
                    format!("<< /Length {} {kind} /Filter /FlateDecode >>", packed.len())
                        .as_bytes(),
                    Some(&packed),
                ),
            ));
            let cmap = crate::deflate(to_unicode_cmap(&slot.cids.text).as_bytes());
            bodies.push((
                tounicode,
                obj_body(
                    tounicode,
                    format!("<< /Length {} /Filter /FlateDecode >>", cmap.len()).as_bytes(),
                    Some(&cmap),
                ),
            ));
            if cff {
                continue;
            }
            let gids: Vec<u8> = slot
                .cids
                .subset_gid
                .iter()
                .flat_map(|g| g.to_be_bytes())
                .collect();
            let packed = crate::deflate(&gids);
            bodies.push((
                map,
                obj_body(
                    map,
                    format!("<< /Length {} /Filter /FlateDecode >>", packed.len()).as_bytes(),
                    Some(&packed),
                ),
            ));
        }
        Ok((resources, bodies))
    }
}

/// A character's Bidi_Mirroring_Glyph, for the Symbol and ZapfDingbats
/// characters that have one.
fn mirror(ch: char) -> char {
    match ch {
        '\u{2264}' => '\u{2265}',
        '\u{2265}' => '\u{2264}',
        c => c,
    }
}

/// Zero-width joiner and non-joiner: ignored for font choice (decision 6),
/// but shaped with their neighbors, and never copied.
fn is_joiner(ch: char) -> bool {
    matches!(ch, '\u{200C}' | '\u{200D}')
}

fn default_name(slot: &Slot<'_>) -> String {
    let face = match slot.face {
        Face::Sans => "Sans",
        Face::Arabic => "Arabic",
        Face::Japanese => "Japanese",
    };
    let weight = if slot.bold { "Bold" } else { "Regular" };
    format!("Hew{face}-{weight}")
}

/// Six capital letters naming a subset, from what it holds (deterministic).
fn subset_tag(face: Face, bold: bool, ids: &[u16]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    eat(face as u8);
    eat(bold as u8);
    for id in ids {
        for b in id.to_be_bytes() {
            eat(b);
        }
    }
    (0..6)
        .map(|i| (b'A' + ((h >> (i * 8)) % 26) as u8) as char)
        .collect()
}

/// Record glyph use and CIDs for one shaped piece, and return its `TJ`
/// operators in CIDs (with `Ts` around glyphs that sit above or below the
/// baseline). Decision 14: `/W` holds nominal advances; a shaped advance
/// that differs, and an x offset, become `TJ` adjustments. A glyph that
/// carries no text is left out of the text: its outline goes to `marks`
/// (an empty glyph draws nothing) and a `TJ` adjustment moves the pen by its
/// advance. Only a glyph whose outline cannot be read, or every mark while
/// the fallback is forced, is written as a text glyph with no text.
/// `pen_em` is where the piece starts, in em from the item's origin.
fn emit_glyphs(
    slot: &mut Slot<'_>,
    piece: &[char],
    glyphs: &[Glyph],
    size_pt: f64,
    pen_em: f64,
    marks: &mut Vec<MarkPath>,
) -> String {
    let texts = carrier_texts(piece, glyphs);
    let carrier = carriers(glyphs);
    let force = FORCE_MARK_TEXT.load(Ordering::Relaxed);
    let scale = 1000.0 / slot.units_per_em;
    let shaper = ShaperFont::new(&slot.font);
    // Segments of one rise each: (rise in font units, TJ elements).
    enum El {
        Glyph(u16),
        Adjust(f64),
    }
    let mut segments: Vec<(i32, Vec<El>)> = Vec::new();
    let mut pen = pen_em * slot.units_per_em;
    for ((g, text), is_carrier) in glyphs.iter().zip(texts).zip(carrier) {
        let at = pen;
        pen += g.advance as f64;
        if !is_carrier {
            let upem = slot.units_per_em;
            let drawn = match outline(&mut slot.outlines, slot.glyf, g.id) {
                Outline::Empty => true,
                Outline::Path(_) if force => false,
                Outline::Path(path) => {
                    marks.push(MarkPath {
                        x_em: (at + g.x_offset as f64) / upem,
                        y_em: g.y_offset as f64 / upem,
                        units_per_em: upem,
                        path: path.clone(),
                    });
                    true
                }
                Outline::Unreadable => false,
            };
            if drawn {
                if g.advance != 0 {
                    let adjust = El::Adjust(-(g.advance as f64) * scale);
                    match segments.last_mut() {
                        Some((_, els)) => els.push(adjust),
                        None => segments.push((0, vec![adjust])),
                    }
                }
                continue;
            }
        }
        let new_id = slot.remap.remap(g.id);
        let cid = slot.cids.cid(g.id, new_id, text);
        let nominal = shaper.glyph_h_advance(GlyphId::new(g.id as u32)) as f64;
        let rise = g.y_offset;
        if segments.last().is_none_or(|(r, _)| *r != rise) {
            segments.push((rise, Vec::new()));
        }
        let Some((_, els)) = segments.last_mut() else {
            continue;
        };
        if g.x_offset != 0 {
            els.push(El::Adjust(-(g.x_offset as f64) * scale));
        }
        els.push(El::Glyph(cid));
        let after = (nominal - g.advance as f64 + g.x_offset as f64) * scale;
        els.push(El::Adjust(after));
    }
    let mut out = String::new();
    let mut rise_now = 0;
    for (rise, els) in segments {
        if rise != rise_now {
            let _ = write!(
                out,
                " {} Ts",
                fmt(rise as f64 / slot.units_per_em * size_pt)
            );
            rise_now = rise;
        }
        // Adjacent glyphs share one hex string; adjacent adjustments add up.
        enum Tok {
            Hex(String),
            Num(f64),
        }
        let mut toks: Vec<Tok> = Vec::new();
        for el in els {
            match (el, toks.last_mut()) {
                (El::Glyph(id), Some(Tok::Hex(h))) => {
                    let _ = write!(h, "{id:04X}");
                }
                (El::Glyph(id), _) => toks.push(Tok::Hex(format!("{id:04X}"))),
                (El::Adjust(a), Some(Tok::Num(n))) => *n += a,
                (El::Adjust(a), _) => toks.push(Tok::Num(a)),
            }
        }
        let parts: Vec<String> = toks
            .into_iter()
            .filter_map(|t| match t {
                Tok::Hex(h) => Some(format!("<{h}>")),
                // A trailing adjustment moves the pen for what follows.
                Tok::Num(n) => Some(fmt(n)).filter(|v| v != "0"),
            })
            .collect();
        let _ = write!(out, " [{}", parts.join(" "));
        out.push_str("] TJ");
    }
    if rise_now != 0 {
        out.push_str(" 0 Ts");
    }
    out
}

/// Decision 16: the text each glyph copies as, in emitted order. A cluster
/// is the glyphs sharing a cluster value; its text is the piece's characters
/// from its start to the next cluster's start. The first glyph of a cluster
/// with a nonzero advance (else its first glyph) carries the whole text, and
/// the other glyphs carry none. ZWJ and ZWNJ are left out of the text, and
/// a cluster of nothing else carries none.
fn carrier_texts(piece: &[char], glyphs: &[Glyph]) -> Vec<Option<String>> {
    let carrier = carriers(glyphs);
    let mut starts: Vec<usize> = glyphs.iter().map(|g| g.cluster).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut texts: Vec<Option<String>> = vec![None; glyphs.len()];
    for (k, &start) in starts.iter().enumerate() {
        let end = starts.get(k + 1).copied().unwrap_or(piece.len());
        // Joiners shape but copy as nothing.
        let text: String = piece
            .iter()
            .take(end)
            .skip(start)
            .filter(|&&c| !is_joiner(c))
            .collect();
        let first = (0..glyphs.len()).find(|&i| glyphs[i].cluster == start && carrier[i]);
        if let Some(i) = first.filter(|_| !text.is_empty()) {
            texts[i] = Some(text);
        }
    }
    texts
}

/// Per glyph, in emitted order: whether it is its cluster's carrier, the
/// first glyph of the cluster with a nonzero advance (else its first
/// glyph). Every other glyph is a mark (decisions 14 and 16).
fn carriers(glyphs: &[Glyph]) -> Vec<bool> {
    let mut chosen: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, g) in glyphs.iter().enumerate() {
        match chosen.get(&g.cluster) {
            Some(&c) if glyphs[c].advance != 0 || g.advance == 0 => {}
            _ => {
                chosen.insert(g.cluster, i);
            }
        }
    }
    let mut out = vec![false; glyphs.len()];
    for &i in chosen.values() {
        out[i] = true;
    }
    out
}

/// ToUnicode: one `bfchar` entry per CID that has text.
fn to_unicode_cmap(texts: &[Option<String>]) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<(usize, &String)> = texts
        .iter()
        .enumerate()
        .filter_map(|(cid, t)| t.as_ref().map(|t| (cid, t)))
        .collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (id, text) in chunk {
            let mut hex = String::new();
            for u in text.encode_utf16() {
                let _ = write!(hex, "{u:04X}");
            }
            let _ = writeln!(s, "<{id:04X}> <{hex}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn cids_count_up_from_one_by_first_use_and_reuse_pairs() {
        let mut c = Cids::new(10, CID_LIMIT);
        assert_eq!(c.cid(5, 1, t("a")), 1);
        assert_eq!(c.cid(5, 1, None), 2);
        assert_eq!(c.cid(5, 1, t("b")), 3);
        assert_eq!(c.cid(0, 0, t("x")), 4, "glyph 0 with text is not CID 0");
        assert_eq!(c.cid(5, 1, t("a")), 1);
        assert_eq!(c.subset_gid, [0, 1, 1, 1, 0]);
        assert_eq!(c.gid, [0, 5, 5, 5, 0]);
        assert_eq!(c.text, [None, t("a"), None, t("b"), t("x")]);
    }

    #[test]
    fn past_the_limit_a_new_pair_reuses_its_glyphs_first_cid() {
        // Room for CIDs 0..=5 in a font of 3 glyphs.
        let mut c = Cids::new(3, 6);
        assert_eq!(c.cid(1, 1, t("a")), 1);
        assert_eq!(c.cid(1, 1, t("b")), 2);
        assert_eq!(c.cid(1, 1, t("c")), 3);
        // Two places stay free for glyphs 0 and 2, not yet seen.
        assert_eq!(c.cid(1, 1, t("d")), 1, "reuses glyph 1's first CID");
        assert_eq!(c.cid(2, 2, t("e")), 4);
        assert_eq!(c.cid(0, 0, t("f")), 5);
        assert_eq!(c.cid(2, 2, t("g")), 4);
        assert_eq!(c.subset_gid.len(), 6);
    }

    #[test]
    fn the_carrier_is_the_first_glyph_with_an_advance() {
        let g = |cluster, advance| Glyph {
            id: 1,
            advance,
            x_offset: 0,
            y_offset: 0,
            cluster,
        };
        let piece: Vec<char> = "abcd".chars().collect();
        // Visual order of a right-to-left piece: cluster 2 (c, d), then 0
        // (a, b) drawn as a zero-advance mark before its base.
        let glyphs = [g(2, 500), g(2, 0), g(0, 0), g(0, 400)];
        assert_eq!(
            carrier_texts(&piece, &glyphs),
            [t("cd"), None, None, t("ab")]
        );
        let marks = [g(0, 0), g(0, 0)];
        assert_eq!(carrier_texts(&piece[..1], &marks), [t("a"), None]);
    }
}
