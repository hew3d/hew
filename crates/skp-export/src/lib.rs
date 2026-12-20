//! Hew [`Document`] -> SketchUp `.skp`, through the clean-room Skpwright
//! writer: the 2026 container every current SketchUp saves, or the stream
//! container in any release Skpwright writes (3 to 8 and 2013 to 2020).
//!
//! The mapping is the one `skp-import` reads back as the same document, so
//! a document survives Hew -> `.skp` -> Hew:
//!
//! - every world **Object** becomes a SketchUp **group** of its own, placed
//!   at the identity: SketchUp's loose geometry sticks together where it
//!   touches, and Hew's solids must stay discrete. The group carries the
//!   Object's name, tag (as its layer), hidden state and base material (as
//!   the placement's paint, which SketchUp's default-material faces
//!   inherit exactly as Hew's unpainted faces resolve to the base);
//! - a **merge group** becomes a SketchUp group whose definition places its
//!   members (world coordinates, identity placement);
//! - a **component definition** becomes a SketchUp component definition: a
//!   lone member Object is the definition's own geometry, several are
//!   nested groups; member groups, member instances and member sketches go
//!   in as they would at world level, in definition-local coordinates;
//! - an **instance** becomes a component placement with its pose;
//! - a **sketch** (drawn, not extruded) becomes loose edges and faces in its
//!   owner's entity list — SketchUp's own form for unextruded drawing;
//! - **tags** become layers: in the 2026 container a path of several
//!   segments is layer folders (every segment but the last) holding a
//!   layer named by the last; a stream release has no folders, so a path
//!   joins with `/` into one flat layer. **Materials** keep
//!   name, color, opacity and texture, **scenes** keep camera, hidden
//!   entities, hidden tags (a hidden tag hides its subtree, so a hidden
//!   folder is a page's hidden folder) and section cut, and their own
//!   transition time and delay, **guides** keep lines and
//!   points, and the section plane, camera and axes come along.
//!
//! What `.skp` cannot hold is reported in [`Export::simplified`] — the
//! app's one-time notice reads it.
//!
//! I/O-free: a document in, bytes out (DEVELOPMENT.md rule 1 posture).

use std::collections::{BTreeMap, BTreeSet};

mod curves;
mod dicts;
mod folders;
mod merge;
mod pbr;
mod pids;
mod source;
mod texture;

pub use merge::{
    SaveUnits, Saved, save, save_in, save_with_guide_walk_limit, save_with_slot_limit,
};

pub use source::{
    DefSource, GroupSketches, MaterialSource, NodeSource, Origin, SkpSource, def_hash,
    geometry_hash, node_hash, object_hash,
};

use dicts::HewDict;
use kernel::{
    AttrTarget, CameraProjection, ComponentId, Document, EntityRef, GroupId, Guide, GuideId,
    InstanceId, MaterialId, NodeId, Object, ObjectId, Point3, SectionPlaneState, SketchId,
    Transform, trig,
};
use skp_import::AnnotationOrigin;
use skpwright::{
    Definition, DefinitionKind, Dictionary, GeometryRun, GuidePoint, Instance, Layer, Material,
    Mesh, MeshEdge, MeshFace, Model, Owner, PlacedInstance, SceneProperties, SectionPlane, Value,
};

/// Which SketchUp file to write: the file of one SketchUp version, or the
/// 2021-and-later container at whatever version holds the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The 2021-and-later container (a ZIP archive, what current SketchUp
    /// saves) at the lowest version that holds the content
    /// ([`skpwright::ArchiveTarget::ByContent`]): SketchUp 2026, unless the
    /// model holds something only SketchUp 2027 saves. Content the file
    /// cannot hold is left out and noted in [`Export::writer_notes`].
    ByContent,
    /// One version's own file: a stream release of
    /// [`skpwright::Release::ALL`] (SketchUp 3 to 8 and 2013 to 2020, each
    /// written in its own layout) or a container year of
    /// [`skpwright::Release::ARCHIVE`] (SketchUp 2021 to 2027, a ZIP
    /// archive). What the version cannot hold is dropped, never refused:
    /// the writer's notes say what, in [`Export::writer_notes`].
    Release(skpwright::Release),
}

impl Target {
    /// The release this target writes (`None` for by content).
    pub fn release(self) -> Option<skpwright::Release> {
        match self {
            Target::ByContent => None,
            Target::Release(r) => Some(r),
        }
    }

    /// Whether the file is the 2021-and-later ZIP container: by content, or
    /// a container year.
    pub fn is_archive(self) -> bool {
        match self {
            Target::ByContent => true,
            Target::Release(r) => r.container() == skpwright::Container::Zip,
        }
    }

    /// Whether the version holds layer folders (nested tags): by content, or
    /// a container year from 2022. Elsewhere Hew writes nested tags as flat
    /// layers named by their path.
    pub fn holds_folders(self) -> bool {
        match self {
            Target::ByContent => true,
            Target::Release(r) => self.is_archive() && r.number() >= 22,
        }
    }
}

/// The target named by a wire name: `"skp"` is by content, `"skp2023"` and
/// `"skp8"` a release (the number is the public one). `None` for anything
/// else, including header-number names such as `"skp14"` or `"skp21"`.
pub fn target_from_name(name: &str) -> Option<Target> {
    if name == "skp" {
        return Some(Target::ByContent);
    }
    skpwright::Release::ALL
        .into_iter()
        .chain(skpwright::Release::ARCHIVE)
        .map(Target::Release)
        .find(|&t| target_name(t) == name)
}

/// The wire name of a target: `"skp"`, or `"skp"` plus the public number of
/// the release (`"skp2023"`, `"skp8"`).
pub fn target_name(target: Target) -> String {
    match target {
        Target::ByContent => "skp".to_string(),
        Target::Release(r) => format!("skp{}", skp_import::public_number(r)),
    }
}

/// The target a save writes back for an opened `.skp` file's bytes: the
/// file's own SketchUp version where Hew can name it. A stream file takes its
/// own release (the header's version, [`skpwright::Release::of_version`]); a
/// stream file of a release Skpwright does not list (a header number that
/// names no release, or a year later than 2020) takes the nearest release it
/// writes, and [`unlisted_note`] says so. A ZIP file takes its container
/// year ([`archive_target`]); a ZIP file whose year cannot be named is
/// written by content.
pub fn target_of(bytes: &[u8]) -> Target {
    match skpwright::detect_container(bytes) {
        skpwright::Container::Stream => {
            let version = skpwright::header_info(bytes).map(|(version, _)| version);
            match version.as_deref().and_then(stream_release) {
                Some(r) => Target::Release(r),
                None => Target::Release(nearest_release(
                    version.as_deref().and_then(version_major).unwrap_or(0),
                )),
            }
        }
        skpwright::Container::Zip => {
            let year = skpwright::header_info(bytes)
                .and_then(|(version, _)| skpwright::Release::of_version(&version))
                .filter(|r| r.container() == skpwright::Container::Zip);
            let revision = skpwright::Document::open(bytes)
                .ok()
                .and_then(|d| d.revision());
            archive_target(year, revision)
        }
        _ => Target::ByContent,
    }
}

/// The target for a ZIP file from the year its label names (`None` when the
/// label names no container year) and the revision of its content.
///
/// A file with no year is by content. A file of 2027 is 2027. A file of 2021
/// to 2026 is its year, unless its content is revision 18 or higher, which
/// that year cannot hold: Skpwright never writes such a file, but a plain
/// Save as that year would lose the content, so it is by content.
pub(crate) fn archive_target(
    year: Option<skpwright::Release>,
    revision: Option<skpwright::Revision>,
) -> Target {
    match year {
        None => Target::ByContent,
        Some(r) if r == skpwright::Release::R2027 => Target::Release(r),
        Some(r) => match revision {
            Some(rev) if rev >= skpwright::Revision::R18 => Target::ByContent,
            _ => Target::Release(r),
        },
    }
}

/// Major number of a header's brace-form version: `"{17.3.116}"` is 17.
fn version_major(version: &str) -> Option<u32> {
    version
        .trim_start_matches('{')
        .split(['.', '}'])
        .next()?
        .parse()
        .ok()
}

/// The stream-container release a header's version names. A label of a
/// 2021-and-later release on a stream-layout file (which Skpwright reads) is
/// no stream release: `Release::of_version` would name an archive release
/// that a stream writer cannot take.
fn stream_release(version: &str) -> Option<skpwright::Release> {
    skpwright::Release::of_version(version).filter(|r| skpwright::Release::ALL.contains(r))
}

/// The written release closest to a version number (the older one on a
/// tie).
fn nearest_release(major: u32) -> skpwright::Release {
    skpwright::Release::ALL
        .into_iter()
        .min_by_key(|r| u32::from(r.number()).abs_diff(major))
        .expect("Release::ALL is not empty")
}

/// What to tell the user when a stream file of a release Skpwright does not
/// list is saved back as `release`: the file's own version cannot be
/// written, so the nearest release is. `None` for a listed release, a ZIP
/// or anything that is no SketchUp file.
pub fn unlisted_note(bytes: &[u8], release: skpwright::Release) -> Option<String> {
    if !matches!(
        skpwright::detect_container(bytes),
        skpwright::Container::Stream
    ) {
        return None;
    }
    let (version, _) = skpwright::header_info(bytes)?;
    if stream_release(&version).is_some() {
        return None;
    }
    let from = match skp_import::public_name(&version) {
        Some(name) => format!("{name} in the older file layout is not one Skpwright writes"),
        None => "the file comes from a SketchUp release Skpwright does not recognize".to_string(),
    };
    Some(format!(
        "{from}; saved as {}",
        skp_import::release_name(release)
    ))
}

/// A written `.skp` file.
#[derive(Debug, Clone)]
pub struct Export {
    /// The file.
    pub bytes: Vec<u8>,
    /// What the document holds that the `.skp` could not carry exactly, as
    /// short user-facing phrases, deduplicated and sorted. Empty when the
    /// file holds everything.
    pub simplified: Vec<String>,
    /// The Skpwright writer's own notes, one sentence per kind of content the
    /// chosen version could not hold, with every version in its public name
    /// ("SketchUp 2022 does not hold physically based materials; 1 left
    /// out"). Empty when the version held everything.
    pub writer_notes: Vec<String>,
    /// The persistent id each written node took: Hew stable id -> `.skp`
    /// persistent id, for objects, groups and instances.
    pub pids: BTreeMap<u64, u32>,
}

/// Why a document could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    /// The writer refused the model (a bug here: the model this crate
    /// builds must always be writable).
    Write(String),
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::Write(m) => write!(f, "could not write the SketchUp file: {m}"),
        }
    }
}

impl std::error::Error for ExportError {}

impl From<skpwright::Error> for ExportError {
    fn from(e: skpwright::Error) -> Self {
        ExportError::Write(e.0)
    }
}

pub use skpwright::WriteEnv;

/// Write `doc` as a `.skp` file in the `target` container. Any open
/// group or component editing session is closed first, exactly as a `.hew`
/// save does. `env` is the save time and seed the file records
/// ([`WriteEnv::system`] where the platform has a clock; the browser
/// passes its own).
pub fn export(doc: &Document, target: Target, env: WriteEnv) -> Result<Export, ExportError> {
    export_in(doc, target, env, None)
}

/// [`export`], the file opening in `units` (a new SketchUp model's units
/// without).
pub fn export_in(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    units: Option<DisplayUnits>,
) -> Result<Export, ExportError> {
    export_limited(doc, target, env, units, SLOT_LIMIT)
}

/// [`export`] with the slot ceiling (65,535 in a real file: a `.skp`
/// numbers its materials and layers in 16 bits) replaced by `limit`, for
/// specs that check what a save does past the ceiling without building
/// 65,536 entries. ``limit` counts slots: materials, and layers including Layer0.
#[doc(hidden)]
pub fn export_with_slot_limit(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    limit: usize,
) -> Result<Export, ExportError> {
    export_limited(doc, target, env, None, limit.min(SLOT_LIMIT))
}

/// The most slots a `.skp` written here reads back whole: materials, and
/// layers counting Layer0 (so one fewer tag). Slots are 16-bit (65,535),
/// but `skpwright::Model::parse` of a file written with 65,535 materials
/// returns only 65,521 material links (14 slots are reserved by the
/// format), and the last layers are lost the same way. Past 65,521 a slot
/// is unreadable, so it is never written.
#[doc(hidden)]
pub const SLOT_LIMIT: usize = 65_521;

fn export_limited(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    units: Option<DisplayUnits>,
    limit: usize,
) -> Result<Export, ExportError> {
    let doc = doc.session_closed();
    let mut authored = author_with(Author {
        folders: target.holds_folders(),
        no_section_fill: target.release().is_some_and(|r| r.number() <= 17),
        slot_limit: limit,
        ..Author::new(&doc)
    });
    if let Some(u) = units {
        authored.model.units = u.units();
    }
    let (bytes, writer_notes) = write(&authored.model, target, env)?;
    Ok(Export {
        bytes,
        simplified: authored.simplified.into_iter().collect(),
        writer_notes,
        pids: authored.pids,
    })
}

/// The length units a written file opens in (SketchUp's Model Info ▸
/// Units) — Hew's display formats, each at the precision Hew shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayUnits {
    Meters,
    Centimeters,
    Millimeters,
    /// Feet and inches, to 1/16".
    Architectural,
    /// Inches with a fraction, to 1/16".
    FractionalInches,
    DecimalInches,
}

impl DisplayUnits {
    /// From the app's format names: `m`, `cm`, `mm`, `arch`, `frac_in`,
    /// `dec_in`.
    pub fn from_name(name: &str) -> Option<DisplayUnits> {
        Some(match name {
            "m" => DisplayUnits::Meters,
            "cm" => DisplayUnits::Centimeters,
            "mm" => DisplayUnits::Millimeters,
            "arch" => DisplayUnits::Architectural,
            "frac_in" => DisplayUnits::FractionalInches,
            "dec_in" => DisplayUnits::DecimalInches,
            _ => return None,
        })
    }

    /// SketchUp's settings for them: format (0 decimal, 1 architectural,
    /// 3 fractional), unit (0 in, 2 mm, 3 cm, 4 m), precision (decimal
    /// places, or 4 for 1/16"), length snapping to one step of that
    /// precision (stored in inches, as SketchUp's own metric files hold
    /// it), angle snapping to 15°, and area and volume in the same unit.
    pub fn units(self) -> skpwright::Units {
        self.over(skpwright::Units::sketchup_default())
    }

    /// `units` with these length settings (format, unit, precision,
    /// snapping step, area and volume) and every other setting as it was:
    /// a file's own angle precision and snapping survive a change of unit.
    pub fn over(self, units: skpwright::Units) -> skpwright::Units {
        use DisplayUnits::*;
        const IN: f64 = 0.0254;
        let (format, unit, precision, snap) = match self {
            Meters => (0, 4, 3, 0.001 / IN),
            Centimeters => (0, 3, 2, 0.0001 / IN),
            Millimeters => (0, 2, 1, 0.0001 / IN),
            Architectural => (1, 0, 4, 0.0625),
            FractionalInches => (3, 0, 4, 0.0625),
            DecimalInches => (0, 0, 3, 0.001),
        };
        skpwright::Units {
            length_format: format,
            length_unit: unit,
            length_precision: precision,
            length_snap_length: snap,
            area_unit: Some(unit),
            volume_unit: Some(unit),
            area_precision: Some(2),
            volume_precision: Some(2),
            ..units
        }
    }
}

/// The model in `target`'s container: the bytes, and what a 2017 file
/// could not take.
pub(crate) fn write(
    model: &Model,
    target: Target,
    env: WriteEnv,
) -> Result<(Vec<u8>, Vec<String>), ExportError> {
    let (bytes, notes) = match target {
        Target::ByContent => {
            let d = skpwright::Document::from_model_with(model, env)?;
            let notes = d.notes().to_vec();
            (d.write()?, notes)
        }
        Target::Release(r) if r.container() == skpwright::Container::Zip => {
            model.to_archive_with(skpwright::ArchiveTarget::Release(r), env)?
        }
        Target::Release(r) => {
            let d = skpwright::StreamDocument::from_model_with(model, r, env)?;
            let notes = d.notes().to_vec();
            (d.write(), notes)
        }
    };
    Ok((bytes, public_notes(notes)))
}

/// Skpwright's notes with every version it names given its public name
/// ("release 2022" is "SketchUp 2022", the header's 14 is "SketchUp 2014",
/// "revision 17" is "SketchUp 2026"). A number outside the versions that
/// exist, and every other word, is left as it is.
pub(crate) fn public_notes(notes: Vec<String>) -> Vec<String> {
    notes.into_iter().map(|n| public_note(&n)).collect()
}

fn public_note(note: &str) -> String {
    let mut out = String::with_capacity(note.len() + 16);
    let mut rest = note;
    let mut before = true;
    while let Some(i) = next_token(rest, before) {
        let (head, tail) = rest.split_at(i);
        out.push_str(head);
        let (word, after_word) = if let Some(t) = tail.strip_prefix("release ") {
            ("release ", t)
        } else {
            ("revision ", &tail["revision ".len()..])
        };
        let digits = after_word
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after_word.len());
        let replaced = after_word[..digits].parse::<u32>().ok().and_then(|n| {
            // A longer run of digits, or a zero-padded one, is not a version.
            if digits > 4 || after_word.starts_with('0') {
                return None;
            }
            if word == "release " {
                match n {
                    3..=8 | 2013..=2027 => Some(n),
                    13..=27 => Some(2000 + n),
                    _ => None,
                }
            } else {
                match n {
                    17 => Some(2026),
                    18 => Some(2027),
                    _ => None,
                }
            }
        });
        match replaced {
            Some(year) if digits > 0 => {
                out.push_str(&format!("SketchUp {year}"));
                rest = &after_word[digits..];
                before = false;
            }
            _ => {
                out.push_str(word);
                rest = after_word;
                before = true;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where the next `release ` or `revision ` token starts, at a word
/// boundary (the start of the text, or after a non-alphanumeric character).
/// `at_start` says whether `s` begins the note.
fn next_token(s: &str, at_start: bool) -> Option<usize> {
    let mut from = 0;
    while from < s.len() {
        let a = s[from..].find("release ").map(|i| i + from);
        let b = s[from..].find("revision ").map(|i| i + from);
        let i = match (a, b) {
            (Some(a), Some(b)) => a.min(b),
            (a, b) => a.or(b)?,
        };
        let ok = if i == 0 {
            at_start
        } else {
            !s[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric())
        };
        if ok {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

/// A document as an Skpwright model, before it is written.
pub struct Authored {
    pub model: Model,
    pub simplified: BTreeSet<String>,
    pub pids: BTreeMap<u64, u32>,
    /// Where each node written now sits in the file (by stable id).
    pub origins: BTreeMap<u64, Origin>,
    /// Each component definition's file definition: name and paint.
    pub def_sources: BTreeMap<u64, (String, u16)>,
    /// Each component definition's file definition, by its map index.
    pub def_maps: BTreeMap<u64, u32>,
    /// Objects written as the file's loose geometry.
    pub loose_written: usize,
    /// Annotations left to the file's own records.
    pub kept_annotations: BTreeSet<kernel::AnnotationId>,
    /// Where each annotation written from the document sits in the file.
    pub written_annotations: BTreeMap<kernel::AnnotationId, AnnotationOrigin>,
    /// Tag stable id -> the written layer's name ([`SkpSource::layers`]).
    pub tag_layers: BTreeMap<u64, String>,
    /// Each scene's stable id, in the written file's scene order.
    pub scene_sids: Vec<u64>,
    /// The source's loose geometry was kept as it was.
    pub loose_kept: bool,
    /// The source file's placements carried unread ([`SkpSource::unread`]).
    pub unread: BTreeSet<u32>,
    /// Material stable id -> the written record ([`SkpSource::materials`]).
    pub material_sources: BTreeMap<u64, MaterialSource>,
}

/// Build the Skpwright model for `doc` (which must have no open session —
/// [`export`] closes it).
pub fn author(doc: &Document) -> Authored {
    author_with(Author::new(doc))
}

/// Run an author over its document: from nothing, or (in reuse mode) into
/// the source file's own model.
pub(crate) fn author_with(mut a: Author) -> Authored {
    let doc = a.doc;
    // More tags than a file numbers: only the ones an entity is on are
    // written, found by a first pass that writes none of them.
    if a.reuse.is_none()
        && a.tag_filter.is_none()
        && !a.probe
        && a.tags.keys().filter(|p| !p.is_empty()).count() >= a.slot_limit
    {
        let probe = Author {
            probe: true,
            slot_limit: a.slot_limit,
            ..Author::new(doc)
        };
        a.tag_filter = Some(author_run(probe).1);
    }
    author_run(a).0
}

fn author_run(mut a: Author) -> (Authored, BTreeSet<Vec<String>>) {
    let doc = a.doc;
    let reuse = a.reuse.is_some();
    if reuse {
        a.materials_on_source();
        a.layers_on_source();
    } else {
        // (The probe paints nothing: it only finds the tags.)
        if !a.probe {
            a.materials();
        }
        a.layers();
    }
    let mut root = if reuse {
        a.root_on_source()
    } else {
        RunBuf::default()
    };
    for node in doc.top_level_nodes() {
        a.place_node(&mut root, node, Frame::World);
    }
    if reuse {
        a.loose_on_source(&mut root);
        a.images_on_source();
    }
    // Free drawing (a group's goes with its group, a solid's with the
    // solid). The file's loose
    // edges standing for a sketch unchanged since the open stay as they
    // are when the loose geometry is kept.
    let loose_kept = a.reuse.as_ref().is_some_and(|r| r.keep_loose);
    let sketches: Vec<SketchId> = doc
        .sketch_ids()
        .into_iter()
        .filter(|&s| source::is_free(doc, s))
        .filter(|&s| {
            !(loose_kept
                && a.reuse.as_ref().is_some_and(|r| {
                    doc.sid_of(&EntityRef::Sketch(s))
                        .is_some_and(|sid| r.source.loose_sketches.contains_key(&sid))
                }))
        })
        .collect();
    if !sketches.is_empty() {
        a.model_hew.set("loose", Value::Text("sketches".into()));
    }
    for sk in sketches {
        a.sketch_into(&mut root, sk);
    }
    // (Before the hidden edges bounding no face: the carry decorates only
    // what the sketches wrote.)
    a.sketch_carry_on_source(&mut root);
    a.hidden_edges_on_source(&mut root);
    a.note_unsaved_attributes();
    a.note_unplaced_components();
    a.loose_kept = loose_kept;
    let sections = if reuse {
        a.guides_on_source(&mut root);
        a.sections_on_source(&mut root)
    } else {
        a.guides(&mut root);
        a.section_planes(&mut root)
    };
    if reuse {
        a.scenes_on_source(&sections);
        a.view();
        a.camera_on_source();
        a.model_dictionaries_on_source();
        a.annotations_on_source(&root);
    } else {
        a.scenes(&sections);
        a.view();
    }
    a.annotations(&mut root);
    let root_map = None;
    a.push_run(root, root_map);
    if reuse {
        a.prune_unplaced_groups_on_source();
        a.prune_materials_on_source();
    }
    let mut src_folders_released = false;
    if a.folders {
        a.release_folder_layers();
    } else if reuse {
        src_folders_released = a.release_source_folders();
    }
    if reuse || a.folders {
        a.prune_layers_on_source();
    }
    if reuse {
        a.drop_unwritable_line_styles();
    }
    if a.folders {
        a.finish_folders();
    }
    if a.folders {
        // The file's folders are the tags' hierarchy: a reader takes them
        // over the recorded paths, which a SketchUp edit leaves stale.
        a.model_hew.set("folders", Value::Bool(true));
    }
    a.finish_pages();
    a.instance_hatch_on_source();
    a.model.definition_links.sort_by_key(|l| l.0);
    a.finish_dictionaries();
    // The layer each tag stands for in the written file, by stable id.
    let tag_layers: BTreeMap<u64, String> = a
        .layer_slot
        .iter()
        .filter_map(|(path, &slot)| {
            let sid = doc.sid_of(&EntityRef::Tag(path.clone()))?;
            let name = a.model.layer_of(slot)?.name.clone();
            Some((sid, name))
        })
        .collect();
    let material_sources: BTreeMap<u64, MaterialSource> = a
        .mat_slot
        .iter()
        .filter_map(|(&id, &slot)| {
            let sid = doc.sid_of(&EntityRef::Material(id))?;
            let record = match a.model.material_of(slot)? {
                skpwright::Material::Solid { name, .. }
                | skpwright::Material::Textured { name, .. } => name.clone(),
            };
            let identity = source::material_hash(doc, Some(id));
            Some((sid, MaterialSource { identity, record }))
        })
        .collect();
    // A version without folders gets no folder tree, the source file's
    // included (`release_source_folders`), so this is the one report.
    if !a.folders {
        if a.tags.keys().any(|p| p.len() > 1) {
            a.note("layer folders: nested tags are written as flat layers named by their path");
        } else if src_folders_released {
            // Nothing is nested, so only folders holding no tag are lost.
            a.note("layer folders: the source file's empty folders are not kept");
        }
    }
    let hits = a.tag_hits.take();
    let authored = Authored {
        tag_layers,
        material_sources,
        scene_sids: a.scene_sids,
        loose_kept: a.loose_kept,
        model: a.model,
        simplified: a.simplified,
        pids: a.pids,
        origins: a.origins,
        def_sources: a.def_sources,
        def_maps: a.def_maps,
        loose_written: a.loose_written,
        kept_annotations: a.kept_annotations,
        written_annotations: a.written_annotations,
        unread: a.reuse.map(|r| r.unread).unwrap_or_default(),
    };
    (authored, hits)
}

/// Every tag the document has, with its hidden flag: the registered ones,
/// and the ones only an entity carries (the registry does not list a tag
/// typed onto something, see [`Document::tag_meta`]; such a tag shows).
fn document_tags(doc: &Document) -> BTreeMap<Vec<String>, bool> {
    let mut tags: BTreeMap<Vec<String>, bool> =
        doc.tag_meta().map(|(p, h)| (p.to_vec(), h)).collect();
    for path in carried_tags(doc) {
        tags.entry(path.to_vec()).or_insert(false);
    }
    tags
}

/// The tags something in the document is on, what is inside component
/// definitions included.
fn carried_tags(doc: &Document) -> BTreeSet<&[String]> {
    // (A definition's Objects are live ones; its groups, placements and
    // drawing are listed by the definition alone.)
    let mut in_defs: Vec<NodeId> = Vec::new();
    let mut def_sketches: Vec<SketchId> = Vec::new();
    for c in doc.component_ids() {
        let mut stack = doc.def_member_nodes(c).unwrap_or_default();
        while let Some(n) = stack.pop() {
            if let NodeId::Group(g) = n {
                stack.extend(doc.group_members(g).unwrap_or_default());
            }
            in_defs.push(n);
        }
        def_sketches.extend(doc.def_member_sketches(c).unwrap_or_default());
    }
    let objects = doc.live_object_ids().into_iter().map(NodeId::Object);
    let groups = doc.group_ids().into_iter().map(NodeId::Group);
    let placed = doc.instance_ids().into_iter().map(NodeId::Instance);
    let sketches = doc.sketch_ids().into_iter().chain(def_sketches);
    objects
        .chain(groups)
        .chain(placed)
        .chain(in_defs)
        .map(|n| doc.node_tags(n))
        .chain(sketches.map(|s| doc.sketch_tags(s)))
        .chain(doc.guide_ids().into_iter().map(|g| doc.guide_tags(g)))
        .chain(
            doc.annotation_ids()
                .into_iter()
                .map(|a| doc.annotation_tags(a)),
        )
        .flatten()
        .map(Vec::as_slice)
        .collect()
}

/// Whether node coordinates are world (a world tree node) or a
/// definition's local frame. The document's geometry is already in the right
/// frame either way; what a save back keeps of the file's is brought into it.
#[derive(Clone, Copy)]
enum Frame {
    World,
    Definition,
}

/// A placement the dictionaries wait on: written ones by the pid they were
/// given (no other written placement has it), carried ones by their list
/// and position (a file may carry several that share a pid).
#[derive(Debug, Clone, Copy)]
enum PlacementRef {
    Pid(u32),
    At(usize, usize),
}

struct Author<'d> {
    doc: &'d Document,
    /// Every tag of the document with its hidden flag ([`document_tags`]).
    tags: BTreeMap<Vec<String>, bool>,
    /// The document's groups' own sketches, looked up once.
    group_sketches: GroupSketches,
    /// The pids holding a name record in `model.instances`, read from it
    /// at the first placement so that rewriting one does not scan them all.
    named_pids: Option<BTreeSet<u32>>,
    /// How many component definitions hold each name
    /// ([`Author::def_taken_name`]), kept current as definitions are
    /// added, claimed and renamed; built at the first name asked for.
    def_names: std::cell::RefCell<Option<BTreeMap<String, u32>>>,
    model: Model,
    /// The next persistent id to hand out (ids start at 1; 0 = none).
    next_pid: u32,
    /// The next definition map index (the key placements name).
    next_def: u32,
    /// Definition map indexes `next_def` steps over: the file's, when it
    /// leaves none past its highest.
    taken_defs: BTreeSet<u32>,
    /// Hew material -> `.skp` face material slot (slot k+1 = materials[k]).
    mat_slot: BTreeMap<MaterialId, u16>,
    /// Tag path -> `.skp` layer slot (slot 0 = the default layer).
    layer_slot: BTreeMap<Vec<String>, u16>,
    /// Component definition -> its `.skp` definition map index.
    def_of: BTreeMap<ComponentId, u32>,
    /// Groups written so far, for SketchUp's "Group#N" definition names.
    groups_written: u32,
    simplified: BTreeSet<String>,
    /// The tile sizes (inches) of the document's textured materials: what
    /// SketchUp may choose for a face that inherits one of them.
    textured_sizes: Vec<(f64, f64)>,
    pids: BTreeMap<u64, u32>,
    /// Dictionaries of placements, by pid or by place (a written
    /// placement's run and place in it are known only once every run is
    /// written; a carried one's are known when it is put in its list).
    placement_dicts: Vec<(PlacementRef, Vec<Dictionary>)>,
    /// Dictionaries of definitions, by map index.
    def_dicts: Vec<(u32, Vec<Dictionary>)>,
    /// The model's `hew` dictionary.
    model_hew: HewDict,
    /// Reuse mode: writing into the source file's own model.
    reuse: Option<merge::Reuse>,
    /// Where each node written sits in the file (by stable id).
    origins: BTreeMap<u64, Origin>,
    /// Each component definition's file definition: name and paint.
    def_sources: BTreeMap<u64, (String, u16)>,
    /// Each component definition's file definition, by its map index.
    def_maps: BTreeMap<u64, u32>,
    loose_written: usize,
    /// Annotations a save back leaves to the file's own record (unchanged
    /// since it was read from it), not written again.
    kept_annotations: BTreeSet<kernel::AnnotationId>,
    /// The others, by the record written for each.
    written_annotations: BTreeMap<kernel::AnnotationId, AnnotationOrigin>,
    /// The attribute dictionaries of a dropped file record, carried onto
    /// the annotation the document writes in its place.
    carried_annotation_dicts: BTreeMap<kernel::AnnotationId, Vec<skpwright::Dictionary>>,
    loose_kept: bool,
    /// Writing the 2026 container: tag paths become layer folders.
    folders: bool,
    /// The target is a stream release with no section-fill byte (17 or
    /// older): a scene's fill on is not kept, and the export says so.
    no_section_fill: bool,
    /// The source file's folders as tag paths, pre-order.
    src_folder_paths: Vec<Vec<String>>,
    /// Tags whose layer this save made (not the file's own).
    new_tag_layers: BTreeSet<Vec<String>>,
    /// The attributes of the tags that stand as folders alone, by path:
    /// they move from the layer the tag gave up to its folder.
    released_attrs: Vec<(Vec<String>, Vec<skpwright::Dictionary>)>,
    /// The most materials, and tags besides Layer0, this save writes.
    slot_limit: usize,
    /// Past the limit: the tags that get a layer (those an entity is on).
    tag_filter: Option<BTreeSet<Vec<String>>>,
    /// A first pass that only finds which tags an entity is on.
    probe: bool,
    /// The tags entities were found on, while `probe`.
    tag_hits: std::cell::RefCell<BTreeSet<Vec<String>>>,
    /// What each group a save back rewrites is painted with, settled once
    /// (`Author::group_paint_kept`).
    group_paint_memo: std::cell::RefCell<BTreeMap<GroupId, u16>>,
    /// The paint a placement of each definition takes from it when it has
    /// none of its own (`Author::def_paint_of`).
    def_paint_memo: std::cell::RefCell<BTreeMap<ComponentId, u16>>,
    /// Each scene's own page settings, in the document's order.
    page_plans: Vec<folders::PagePlan>,
    /// Each document scene's stable id, in the order written.
    scene_sids: Vec<u64>,
    /// The folders' paths before and after this save, pre-order.
    folder_paths: Option<folders::FolderPaths>,
}

impl<'d> Author<'d> {
    fn new(doc: &'d Document) -> Self {
        Author {
            doc,
            tags: document_tags(doc),
            group_sketches: GroupSketches::of(doc),
            named_pids: None,
            def_names: std::cell::RefCell::new(None),
            group_paint_memo: std::cell::RefCell::default(),
            def_paint_memo: std::cell::RefCell::default(),
            model: Model::default(),
            next_pid: 1,
            next_def: 1,
            taken_defs: BTreeSet::new(),
            mat_slot: BTreeMap::new(),
            layer_slot: BTreeMap::new(),
            def_of: BTreeMap::new(),
            groups_written: 0,
            simplified: BTreeSet::new(),
            textured_sizes: doc
                .materials()
                .iter()
                .filter_map(|(_, m)| m.texture.as_ref())
                .map(|t| (inches(t.world_size[0]), inches(t.world_size[1])))
                .collect(),
            pids: BTreeMap::new(),
            placement_dicts: Vec::new(),
            def_dicts: Vec::new(),
            model_hew: HewDict::default(),
            reuse: None,
            origins: BTreeMap::new(),
            def_sources: BTreeMap::new(),
            def_maps: BTreeMap::new(),
            loose_written: 0,
            kept_annotations: BTreeSet::new(),
            written_annotations: BTreeMap::new(),
            carried_annotation_dicts: BTreeMap::new(),
            loose_kept: false,
            folders: false,
            no_section_fill: false,
            src_folder_paths: Vec::new(),
            new_tag_layers: BTreeSet::new(),
            released_attrs: Vec::new(),
            page_plans: Vec::new(),
            scene_sids: Vec::new(),
            folder_paths: None,
            slot_limit: SLOT_LIMIT,
            tag_filter: None,
            probe: false,
            tag_hits: Default::default(),
        }
    }

    /// The Hew attributes of `target` as SketchUp dictionaries.
    fn attrs(&self, target: AttrTarget) -> Vec<Dictionary> {
        match self.doc.attr_get(&target) {
            Ok(Some(d)) => dicts::from_attrs(d),
            _ => Vec::new(),
        }
    }

    /// Whether the root list's loose geometry is Hew's: written from the
    /// document, or kept from a source whose loose geometry Hew built.
    fn loose_built(&self) -> bool {
        self.reuse
            .as_ref()
            .is_none_or(|r| !r.keep_loose || r.source_loose_built)
    }

    /// Push a finished entity list into the model, its faces'
    /// dictionaries with it.
    fn push_run(&mut self, mut run: RunBuf, def: Option<u32>) -> usize {
        // A definition rewritten in its file record's place takes back the
        // hidden edges bounding no face the document never held.
        if let Some(at) = def.and_then(|map| self.reuse.as_ref()?.replace_runs.get(&map).copied()) {
            self.def_hidden_edges_into(&mut run, at);
        }
        let ri = self.model.geometry.len();
        // One attribute set per face and per edge: what a piece carried
        // from the file and what the writer makes for it are merged.
        let mut face_at: BTreeMap<usize, usize> = BTreeMap::new();
        for (fi, d) in std::mem::take(&mut run.face_dicts) {
            match face_at.get(&fi) {
                Some(&k) => self.model.dictionaries[k].dictionaries.push(d),
                None => {
                    face_at.insert(fi, self.model.dictionaries.len());
                    self.model.dictionaries.push(skpwright::Attributes {
                        owner: Owner::Face(ri, fi),
                        dictionaries: vec![d],
                    });
                }
            }
        }
        let mut edge_at: BTreeMap<usize, usize> = BTreeMap::new();
        for (ei, dictionaries) in std::mem::take(&mut run.edge_dicts) {
            match edge_at.get(&ei) {
                Some(&k) => self.model.dictionaries[k].dictionaries.extend(dictionaries),
                None => {
                    edge_at.insert(ei, self.model.dictionaries.len());
                    self.model.dictionaries.push(skpwright::Attributes {
                        owner: Owner::Edge(ri, ei),
                        dictionaries,
                    });
                }
            }
        }
        for (k, d) in std::mem::take(&mut run.section_dicts) {
            self.model.dictionaries.push(skpwright::Attributes {
                owner: Owner::SectionPlane(ri, k),
                dictionaries: vec![d],
            });
        }
        for (ci, d) in std::mem::take(&mut run.curve_dicts) {
            self.model.dictionaries.push(skpwright::Attributes {
                owner: Owner::Curve(ri, ci),
                dictionaries: vec![d],
            });
        }
        let planes = std::mem::take(&mut run.sketch_planes);
        let imported_sketches = std::mem::take(&mut run.imported_sketches);
        let tagged_sketches = std::mem::take(&mut run.sketch_tag_paths);
        // The tags of each tagged sketch that owns no edge alone: a shared
        // edge carries one layer for all its owners, so those tags are
        // recorded here (`shared_sketch_tags`).
        let mut shared_sketch_tags: Vec<Value> = Vec::new();
        // A lone edge's `one_curve` entries, `[[sketch, number], …]`, by edge.
        let mut lone_numbers: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
        for (ei, si, n) in std::mem::take(&mut run.lone_curves) {
            lone_numbers
                .entry(ei)
                .or_default()
                .push(Value::Array(vec![Value::Int(si as i32), Value::Int(n)]));
        }
        if planes.len() > 1 {
            // An edge two sketches share is written once; `sketch` names
            // the first owner and `sketches`, written for such an edge
            // only, every owner from the one list (the first among them).
            let mut owners: Vec<(usize, Vec<usize>)> = Vec::new();
            let mut at: BTreeMap<usize, usize> = BTreeMap::new();
            for (ei, si) in std::mem::take(&mut run.sketch_edges) {
                match at.get(&ei) {
                    Some(&k) => {
                        if !owners[k].1.contains(&si) {
                            owners[k].1.push(si);
                        }
                    }
                    None => {
                        at.insert(ei, owners.len());
                        owners.push((ei, vec![si]));
                    }
                }
            }
            let mut has_edge: BTreeSet<usize> = BTreeSet::new();
            let mut has_own: BTreeSet<usize> = BTreeSet::new();
            for (_, sketches) in &owners {
                has_edge.extend(sketches.iter().copied());
                if let [only] = sketches.as_slice() {
                    has_own.insert(*only);
                }
            }
            for (si, paths) in &tagged_sketches {
                if has_edge.contains(si) && !has_own.contains(si) {
                    shared_sketch_tags.push(Value::Array(vec![
                        Value::Int(*si as i32),
                        Value::Array(paths.iter().map(|p| dicts::path_value(p)).collect()),
                    ]));
                }
            }
            for (ei, sketches) in owners {
                let mut h = HewDict::default();
                h.set("sketch", Value::Int(sketches[0] as i32));
                if let Some(v) = lone_numbers.remove(&ei) {
                    h.set("one_curve", Value::Array(v));
                }
                if sketches.len() > 1 {
                    h.set(
                        "sketches",
                        Value::Array(sketches.iter().map(|&s| Value::Int(s as i32)).collect()),
                    );
                }
                let hew = h.into_dictionary().into_iter();
                match edge_at.get(&ei) {
                    Some(&k) => self.model.dictionaries[k].dictionaries.extend(hew),
                    None => self.model.dictionaries.push(skpwright::Attributes {
                        owner: Owner::Edge(ri, ei),
                        dictionaries: hew.collect(),
                    }),
                }
            }
        }
        // A lone edge of a list with one sketch has no `sketch` entry to
        // carry its number.
        for (ei, v) in lone_numbers {
            let mut h = HewDict::default();
            h.set("one_curve", Value::Array(v));
            let hew = h.into_dictionary().into_iter();
            match edge_at.get(&ei) {
                Some(&k) => self.model.dictionaries[k].dictionaries.extend(hew),
                None => self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Edge(ri, ei),
                    dictionaries: hew.collect(),
                }),
            }
        }
        // Geometry Hew built (not a file's own, carried as it was): a reader
        // takes it as written, without the repair a foreign mesh needs.
        if def.is_none() && self.loose_built() {
            self.model_hew.set("loose_built", Value::Bool(true));
        }
        match def {
            Some(map) => {
                let mut h = HewDict::default();
                h.set("built", Value::Bool(true));
                if let Some(loose) = run.loose {
                    h.set("loose", Value::Text(loose.into()));
                }
                if !planes.is_empty() {
                    h.set("sketch_planes", Value::Array(planes));
                }
                if !imported_sketches.is_empty() {
                    h.set("imported_sketches", Value::Array(imported_sketches));
                }
                if !shared_sketch_tags.is_empty() {
                    h.set("shared_sketch_tags", Value::Array(shared_sketch_tags));
                }
                if run.imported {
                    h.set("imported", Value::Bool(true));
                }
                self.def_dicts
                    .extend(h.into_dictionary().map(|d| (map, vec![d])));
            }
            None => {
                if !planes.is_empty() {
                    self.model_hew.set("sketch_planes", Value::Array(planes));
                }
                if !imported_sketches.is_empty() {
                    self.model_hew
                        .set("imported_sketches", Value::Array(imported_sketches));
                }
                if !shared_sketch_tags.is_empty() {
                    self.model_hew
                        .set("shared_sketch_tags", Value::Array(shared_sketch_tags));
                }
            }
        }
        // The root list in reuse mode, and a definition rewritten in its
        // file record's place, replace the file's run: what the document
        // does not hold of it (images, polylines, a definition's own
        // section planes and guide points) stays.
        let replace = match (&self.reuse, def) {
            (Some(r), None) => Some(r.root),
            (Some(r), Some(map)) => r.replace_runs.get(&map).copied(),
            (None, _) => None,
        };
        match replace {
            Some(at) => {
                let new = run.finish(def);
                // The file's images the document read in are written as
                // the document has them (`image_into`); one it could not
                // show stays as it was.
                let read_in: BTreeSet<u32> = self
                    .reuse
                    .as_ref()
                    .map(|r| {
                        r.source
                            .nodes
                            .values()
                            .filter_map(|n| match n.origin {
                                Origin::Image { pid } => Some(pid),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let old = &mut self.model.geometry[at];
                let keep_own = def.is_some();
                old.mesh = new.mesh;
                old.curves = new.curves;
                old.placed = new.placed;
                // (The root list's own images are edited where they are,
                // `reuse_node`; a rewritten definition's are written anew.)
                if keep_own {
                    old.images.retain(|im| !read_in.contains(&im.pid));
                }
                old.images.extend(new.images);
                let carried = self.carried_into(at);
                self.model.geometry[at].placed.extend(carried);
                // (A group definition reframed to the identity keeps none
                // of its old guide points: they were in the old frame. Its
                // sections were carried into the new one, `group_in_place`.)
                let reframed = self.reuse.as_ref().is_some_and(|r| {
                    def.is_some_and(|map| r.reframed_defs.contains(&(map as usize)))
                });
                let old = &mut self.model.geometry[at];
                old.curve_members.clear();
                old.relationships.clear();
                if !keep_own || !new.sections.is_empty() {
                    old.sections = new.sections;
                }
                if !keep_own || reframed || !new.guide_points.is_empty() {
                    old.guide_points = new.guide_points;
                }
                if def.is_none() {
                    old.active_section = new.active_section;
                }
                // Dictionaries authored for this run were keyed to `ri`.
                for a in self.model.dictionaries.iter_mut() {
                    match &mut a.owner {
                        Owner::Face(x, _) | Owner::Edge(x, _) | Owner::Curve(x, _) if *x == ri => {
                            *x = at
                        }
                        _ => {}
                    }
                }
                at
            }
            None => {
                self.model.geometry.push(run.finish(def));
                ri
            }
        }
    }

    /// Resolve every pending dictionary to its owner and add the model's.
    fn finish_dictionaries(&mut self) {
        let mut at: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        for (ri, r) in self.model.geometry.iter().enumerate() {
            for (pi, p) in r.placed.iter().enumerate() {
                at.insert(p.pid, (ri, pi));
            }
        }
        for (owner, dictionaries) in std::mem::take(&mut self.placement_dicts) {
            // A placement the file carried keeps its place, whatever pid it
            // shares; one written is told by its pid, which no other
            // written placement has.
            let place = match owner {
                PlacementRef::At(ri, pi) => Some((ri, pi)),
                PlacementRef::Pid(pid) => at.get(&pid).copied(),
            };
            if let Some((ri, pi)) = place {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Instance(ri, pi),
                    dictionaries,
                });
            }
        }
        // One dictionary per name and definition: a definition's `hew`
        // entries come from more than one place (its member, its run).
        let mut by_def: BTreeMap<u32, Vec<Dictionary>> = BTreeMap::new();
        for (map, ds) in std::mem::take(&mut self.def_dicts) {
            let list = by_def.entry(map).or_default();
            for d in ds {
                match list.iter_mut().find(|e| e.name == d.name) {
                    Some(e) => e.entries.extend(d.entries),
                    None => list.push(d),
                }
            }
        }
        if let Some(r) = self.reuse.as_ref() {
            for (&map, theirs) in &r.rewritten_def_dicts {
                let ours = by_def.remove(&map).unwrap_or_default();
                let mut kept = merge::keep_unread(theirs, ours);
                // A group's definition is nothing the document holds, so
                // none of what its dictionaries say was read: they stay.
                if self
                    .model
                    .definitions
                    .iter()
                    .any(|d| d.map_index == Some(map as usize) && d.kind == DefinitionKind::Group)
                {
                    for d in theirs.iter().filter(|d| d.name != dicts::HEW) {
                        match kept.iter_mut().find(|k| k.name == d.name) {
                            Some(k) => *k = d.clone(),
                            None => kept.push(d.clone()),
                        }
                    }
                }
                if !kept.is_empty() {
                    by_def.insert(map, kept);
                }
            }
        }
        for (map, dictionaries) in by_def {
            if let Some(di) = self
                .model
                .definitions
                .iter()
                .position(|d| d.map_index == Some(map as usize))
            {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Definition(di),
                    dictionaries,
                });
            }
        }
        let mut model = if self.reuse.is_some() {
            Vec::new()
        } else {
            self.attrs(AttrTarget::Document)
        };
        self.model_hew.set("version", Value::Int(1));
        // Every camera here stores its angle across the frame when it holds
        // a ratio (`frame_fov_deg`); an earlier Hew stored the vertical
        // angle there, and its files carry no such mark.
        self.model_hew.set("fov_across", Value::Bool(true));
        // Every texture side this writer placed is flagged (`side_flag`);
        // an earlier Hew's file carries no such mark, and the save over it
        // flags the faces it keeps (`flag_earlier_placements`).
        self.model_hew.set("placed_flags", Value::Bool(true));
        // This writer records which solids and sketches are still a foreign
        // file's (`imported`, `imported_sketches`): a reader marks exactly
        // those, and what this writer carried as the file's own records.
        // An earlier Hew's files carry no such mark and reopen unmarked.
        self.model_hew.set("imported_marks", Value::Bool(true));
        if let Some(h) = std::mem::take(&mut self.model_hew).into_dictionary() {
            model.push(h);
        }
        self.model.dictionaries.push(skpwright::Attributes {
            owner: Owner::Model,
            dictionaries: model,
        });
    }

    fn pid(&mut self) -> u32 {
        let p = self.next_pid;
        self.next_pid += 1;
        p
    }

    fn note(&mut self, what: &str) {
        self.simplified.insert(what.to_string());
    }

    /// A `.skp` Hew writes gives no attributes back on a guide or a
    /// drawing: the notes say so.
    fn note_unsaved_attributes(&mut self) {
        let doc = self.doc;
        let has = |e: EntityRef| !self.attrs(AttrTarget::Entity(e)).is_empty();
        let guides = doc
            .guide_ids()
            .into_iter()
            .any(|g| has(EntityRef::Guide(g)));
        let drawing = doc
            .sketch_ids()
            .into_iter()
            .any(|s| has(EntityRef::Sketch(s)));
        if guides {
            self.note("attributes on a guide are not kept in a SketchUp file");
        }
        if drawing {
            self.note("attributes on a drawing are not kept in a SketchUp file");
        }
    }

    /// A component with no copies left is in no list of the file, so it is
    /// not written (SketchUp purges such definitions itself): the notes say
    /// so. One the file being saved over already has, unchanged, stays in
    /// it.
    fn note_unplaced_components(&mut self) {
        let doc = self.doc;
        let left_out = doc.component_ids().into_iter().any(|c| {
            !self.def_of.contains_key(&c)
                && !(self.reuse.is_some() && self.file_component(c).is_some())
        });
        if left_out {
            self.note("components with no copies in the model are not kept in a SketchUp file");
        }
    }

    // ── Materials and layers ──────────────────────────────────────────────

    /// The palette materials a file of `limit` materials is to hold, and
    /// the ones that stand in for another. A palette within the limit is
    /// written whole. Past it, only the materials something is painted
    /// with are written, and one byte-identical to an earlier (same color,
    /// texture and PBR, no attributes of its own) is written once.
    /// Returns the materials to write, each written one's stand-ins, and
    /// how many of the used ones did not fit (a material standing in for a
    /// cut twin included).
    fn palette_to_write(
        &self,
        limit: usize,
    ) -> (Vec<MaterialId>, Vec<(MaterialId, MaterialId)>, usize, usize) {
        let ids = self.doc.material_ids();
        if ids.len() <= limit {
            return (ids, Vec::new(), 0, 0);
        }
        let unused: BTreeSet<MaterialId> = self.doc.unused_materials().into_iter().collect();
        let mut written: Vec<MaterialId> = Vec::new();
        let mut same: Vec<(MaterialId, MaterialId)> = Vec::new();
        type Look = (u8, u8, u8, u8, bool, bool);
        let mut buckets: BTreeMap<Look, Vec<MaterialId>> = BTreeMap::new();
        for id in ids.into_iter().filter(|id| !unused.contains(id)) {
            let Some(m) = self.doc.material(id) else {
                continue;
            };
            let look: Look = (
                m.color.r,
                m.color.g,
                m.color.b,
                m.color.a,
                m.texture.is_some(),
                m.pbr.is_some(),
            );
            let plain = self
                .attrs(AttrTarget::Entity(EntityRef::Material(id)))
                .is_empty();
            if plain {
                let twin = buckets.get(&look).and_then(|b| {
                    b.iter().copied().find(|&c| {
                        self.doc
                            .material(c)
                            .is_some_and(|o| o.texture == m.texture && o.pbr == m.pbr)
                    })
                });
                if let Some(c) = twin {
                    same.push((id, c));
                    continue;
                }
                buckets.entry(look).or_default().push(id);
            }
            written.push(id);
        }
        let mut used = written.len();
        let mut left_out = used.saturating_sub(limit);
        written.truncate(limit);
        // A material that rides on a twin the limit cut has no slot
        // either: it is in use, and left out.
        let kept: BTreeSet<MaterialId> = written.iter().copied().collect();
        let riders = same.iter().filter(|(_, twin)| !kept.contains(twin)).count();
        used = used.saturating_add(riders);
        left_out = left_out.saturating_add(riders);
        (written, same, used, left_out)
    }

    fn materials(&mut self) {
        let (ids, same, used, left_out) = self.palette_to_write(self.slot_limit);
        for id in ids {
            let Some(m) = self.doc.material(id) else {
                continue;
            };
            // Names are written as the document holds them: the format
            // allows repeats, nothing finds a material by name, and a
            // suffix would reach the person on reopen. Only an empty name
            // takes the fallback.
            let name = if m.name.trim().is_empty() {
                "Material"
            } else {
                m.name.as_str()
            };
            let written = material_record(name, m);
            self.model.materials.push(written);
            if m.pbr.is_some() {
                let mut rec = skpwright::PbrMaterial::default();
                pbr::apply(&mut rec, m.pbr.as_ref(), true);
                self.model
                    .features
                    .material_pbr
                    .push((self.model.materials.len() - 1, rec));
            }
            // (At most `slot_limit` <= 65,521 are written.)
            let slot = u16::try_from(self.model.materials.len()).expect("within the slot limit");
            self.model
                .material_links
                .push((slot, self.model.materials.len() - 1));
            self.mat_slot.insert(id, slot);
            let d = self.attrs(AttrTarget::Entity(EntityRef::Material(id)));
            if !d.is_empty() {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Material(self.model.materials.len() - 1),
                    dictionaries: d,
                });
            }
        }
        for (id, twin) in same {
            if let Some(&slot) = self.mat_slot.get(&twin) {
                self.mat_slot.insert(id, slot);
            }
        }
        if left_out > 0 {
            let fit = self.slot_limit;
            self.note_slots_left_out("materials", fit, used, left_out, "are left unpainted");
        }
    }

    /// Tell that `left_out` of the `used` materials or tags did not fit
    /// the file's `slot_limit`, and what became of what used them.
    fn note_slots_left_out(
        &mut self,
        what: &str,
        fit: usize,
        used: usize,
        left_out: usize,
        fate: &str,
    ) {
        let limit = group_digits(fit);
        let (used, left_out) = (group_digits(used), group_digits(left_out));
        self.note(&format!(
            "{what}: only the first {limit} of the {used} in use fit a SketchUp file; the other {left_out} {fate}"
        ));
    }

    fn mat(&self, m: Option<MaterialId>) -> Option<u16> {
        m.and_then(|id| self.mat_slot.get(&id).copied())
    }

    fn layers(&mut self) {
        self.model.layers.push(Layer {
            name: "Layer0".into(),
            visible: true,
            rgba: [255, 255, 255, 255],
        });
        self.model.layer_links.push((0, 0));
        let tags = self.tags.clone();
        let mut taken: BTreeSet<String> = ["Layer0".to_string()].into();
        let mut tag_paths = Vec::new();
        let (mut used, mut left_out) = (0usize, 0usize);
        for (path, hidden) in tags {
            if path.is_empty() {
                continue;
            }
            if self.probe {
                // Which tags an entity is on is all a probe wants.
                self.layer_slot.insert(path, 0);
                continue;
            }
            if self.tag_filter.as_ref().is_some_and(|f| !f.contains(&path)) {
                continue;
            }
            used += 1;
            if self.model.layers.len() >= self.slot_limit {
                // No slot left: what is on this tag stays on Layer0.
                left_out += 1;
                continue;
            }
            let name = unique_name(&self.layer_name_for(&path), "Tag", &mut taken);
            self.new_tag_layers.insert(path.clone());
            tag_paths.push(Value::Array(vec![
                Value::Text(name.clone()),
                dicts::path_value(&path),
            ]));
            let d = self.attrs(AttrTarget::Entity(EntityRef::Tag(path.clone())));
            if !d.is_empty() {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Layer(self.model.layers.len()),
                    dictionaries: d,
                });
            }
            let visible = self.tag_visible(&path, hidden);
            self.model.layers.push(Layer {
                name,
                visible,
                rgba: layer_color(self.model.layers.len()),
            });
            let i = self.model.layers.len() - 1;
            // (Layer 0 and at most `slot_limit` <= 65,521 tags.)
            let slot = u16::try_from(i).expect("within the slot limit");
            self.model.layer_links.push((slot, i));
            self.layer_slot.insert(path, slot);
        }
        if left_out > 0 {
            let fit = self.slot_limit - 1;
            self.note_slots_left_out("tags", fit, used, left_out, "are left on Layer0");
        }
        if !tag_paths.is_empty() {
            self.model_hew.set("tag_paths", Value::Array(tag_paths));
        }
    }

    /// The layer slot of a tag, noting (for a probe) that something is on
    /// it.
    fn tag_slot(&self, path: &[String]) -> Option<u16> {
        if self.probe {
            self.tag_hits.borrow_mut().insert(path.to_vec());
        }
        self.layer_slot.get(path).copied()
    }

    /// The layer slot for a node's tags: SketchUp gives an entity one layer,
    /// so the first tag wins and any others are reported.
    fn node_layer(&mut self, node: NodeId) -> u16 {
        let tags = self.doc.node_tags(node);
        if tags.len() > 1 {
            self.note("objects with more than one tag show only their first in SketchUp");
        }
        tags.first().and_then(|p| self.tag_slot(p)).unwrap_or(0)
    }

    // ── The node tree ──────────────────────────────────────────────────────

    /// Place one tree node into `run` (the world root, a group's definition,
    /// or a component definition).
    fn place_node(&mut self, run: &mut RunBuf, node: NodeId, frame: Frame) {
        if self.reuse.is_some() && (self.reuse_node(run, node, frame) || self.image_into(run, node))
        {
            return;
        }
        match node {
            NodeId::Object(id) => self.place_object(run, id, frame),
            NodeId::Group(id) => {
                if let Some(p) = self.merge_group(id, frame) {
                    run.placed.push(p);
                }
            }
            NodeId::Instance(id) => self.place_instance(run, id),
        }
    }

    // The two leaves of the walk are kept out of `place_node`, which
    // recurses once per group level: their placements would each take a
    // slot in every level's frame.
    #[inline(never)]
    fn place_object(&mut self, run: &mut RunBuf, id: ObjectId, frame: Frame) {
        if let Some(p) = self.object_group(id, frame) {
            run.placed.push(p);
        }
    }

    #[inline(never)]
    fn place_instance(&mut self, run: &mut RunBuf, id: InstanceId) {
        if let Some(p) = self.instance(id) {
            run.placed.push(p);
        }
    }

    /// A new definition: pushes it with its link and returns its map index.
    fn definition(&mut self, name: String, kind: DefinitionKind) -> u32 {
        while self.taken_defs.contains(&self.next_def) {
            self.next_def += 1;
        }
        let map = self.next_def;
        self.next_def += 1;
        self.model.definitions.push(Definition {
            name,
            kind,
            map_index: Some(map as usize),
            ..Default::default()
        });
        // (In order of the numbers, which the writer searches.)
        let links = &mut self.model.definition_links;
        let at = links.partition_point(|l| l.0 < map);
        links.insert(at, (map, self.model.definitions.len() - 1));
        self.names_remember(self.model.definitions.len() - 1);
        map
    }

    /// A group definition's name: the node's own name where it has one
    /// (a reader that names a group after its definition then still gets
    /// it), else SketchUp's own "Group#N".
    fn group_def_name(&mut self, own: Option<&str>) -> String {
        let n = self.groups_written;
        self.groups_written += 1;
        match own.filter(|s| !s.is_empty()) {
            Some(s) => s.to_string(),
            None => format!("Group#{n}"),
        }
    }

    /// A placement of definition `defref`, its pid recorded against the
    /// Hew node's stable id, and its name (SketchUp keeps a placement's
    /// name on the instance list, by pid).
    fn placement(
        &mut self,
        node: NodeId,
        defref: u32,
        transform: [f64; 13],
        is_group: bool,
        material: u16,
        name: Option<&str>,
    ) -> PlacedInstance {
        let pid = self.claim_pid(node).unwrap_or_else(|| self.pid());
        self.placement_with_pid(node, defref, transform, is_group, material, name, pid)
    }

    /// [`Author::placement`] with its persistent id chosen.
    #[allow(clippy::too_many_arguments)]
    fn placement_with_pid(
        &mut self,
        node: NodeId,
        defref: u32,
        transform: [f64; 13],
        is_group: bool,
        material: u16,
        name: Option<&str>,
        pid: u32,
    ) -> PlacedInstance {
        let entity = match node {
            NodeId::Object(id) => EntityRef::Object(id),
            NodeId::Group(id) => EntityRef::Group(id),
            NodeId::Instance(id) => EntityRef::Instance(id),
        };
        if let Some(sid) = self.doc.sid_of(&entity) {
            self.pids.insert(sid, pid);
            self.origins.insert(
                sid,
                match node {
                    NodeId::Object(_) => Origin::GroupGeometry { pid },
                    NodeId::Group(_) => Origin::Group { pid },
                    NodeId::Instance(_) => Origin::Instance { pid },
                },
            );
        }
        let mut dictionaries = self.attrs(AttrTarget::Entity(entity));
        // What the import could not read of the file's placement this node
        // came from goes back on it.
        if let Some(theirs) = self.source_placement_dicts(node) {
            dictionaries = merge::keep_unread(theirs, dictionaries);
        }
        let mut hew = HewDict::default();
        match node {
            NodeId::Object(_) => hew.set("kind", Value::Text("object".into())),
            NodeId::Group(_) => hew.set("kind", Value::Text("group".into())),
            NodeId::Instance(_) => {}
        }
        if name.is_none_or(str::is_empty) {
            hew.set("unnamed", Value::Bool(true));
        }
        let tags = self.doc.node_tags(node);
        if tags.len() > 1 {
            hew.set(
                "tags",
                Value::Array(tags.iter().map(|p| dicts::path_value(p)).collect()),
            );
        }
        if let Some(d) = hew.into_dictionary() {
            dictionaries.push(d);
        }
        if !dictionaries.is_empty() {
            self.placement_dicts
                .push((PlacementRef::Pid(pid), dictionaries));
        }
        // The shape's lock, on every copy (OW-1): SketchUp locks one
        // placement at a time, Hew a shape, so an Object or group writes
        // its own lock and an instance its definition's. (A linked set's
        // root member carries none of its own; its placements carry the
        // set's.)
        let locked = self.doc.node_locked(node);
        // One name record per pid.
        let named = self
            .named_pids
            .get_or_insert_with(|| self.model.instances.iter().map(|i| i.pid).collect());
        if named.remove(&pid) {
            self.model.instances.retain(|i| i.pid != pid);
        }
        if let Some(n) = name.filter(|n| !n.is_empty()) {
            named.insert(pid);
            self.model.instances.push(Instance {
                pid,
                definition: None,
                defref,
                offset: 0,
                translation_m: [transform[9], transform[10], transform[11]]
                    .map(|v| v / skpwright::INCH),
                transform,
                material: Some(material),
                name: Some(n.to_string()),
                is_group: Some(is_group),
                hidden: Some(self.doc.node_user_hidden(node)),
                casts_shadows: Some(true),
                receives_shadows: Some(true),
                locked: Some(locked),
                layer: None,
                slot: None,
                guid: String::new(),
            });
        }
        let layer = self.node_layer(node);
        PlacedInstance {
            pid,
            defref,
            transform,
            is_group,
            material,
            hidden: self.doc.node_user_hidden(node),
            layer,
            locked,
            ..Default::default()
        }
    }

    /// One Object as a group of its own (identity placement), its faces
    /// and edges the group definition's geometry, with the lines drawn on
    /// it. One read from a group of the file is rewritten in that group's
    /// own definition, which keeps what else it holds.
    #[inline(never)]
    fn object_group(&mut self, id: ObjectId, frame: Frame) -> Option<PlacedInstance> {
        let obj = self.doc.object(id)?;
        if obj.faces().is_empty() {
            return None;
        }
        let name = self.doc.object_name(id).map(str::to_string);
        let map = match self
            .reuse
            .is_some()
            .then(|| self.group_in_place(NodeId::Object(id), frame))
            .flatten()
        {
            Some(map) => map,
            None => {
                let def_name = self.group_def_name(name.as_deref());
                self.definition(def_name, DefinitionKind::Group)
            }
        };
        let mut run = RunBuf {
            imported: self.doc.object_is_imported(id),
            ..RunBuf::default()
        };
        self.object_into(&mut run, obj);
        self.loose_state_into_group(&mut run, id);
        self.object_drawing_into(&mut run, id, map);
        self.push_run(run, Some(map));
        let material = self.mat(obj.default_material()).unwrap_or(0);
        Some(self.placement(
            NodeId::Object(id),
            map,
            transform13(&Transform::IDENTITY),
            true,
            material,
            name.as_deref(),
        ))
    }

    /// A merge group: a SketchUp group placing its members.
    ///
    /// The walk recurses once per nesting level, so what stays in this
    /// frame is only what the recursion needs; the rest lives in
    /// `#[inline(never)]` helpers. A group nested a thousand deep must
    /// still fit the stack of a test thread or a Windows main thread.
    fn merge_group(&mut self, id: GroupId, frame: Frame) -> Option<PlacedInstance> {
        let members = self.doc.group_members(id)?;
        let map = self.group_definition(id, frame);
        // On the heap: the buffer is large, and one lives in every level of
        // the recursion.
        let mut run = Box::new(RunBuf::default());
        for m in members {
            self.place_node(&mut run, m, frame);
        }
        Some(self.finish_group(id, map, run))
    }

    /// The definition a merge group is written into: its own, when the
    /// file already has the group, else a new one.
    #[inline(never)]
    fn group_definition(&mut self, id: GroupId, frame: Frame) -> u32 {
        let name = self.doc.group_name(id).map(str::to_string);
        // A group the file already has is rewritten in its own definition.
        match self
            .reuse
            .is_some()
            .then(|| self.group_in_place(NodeId::Group(id), frame))
            .flatten()
        {
            Some(map) => map,
            None => {
                let def_name = self.group_def_name(name.as_deref());
                self.definition(def_name, DefinitionKind::Group)
            }
        }
    }

    /// Everything a merge group writes after its members are placed.
    #[inline(never)]
    fn finish_group(&mut self, id: GroupId, map: u32, mut run: Box<RunBuf>) -> PlacedInstance {
        let name = self.doc.group_name(id).map(str::to_string);
        // The group's own drawing, as loose edges of its list.
        let sketches = self.group_sketches.of_group(id).to_vec();
        if !sketches.is_empty() {
            run.loose = Some("sketches");
        }
        for sk in sketches {
            self.sketch_into(&mut run, sk);
        }
        self.push_run(*run, Some(map));
        // A group has no paint in Hew: the file's paint on the group it
        // was read from stays on it only while every member that falls
        // through to it shows that paint (`group_paint_kept`).
        let paint = self.group_paint_kept(id);
        self.placement(
            NodeId::Group(id),
            map,
            transform13(&Transform::IDENTITY),
            true,
            paint,
            name.as_deref(),
        )
    }

    /// A component instance: a placement of its (written-once) definition.
    #[inline(never)]
    fn instance(&mut self, id: InstanceId) -> Option<PlacedInstance> {
        let def = self.doc.instance_def(id)?;
        let pose = self.doc.instance_pose(id)?;
        let map = self.component(def)?;
        // The placement's own material, else (for a reused file
        // definition) the paint the definition passes down. The paint a
        // painted group of the file hands down is not its own: it stays
        // the group's, so a later repaint of the group still reaches it.
        let own = self
            .doc
            .instance_material(id)
            .flatten()
            .and_then(|m| self.mat(Some(m)))
            .filter(|&slot| self.inherited_slot(NodeId::Instance(id)) != Some(slot));
        let paint = own.unwrap_or_else(|| {
            self.reuse
                .as_ref()
                .and_then(|r| r.def_paint.get(&def).copied())
                .unwrap_or(0)
        });
        let name = self.doc.instance_name(id).map(str::to_string);
        Some(self.placement(
            NodeId::Instance(id),
            map,
            transform13(&pose),
            false,
            paint,
            name.as_deref(),
        ))
    }

    /// A component definition, written on first use.
    fn component(&mut self, def: ComponentId) -> Option<u32> {
        if let Some(&m) = self.def_of.get(&def) {
            return Some(m);
        }
        if self.reuse.is_some()
            && let Some(m) = self.reuse_component(def)
        {
            self.def_of.insert(def, m);
            return Some(m);
        }
        let members = self.doc.def_member_nodes(def)?;
        // The definition's own drawing: a sketch one of its groups holds
        // is written with that group (`merge_group`) and one a solid of it
        // owns with the solid (`object_group`), not here too.
        let sketches: Vec<SketchId> = self
            .doc
            .def_member_sketches(def)
            .unwrap_or_default()
            .into_iter()
            .filter(|&s| source::is_free(self.doc, s))
            .collect();
        let name = self
            .doc
            .component_name(def)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Component#{}", self.def_of.len()));
        // The name a reader gave the solid it read from this definition's
        // geometry, before a save back numbers the definition apart from
        // the file's own.
        let own_name = name.clone();
        let in_place = if self.reuse.is_some() {
            self.in_place(def)
        } else {
            None
        };
        let (map, name) = match in_place {
            Some((map, _)) => (map, name),
            None => {
                let name = if self.reuse.is_some() {
                    self.unique_def_name(name)
                } else {
                    name
                };
                (
                    self.definition(name.clone(), DefinitionKind::Component),
                    name,
                )
            }
        };
        if let Some(sid) = self.doc.sid_of(&EntityRef::Component(def)) {
            let written = match in_place {
                Some(_) => self
                    .model
                    .definitions
                    .iter()
                    .find(|d| d.map_index == Some(map as usize))
                    .map_or(name.clone(), |d| d.name.clone()),
                None => name.clone(),
            };
            self.def_sources.insert(sid, (written, 0));
            self.def_maps.insert(sid, map);
        }
        // Registered before the members are written, so a (malformed)
        // self-placing definition terminates.
        self.def_of.insert(def, map);
        let mut run = RunBuf::default();
        // A lone member solid is written as the definition's own geometry,
        // as SketchUp draws a component — when nothing of the solid's own
        // would be lost there: no name of its own (a reader names the
        // definition's geometry after the definition), no tag, not hidden,
        // not locked (the geometry has no placement to carry a lock), no
        // lines drawn on it.
        let lone_object = match members.as_slice() {
            [NodeId::Object(o)]
                if sketches.is_empty()
                    && self
                        .doc
                        .object_name(*o)
                        .is_none_or(|n| n.is_empty() || n == own_name)
                    && self.doc.node_tags(NodeId::Object(*o)).is_empty()
                    && !self.doc.node_user_hidden(NodeId::Object(*o))
                    && !self.doc.node_locked(NodeId::Object(*o))
                    && self.group_sketches.of_object(*o).is_empty()
                    && self
                        .attrs(AttrTarget::Entity(EntityRef::Object(*o)))
                        .is_empty() =>
            {
                Some(*o)
            }
            _ => None,
        };
        match lone_object {
            // A lone solid is the definition's own geometry, as SketchUp
            // draws a component; its base material is a face-level fact
            // here (there is no placement of its own to carry it).
            Some(o) => {
                if let Some(obj) = self.doc.object(o) {
                    let base = self.mat(obj.default_material());
                    self.object_into_with_base(&mut run, obj, base);
                }
                // (The solid keeps its place: its faces are where the
                // file's loose ones were.)
                self.loose_state_into_group(&mut run, o);
                run.loose = Some("object");
                run.imported = self.doc.object_is_imported(o);
                // The definition's geometry takes the definition's name in
                // a reader; record that the solid had none of its own.
                if self.doc.object_name(o).is_none_or(str::is_empty) {
                    let mut h = HewDict::default();
                    h.set("unnamed", Value::Bool(true));
                    self.def_dicts
                        .extend(h.into_dictionary().map(|d| (map, vec![d])));
                }
            }
            None => {
                for m in members {
                    self.place_node(&mut run, m, Frame::Definition);
                }
                if !sketches.is_empty() {
                    run.loose = Some("sketches");
                }
                for sk in sketches {
                    self.sketch_into(&mut run, sk);
                }
            }
        }
        let d = self.attrs(AttrTarget::Entity(EntityRef::Component(def)));
        if !d.is_empty() {
            self.def_dicts.push((map, d));
        }
        self.push_run(run, Some(map));
        Some(map)
    }

    // ── Geometry ───────────────────────────────────────────────────────────

    /// Every arc the file holds in world coordinates, where a radius
    /// dimension can hang: those of `root`, and of each group at the
    /// identity in it, at any depth, whose definition is placed once (a
    /// reader takes a dimension from no other). The groups are read from
    /// the model, so one a save back leaves as the file has it counts too.
    fn arc_sites(&self, root: &RunBuf) -> Vec<ArcSite> {
        let model = &self.model;
        let at_root = self.reuse.as_ref().map(|r| r.root);
        let map_of: BTreeMap<u32, usize> = model
            .definition_links
            .iter()
            .filter_map(|&(defref, di)| Some((defref, model.definitions.get(di)?.map_index?)))
            .collect();
        let mut list_of: BTreeMap<usize, usize> = BTreeMap::new();
        for (ri, r) in model.geometry.iter().enumerate() {
            if let Some(map) = r.def_index
                && Some(ri) != at_root
            {
                list_of.entry(map).or_insert(ri);
            }
        }
        // How often each definition is placed in what the root reaches.
        let mut times: BTreeMap<usize, usize> = BTreeMap::new();
        let mut todo = vec![&root.placed[..]];
        while let Some(placed) = todo.pop() {
            for map in placed.iter().filter_map(|p| map_of.get(&p.defref)) {
                let n = times.entry(*map).or_insert(0);
                *n += 1;
                if let (1, Some(&ri)) = (*n, list_of.get(map)) {
                    todo.push(&model.geometry[ri].placed);
                }
            }
        }
        let identity = transform13(&Transform::IDENTITY);
        let mut sites = Vec::new();
        let mut todo = vec![(None, &root.mesh, &root.curves[..], &root.placed[..])];
        while let Some((list, mesh, curves, placed)) = todo.pop() {
            let mut seen: BTreeSet<u32> = BTreeSet::new();
            for (edge, e) in mesh.edges.iter().enumerate() {
                if let Some(ci) = e.curve
                    && seen.insert(ci)
                    && let Some(arc) = curves.get(ci as usize).and_then(|c| c.arc.clone())
                {
                    sites.push(ArcSite { arc, list, edge });
                }
            }
            for p in placed {
                let here = p
                    .transform
                    .iter()
                    .zip(&identity)
                    .all(|(x, y)| (x - y).abs() < 1e-9);
                if p.is_group
                    && here
                    && let Some(map) = map_of.get(&p.defref)
                    && times.get(map) == Some(&1)
                    && let Some(&ri) = list_of.get(map)
                {
                    let r = &model.geometry[ri];
                    todo.push((Some(ri), &r.mesh, &r.curves, &r.placed));
                }
            }
        }
        sites
    }

    fn object_into(&mut self, run: &mut RunBuf, obj: &Object) {
        self.object_into_with_base(run, obj, None);
    }

    /// An Object's faces and edges into `run`. `base` paints the faces that
    /// carry no material of their own (used where no placement carries the
    /// Object's base material).
    fn object_into_with_base(&mut self, run: &mut RunBuf, obj: &Object, base: Option<u16>) {
        let he = obj.half_edges();
        let verts = obj.vertices();
        let mut index: BTreeMap<kernel::VertexId, u32> = BTreeMap::new();
        let mut vi = |run: &mut RunBuf, v: kernel::VertexId| -> u32 {
            *index
                .entry(v)
                .or_insert_with(|| run.vertex(verts[v].position))
        };
        // Circle claims, keyed by the circle, for welding below.
        let mut claimed: BTreeMap<[i64; 4], (kernel::CurveGeom, Vec<curves::Member>)> =
            BTreeMap::new();
        // The faces around each claimed edge, for an arc its chords give
        // no plane.
        let mut around: curves::Hints = BTreeMap::new();
        let rank: BTreeMap<kernel::FaceId, usize> = obj
            .faces()
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (id, i))
            .collect();
        let surface_of = |h: kernel::HalfEdgeId| {
            let face = obj.loops()[he[h].loop_id].face;
            obj.faces()[face].surface
        };
        for (eid, e) in obj.edges().iter() {
            let h = he[e.half_edge];
            let a = vi(run, h.origin);
            let b = vi(run, he[h.next].origin);
            let (pa, pb) = (verts[h.origin].position, verts[he[h.next].origin].position);
            let near = surface_of(e.half_edge);
            let far = e.twin_half_edge.and_then(surface_of);
            // A seam between two facets of one curved surface, or a tangent
            // joint between two surfaces (a fillet rail), is what SketchUp
            // draws soft and smooth — the tessellator classifies through the
            // same predicate, so the two never disagree. A creased edge is
            // the user's "keep this sharp" and reads Hard here.
            let smooth = obj.edge_smoothness(eid) != kernel::EdgeSmoothness::Hard;
            let seam = matches!((near, far), (Some(x), Some(y)) if x.same_surface(&y));
            let Some(idx) = run.edge(a, b, smooth) else {
                continue;
            };
            // The circle the edge is a chord of: its own claim, else the
            // rim where a cylinder wall meets a face off that cylinder.
            let claim = e.curve.or_else(|| match (near, far) {
                (Some(w), other) | (other, Some(w))
                    if !seam && other.is_none_or(|o| !o.same_surface(&w)) =>
                {
                    rim_circle(&w, pa, pb)
                }
                _ => None,
            });
            if let Some(g) = claim {
                let key = [g.center.x, g.center.y, g.center.z, g.radius]
                    .map(|v| (v * 1e9).round() as i64);
                claimed
                    .entry(key)
                    .or_insert_with(|| (g, Vec::new()))
                    .1
                    .push(curves::Member {
                        edge: idx,
                        a,
                        b,
                        pa,
                        pb,
                    });
                let hint = |h: kernel::HalfEdgeId| {
                    let face = obj.loops()[he[h].loop_id].face;
                    let plane = obj.faces()[face].plane;
                    curves::FaceHint {
                        face: rank[&face],
                        normal: plane.normal(),
                        offset: plane.offset(),
                    }
                };
                around.insert(
                    idx,
                    std::iter::once(e.half_edge)
                        .chain(e.twin_half_edge)
                        .map(hint)
                        .collect(),
                );
            }
        }
        for (_, (g, members)) in claimed {
            let chains = curves::chains_in(
                &members,
                curves::Claim::Circle {
                    center: g.center,
                    radius: g.radius,
                },
                &around,
            );
            if chains.iter().map(|c| c.members.len()).sum::<usize>() < members.len() {
                self.note("an arc that could not be rebuilt is saved as plain edges");
            }
            run.weld(chains);
        }
        for (_, f) in obj.faces().iter() {
            let ring = |run: &mut RunBuf,
                        vi: &mut dyn FnMut(&mut RunBuf, kernel::VertexId) -> u32,
                        l: kernel::LoopId|
             -> Vec<u32> {
                obj.loop_half_edges(l)
                    .map(|h| vi(run, he[h].origin))
                    .collect()
            };
            let outer = ring(run, &mut vi, f.outer_loop);
            let holes: Vec<Vec<u32>> = f
                .inner_loops
                .iter()
                .map(|&l| ring(run, &mut vi, l))
                .collect();
            let mut material = self.mat(f.material).or(base);
            if f.surface.is_some() {
                self.note("curved surfaces are written as smooth facets");
            }
            let n = f.plane.normal();
            // A textured face carries its placement explicitly, so SketchUp
            // maps the image exactly as Hew draws it. The face is painted
            // with its effective material for that: SketchUp places an
            // inherited texture by its own default, not by a face's FTC.
            let effective = f.material.or(obj.default_material());
            let corners_of = || -> Vec<Point3> {
                obj.loop_half_edges(f.outer_loop)
                    .map(|h| verts[he[h].origin].position)
                    .collect()
            };
            // A face with no paint of its own that a placement may paint
            // keeps its frame, though SketchUp positions such a texture
            // itself and ignores the face's: Hew's own reopen uses it. The
            // position is measured in one nominal tile size, whatever
            // paint a placement lends and whatever that paint's tile size,
            // so the frame is the document's under every placement. A face
            // with no frame is written with none (it draws by Hew's own
            // default under each placement's paint). The note is made only
            // when SketchUp's choice differs from the frame, for every
            // tile size the document's textures have.
            let inherited = match (effective, f.uv_frame) {
                (None, Some(frame)) => {
                    let corners = corners_of();
                    let placement = face_texture(&frame, n, &corners, skp_import::NOMINAL_TILE_IN);
                    if placement.is_some()
                        && !self.textured_sizes.is_empty()
                        && !self
                            .textured_sizes
                            .iter()
                            .any(|&size| frame_is_sketchups(&frame, n, &corners, size))
                    {
                        self.note(INHERITED_UV_NOTE);
                    }
                    placement
                }
                _ => None,
            };
            let placed = effective
                .and_then(|id| Some((id, self.doc.materials().get(id)?.texture.as_ref()?)))
                .and_then(|(id, tex)| {
                    let frame = f
                        .uv_frame
                        .unwrap_or_else(|| obj.texture_axes().projection(n).frame(tex.world_size));
                    let corners: Vec<Point3> = obj
                        .loop_half_edges(f.outer_loop)
                        .map(|h| verts[he[h].origin].position)
                        .collect();
                    let size = (inches(tex.world_size[0]), inches(tex.world_size[1]));
                    let mut placement = face_texture(&frame, n, &corners, size)?;
                    placement.flags[0] = side_flag(&placement.front);
                    material = self.mat(Some(id));
                    Some(placement)
                });
            // The inherited frame stays unflagged: SketchUp positions such a
            // texture itself.
            let texture = placed.or(inherited);
            run.face(outer, holes, [n.x, n.y, n.z], material);
            if texture.is_some() {
                run.mesh.faces.last_mut().expect("just pushed").texture = texture.map(Box::new);
            }
            // A painted back goes on the back. Without one Hew draws a
            // face's material on both its sides: a closed solid's inner side
            // is never seen; an open shell's is, so its faces carry the
            // material (and its placement) on the back too — SketchUp draws
            // an unpainted back in its back-face color.
            if let Some(back) = f.back_material {
                // Its texture lies where Hew draws it: by the face's frame,
                // in the back's own tile size.
                let doc = self.doc;
                let nominal = f
                    .uv_frame
                    .and_then(|u| face_texture(&u, n, &corners_of(), skp_import::NOMINAL_TILE_IN));
                let placement = doc
                    .materials()
                    .get(back)
                    .and_then(|m| m.texture.as_ref())
                    .and_then(|tex| {
                        let frame = f.uv_frame.unwrap_or_else(|| {
                            obj.texture_axes().projection(n).frame(tex.world_size)
                        });
                        let size = (inches(tex.world_size[0]), inches(tex.world_size[1]));
                        face_texture(&frame, n, &corners_of(), size)
                    });
                let back = self.mat(Some(back));
                if let Some(face) = run.mesh.faces.last_mut() {
                    face.back_material = back;
                    match (face.texture.as_mut(), placement) {
                        (Some(t), Some(p)) => {
                            t.back = p.front;
                            t.flags[1] = side_flag(&t.back);
                        }
                        // A plain front has no position. One with no paint
                        // of its own holds the face's frame as such a face
                        // does (`inherited`); with no frame it holds the
                        // identity, unflagged, which a reader takes for no
                        // position at all beside a textured back.
                        (None, Some(p)) => {
                            let front = match face.front_material {
                                Some(_) => p.back,
                                None => nominal.map_or(p.back, |t| t.front),
                            };
                            face.texture = Some(Box::new(skpwright::FaceTexture {
                                front,
                                back: p.front,
                                flags: [0, side_flag(&p.front)],
                                ..p
                            }));
                        }
                        (_, None) => {}
                    }
                }
            } else if obj.watertight() == kernel::WatertightState::Open
                && let Some(face) = run.mesh.faces.last_mut()
            {
                face.back_material = face.front_material;
                if let Some(t) = face.texture.as_mut() {
                    t.back = t.front;
                    t.flags[1] = t.flags[0];
                }
            }
            if let Some(kernel::SurfaceRef::Cylinder {
                axis_point: p,
                axis: d,
                radius,
            }) = f.surface
            {
                let mut h = HewDict::default();
                h.set(
                    "surface",
                    Value::Array(
                        [p.x, p.y, p.z, d.x, d.y, d.z, radius]
                            .into_iter()
                            .map(Value::Double)
                            .collect(),
                    ),
                );
                let fi = run.mesh.faces.len() - 1;
                run.face_dicts.extend(h.into_dictionary().map(|d| (fi, d)));
            }
        }
    }

    /// A sketch's edges and regions as loose geometry in `run`. The
    /// sketch's tag is its edges' layer (SketchUp gives an entity one
    /// layer: the first tag's, like a node's).
    fn sketch_into(&mut self, run: &mut RunBuf, id: SketchId) {
        let Some(sk) = self.doc.sketch(id) else {
            return;
        };
        let tags = self.doc.sketch_tags(id);
        if tags.len() > 1 {
            self.note("drawing with more than one tag shows only its first in SketchUp");
        }
        let layer = tags.first().and_then(|p| self.tag_slot(p)).unwrap_or(0);
        let n = sk.plane().normal();
        let o = sk.plane().point();
        let sketch_index = run.sketch_planes.len();
        run.sketch_ids.push(id);
        if !tags.is_empty() {
            run.sketch_tag_paths.push((sketch_index, tags.to_vec()));
        }
        if self.doc.sketch_is_imported(id) {
            run.imported_sketches.push(Value::Int(sketch_index as i32));
        }
        run.sketch_planes.push(Value::Array(
            [o.x, o.y, o.z, n.x, n.y, n.z]
                .into_iter()
                .map(Value::Double)
                .collect(),
        ));
        let mut index = BTreeMap::new();
        for (vid, v) in sk.vertices().iter() {
            index.insert(vid, run.vertex(v.position));
        }
        let mut chained: BTreeMap<kernel::SketchCurveId, Vec<curves::Member>> = BTreeMap::new();
        for (_, e) in sk.edges().iter() {
            if let (Some(&a), Some(&b)) = (index.get(&e.from), index.get(&e.to)) {
                let Some(idx) = run.edge(a, b, false) else {
                    continue;
                };
                // An edge two sketches share keeps the first non-zero layer: an
                // untagged first owner does not block a tagged second one.
                if run.mesh.edges[idx].layer == 0 {
                    run.mesh.edges[idx].layer = layer;
                }
                run.sketch_edges.push((idx, sketch_index));
                if let Some(c) = e.curve {
                    chained.entry(c).or_default().push(curves::Member {
                        edge: idx,
                        a,
                        b,
                        pa: sk.vertices()[e.from].position,
                        pb: sk.vertices()[e.to].position,
                    });
                }
            }
        }
        // The next circle number for a circle welded as several `.skp` curves.
        let mut next_one_curve = 1i32;
        for (c, members) in chained {
            let claim = match sk.curve_analytic(c) {
                Some(kernel::CurveAnalytic {
                    geom,
                    kind: kernel::SketchCurveKind::Circle,
                }) => curves::Claim::Circle {
                    center: geom.center,
                    radius: geom.radius,
                },
                _ => curves::Claim::Plain,
            };
            let welded = run.weld(curves::chains(&members, claim));
            let lone = curves::lone_edges(&members, claim);
            // A curve a `.skp` curve cannot hold whole (a circle's chains,
            // a plain curve's chains and the one-edge pieces between them)
            // carries one number: on each welded curve's `hew` dictionary,
            // and on each lone edge's, which tells a reader the pieces are
            // one curve.
            // A circle's numbers count up from 1 in each sketch. A plain
            // curve's count down from -1 across the whole run: a chain is
            // read under every sketch that owns one of its edges, so a
            // number another sketch's curve could also carry would join
            // two curves.
            let number = (welded.len() + lone.len() > 1).then(|| {
                if matches!(claim, curves::Claim::Circle { .. }) {
                    next_one_curve += 1;
                    next_one_curve - 1
                } else {
                    run.plain_curves += 1;
                    -run.plain_curves
                }
            });
            let polygon = match sk.curve_analytic(c) {
                Some(kernel::CurveAnalytic {
                    geom,
                    kind: kernel::SketchCurveKind::Polygon,
                }) => Some(geom),
                _ => None,
            };
            // A polygon's sides weld as a plain curve; its drawn center
            // and circumradius ride in the curve's `hew` dictionary.
            if number.is_some() || polygon.is_some() {
                for ci in welded {
                    let mut h = HewDict::default();
                    if let Some(n) = number {
                        h.set("one_curve", Value::Int(n));
                    }
                    if let Some(geom) = polygon {
                        h.set(
                            "polygon",
                            Value::Array(
                                [geom.center.x, geom.center.y, geom.center.z, geom.radius]
                                    .into_iter()
                                    .map(Value::Double)
                                    .collect(),
                            ),
                        );
                    }
                    run.curve_dicts.extend(h.into_dictionary().map(|d| (ci, d)));
                }
            }
            if let Some(n) = number {
                for edge in lone {
                    run.lone_curves.push((edge, sketch_index, n));
                }
            }
        }
        // (A loop with no face — `sketch.rs` rule 6 — writes its edges
        // alone, as SketchUp holds it.)
        for (_, r) in sk.regions().iter().filter(|(_, r)| !r.faceless) {
            let ring = |vs: &[kernel::SketchVertexId]| -> Option<Vec<u32>> {
                vs.iter().map(|v| index.get(v).copied()).collect()
            };
            let Some(outer) = ring(&r.outer) else {
                continue;
            };
            let holes: Option<Vec<Vec<u32>>> = r.holes.iter().map(|h| ring(h)).collect();
            let Some(holes) = holes else {
                continue;
            };
            let before = run.mesh.faces.len();
            run.face(outer, holes, [n.x, n.y, n.z], None);
            if run.mesh.faces.len() > before {
                run.sketch_faces.push((before, sketch_index));
            }
        }
    }

    /// The lines drawn on an Object, into the list holding its faces, which
    /// is where SketchUp keeps a line drawn on a face of a group. What tells
    /// them from the solid is Hew's own record: each edge says which
    /// sketches (and which curve of each) it is a segment of, and the
    /// definition `map` holds the rest of each sketch (`drawing`, see
    /// [`dicts`]). Everything of the solid stays as it was written: an edge
    /// the two share keeps the solid's layer and curve, and a region with a
    /// face is recorded, not written over the solid's own face.
    fn object_drawing_into(&mut self, run: &mut RunBuf, id: ObjectId, map: u32) {
        let sketches = self.group_sketches.of_object(id).to_vec();
        if sketches.is_empty() {
            return;
        }
        let solid = run.mesh.edges.len();
        let xyz = |p: Point3| [p.x, p.y, p.z].map(Value::Double);
        let mut drawing: Vec<Value> = Vec::new();
        // Edge -> `[sketch, curve, ...]`, the curve -1 for a plain line.
        let mut marks: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
        for (si, sid) in sketches.into_iter().enumerate() {
            let Some(sk) = self.doc.sketch(sid) else {
                drawing.push(Value::Nil);
                continue;
            };
            let tags = self.doc.sketch_tags(sid);
            if tags.len() > 1 {
                self.note("drawing with more than one tag shows only its first in SketchUp");
            }
            let layer = tags.first().and_then(|p| self.tag_slot(p)).unwrap_or(0);
            let mut curve_at: BTreeMap<kernel::SketchCurveId, usize> = BTreeMap::new();
            let mut chained: Vec<(Option<kernel::CurveAnalytic>, Vec<curves::Member>)> = Vec::new();
            for (_, e) in sk.edges().iter() {
                let (pa, pb) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                let (a, b) = (run.vertex(pa), run.vertex(pb));
                let Some(edge) = run.edge(a, b, false) else {
                    continue;
                };
                let curve = e.curve.map(|c| {
                    *curve_at.entry(c).or_insert_with(|| {
                        chained.push((sk.curve_analytic(c), Vec::new()));
                        chained.len() - 1
                    })
                });
                if edge >= solid {
                    if run.mesh.edges[edge].layer == 0 {
                        run.mesh.edges[edge].layer = layer;
                    }
                    if let Some(c) = curve {
                        chained[c].1.push(curves::Member { edge, a, b, pa, pb });
                    }
                }
                marks.entry(edge).or_default().extend([
                    Value::Int(si as i32),
                    Value::Int(curve.map_or(-1, |c| c as i32)),
                ]);
            }
            let n = sk.plane().normal();
            let plane: Vec<Value> = xyz(sk.plane().point())
                .into_iter()
                .chain([n.x, n.y, n.z].map(Value::Double))
                .collect();
            let filled: Vec<Value> = sk
                .regions()
                .values()
                .filter(|r| !r.faceless)
                .map(|r| {
                    Value::Array(
                        r.outer
                            .iter()
                            .flat_map(|&v| xyz(sk.vertices()[v].position))
                            .collect(),
                    )
                })
                .collect();
            let mut claims: Vec<Value> = Vec::new();
            for (analytic, members) in chained {
                let mut record = Vec::new();
                let mut claim = curves::Claim::Plain;
                if let Some(kernel::CurveAnalytic { geom, kind }) = analytic {
                    let name = match kind {
                        kernel::SketchCurveKind::Circle => {
                            claim = curves::Claim::Circle {
                                center: geom.center,
                                radius: geom.radius,
                            };
                            "circle"
                        }
                        kernel::SketchCurveKind::Polygon => "polygon",
                    };
                    record.push(Value::Text(name.into()));
                    record.extend(xyz(geom.center));
                    record.push(Value::Double(geom.radius));
                }
                claims.push(Value::Array(record));
                run.weld(curves::chains(&members, claim));
            }
            drawing.push(Value::Array(vec![
                Value::Array(plane),
                Value::Array(tags.iter().map(|p| dicts::path_value(p)).collect()),
                Value::Bool(self.doc.sketch_is_imported(sid)),
                Value::Array(claims),
                Value::Array(filled),
            ]));
        }
        for (edge, mark) in marks {
            let mut h = HewDict::default();
            h.set("drawing", Value::Array(mark));
            run.edge_dicts
                .push((edge, h.into_dictionary().into_iter().collect()));
        }
        let mut h = HewDict::default();
        h.set("drawing", Value::Array(drawing));
        self.def_dicts
            .extend(h.into_dictionary().map(|d| (map, vec![d])));
    }

    // ── Helpers, view state ────────────────────────────────────────────────

    /// The document's guides among the model's own entities. A guide's tag
    /// is its layer (SketchUp gives an entity one layer: the first tag's,
    /// like a node's).
    fn guides(&mut self, root: &mut RunBuf) {
        for gid in self.doc.guide_ids() {
            let Some(g) = self.doc.guide(gid).copied() else {
                continue;
            };
            let pid = self.pid();
            let layer = self.guide_layer(gid);
            match g {
                Guide::Line {
                    origin,
                    direction,
                    span,
                } => {
                    let d = self.attrs(AttrTarget::Entity(EntityRef::Guide(gid)));
                    if !d.is_empty() {
                        self.model.dictionaries.push(skpwright::Attributes {
                            owner: Owner::Guide(self.model.guides.len()),
                            dictionaries: d,
                        });
                    }
                    self.model.guides.push(skpwright::Guide {
                        def_index: None,
                        point_m: [origin.x, origin.y, origin.z],
                        direction: [direction.x, direction.y, direction.z],
                        pid,
                        bounds: guide_bounds(span),
                        layer,
                        material: None,
                        hidden: false,
                        casts_shadows: true,
                        receives_shadows: true,
                        stipple: self.doc.guide_dash(gid).mask(),
                    })
                }
                Guide::Point { position } => {
                    let p = [position.x, position.y, position.z];
                    root.guide_points.push(GuidePoint {
                        pid,
                        point_m: p,
                        anchor_m: p,
                        layer,
                        ..Default::default()
                    });
                }
            }
        }
    }

    /// The layer slot a guide is written on: its first tag's, the default
    /// layer for an untagged guide (or a tag no layer stands for).
    fn guide_layer(&mut self, gid: GuideId) -> u16 {
        let tags = self.doc.guide_tags(gid);
        if tags.len() > 1 {
            self.note("a guide with more than one tag shows only its first in SketchUp");
        }
        tags.first().and_then(|p| self.tag_slot(p)).unwrap_or(0)
    }

    /// Every distinct section plane — the document's and each scene's — as
    /// a section plane among the model's own entities. Returns each plane's
    /// pid by its geometry.
    fn section_planes(&mut self, root: &mut RunBuf) -> Vec<(SectionPlaneState, u32)> {
        let mut planes: Vec<(SectionPlaneState, u32)> = Vec::new();
        let doc_plane = self.doc.section_plane();
        let scene_planes: Vec<SectionPlaneState> = self
            .doc
            .scenes()
            .iter()
            .filter_map(|s| s.section.flatten())
            .collect();
        for s in doc_plane.iter().chain(scene_planes.iter()) {
            if planes.iter().any(|(p, _)| same_plane(p, s)) {
                continue;
            }
            let pid = self.pid();
            if let Some(d) = dicts::section_origin_dict(s) {
                root.section_dicts.push((root.sections.len(), d));
            }
            root.sections.push(SectionPlane {
                pid,
                plane: skp_plane(s),
                ..Default::default()
            });
            planes.push((*s, pid));
        }
        if let Some(s) = doc_plane.filter(|s| s.active) {
            root.active_section = planes
                .iter()
                .find(|(p, _)| same_plane(p, &s))
                .map(|&(_, pid)| pid);
        }
        planes
    }

    fn scenes(&mut self, planes: &[(SectionPlaneState, u32)]) {
        // Tag stable id -> layer index, through the registry's paths.
        let tag_layer: BTreeMap<u64, usize> = self
            .doc
            .sids()
            .filter_map(|(e, sid)| match e {
                // A scene names layers by index (the slot is what
                // entities carry; a file's own may differ).
                EntityRef::Tag(path) => self.layer_slot.get(path).and_then(|&slot| {
                    let index = self.model.layer_links.iter().find(|l| l.0 == slot)?.1;
                    Some((sid, index))
                }),
                _ => None,
            })
            .collect();
        let tag_path: BTreeMap<u64, Vec<String>> = self
            .doc
            .sids()
            .filter_map(|(e, sid)| match e {
                EntityRef::Tag(path) => Some((sid, path.clone())),
                _ => None,
            })
            .collect();
        let scenes: Vec<kernel::Scene> = self.doc.scenes().to_vec();
        let mut displays = Vec::new();
        for s in scenes {
            let mut saved = 0u32;
            let camera = s.camera.as_ref().map(camera);
            if camera.is_some() {
                saved |= SceneProperties::CAMERA;
            }
            let mut hidden_entities = Vec::new();
            if let Some(nodes) = &s.hidden_nodes {
                saved |= SceneProperties::HIDDEN_GEOMETRY
                    | SceneProperties::HIDDEN_GEOMETRY_2
                    | SceneProperties::HIDDEN_OBJECTS;
                hidden_entities = nodes
                    .iter()
                    .filter_map(|sid| self.pids.get(sid).copied())
                    .collect();
            }
            let mut hidden_layers = Vec::new();
            let mut hidden_paths = None;
            if let Some(tags) = &s.hidden_tags {
                saved |= SceneProperties::VISIBLE_LAYERS;
                hidden_layers = tags
                    .iter()
                    .filter_map(|sid| tag_layer.get(sid).copied())
                    .collect();
                let paths: Vec<Vec<String>> = tags
                    .iter()
                    .filter_map(|sid| tag_path.get(sid).cloned())
                    .collect();
                // A hidden tag hides its subtree: the layers under a hidden
                // folder are hidden on the page too, and so are the layers
                // of the tags under a hidden tag where the version holds no
                // folders and they are flat.
                for (p, slot) in &self.layer_slot {
                    if paths.iter().any(|h| p.starts_with(h))
                        && let Some(l) = self.model.layer_links.iter().find(|l| l.0 == *slot)
                        && !hidden_layers.contains(&l.1)
                    {
                        hidden_layers.push(l.1);
                    }
                }
                hidden_paths = Some(paths);
            }
            self.scene_sids.push(s.sid);
            self.page_plans.push(folders::PagePlan {
                transition_s: s.transition_s,
                delay_s: s.delay_s,
                hidden: hidden_paths,
            });
            let mut active_section_planes = Vec::new();
            if let Some(section) = s.section {
                saved |= SceneProperties::ACTIVE_SECTION_PLANES;
                if let Some(p) = section {
                    if p.active {
                        active_section_planes.extend(
                            planes
                                .iter()
                                .filter(|(q, _)| same_plane(q, &p))
                                .map(|&(_, pid)| pid),
                        );
                    } else {
                        self.note("a scene's switched-off section plane is saved as no cut");
                    }
                }
            }
            if self.no_section_fill
                && s.view_style
                    .as_ref()
                    .is_some_and(|v| v.section.fill == Some(true))
            {
                self.note("section fill is not kept in SketchUp 2017 and older files");
            }
            if let Some(d) = s.display {
                displays.push(Value::Array(vec![
                    Value::Text(s.name.clone()),
                    Value::Bool(d.grid),
                    Value::Bool(d.axes),
                    Value::Bool(d.guides),
                ]));
            }
            // The scene's look: a style of SketchUp's defaults with the
            // backdrop and axes the scene captured.
            let rendering = s.view_style.map(|v| {
                saved |= SceneProperties::STYLE_AND_FOG;
                let mut r = skpwright::RenderingOptions::sketchup_default();
                style_into(&mut r, v, true);
                r
            });
            self.model.scenes.push(skpwright::Scene {
                name: s.name.clone(),
                description: s.description.clone(),
                saved: SceneProperties(saved),
                camera,
                rendering,
                hidden_entities,
                hidden_layers,
                active_section_planes,
                ..Default::default()
            });
        }
        if !displays.is_empty() {
            self.model_hew.set("scene_display", Value::Array(displays));
        }
    }

    /// Dimensions and leader texts, among the model's own entities. Their
    /// anchors are written as points: a SketchUp dimension attached to an
    /// entity names it by persistent id, which a written Object's vertices
    /// do not carry yet.
    /// Dimensions and leader texts, among the model's own entities, each
    /// with the Hew annotation it came from in its `hew` dictionary (how a
    /// later open, or save back over the file, knows it). Anchors are
    /// written as points: a SketchUp dimension attached to an entity names
    /// it by persistent id, which a written Object's vertices do not carry.
    /// A radius or diameter dimension hangs on an edge of the arc it
    /// measures, in the list that arc is in.
    fn annotations(&mut self, root: &mut RunBuf) {
        let measures_arc = |id: &kernel::AnnotationId| {
            !self.kept_annotations.contains(id)
                && matches!(
                    self.doc.annotation(*id),
                    Some(kernel::Annotation::RadialDimension { .. })
                )
        };
        let arc_sites = if self.doc.annotation_ids().iter().any(measures_arc) {
            self.arc_sites(root)
        } else {
            Vec::new()
        };
        let m = |p: Point3| [p.x, p.y, p.z];
        // A point in space is anchor kind 1, as SketchUp writes one; kind
        // 0 is no anchor at all, which SketchUp reads as the origin.
        let free = |p: Point3| skpwright::Anchor {
            kind: 1,
            point_m: m(p),
            ..Default::default()
        };
        let mut unwritten = Vec::new();
        for id in self.doc.annotation_ids() {
            if self.kept_annotations.contains(&id) {
                continue;
            }
            let Some(a) = self.doc.annotation(id).cloned() else {
                continue;
            };
            // SketchUp gives an entity one layer: the first tag's.
            let layer = self
                .doc
                .annotation_tags(id)
                .first()
                .and_then(|p| self.tag_slot(p))
                .unwrap_or(0);
            let mut hew = HewDict::default();
            hew.set("annotation", dicts::encode_annotation(&a));
            let attached = |x: &kernel::Anchor| x.node.is_some();
            let following =
                "dimensions are placed in SketchUp but do not follow the geometry they measure";
            match a {
                kernel::Annotation::LinearDimension {
                    a,
                    b,
                    offset,
                    plane,
                    text_override,
                } => {
                    let Ok(x) = (b.point - a.point).normalized() else {
                        continue;
                    };
                    if attached(&a) || attached(&b) {
                        self.note(following);
                    }
                    let mut n = plane.normal();
                    // The dimension line lies off the measured line along
                    // n × x; the normal's sign puts the offset on that side.
                    if n.cross(x).dot(offset) < 0.0 {
                        n = n * -1.0;
                    }
                    let pid = self.pid();
                    self.model.dimensions.push(skpwright::Dimension {
                        pid,
                        text_override: dimension_text(text_override.as_deref()),
                        start: free(a.point),
                        end: free(b.point),
                        normal: m(Point3::ORIGIN + n),
                        x_axis: m(Point3::ORIGIN + x),
                        offset_m: n.cross(x).dot(offset),
                        aligned: true,
                        layer,
                        ..Default::default()
                    });
                    let index = self.model.dimensions.len() - 1;
                    self.written_annotations
                        .insert(id, AnnotationOrigin::Dimension { index, pid });
                    self.annotation_dict(Owner::Dimension(index), hew, id);
                }
                kernel::Annotation::LeaderText {
                    anchor,
                    offset,
                    text,
                } => {
                    if attached(&anchor) {
                        self.note(following);
                    }
                    let pid = self.pid();
                    self.model.texts.push(skpwright::Text {
                        pid,
                        content: text,
                        anchor: free(anchor.point),
                        leader_offset: [offset.x, offset.y, offset.z],
                        leader: skpwright::Leader::Pushpin,
                        arrow: 2,
                        layer,
                        ..Default::default()
                    });
                    let index = self.model.texts.len() - 1;
                    self.written_annotations
                        .insert(id, AnnotationOrigin::Text { index, pid });
                    self.annotation_dict(Owner::Text(index), hew, id);
                }
                kernel::Annotation::RadialDimension {
                    anchor,
                    kind,
                    curve,
                    leader_dir,
                    text_override,
                } => {
                    let n = curve.plane.normal();
                    let on_circle: Vec<&ArcSite> = arc_sites
                        .iter()
                        .filter(|s| {
                            let c = Point3::new(
                                s.arc.center_m[0],
                                s.arc.center_m[1],
                                s.arc.center_m[2],
                            );
                            let an = kernel::Vec3::new(
                                s.arc.normal[0],
                                s.arc.normal[1],
                                s.arc.normal[2],
                            );
                            (c - curve.center).length() < 1e-6
                                && (s.arc.radius_m - curve.radius).abs() < 1e-6
                                && an.dot(n).abs() > 1.0 - 1e-6
                        })
                        .collect();
                    let arcs: Vec<&skpwright::Arc> = on_circle.iter().map(|s| &s.arc).collect();
                    let Some(site) = radial_arc(&arcs, anchor.point).map(|i| on_circle[i]) else {
                        self.note(
                            "radius dimensions with no circle of their own in the file are kept for Hew only",
                        );
                        unwritten.push(hew.into_value());
                        continue;
                    };
                    if attached(&anchor) {
                        self.note(following);
                    }
                    // The leader's angle in the arc's own frame, and its end
                    // a quarter radius off the curve, out or in as Hew draws
                    // it.
                    let c = Point3::new(
                        site.arc.center_m[0],
                        site.arc.center_m[1],
                        site.arc.center_m[2],
                    );
                    let xa = kernel::Vec3::new(
                        site.arc.x_axis_m[0],
                        site.arc.x_axis_m[1],
                        site.arc.x_axis_m[2],
                    );
                    let ya = kernel::Vec3::new(
                        site.arc.y_axis_m[0],
                        site.arc.y_axis_m[1],
                        site.arc.y_axis_m[2],
                    );
                    let d = anchor.point - c;
                    let angle = trig::atan2(d.dot(ya), d.dot(xa));
                    let out = leader_dir.dot(d) >= 0.0;
                    let off = inches(curve.radius * 0.25) * if out { -1.0 } else { 1.0 };
                    // The edge it names gets a persistent id when it has
                    // none; no other edge of an arc needs one.
                    let fresh = self.pid();
                    let (def_index, mesh) = match site.list {
                        None => (None, &mut root.mesh),
                        Some(ri) => {
                            let r = &mut self.model.geometry[ri];
                            (r.def_index, &mut r.mesh)
                        }
                    };
                    let edge = &mut mesh.edges[site.edge].pid;
                    if *edge == 0 {
                        *edge = fresh;
                    }
                    let edge = *edge;
                    let pid = self.pid();
                    self.model
                        .radial_dimensions
                        .push(skpwright::RadialDimension {
                            pid,
                            def_index,
                            edge: Some(edge),
                            diameter: kind == kernel::RadialKind::Diameter,
                            leader: [angle, off],
                            text_override: dimension_text(text_override.as_deref()),
                            layer,
                            ..Default::default()
                        });
                    let index = self.model.radial_dimensions.len() - 1;
                    self.written_annotations
                        .insert(id, AnnotationOrigin::RadialDimension { index, pid });
                    self.annotation_dict(Owner::RadialDimension(index), hew, id);
                }
            }
        }
        if !unwritten.is_empty() {
            self.model_hew.set("annotations", Value::Array(unwritten));
        }
    }

    fn annotation_dict(&mut self, owner: Owner, hew: HewDict, id: kernel::AnnotationId) {
        let mut dictionaries: Vec<_> = hew.into_dictionary().into_iter().collect();
        if !dictionaries.is_empty() {
            dictionaries.extend(
                self.carried_annotation_dicts
                    .get(&id)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        if !dictionaries.is_empty() {
            self.model.dictionaries.push(skpwright::Attributes {
                owner,
                dictionaries,
            });
        }
    }

    fn geo_reference(&mut self) {
        let unknown = self
            .model
            .features
            .crs
            .take()
            .map(|c| c.unknown)
            .unwrap_or_default();
        self.model.features.crs = self.doc.geo_reference().map(|g| crs_of(g, unknown));
    }

    fn view(&mut self) {
        // (A save back sets the camera from the file's own: `camera_on_source`.)
        if self.reuse.is_none() {
            self.model.camera = self.doc.camera_state().as_ref().map(camera);
        }
        // The document's view style sets the backdrop and the axes in the
        // display settings (the rest stays as the file has it, or as a
        // new SketchUp document's); a file without one is written with
        // SketchUp's own look, and says so to a reader of Hew's.
        if let Some(v) = self.doc.view_style() {
            let fresh = self.reuse.is_none();
            let r = self
                .model
                .rendering
                .get_or_insert_with(skpwright::RenderingOptions::sketchup_default);
            style_into(r, v, fresh);
            self.model_hew.set("view_style", Value::Bool(true));
        }
        self.geo_reference();
        let ax = self.doc.axes();
        let z = ax.x.cross(ax.y);
        self.model.axes = Some(skpwright::Axes {
            origin_m: [ax.origin.x, ax.origin.y, ax.origin.z],
            x: [ax.x.x, ax.x.y, ax.x.z],
            y: [ax.y.x, ax.y.y, ax.y.z],
            z: [z.x, z.y, z.z],
        });
    }
}

/// The coordinate reference system of the written model, carried by the
/// 2026 container only. The document's record sets every field it holds;
/// a save back keeps the file's trailing records Hew does not read
/// (`Crs::unknown`), and a document without a record writes none.
fn crs_of(g: &kernel::GeoReference, unknown: Vec<(u16, Vec<u8>)>) -> skpwright::Crs {
    skpwright::Crs {
        eastings: g.easting,
        northings: g.northing,
        height: g.height,
        x_axis: g.x_axis,
        scale: g.scale,
        name: g.name.clone(),
        description: g.description.clone(),
        map_zone: g.map_zone.clone(),
        geodetic_datum: g.geodetic_datum.clone(),
        vertical_datum: g.vertical_datum.clone(),
        map_projection: g.map_projection.clone(),
        map_unit: g.map_unit.clone(),
        map_unit_meters: g.map_unit_metres,
        tgl_id: g.tgl_id.clone(),
        calibration_file_name: g.calibration_file_name.clone(),
        unknown,
    }
}

/// An arc in world coordinates, where a radius dimension can hang: its
/// geometry, the list holding it (`None` for the model's own, else its
/// place in the model's geometry) and one of its edges there.
struct ArcSite {
    arc: skpwright::Arc,
    list: Option<usize>,
    edge: usize,
}

/// Which of a circle's welded arcs a radius dimension hangs on: the one
/// under its `point` (a circle SketchUp drew as several arcs keeps each
/// one's dimension on it), else the longest.
fn radial_arc(arcs: &[&skpwright::Arc], point: Point3) -> Option<usize> {
    let holds = |a: &skpwright::Arc| {
        let v = |m: [f64; 3]| kernel::Vec3::new(m[0], m[1], m[2]);
        let d = point - Point3::new(a.center_m[0], a.center_m[1], a.center_m[2]);
        // Measured from the arc's start, so a point a hair before its first
        // vertex reads as just below zero rather than wrapping to a full
        // turn.
        let angle = trig::atan2(d.dot(v(a.y_axis_m)), d.dot(v(a.x_axis_m))) - a.start_rad;
        let angle = angle.rem_euclid(std::f64::consts::TAU);
        let angle = if std::f64::consts::TAU - angle < 1e-9 {
            0.0
        } else {
            angle
        };
        angle <= a.end_rad - a.start_rad + 1e-9
    };
    (0..arcs.len()).find(|&i| holds(arcs[i])).or_else(|| {
        (0..arcs.len()).max_by(|&i, &j| {
            let sweep = |a: &skpwright::Arc| a.end_rad - a.start_rad;
            sweep(arcs[i]).total_cmp(&sweep(arcs[j]))
        })
    })
}

/// One entity list under construction: a mesh whose vertices are welded by
/// exact position and whose edges are unique per vertex pair, plus the
/// list's placements and helpers.
#[derive(Default)]
struct RunBuf {
    mesh: Mesh,
    at: BTreeMap<[u64; 3], u32>,
    edge_at: BTreeMap<(u32, u32), usize>,
    placed: Vec<PlacedInstance>,
    sections: Vec<SectionPlane>,
    /// Dictionaries of section planes, by index in `sections` (a fresh
    /// write only).
    section_dicts: Vec<(usize, Dictionary)>,
    guide_points: Vec<GuidePoint>,
    active_section: Option<u32>,
    curves: Vec<skpwright::Curve>,
    /// The file's placed images the list keeps (a save back only).
    images: Vec<skpwright::ImagePlacement>,
    /// Dictionaries of faces, by index in `mesh.faces`.
    face_dicts: Vec<(usize, Dictionary)>,
    /// Dictionaries of the file's edges carried into the list, by index in
    /// `mesh.edges`.
    edge_dicts: Vec<(usize, Vec<Dictionary>)>,
    /// What the list's loose geometry is, for the `hew` dictionary.
    loose: Option<&'static str>,
    /// The planes of the sketches drawn into the list, `[origin, normal]`.
    sketch_planes: Vec<Value>,
    /// Dictionaries of curves, by index in `curves`.
    curve_dicts: Vec<(usize, Dictionary)>,
    /// The one-edge pieces of a curve written as several, `(edge index,
    /// index into sketch_planes, the curve's `one_curve` number)`.
    lone_curves: Vec<(usize, usize, i32)>,
    /// How many plain curves written as several pieces have a number.
    plain_curves: i32,
    /// Each sketch edge's sketch, `(edge index, index into
    /// sketch_planes)`: written per edge when the list holds more than one
    /// sketch, since two sketches can share a plane.
    sketch_edges: Vec<(usize, usize)>,
    /// Each tagged sketch's tag paths, `(index into sketch_planes, paths)`.
    sketch_tag_paths: Vec<(usize, Vec<Vec<String>>)>,
    /// The sketches drawn into the list, in `sketch_planes` order.
    sketch_ids: Vec<SketchId>,
    /// Each sketch face's sketch, `(face index, index into sketch_planes)`.
    sketch_faces: Vec<(usize, usize)>,
    /// The indexes into `sketch_planes` of the sketches still imported
    /// (a foreign file's drawing the user has not drawn in).
    imported_sketches: Vec<Value>,
    /// The list's geometry is one Object still imported (a foreign file's
    /// solid the user has not drawn on).
    imported: bool,
}

impl RunBuf {
    /// Start from an existing list's geometry (new geometry welds onto it).
    fn seed(&mut self, mesh: &Mesh, curves: &[skpwright::Curve]) {
        self.mesh = mesh.clone();
        self.curves = curves.to_vec();
        for (i, v) in mesh.vertices.iter().enumerate() {
            self.at.insert(v.map(|c| (c + 0.0).to_bits()), i as u32);
        }
        for (i, e) in mesh.edges.iter().enumerate() {
            self.edge_at.insert((e.v0.min(e.v1), e.v0.max(e.v1)), i);
        }
    }

    fn vertex(&mut self, p: Point3) -> u32 {
        // -0.0 and 0.0 are one position.
        let key = [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits());
        if let Some(&i) = self.at.get(&key) {
            return i;
        }
        let i = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push([p.x, p.y, p.z]);
        self.at.insert(key, i);
        i
    }

    fn edge(&mut self, a: u32, b: u32, soft: bool) -> Option<usize> {
        if a == b {
            return None;
        }
        let key = (a.min(b), a.max(b));
        if let Some(&i) = self.edge_at.get(&key) {
            let e = &mut self.mesh.edges[i];
            e.soft |= soft;
            e.smooth |= soft;
            return Some(i);
        }
        let i = self.mesh.edges.len();
        self.edge_at.insert(key, i);
        self.mesh.edges.push(MeshEdge {
            v0: a,
            v1: b,
            // SketchUp draws a curved surface's facet seams soft AND
            // smooth; Hew's soft edge is exactly that seam.
            soft,
            smooth: soft,
            ..Default::default()
        });
        Some(i)
    }

    /// Weld chains into curves: each member edge is turned to run along
    /// its chain and names the chain's curve.
    /// Returns the indices of the curves it added.
    fn weld(&mut self, chains: Vec<curves::Chain>) -> std::ops::Range<usize> {
        let first = self.curves.len();
        for c in chains {
            let ci = self.curves.len() as u32;
            for &(e, from, to) in &c.members {
                let edge = &mut self.mesh.edges[e];
                // An edge already in a curve keeps its first one.
                if edge.curve.is_some() {
                    continue;
                }
                edge.v0 = from;
                edge.v1 = to;
                edge.curve = Some(ci);
            }
            self.curves.push(c.curve);
        }
        first..self.curves.len()
    }

    fn face(
        &mut self,
        outer: Vec<u32>,
        holes: Vec<Vec<u32>>,
        normal: [f64; 3],
        material: Option<u16>,
    ) {
        // Every ring side needs its edge (the writer frames loops by edge
        // use); a kernel face's sides are its edges already, a sketch
        // region's too — this only guards against a degenerate ring.
        for ring in std::iter::once(&outer).chain(holes.iter()) {
            if ring.len() < 3 {
                return;
            }
            for k in 0..ring.len() {
                let _ = self.edge(ring[k], ring[(k + 1) % ring.len()], false);
            }
        }
        // Skpwright's rings all run counter-clockwise about the normal, holes
        // included (its writer turns holes back to SketchUp's clockwise
        // storage); Hew's holes run clockwise.
        let holes = holes
            .into_iter()
            .map(|mut h| {
                h.reverse();
                h
            })
            .collect();
        self.mesh.faces.push(MeshFace {
            outer,
            holes,
            normal,
            front_material: material,
            ..Default::default()
        });
    }

    fn finish(self, def: Option<u32>) -> GeometryRun {
        GeometryRun {
            def_index: def.map(|d| d as usize),
            mesh: self.mesh,
            placed: self.placed,
            sections: self.sections,
            guide_points: self.guide_points,
            active_section: self.active_section,
            curves: self.curves,
            images: self.images,
            ..Default::default()
        }
    }
}

/// The circle a chord `pa`–`pb` of a cylinder's rim lies on: the chord
/// must be square to the axis (both ends at one height) with both ends on
/// the cylinder. `None` for any other edge of the wall (a seam, a slanted
/// cut).
fn rim_circle(wall: &kernel::SurfaceRef, pa: Point3, pb: Point3) -> Option<kernel::CurveGeom> {
    let kernel::SurfaceRef::Cylinder {
        axis_point,
        axis,
        radius,
    } = *wall
    else {
        return None;
    };
    let ha = (pa - axis_point).dot(axis);
    let hb = (pb - axis_point).dot(axis);
    let tol = 1e-6 * radius.max(1.0);
    if (ha - hb).abs() > tol {
        return None;
    }
    let center = axis_point + axis * ha;
    let on = |p: Point3| ((p - center).length() - radius).abs() <= tol;
    (on(pa) && on(pb)).then_some(kernel::CurveGeom { center, radius })
}

/// What an export says when a texture's position on a face painted through
/// its group or component is not the one SketchUp will choose.
const INHERITED_UV_NOTE: &str =
    "a texture's position on faces painted through their group or component is set by SketchUp";

/// Whether `frame` puts each of `corners` where SketchUp's own placement of
/// an inherited texture does: the face-local inches over the tile size.
fn frame_is_sketchups(
    frame: &kernel::UvFrame,
    n: kernel::Vec3,
    corners: &[Point3],
    size: (f64, f64),
) -> bool {
    let (u_axis, v_axis) = face_frame(n);
    corners.iter().all(|&p| {
        let q = p.to_vec() * (1.0 / 0.0254);
        let uv = frame.apply(p);
        (uv[0] - q.dot(u_axis) / size.0).abs() < 1e-6
            && (uv[1] - q.dot(v_axis) / size.1).abs() < 1e-6
    })
}

/// A Hew UV frame as `.skp`'s face texture placement (`SKP_FORMAT.md` §4v):
/// the projective matrix `K` whose inverse takes face-local inches
/// `(x, y, 1)` to texture inches, so that texture inches ÷ the applied
/// size `size` are the frame's UV. The frame is affine, so `K` is too.
///
/// A reader measures each corner in the face's plane only (`x`, `y`, not
/// its height off the plane), so on a face a hair off planar (a large
/// model's rounded coordinates) the frame's slope along `n` would shift
/// the corners' UV. Two placements are tried against the UV Hew draws at
/// each of the face's `corners`, and the closer one is written: the
/// frame's own map taken at the corners' mean height, and a map fitted to
/// the corners (exact for a triangle, but ill-conditioned on a sliver).
fn face_texture(
    frame: &kernel::UvFrame,
    n: kernel::Vec3,
    corners: &[Point3],
    size: (f64, f64),
) -> Option<skpwright::FaceTexture> {
    let (u_axis, v_axis) = face_frame(n);
    let inch = |p: Point3| p.to_vec() * (1.0 / 0.0254);
    let local = |p: Point3| (inch(p).dot(u_axis), inch(p).dot(v_axis));
    let want = |p: Point3| {
        let uv = frame.apply(p);
        [uv[0] * size.0, uv[1] * size.1]
    };
    // How far the reader's UV, in texture inches, lands from Hew's.
    let miss = |kinv: &[f64; 9]| {
        corners.iter().fold(0.0f64, |worst, &p| {
            let (x, y) = local(p);
            let t = want(p);
            let got = [
                x * kinv[0] + y * kinv[3] + kinv[6],
                x * kinv[1] + y * kinv[4] + kinv[7],
            ];
            worst.max((got[0] - t[0]).abs()).max((got[1] - t[1]).abs())
        })
    };
    // A face point in inches is x·u + y·v + d·n; UV is s·p_m + u0 with
    // p_m = p_in · 0.0254.
    let k = corners.len().max(1) as f64;
    let d = corners.iter().map(|&p| inch(p).dot(n)).sum::<f64>() / k;
    let m = 0.0254;
    let (s, t) = (frame.s, frame.t);
    let own = [
        size.0 * m * s.dot(u_axis),
        size.1 * m * t.dot(u_axis),
        0.0,
        size.0 * m * s.dot(v_axis),
        size.1 * m * t.dot(v_axis),
        0.0,
        size.0 * (m * d * s.dot(n) + frame.u0),
        size.1 * (m * d * t.dot(n) + frame.v0),
        1.0,
    ];
    let kinv = match fitted_map(corners.iter().map(|&p| (local(p), want(p)))) {
        Some(fit) if miss(&fit) < miss(&own) => fit,
        _ => own,
    };
    let k = inv3(&kinv)?;
    Some(skpwright::FaceTexture {
        front: k,
        back: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        front_extra: [0.0; 3],
        back_extra: [0.0; 3],
        front_pins: Vec::new(),
        back_pins: Vec::new(),
        flags: [0, 0],
    })
}

/// The flag of a placed texture side (`FaceTexture::flags`): SketchUp
/// obeys a side's matrix only when its flag is 1, and draws a side at 0 in
/// its default position, the identity. A side Hew placed is flagged unless
/// its matrix is that identity, which a side SketchUp has not positioned
/// holds with its flag clear. Both readings of an identity draw alike.
fn side_flag(k: &[f64; 9]) -> u32 {
    const ID: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    // Rounding in the fit leaves an identity a hair off: taken as one within
    // a millionth of an inch in the offsets, a billionth in the axes.
    let tol = [1e-9, 1e-9, 1e-9, 1e-9, 1e-9, 1e-9, 1e-6, 1e-6, 1e-9];
    let identity = k[8] != 0.0
        && k.iter()
            .zip(ID)
            .zip(tol)
            .all(|((a, b), t)| (a / k[8] - b).abs() <= t);
    u32::from(!identity)
}

/// The affine map (as `face_texture`'s `K⁻¹`) taking each face-local
/// point to its texture inches, by least squares on centered coordinates;
/// `None` for fewer than three points or (nearly) collinear ones.
fn fitted_map(pts: impl Iterator<Item = ((f64, f64), [f64; 2])>) -> Option<[f64; 9]> {
    let pts: Vec<_> = pts.collect();
    if pts.len() < 3 {
        return None;
    }
    let k = pts.len() as f64;
    let (mx, my) = pts
        .iter()
        .fold((0.0, 0.0), |(x, y), ((px, py), _)| (x + px / k, y + py / k));
    let mt = [0, 1].map(|i| pts.iter().map(|(_, t)| t[i] / k).sum::<f64>());
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    let (mut sxt, mut syt) = ([0.0; 2], [0.0; 2]);
    for ((x, y), t) in &pts {
        let (dx, dy) = (x - mx, y - my);
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
        for i in 0..2 {
            sxt[i] += dx * (t[i] - mt[i]);
            syt[i] += dy * (t[i] - mt[i]);
        }
    }
    let det = sxx * syy - sxy * sxy;
    if !(det.is_finite() && det > 1e-12 * (sxx * syy).max(f64::MIN_POSITIVE)) {
        return None;
    }
    let ab = |i: usize| {
        let a = (sxt[i] * syy - syt[i] * sxy) / det;
        let b = (syt[i] * sxx - sxt[i] * sxy) / det;
        (a, b, mt[i] - a * mx - b * my)
    };
    let ((au, bu, cu), (av, bv, cv)) = (ab(0), ab(1));
    Some([au, av, 0.0, bu, bv, 0.0, cu, cv, 1.0])
}

/// The face-local texture frame `.skp` measures placements in (§4v): a
/// horizontal face takes `v = +Y`; any other takes world Z projected onto
/// its plane; `u = v × n`.
fn face_frame(n: kernel::Vec3) -> (kernel::Vec3, kernel::Vec3) {
    let v = if n.z.abs() > 1.0 - 1e-9 {
        kernel::Vec3::new(0.0, 1.0, 0.0)
    } else {
        let raw = kernel::Vec3::new(-n.z * n.x, -n.z * n.y, 1.0 - n.z * n.z);
        raw * (1.0 / raw.length())
    };
    (v.cross(n), v)
}

/// Row-major 3×3 inverse; `None` when singular.
fn inv3(k: &[f64; 9]) -> Option<[f64; 9]> {
    let [a, b, c, d, e, f, g, h, i] = *k;
    let ca = e * i - f * h;
    let cb = -(d * i - f * g);
    let cc = d * h - e * g;
    let det = a * ca + b * cb + c * cc;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    Some([
        ca / det,
        -(b * i - c * h) / det,
        (b * f - c * e) / det,
        cb / det,
        (a * i - c * g) / det,
        -(a * f - c * d) / det,
        cc / det,
        -(a * h - b * g) / det,
        (a * e - b * d) / det,
    ])
}

/// A Hew material as a `.skp` material record named `name`.
fn material_record(name: &str, m: &kernel::Material) -> Material {
    let name = name.to_string();
    let opacity = f64::from(m.color.a) / 255.0;
    let rgba = [m.color.r, m.color.g, m.color.b, 255];
    match &m.texture {
        None => Material::Solid {
            name,
            rgba,
            opacity,
            colorize_type: 0,
        },
        Some(t) => {
            let ext = match t.format {
                kernel::ImageFormat::Png => "png",
                kernel::ImageFormat::Jpeg => "jpg",
            };
            Material::Textured {
                texture: Some(format!("{name}.{ext}")),
                name,
                applied_size_in: Some((inches(t.world_size[0]), inches(t.world_size[1]))),
                jpeg_quality: None,
                image_bytes: Some(t.image.clone()),
                // SketchUp draws the material in its image's average color
                // with textures off (Hew's own color is the white tint).
                avg_rgba: Some(texture::average_rgba(&t.image, t.format).unwrap_or(rgba)),
                colorized: false,
                texture_avg_rgba: None,
                colorize_type: 0,
                opacity,
            }
        }
    }
}

/// Meters -> the inches whose meter value is exactly `m` again where one
/// exists (the reader multiplies by 0.0254): the quotient, or a neighbor.
fn inches(m: f64) -> f64 {
    let q = m / 0.0254;
    for c in [q, q.next_up(), q.next_down()] {
        if c * 0.0254 == m {
            return c;
        }
    }
    q
}

/// A kernel pose as `.skp`'s 13-f64 transform: the 3×3 row-major (first
/// row first), the translation in inches, and the weight.
fn transform13(t: &Transform) -> [f64; 13] {
    let a = t.to_affine();
    [
        a[0],
        a[1],
        a[2],
        a[4],
        a[5],
        a[6],
        a[8],
        a[9],
        a[10],
        inches(a[3]),
        inches(a[7]),
        inches(a[11]),
        1.0,
    ]
}

fn camera(c: &kernel::CameraState) -> skpwright::Camera {
    let eye = [c.eye.x, c.eye.y, c.eye.z];
    let target = [c.target.x, c.target.y, c.target.z];
    // SketchUp keeps the camera's up square to the view; Hew may hold the
    // world up it was given. The same view either way.
    let view = (c.target - c.eye).normalized().ok();
    let up = view
        .and_then(|v| (c.up - v * c.up.dot(v)).normalized().ok())
        .unwrap_or(c.up);
    skpwright::Camera {
        eye_m: eye,
        target_m: target,
        up: [up.x, up.y, up.z],
        perspective: c.projection == CameraProjection::Perspective,
        fov_deg: frame_fov_deg(c.fov_deg, c.aspect_ratio),
        parallel_height_m: c.parallel_height,
        two_point_perspective: false,
        description: String::new(),
        undecoded: [1.0, 1000.0],
        // Unset is zero in a file.
        aspect_ratio: c.aspect_ratio.unwrap_or(0.0),
        scale_2d: 1.0,
        offset_2d: [0.0, 0.0],
        image_width: c.image_width.map_or(0.0, |w| w * skpwright::INCH),
    }
}

/// The angle a file stores for a camera: across the frame when it holds an
/// aspect ratio, up the frame when it holds none. Hew's `fov_deg` is always
/// vertical; this is the inverse of `skp-import`'s `vertical_fov_deg`.
fn frame_fov_deg(vertical_deg: f64, aspect_ratio: Option<f64>) -> f64 {
    match aspect_ratio {
        Some(a) if a > 0.0 && vertical_deg > 0.0 && vertical_deg < 180.0 => {
            2.0 * trig::atan(trig::tan(vertical_deg.to_radians() / 2.0) * a).to_degrees()
        }
        _ => vertical_deg,
    }
}

/// The vertical angle of a file camera (`skp-import`'s reading of it).
fn vertical_fov_deg(c: &skpwright::Camera) -> f64 {
    let a = c.aspect_ratio;
    if a > 0.0 && c.fov_deg > 0.0 && c.fov_deg < 180.0 {
        2.0 * trig::atan(trig::tan(c.fov_deg.to_radians() / 2.0) / a).to_degrees()
    } else {
        c.fov_deg
    }
}

/// Whether two cameras look the same way from the same place: projection,
/// eye, view direction, up and field of view (the target's depth and the
/// stored height aside, which Hew re-measures at an open).
fn same_look(a: &skpwright::Camera, b: &skpwright::Camera) -> bool {
    let v = |c: &skpwright::Camera| {
        let d = [
            c.target_m[0] - c.eye_m[0],
            c.target_m[1] - c.eye_m[1],
            c.target_m[2] - c.eye_m[2],
        ];
        let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        [d[0] / n, d[1] / n, d[2] / n]
    };
    let close = |x: [f64; 3], y: [f64; 3]| (0..3).all(|i| (x[i] - y[i]).abs() < 1e-6);
    a.perspective == b.perspective
        && (vertical_fov_deg(a) - vertical_fov_deg(b)).abs() < 1e-6
        && close(a.eye_m, b.eye_m)
        && close(a.up, b.up)
        && close(v(a), v(b))
}

/// A Hew cut as a SketchUp plane `[a, b, c, d]` (inches): SketchUp's
/// normal points at the side the cut keeps, a Hew cut's at the side it
/// removes, so the normal turns over.
pub(crate) fn skp_plane(s: &SectionPlaneState) -> [f64; 4] {
    let n = -s.normal;
    let d = -(n.x * inches(s.origin.x) + n.y * inches(s.origin.y) + n.z * inches(s.origin.z));
    [n.x, n.y, n.z, d]
}

fn same_plane(a: &SectionPlaneState, b: &SectionPlaneState) -> bool {
    a.origin == b.origin && a.normal == b.normal
}

/// `name`, or `name` with a SketchUp-style `#n` suffix when another
/// material already took it; an empty name falls back to `fallback`.
fn unique_name(name: &str, fallback: &str, taken: &mut BTreeSet<String>) -> String {
    let base = if name.trim().is_empty() {
        fallback
    } else {
        name
    };
    let mut candidate = base.to_string();
    let mut n = 1;
    while taken.contains(&candidate) {
        candidate = format!("{base}#{n}");
        n += 1;
    }
    taken.insert(candidate.clone());
    candidate
}

/// A display color for layer `i`: SketchUp gives each new layer a color
/// of its own; these cycle through a fixed set.
fn layer_color(i: usize) -> [u8; 4] {
    const SET: [[u8; 4]; 6] = [
        [255, 84, 84, 255],
        [84, 168, 255, 255],
        [120, 200, 90, 255],
        [255, 190, 60, 255],
        [170, 110, 220, 255],
        [70, 200, 200, 255],
    ];
    SET[i % SET.len()]
}

/// Sets the part of a style Hew keeps (`kernel::ViewStyle`) into a
/// file's rendering options: the backdrop and the model axes; the rest
/// stays as it is.
///
/// `fresh` says `r` is SketchUp's default style, not a file's: the 2026-only
/// fill settings Hew holds no value for are then unset, as they were read,
/// rather than the default's.
pub(crate) fn style_into(r: &mut skpwright::RenderingOptions, v: kernel::ViewStyle, fresh: bool) {
    let rgba = |c: [u8; 3]| [c[0], c[1], c[2], 255];
    r.background = rgba(v.background);
    r.sky = v.sky.is_some();
    if let Some(c) = v.sky {
        r.sky_color = rgba(c);
    }
    r.ground = v.ground.is_some();
    if let Some(c) = v.ground {
        r.ground_color = rgba(c);
    }
    r.model_axes = v.axes;
    // The section cut and guide settings: a value Hew holds is written (its
    // color keeping the file's alpha); one it does not hold leaves the
    // file's own, and every other setting (hidden geometry and objects, the
    // section display bits) stays as the file has it.
    let keep_alpha = |c: [u8; 3], old: [u8; 4]| [c[0], c[1], c[2], old[3]];
    let s = v.section;
    if let Some(c) = s.cut_color {
        r.section_cut_color = keep_alpha(c, r.section_cut_color);
    }
    if let Some(w) = s.cut_width {
        r.section_cut_width = w;
    }
    if fresh || s.fill.is_some() {
        r.section_fill = s.fill;
    }
    match s.fill_color {
        Some(c) => {
            r.section_fill_color = Some(keep_alpha(
                c,
                r.section_fill_color.unwrap_or([0, 0, 0, 255]),
            ));
        }
        None if fresh => r.section_fill_color = None,
        None => {}
    }
    if let Some(c) = s.active_color {
        r.active_section_color = keep_alpha(c, r.active_section_color);
    }
    if let Some(c) = v.guides_color {
        r.guides_color = keep_alpha(c, r.guides_color);
    }
    if let Some(h) = v.guides_hidden {
        r.guides_hidden = h;
    }
}

/// A guide line's stretch as a `.skp` file holds it: line parameters in
/// inches along the (unit) direction, ±1e30 for an end that runs on
/// forever.
pub(crate) fn guide_bounds(span: kernel::GuideSpan) -> [f64; 2] {
    [
        span.from.map_or(-1e30, |a| a * skpwright::INCH),
        span.to.map_or(1e30, |b| b * skpwright::INCH),
    ]
}

/// A `.skp` guide line's stretch in meters along its direction once
/// posed, `direction_length` being how long the file's direction is after
/// the pose (the inverse of [`guide_bounds`]).
pub(crate) fn file_guide_span(bounds: [f64; 2], direction_length: f64) -> kernel::GuideSpan {
    const OPEN: f64 = 1.0e29;
    let end = |b: f64| (b.abs() < OPEN).then_some(b / skpwright::INCH * direction_length);
    kernel::GuideSpan {
        from: end(bounds[0]),
        to: end(bounds[1]),
    }
}

/// Whether a file guide line, at `p` along unit `d` over `file`, is the
/// same stretch of the same line as a document guide: collinear, and the
/// same ends once read along the document guide's direction (either way
/// round).
pub(crate) fn same_guide_line(
    p: kernel::Point3,
    d: kernel::Vec3,
    file: kernel::GuideSpan,
    origin: kernel::Point3,
    direction: kernel::Vec3,
    span: kernel::GuideSpan,
) -> bool {
    let along = (origin - p).cross(d).length() < 1e-6 && d.cross(direction).length() < 1e-6;
    if !along {
        return false;
    }
    let off = (p - origin).dot(direction);
    let mapped = if d.dot(direction) > 0.0 {
        kernel::GuideSpan {
            from: file.from.map(|a| off + a),
            to: file.to.map(|b| off + b),
        }
    } else {
        kernel::GuideSpan {
            from: file.to.map(|b| off - b),
            to: file.from.map(|a| off - a),
        }
    };
    let end = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-6,
        (None, None) => true,
        _ => false,
    };
    end(mapped.from, span.from) && end(mapped.to, span.to)
}

/// The text a dimension record carries in a `.skp`: Hew's override as typed,
/// minus a leading `~` (Hew's mark for a rounded readout, which SketchUp
/// has no use for). No override is the empty string, which SketchUp reads as
/// "show the measured length".
fn dimension_text(text: Option<&str>) -> String {
    let t = text.unwrap_or_default();
    t.strip_prefix('~').map_or(t, str::trim_start).to_string()
}

/// `n` with its thousands grouped by commas (65,535).
fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dimension_text_drops_a_leading_tilde() {
        assert_eq!(dimension_text(None), "");
        assert_eq!(dimension_text(Some("1' 2\"")), "1' 2\"");
        assert_eq!(dimension_text(Some("~3/16\"")), "3/16\"");
        assert_eq!(dimension_text(Some("~ 0.33 m")), "0.33 m");
        assert_eq!(dimension_text(Some("~")), "");
        // Only a leading mark goes.
        assert_eq!(dimension_text(Some("about ~3")), "about ~3");
    }

    use super::*;

    #[test]
    fn a_placement_holds_every_corners_uv_on_a_face_a_hair_off_planar() {
        // A tilted triangle far from the origin, one corner 2 µm off the
        // plane the others share (a large model's rounded coordinates),
        // under a frame that slopes along the normal: a reader measuring
        // corners in the plane gets back the UV Hew draws at each one.
        let n = kernel::Vec3::new(0.0, -0.6, 0.8);
        let corners = [
            Point3::new(-8.98, 0.44, 32.36),
            Point3::new(-8.90, 1.32, 33.02),
            Point3::new(-8.95, 0.88, 32.69) + n * 2e-6,
        ];
        let frame = kernel::UvFrame::new(
            kernel::Vec3::new(4.9, 0.3, 1.1),
            kernel::Vec3::new(-0.2, 3.1, 2.7),
            0.25,
            -0.5,
        );
        let size = (24.0, 36.0);
        let k = face_texture(&frame, n, &corners, size)
            .expect("a placement")
            .front;
        let kinv = inv3(&k).unwrap();
        let (u_axis, v_axis) = face_frame(n);
        for p in corners {
            let q = p.to_vec() * (1.0 / 0.0254);
            let (x, y) = (q.dot(u_axis), q.dot(v_axis));
            let w = x * kinv[2] + y * kinv[5] + kinv[8];
            let got = [
                (x * kinv[0] + y * kinv[3] + kinv[6]) / w / size.0,
                (x * kinv[1] + y * kinv[4] + kinv[7]) / w / size.1,
            ];
            let want = frame.apply(p);
            for i in 0..2 {
                assert!((got[i] - want[i]).abs() < 1e-9, "{got:?} vs {want:?}");
            }
        }
    }

    #[test]
    fn a_unit_change_keeps_a_files_other_unit_settings() {
        let own = skpwright::Units {
            angle_precision: 3,
            snap_angle: 7.5,
            angle_snap: false,
            suppress_units_display: true,
            force_inch_display: true,
            length_snap: false,
            ..skpwright::Units::sketchup_default()
        };
        let u = DisplayUnits::Millimeters.over(own.clone());
        assert_eq!(
            (u.length_format, u.length_unit, u.length_precision),
            (0, 2, 1)
        );
        assert_eq!(
            (
                u.angle_precision,
                u.snap_angle,
                u.angle_snap,
                u.suppress_units_display,
                u.force_inch_display,
                u.length_snap
            ),
            (3, 7.5, false, true, true, false)
        );
    }

    #[test]
    fn a_radius_dimension_hangs_on_the_arc_under_its_point() {
        // A unit circle at the origin welded as two arcs, 0°–90° and
        // 90°–360°; a point at 45° is on the first, one at 200° on the
        // second, and with no arc under the point, the longest.
        let arc = |from_deg: f64, sweep_deg: f64| {
            let t = from_deg.to_radians();
            skpwright::Arc {
                center_m: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                x_axis_m: [trig::cos(t), trig::sin(t), 0.0],
                y_axis_m: [-trig::sin(t), trig::cos(t), 0.0],
                radius_m: 1.0,
                start_rad: 0.0,
                end_rad: sweep_deg.to_radians(),
            }
        };
        let (a, b) = (arc(0.0, 90.0), arc(90.0, 270.0));
        let at = |deg: f64| {
            let t = f64::to_radians(deg);
            Point3::new(trig::cos(t), trig::sin(t), 0.0)
        };
        assert_eq!(radial_arc(&[&b, &a], at(45.0)), Some(1));
        assert_eq!(radial_arc(&[&a, &b], at(200.0)), Some(1));
        let (c, d) = (arc(0.0, 30.0), arc(60.0, 60.0));
        assert_eq!(radial_arc(&[&c, &d], at(45.0)), Some(1));
        assert_eq!(radial_arc(&[], at(45.0)), None);
        // A point on an arc's first vertex, a hair before it in float
        // noise, is still on that arc.
        let (e, f) = (arc(0.0, 120.0), arc(180.0, 90.0));
        let t = 180f64.to_radians() - 1e-12;
        let p = Point3::new(trig::cos(t), trig::sin(t), 0.0);
        assert_eq!(radial_arc(&[&e, &f], p), Some(1));
    }

    #[test]
    fn a_sliver_keeps_its_texture_placed_exactly() {
        // A planar triangle a micrometre wide and ten meters long, on the
        // diagonal: too thin to fit a map to, so the frame's own map is
        // written, exact at every corner.
        let n = kernel::Vec3::new(0.0, 0.0, 1.0);
        let d = kernel::Vec3::new(1.0, 1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2;
        let w = kernel::Vec3::new(-1.0, 1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2;
        let o = Point3::new(3.0, -2.0, 0.5);
        let corners = [o, o + d * 10.0, o + d * 5.0 + w * 1e-6];
        let frame = kernel::UvFrame::new(
            kernel::Vec3::new(1.0, 0.2, 0.1),
            kernel::Vec3::new(-0.1, 0.9, 0.3),
            0.25,
            -0.5,
        );
        let size = (24.0, 36.0);
        let k = face_texture(&frame, n, &corners, size)
            .expect("a placement")
            .front;
        let kinv = inv3(&k).unwrap();
        let (u_axis, v_axis) = face_frame(n);
        for p in corners {
            let q = p.to_vec() * (1.0 / 0.0254);
            let (x, y) = (q.dot(u_axis), q.dot(v_axis));
            let got = [
                (x * kinv[0] + y * kinv[3] + kinv[6]) / size.0,
                (x * kinv[1] + y * kinv[4] + kinv[7]) / size.1,
            ];
            let want = frame.apply(p);
            for i in 0..2 {
                assert!((got[i] - want[i]).abs() < 1e-9, "{got:?} vs {want:?}");
            }
        }
    }
}

#[cfg(test)]
mod version_name_tests {
    use super::*;
    use skpwright::{Release, Revision};

    fn pub_one(note: &str) -> String {
        public_notes(vec![note.to_string()]).remove(0)
    }

    // ── archive_target: one test per row of the design's table ─────────────

    #[test]
    fn a_container_file_with_no_year_is_by_content() {
        for revision in [None, Some(Revision::R17), Some(Revision::R18)] {
            assert_eq!(archive_target(None, revision), Target::ByContent);
        }
    }

    #[test]
    fn a_file_of_2027_saves_as_2027_whatever_its_revision() {
        for revision in [None, Some(Revision::R17), Some(Revision::R18)] {
            assert_eq!(
                archive_target(Some(Release::R2027), revision),
                Target::Release(Release::R2027)
            );
        }
    }

    #[test]
    fn a_file_of_2021_to_2026_at_revision_17_or_lower_saves_as_its_year() {
        for year in Release::ARCHIVE {
            if year == Release::R2027 {
                continue;
            }
            for revision in [
                None,
                Some(Revision(11)),
                Some(Revision(13)),
                Some(Revision(14)),
                Some(Revision::R17),
            ] {
                assert_eq!(
                    archive_target(Some(year), revision),
                    Target::Release(year),
                    "{year:?} {revision:?}"
                );
            }
        }
    }

    #[test]
    fn a_file_of_2021_to_2026_holding_revision_18_saves_by_content() {
        // Skpwright never writes such a file: no file is built.
        for year in Release::ARCHIVE {
            if year == Release::R2027 {
                continue;
            }
            for revision in [Revision::R18, Revision(19)] {
                assert_eq!(
                    archive_target(Some(year), Some(revision)),
                    Target::ByContent,
                    "{year:?} {revision:?}"
                );
            }
        }
    }

    // ── public_notes ────────────────────────────────────────────────────────

    #[test]
    fn a_stream_note_names_the_public_year() {
        assert_eq!(
            pub_one(
                "instance identifiers are not stored by release 13; 2 instances are written without theirs"
            ),
            "instance identifiers are not stored by SketchUp 2013; 2 instances are written without theirs"
        );
        assert_eq!(
            pub_one("attribute dictionaries are not stored by release 3; 3 are left out"),
            "attribute dictionaries are not stored by SketchUp 3; 3 are left out"
        );
    }

    #[test]
    fn a_container_year_note_names_the_year() {
        assert_eq!(
            pub_one("release 2022 does not hold physically based materials; 1 left out"),
            "SketchUp 2022 does not hold physically based materials; 1 left out"
        );
        assert_eq!(
            pub_one("release 2021 does not hold page extras; 2 left out"),
            "SketchUp 2021 does not hold page extras; 2 left out"
        );
    }

    #[test]
    fn a_revision_note_names_the_year() {
        assert_eq!(
            pub_one("revision 17 does not hold hatch patterns; 2 left out"),
            "SketchUp 2026 does not hold hatch patterns; 2 left out"
        );
        assert_eq!(
            pub_one("revision 18 does not hold snaps; 1 left out"),
            "SketchUp 2027 does not hold snaps; 1 left out"
        );
    }

    #[test]
    fn every_boundary_of_the_mapping() {
        for (given, said) in [
            ("release 3", "SketchUp 3"),
            ("release 8", "SketchUp 8"),
            ("release 13", "SketchUp 2013"),
            ("release 20", "SketchUp 2020"),
            ("release 21", "SketchUp 2021"),
            ("release 27", "SketchUp 2027"),
            ("release 2013", "SketchUp 2013"),
            ("release 2027", "SketchUp 2027"),
        ] {
            assert_eq!(
                pub_one(&format!("{given} does not hold x")),
                format!("{said} does not hold x")
            );
        }
    }

    #[test]
    fn numbers_outside_the_ranges_and_other_text_are_left_alone() {
        for note in [
            "release 9 does not hold x",
            "release 12 does not hold x",
            "release 28 does not hold x",
            "release 1 does not hold x",
            "release 2012 does not hold x",
            "release 2028 does not hold x",
            "revision 16 does not hold x",
            "revision 19 does not hold x",
            "the line style is left out",
            "",
        ] {
            assert_eq!(pub_one(note), note);
        }
    }

    #[test]
    fn a_note_with_two_numbers_names_both_and_the_list_keeps_its_order() {
        assert_eq!(
            public_notes(vec![
                "file labeled release 25 saved as release 20".to_string(),
                "no number here".to_string(),
                "release 8 and release 2013".to_string(),
            ]),
            vec![
                "file labeled SketchUp 2025 saved as SketchUp 2020".to_string(),
                "no number here".to_string(),
                "SketchUp 8 and SketchUp 2013".to_string(),
            ]
        );
    }

    #[test]
    fn a_token_inside_a_longer_word_is_left_alone() {
        // "prerelease 17" is not "release 17", and "xrevision 17" is not
        // "revision 17": the word must start at a word boundary.
        assert_eq!(pub_one("prerelease 17"), "prerelease 17");
        assert_eq!(pub_one("xrevision 17"), "xrevision 17");
    }

    #[test]
    fn a_zero_padded_number_is_not_a_version() {
        assert_eq!(pub_one("release 0013"), "release 0013");
    }
}
