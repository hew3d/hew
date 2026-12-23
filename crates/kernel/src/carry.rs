//! Carried data from newer builds (future-proof-files design, D7 to D27).
//!
//! A container-34 file may hold data this build does not understand: keys
//! on manifest entries and at the top level, guide and annotation entries
//! of an unknown `kind`, version-12 geometry blocks and zip entries. The
//! reader keeps all of it, as raw text and bytes, in one side table on
//! [`Document`] keyed by `sid` plus one key for the document (D14), each
//! item tagged with its feature and the rule applied to it (D10). Every
//! save decides again, per item, whether it is written (D15): `keep` while
//! the owner is live, `tied` while the owner's fingerprint (D13) equals the
//! one taken at load, `readonly` while the owner is live. The writer picks
//! the lowest container the output needs (D3): with nothing carried in the
//! output it writes exactly what the baseline writer writes.
//!
//! The manifest side works on text. [`read_manifest_34`] finds the unknown
//! keys by parsing the manifest twice, once into an ordered span tree and
//! once into the typed manifest, and diffing the span tree against the
//! typed manifest serialized back: a key the typed parse does not define is
//! one its re-serialization lacks (D17's lift, at any depth). The writer
//! serializes the typed manifest as today and splices the carried members
//! back into that text, after the baseline members of their object and in
//! ascending key order (D12), so an untouched round trip is byte-identical
//! except for `app_version`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::document::{Document, EntityRef, LIBRARY_ATTR_NS};
use crate::ids::MaterialId;
use crate::math::Point3;
use crate::serialize::{
    self, BuiltDocument, DocSaveData, GEOMETRY_FORMAT_VERSION, GeometryBlock, LoadError,
    MANIFEST_FORMAT_VERSION, MANIFEST_MAX_READ, Manifest, NEEDS_HEW_CONTAINER_34,
};
use crate::topo::Object;

// ═══════════════════════════════════════════════════════════════ rules

/// How carried data behaves when its owner is edited (D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CarryRule {
    /// Carried while its owner exists.
    Keep,
    /// Carried while its owner's fingerprint equals the one taken at load.
    Tied,
    /// The owner is frozen and the data is carried always.
    Readonly,
}

impl CarryRule {
    /// The rule a `features` declaration names, or `None` for one this
    /// build does not know (refused with `UnsupportedVersion`, D10).
    pub fn from_token(token: &str) -> Option<CarryRule> {
        match token {
            "keep" => Some(CarryRule::Keep),
            "tied" => Some(CarryRule::Tied),
            "readonly" => Some(CarryRule::Readonly),
            _ => None,
        }
    }

    /// The rule's token in a `features` declaration.
    pub fn token(self) -> &'static str {
        match self {
            CarryRule::Keep => "keep",
            CarryRule::Tied => "tied",
            CarryRule::Readonly => "readonly",
        }
    }
}

/// A release number, `Copy` so that [`crate::document::DocumentError`]
/// stays `Copy` (D19). Parsed from a feature's `since` text; displays as
/// `major.minor.patch` and orders as a release number (9.10.0 > 9.9.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Since {
    /// Major version.
    pub major: u32,
    /// Minor version.
    pub minor: u32,
    /// Patch version.
    pub patch: u32,
}

impl std::fmt::Display for Since {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Since {
    /// `major.minor.patch`, each a decimal `u32`, optionally followed by a
    /// `-suffix` or `+suffix` (a pre-release or build tag: ASCII letters,
    /// digits, `.`, `-` and `+`, at least one). The suffix is not kept:
    /// releases order by the three numbers only, and the declaration is
    /// written back from its raw text. Anything else is `None`.
    pub fn parse(text: &str) -> Option<Since> {
        let (numbers, suffix) = match text.find(['-', '+']) {
            Some(at) => (&text[..at], Some(&text[at + 1..])),
            None => (text, None),
        };
        if let Some(suffix) = suffix
            && (suffix.is_empty()
                || !suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+')))
        {
            return None;
        }
        let mut parts = numbers.split('.');
        let mut next = || {
            parts
                .next()
                .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|p| p.parse::<u32>().ok())
        };
        let since = Since {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        parts.next().is_none().then_some(since)
    }
}

/// The kind of entity that owns carried data. Decides which rule applies
/// (the D10 table) and how its fingerprint is taken (D13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OwnerKind {
    /// An `objects[]` entry.
    Object,
    /// A `groups[]` entry.
    Group,
    /// A `components[]` entry.
    Component,
    /// An `instances[]` entry.
    Instance,
    /// A `sketches[]` entry.
    Sketch,
    /// A `guides[]` entry.
    Guide,
    /// A `materials[]` entry.
    Material,
    /// An `annotations[]` entry.
    Annotation,
    /// A `tags[]` entry.
    Tag,
    /// A `scenes[]` entry.
    Scene,
    /// The document: top-level keys, keys in top-level sub-objects, opaque
    /// entries and zip entries.
    Document,
}

/// The top-level arrays whose entries carry a `sid`, in manifest order.
pub(crate) const ENTRY_ARRAYS: &[&str] = &[
    "materials",
    "objects",
    "groups",
    "components",
    "instances",
    "sketches",
    "guides",
    "tags",
    "annotations",
    "scenes",
];

impl OwnerKind {
    /// The owner kind of entries of top-level array `array`.
    pub fn of_array(array: &str) -> Option<OwnerKind> {
        Some(match array {
            "materials" => OwnerKind::Material,
            "objects" => OwnerKind::Object,
            "groups" => OwnerKind::Group,
            "components" => OwnerKind::Component,
            "instances" => OwnerKind::Instance,
            "sketches" => OwnerKind::Sketch,
            "guides" => OwnerKind::Guide,
            "tags" => OwnerKind::Tag,
            "annotations" => OwnerKind::Annotation,
            "scenes" => OwnerKind::Scene,
            _ => return None,
        })
    }

    /// The top-level array holding this kind's entries.
    pub fn array(self) -> Option<&'static str> {
        Some(match self {
            OwnerKind::Material => "materials",
            OwnerKind::Object => "objects",
            OwnerKind::Group => "groups",
            OwnerKind::Component => "components",
            OwnerKind::Instance => "instances",
            OwnerKind::Sketch => "sketches",
            OwnerKind::Guide => "guides",
            OwnerKind::Tag => "tags",
            OwnerKind::Annotation => "annotations",
            OwnerKind::Scene => "scenes",
            OwnerKind::Document => return None,
        })
    }

    /// The rule that applies to data declared under `declared` on an
    /// owner of this kind (the D10 table): `readonly` freezes only an
    /// object, group or component and is `tied` on the other entities;
    /// on a scene, a tag or the document every rule is `keep`.
    pub fn apply(self, declared: CarryRule) -> CarryRule {
        match self {
            OwnerKind::Object | OwnerKind::Group | OwnerKind::Component => declared,
            OwnerKind::Instance
            | OwnerKind::Sketch
            | OwnerKind::Guide
            | OwnerKind::Material
            | OwnerKind::Annotation => match declared {
                CarryRule::Readonly => CarryRule::Tied,
                other => other,
            },
            OwnerKind::Tag | OwnerKind::Scene | OwnerKind::Document => CarryRule::Keep,
        }
    }

    /// Whether a save fingerprints this kind (D13): every kind whose data
    /// can be `tied`.
    pub fn fingerprinted(self) -> bool {
        !matches!(
            self,
            OwnerKind::Tag | OwnerKind::Scene | OwnerKind::Document
        )
    }
}

// ═══════════════════════════════════════════════════════════════ items

/// One step of the path from an owner's manifest entry (or from the
/// manifest root, for the document) to the object that holds a carried key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PathStep {
    /// A member of an object, by its decoded key.
    Key(String),
    /// An element of an array.
    Index(usize),
}

/// The two arrays whose entries may be opaque (D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpaqueArray {
    /// `guides`.
    Guides,
    /// `annotations`.
    Annotations,
}

impl OpaqueArray {
    /// The manifest key of the array.
    pub fn key(self) -> &'static str {
        match self {
            OpaqueArray::Guides => "guides",
            OpaqueArray::Annotations => "annotations",
        }
    }

    fn of(array: &str) -> Option<OpaqueArray> {
        match array {
            "guides" => Some(OpaqueArray::Guides),
            "annotations" => Some(OpaqueArray::Annotations),
            _ => None,
        }
    }

    /// The `kind` values the baseline defines for this array.
    fn baseline_kind(self, kind: &str) -> bool {
        match self {
            OpaqueArray::Guides => matches!(kind, "line" | "point"),
            OpaqueArray::Annotations => matches!(
                kind,
                serialize::ANNOTATION_KIND_LINEAR
                    | serialize::ANNOTATION_KIND_RADIAL
                    | serialize::ANNOTATION_KIND_LEADER
            ),
        }
    }
}

/// What one carried item holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CarriedData {
    /// A key this build does not define. `path` leads from the owner's
    /// entry (for the document, from the manifest root) to the object that
    /// holds the key; it is empty for a key on the entry itself or at the
    /// top level. `key` is decoded; `key_raw` is the text between the
    /// quotes as the file wrote it; `raw` is the value's JSON text,
    /// verbatim.
    Key {
        path: Vec<PathStep>,
        key: String,
        key_raw: String,
        raw: String,
    },
    /// A guide or annotation entry of a claimed unknown `kind`, whole, as
    /// JSON text. Owned by the document; its `sid` counts toward the
    /// duplicate-sid check and the `next_sid` seat (D8).
    Entry {
        array: OpaqueArray,
        sid: u64,
        raw: String,
    },
    /// A block of the owner object's version-12 geometry buffer (D11).
    Block(GeometryBlock),
    /// A claimed zip entry, owned by the document.
    Zip { path: String, bytes: Vec<u8> },
}

/// One item of carried data, tagged with its feature and the rule applied
/// (D14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedItem {
    /// The feature that owns the item, or `None` for unclaimed data (D9).
    pub feature: Option<String>,
    /// The rule applied to it: the D10 table's answer for its owner kind,
    /// with a `block:` under `keep` applied as `tied`.
    pub rule: CarryRule,
    /// The data itself.
    pub data: CarriedData,
}

// ═══════════════════════════════════════════════════════════ registry

/// A feature's `validate` hook (D26): the document, its objects by sid,
/// the owner's sid (`None` for the document), the item.
pub type ValidateFn = fn(&Document, &SidObjects, Option<u64>, &CarriedItem) -> bool;

/// A document's live objects by stable id, built once for a pass over the
/// carried items so each lookup is not a scan of every sid.
pub struct SidObjects(BTreeMap<u64, crate::ids::ObjectId>);

impl SidObjects {
    /// The index of `doc`'s objects.
    pub fn of(doc: &Document) -> SidObjects {
        SidObjects(
            doc.sids()
                .filter_map(|(e, s)| match e {
                    EntityRef::Object(o) => Some((s, *o)),
                    _ => None,
                })
                .collect(),
        )
    }

    /// The object with stable id `sid`.
    pub fn id(&self, sid: u64) -> Option<crate::ids::ObjectId> {
        self.0.get(&sid).copied()
    }
}

/// One feature this build writes (D26).
pub struct FeatureDef {
    /// Lowercase ASCII with hyphens.
    pub name: &'static str,
    /// The first release that understands the feature.
    pub since: &'static str,
    /// What happens to the data when its owner is edited.
    pub rule: CarryRule,
    /// True when a build that ignores the feature draws the owner in a
    /// visibly different shape.
    pub approx: bool,
    /// What the feature owns, in the forms of D8.
    pub claims: &'static [&'static str],
    /// The message key naming the feature in the leftover dialog.
    pub label_key: &'static str,
    /// Run at load on each item of a known feature; a `false` makes the
    /// item a leftover (D27).
    pub validate: Option<ValidateFn>,
}

/// `blend-picks`: `objects[].blend_picks`, the edges a person picked for a
/// blend record, as segments, where they say more than the record's own
/// edge list (see [`blend_picks_text`]). `tied`: a build that cannot read
/// the key and edits the object leaves it describing edges that may be
/// gone. Like [`BLEND_SIDES`], this build moves the data into the records
/// at load and writes it from them.
pub const BLEND_PICKS: FeatureDef = FeatureDef {
    name: "blend-picks",
    since: "1.6.0",
    rule: CarryRule::Tied,
    approx: false,
    claims: &["objects.blend_picks"],
    label_key: "blend-picks",
    validate: Some(validate_blend_picks),
};

/// The key [`BLEND_PICKS`] claims on an object entry.
pub(crate) const BLEND_PICKS_KEY: &str = "blend_picks";

/// `blend-sides`: `objects[].blend_sides`, side A of each edge of every
/// blend record whose profile is not its own mirror image (see
/// [`blend_sides_text`]). `tied`: a build that cannot read the key and
/// edits the object leaves it describing edges and faces that may be gone.
/// This build moves the data into the records at load and writes it from
/// them, so it is carried only by a build that does not know it, or as a
/// leftover.
pub const BLEND_SIDES: FeatureDef = FeatureDef {
    name: "blend-sides",
    since: "1.6.0",
    rule: CarryRule::Tied,
    approx: false,
    claims: &["objects.blend_sides"],
    label_key: "blend-sides",
    validate: Some(validate_blend_sides),
};

/// The key [`BLEND_SIDES`] claims on an object entry.
pub(crate) const BLEND_SIDES_KEY: &str = "blend_sides";

/// `hefty-texture-axes`: `objects[].texture_axes`, where a texture lies on
/// the faces of an Object that have no UV frame (`texture_axes.rs`). An
/// Object that shows a texture so and has no such key lies as files wrote
/// it before the feature. `keep`: a build that cannot read the key draws
/// the picture the old way round, and when it moves the Object the key goes
/// on saying which way is up.
pub const TEXTURE_AXES: FeatureDef = FeatureDef {
    name: "hefty-texture-axes",
    since: "1.6.0",
    rule: CarryRule::Keep,
    approx: false,
    claims: &["objects.texture_axes"],
    label_key: "hefty-texture-axes",
    validate: Some(validate_texture_axes),
};

/// The key [`TEXTURE_AXES`] claims on an object entry.
pub(crate) const TEXTURE_AXES_KEY: &str = "texture_axes";

/// The features this build writes (D26), in ascending name order. Every
/// entry must be named in `HEW_FILE_FORMAT.md`, apply `readonly` only to
/// objects, groups and components, and never claim a `block:` under
/// `keep`; the `d26_registry_self_test` spec checks each.
#[cfg(not(feature = "format-probe"))]
pub static FEATURES: &[FeatureDef] = &[BLEND_PICKS, BLEND_SIDES, TEXTURE_AXES];

/// The features this build writes (D26): under `format-probe`, the released
/// ones and the probe features of D28 (see `carry_probe.rs`).
#[cfg(feature = "format-probe")]
pub static FEATURES: &[FeatureDef] = probe::FEATURES;

#[cfg(feature = "format-probe")]
#[path = "carry_probe.rs"]
pub(crate) mod probe;

// The features a masked load (`Document::load_masked`, D28) reads as
// unknown, for the duration of that load on this thread.
#[cfg(feature = "format-probe")]
thread_local! {
    static MASK: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The registry entry named `name`, if this build writes that feature.
pub fn known_feature(name: &str) -> Option<&'static FeatureDef> {
    #[cfg(feature = "format-probe")]
    if MASK.with(|m| m.borrow().iter().any(|n| n == name)) {
        return None;
    }
    FEATURES.iter().find(|f| f.name == name)
}

// ═══════════════════════════════════════════════════════════ report

/// A carried feature this build does not know (D22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerFeature {
    /// `None` for unclaimed data (D9).
    pub name: Option<String>,
    /// The declaration's `since`, when it has one.
    pub since: Option<String>,
    /// The rule as applied by the D10 table.
    pub rule: CarryRule,
    /// Whether the declaration says `approx`.
    pub approx: bool,
    /// How many owners hold data of this feature.
    pub owners: u32,
}

/// Carried data of a known feature that no longer matches the model (D22,
/// D27).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// The feature's name.
    pub feature: String,
    /// The feature's `label_key`.
    pub label_key: &'static str,
    /// `None` when the document owns it.
    pub owner_sid: Option<u64>,
}

/// What a load found, and what a query finds later (D22).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewerData {
    /// Carried features unknown to this build.
    pub features: Vec<NewerFeature>,
    /// Kept data that failed its feature's `validate`.
    pub leftovers: Vec<Leftover>,
    /// Owners whose `tied` data a save now would not write (D21).
    pub touched: u32,
    /// Distinct owners (entities and the document) whose row holds
    /// `readonly` data of a feature this build does not know. An owner
    /// with several such features counts once.
    pub readonly_owners: u32,
}

/// `touched`'s memo between queries (D21): a cursor into the change ring
/// and each `tied` owner's fingerprint as of it. Session-only; a clone
/// starts without it (a snapshot put back, a checkpoint restored), and so
/// does anything that edits a sketch in place, unrecorded
/// (`Document::sketch_mut`).
#[derive(Default)]
pub(crate) struct TouchedMemo(std::sync::Mutex<Option<TouchedEntry>>);

/// A [`TouchedEntry`]'s cursor: the newest record's epoch and what it
/// named (`None`: everything).
type RingCursor = (u64, Option<BTreeSet<u64>>);

/// One [`TouchedMemo`] answer.
pub(crate) struct TouchedEntry {
    /// The epoch of the newest record read (the document's epoch when the
    /// ring was empty).
    epoch: u64,
    /// What that record named when it was read (`None`: everything).
    newest_named: Option<BTreeSet<u64>>,
    /// Each `tied` owner's fingerprint as of the cursor, `None` for one
    /// that was not live.
    now: BTreeMap<u64, Option<u64>>,
}

impl Clone for TouchedMemo {
    fn clone(&self) -> TouchedMemo {
        TouchedMemo::default()
    }
}

impl std::fmt::Debug for TouchedMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TouchedMemo")
    }
}

impl TouchedMemo {
    /// The entry, a poisoned lock taken as it stands: the entry is only
    /// ever replaced whole.
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<TouchedEntry>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Forgets the answer: the next query re-fingerprints every owner.
    pub(crate) fn clear(&mut self) {
        *self
            .0
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

// ═══════════════════════════════════════════════════════════ the table

/// A row key of the carry table (D14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CarryKey {
    /// The document's own row.
    Document,
    /// The entity with this stable id.
    Sid(u64),
}

/// A feature declaration from the file's `features` table (D7), kept as the
/// file wrote it so a save writes it back verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureDecl {
    /// The feature's name.
    pub name: String,
    /// `since` as written.
    pub since: String,
    /// `since` as a release number.
    pub release: Since,
    /// The rule as declared (before the D10 table).
    pub rule: CarryRule,
    /// The declaration's `approx`.
    pub approx: bool,
    /// The claims as written.
    pub claims: Vec<String>,
    /// Whether this build knows the feature ([`FEATURES`]) — a known
    /// feature's data is not reported as newer (D22).
    pub known: bool,
    /// The declaration's JSON text, verbatim.
    raw: String,
}

impl FeatureDecl {
    /// The declaration's JSON text as the file wrote it.
    pub fn raw(&self) -> &str {
        &self.raw
    }
}

/// One row of the carry table: everything carried for one owner (D14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarryRow {
    /// The owner's kind.
    pub owner: OwnerKind,
    /// The owner's fingerprint taken at load (D13), for a kind that has
    /// one ([`OwnerKind::fingerprinted`]). Never written to a file.
    pub load_fingerprint: Option<u64>,
    /// The carried items, in file order.
    pub items: Vec<CarriedItem>,
}

impl CarryRow {
    /// Whether any item of the row is `tied`.
    pub fn has_tied(&self) -> bool {
        self.items.iter().any(|i| i.rule == CarryRule::Tied)
    }

    /// Whether any item of the row is `readonly`.
    pub fn has_readonly(&self) -> bool {
        self.items.iter().any(|i| i.rule == CarryRule::Readonly)
    }
}

/// Carried data, keyed by owner (D14). Filled at load; changed afterwards
/// only by `discard_leftovers`. Cloning a [`Document`] shares it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarryTable {
    features: BTreeMap<String, FeatureDecl>,
    rows: BTreeMap<CarryKey, CarryRow>,
    opaque_sids: BTreeSet<u64>,
    /// Items of a known feature that failed its `validate` at load, as
    /// `(row, index into the row's items)` (D27). They are `keep` items
    /// like any other until `discard_leftovers` removes them.
    leftovers: BTreeSet<(CarryKey, usize)>,
}

impl CarryTable {
    /// True when nothing is carried: the document saves exactly as the
    /// baseline writer saves it.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Every row, by key.
    pub fn rows(&self) -> impl Iterator<Item = (&CarryKey, &CarryRow)> {
        self.rows.iter()
    }

    /// The row of `key`.
    pub fn row(&self, key: CarryKey) -> Option<&CarryRow> {
        self.rows.get(&key)
    }

    /// Every feature the file declared, by name.
    pub fn features(&self) -> impl Iterator<Item = &FeatureDecl> {
        self.features.values()
    }

    /// The declaration of feature `name`.
    pub fn feature(&self, name: &str) -> Option<&FeatureDecl> {
        self.features.get(name)
    }

    /// The `sid`s of opaque guide and annotation entries (D8).
    pub fn opaque_sids(&self) -> &BTreeSet<u64> {
        &self.opaque_sids
    }

    /// The highest `since` among the features whose `readonly` data the
    /// row of `sid` holds, or `None` when it holds none (the `since` of
    /// `NewerNode`, D19). Unclaimed data is never `readonly`. A feature
    /// this build knows does not freeze: how its data moves between the
    /// table and the model is that feature's own design (D26).
    pub fn readonly_since(&self, sid: u64) -> Option<Since> {
        self.rows
            .get(&CarryKey::Sid(sid))?
            .items
            .iter()
            .filter(|i| i.rule == CarryRule::Readonly)
            .filter_map(|i| self.features.get(i.feature.as_deref()?))
            .filter(|d| !d.known)
            .map(|d| d.release)
            .max()
    }

    /// Whether the row of `key` holds data of an `approx` feature this
    /// build does not know (the node's "Shown approximately", D22, D24).
    pub fn approx(&self, key: CarryKey) -> bool {
        self.rows.get(&key).is_some_and(|r| {
            r.items.iter().any(|i| {
                i.feature
                    .as_deref()
                    .and_then(|f| self.features.get(f))
                    .is_some_and(|d| d.approx && !d.known)
            })
        })
    }

    fn push(&mut self, key: CarryKey, owner: OwnerKind, item: CarriedItem) {
        self.rows
            .entry(key)
            .or_insert_with(|| CarryRow {
                owner,
                load_fingerprint: None,
                items: Vec::new(),
            })
            .items
            .push(item);
    }
}

// ═══════════════════════════════════════════════════════════ reading

fn malformed(what: impl Into<String>) -> LoadError {
    LoadError::MalformedManifest { what: what.into() }
}

/// What the reader extracts before the manifest is parsed (D6).
struct Peek {
    format_version: u32,
    needs_hew: Option<String>,
    has_features: bool,
}

/// Reads `format_version`, `needs_hew` and whether `features` is present,
/// ignoring everything else, so a container this build does not know is
/// refused as such whatever the rest of its manifest looks like (D6).
///
/// The manifest must be a JSON object: an array, whose elements a derived
/// struct would read by position, is `MalformedManifest`. An integer
/// `format_version` beyond `u32` is a container from a newer build, so it
/// saturates to `u32::MAX` and is refused as `UnsupportedVersion`, never
/// reported as damage. A version that is not an integer stays malformed.
fn peek(bytes: &[u8]) -> Result<Peek, LoadError> {
    use serde::de::{self, IgnoredAny, MapAccess, Visitor};
    #[derive(Default)]
    struct P {
        format_version: Option<Value>,
        needs_hew: Option<Value>,
        features: bool,
    }
    struct Objects;
    impl<'de> Visitor<'de> for Objects {
        type Value = P;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a manifest object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<P, A::Error> {
            let mut p = P::default();
            while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                let slot = match &*key {
                    "format_version" => &mut p.format_version,
                    "needs_hew" => &mut p.needs_hew,
                    "features" => {
                        if p.features {
                            return Err(de::Error::duplicate_field("features"));
                        }
                        map.next_value::<IgnoredAny>()?;
                        p.features = true;
                        continue;
                    }
                    _ => {
                        map.next_value::<IgnoredAny>()?;
                        continue;
                    }
                };
                if slot.is_some() {
                    return Err(de::Error::custom(format!("duplicate field `{key}`")));
                }
                *slot = Some(map.next_value()?);
            }
            Ok(p)
        }
    }
    impl<'de> Deserialize<'de> for P {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<P, D::Error> {
            d.deserialize_map(Objects)
        }
    }
    let p: P = serde_json::from_slice(bytes).map_err(|e| malformed(e.to_string()))?;
    let format_version = match p.format_version.as_ref() {
        Some(Value::Number(n)) => match (n.as_u64(), n.as_f64()) {
            (Some(v), _) => Some(u32::try_from(v).unwrap_or(u32::MAX)),
            // An integer past `u64` parses as a float: still a version.
            (None, Some(f)) if n.is_f64() && f.fract() == 0.0 && f >= u64::MAX as f64 => {
                Some(u32::MAX)
            }
            _ => None,
        },
        _ => None,
    }
    .ok_or_else(|| malformed("format_version is not an integer"))?;
    // D5: a malformed `needs_hew` is treated as absent.
    let needs_hew = p
        .needs_hew
        .as_ref()
        .and_then(Value::as_str)
        .filter(|s| Since::parse(s).is_some())
        .map(str::to_string);
    Ok(Peek {
        format_version,
        needs_hew,
        has_features: p.features,
    })
}

/// What a container-34 manifest carries, before the geometry buffers and
/// zip entries are read.
#[derive(Debug, Default)]
pub(crate) struct CarryLoad {
    table: CarryTable,
    claims: Claims,
}

impl CarryLoad {
    /// The opaque entries' sids, for the duplicate-sid check (D8).
    pub(crate) fn opaque_sids(&self) -> &BTreeSet<u64> {
        &self.table.opaque_sids
    }

    /// The finished table.
    pub(crate) fn into_table(self) -> CarryTable {
        self.table
    }

    /// Keeps the claimed zip entries of `zip`: every entry the manifest
    /// does not name whose path starts with a claimed `entry:` prefix
    /// (D8). Anything else the manifest does not name is dropped (D9).
    pub(crate) fn collect_zip_entries<R: Read + std::io::Seek>(
        &mut self,
        zip: &mut zip::ZipArchive<R>,
        named: &BTreeSet<String>,
    ) -> Result<(), LoadError> {
        if self.claims.zip.is_empty() {
            return Ok(());
        }
        // A name the zip cannot decode is no claimed path: dropped (D9).
        let names: Vec<String> = zip
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .collect();
        // Two raw names can decode to one path (a UTF-8-flagged name and
        // its code-page twin). No writer emits that, and carrying both
        // would write one name twice at save, so the file is refused.
        let mut taken: BTreeSet<&str> = BTreeSet::new();
        for name in &names {
            if name == "manifest.json" || named.contains(name) {
                continue;
            }
            // The longest claimed prefix wins.
            let Some((_, feature, declared)) = self
                .claims
                .zip
                .iter()
                .filter(|(p, ..)| name.starts_with(p.as_str()))
                .max_by_key(|(p, ..)| p.len())
                .cloned()
            else {
                continue;
            };
            if !taken.insert(name.as_str()) {
                return Err(LoadError::MalformedManifest {
                    what: format!("two zip entries decode to the claimed path {name}"),
                });
            }
            let bytes = serialize::zip_read_entry(zip, name)?;
            self.table.push(
                CarryKey::Document,
                OwnerKind::Document,
                CarriedItem {
                    feature: Some(feature),
                    rule: OwnerKind::Document.apply(declared),
                    data: CarriedData::Zip {
                        path: name.clone(),
                        bytes,
                    },
                },
            );
        }
        Ok(())
    }

    /// Keeps the blocks of the object `sid`'s version-12 buffer. A block
    /// whose tag no feature claims is an error, as an unknown tag is today
    /// (D9).
    fn add_blocks(
        &mut self,
        sid: Option<u64>,
        blocks: Vec<GeometryBlock>,
    ) -> Result<(), LoadError> {
        if blocks.is_empty() {
            return Ok(());
        }
        let sid = sid.ok_or_else(|| malformed("an object with geometry blocks has no sid"))?;
        for block in blocks {
            let Some((feature, declared)) = self.claims.block.get(&block.tag).cloned() else {
                return Err(malformed(format!(
                    "object sid {sid}: geometry block '{}' is claimed by no feature",
                    String::from_utf8_lossy(&block.tag)
                )));
            };
            // A block indexes its object's faces: `keep` is applied as
            // `tied` (D10).
            let rule = match OwnerKind::Object.apply(declared) {
                CarryRule::Keep => CarryRule::Tied,
                r => r,
            };
            self.table.push(
                CarryKey::Sid(sid),
                OwnerKind::Object,
                CarriedItem {
                    feature: Some(feature),
                    rule,
                    data: CarriedData::Block(block),
                },
            );
        }
        Ok(())
    }
}

/// Parses `manifest.json` under the version gates of D2, D4 and D6: the
/// container is peeked first, a higher one is refused with
/// `UnsupportedVersion` naming `needs_hew`, a baseline one (33 and below)
/// parses exactly as before, and a 34 one goes through
/// [`read_manifest_34`].
pub(crate) fn parse_manifest(bytes: &[u8]) -> Result<(Manifest, Option<CarryLoad>), LoadError> {
    let p = peek(bytes)?;
    if p.format_version == 0 {
        return Err(LoadError::UnsupportedVersion {
            found: 0,
            needs_hew: None,
        });
    }
    if p.format_version > MANIFEST_MAX_READ {
        return Err(LoadError::UnsupportedVersion {
            found: p.format_version,
            needs_hew: p.needs_hew,
        });
    }
    if p.format_version <= MANIFEST_FORMAT_VERSION {
        if p.has_features {
            return Err(malformed(format!(
                "a v{} manifest must not carry features (introduced at v{MANIFEST_MAX_READ})",
                p.format_version
            )));
        }
        let manifest: Manifest =
            serde_json::from_slice(bytes).map_err(|e| malformed(e.to_string()))?;
        reject_unknown_in_closed_dtos(bytes, &manifest)?;
        return Ok((manifest, None));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| malformed(e.to_string()))?;
    let (manifest, load) = read_manifest_34(text, p.format_version)?;
    Ok((manifest, Some(load)))
}

/// A baseline manifest refuses an unknown key inside `geo`, a material's
/// `pbr` or a PBR map, exactly as it did when those DTOs denied unknown
/// fields (D2: "as today"). The DTOs no longer deny them, so that a
/// container-34 file can carry such keys (D9); this keeps the refusal for
/// containers 33 and below. Every other unknown key in a baseline manifest
/// is dropped, as before.
fn reject_unknown_in_closed_dtos(bytes: &[u8], manifest: &Manifest) -> Result<(), LoadError> {
    use crate::serialize::{GeoReferenceDto, PbrDto, PbrMapDto};
    if manifest.geo.is_none() && manifest.materials.iter().all(|m| m.pbr.is_none()) {
        return Ok(());
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|e| malformed(e.to_string()))?;
    let check = |obj: Option<&Value>, fields: &[&str], what: &str| -> Result<(), LoadError> {
        let Some(map) = obj.and_then(Value::as_object) else {
            return Ok(());
        };
        match map.keys().find(|k| !fields.contains(&k.as_str())) {
            Some(k) => Err(malformed(format!("{what}: unknown field `{k}`"))),
            None => Ok(()),
        }
    };
    check(v.get("geo"), fields_of::<GeoReferenceDto>(), "geo")?;
    for (i, m) in v
        .get("materials")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let pbr = m.get("pbr");
        check(pbr, fields_of::<PbrDto>(), &format!("material {i} pbr"))?;
        for slot in [
            "metallic_map",
            "roughness_map",
            "normal_map",
            "occlusion_map",
        ] {
            check(
                pbr.and_then(|p| p.get(slot)),
                fields_of::<PbrMapDto>(),
                &format!("material {i} pbr {slot}"),
            )?;
        }
    }
    Ok(())
}

/// Decodes one geometry buffer of a manifest at `format_version`. Below
/// container 34 a version-12 buffer is `MalformedManifest` (D2) and
/// decoding is exactly as before; at 34 the buffer's blocks join the table
/// under the object `sid`.
pub(crate) fn decode_object_buffer(
    buf: &[u8],
    dense_material: &impl Fn(u32) -> Option<MaterialId>,
    format_version: u32,
    sid: Option<u64>,
    load: Option<&mut CarryLoad>,
) -> Result<Object, LoadError> {
    if format_version <= MANIFEST_FORMAT_VERSION || load.is_none() {
        let header = buf
            .get(4..8)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if header == Some(serialize::BLOCKS_GEOMETRY_VERSION) {
            return Err(malformed(format!(
                "a v{format_version} manifest names a version-{} geometry buffer \
                 (introduced with container {MANIFEST_MAX_READ})",
                serialize::BLOCKS_GEOMETRY_VERSION
            )));
        }
        return Object::decode(buf, dense_material).map_err(LoadError::from);
    }
    let (obj, blocks) = Object::decode_with_blocks(buf, dense_material).map_err(LoadError::from)?;
    if let Some(load) = load {
        load.add_blocks(sid, blocks)?;
    }
    Ok(obj)
}

// ─────────────────────────────────────────────────────────── claims

/// A feature name: lowercase ASCII letters, digits and hyphens (D7).
fn valid_feature_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The claims of every declared feature, indexed by what they claim.
/// Each value is the feature's name and its declared rule.
#[derive(Debug, Default)]
struct Claims {
    entry: BTreeMap<(String, String), (String, CarryRule)>,
    manifest: BTreeMap<String, (String, CarryRule)>,
    kind: BTreeMap<(OpaqueArray, String), (String, CarryRule)>,
    block: BTreeMap<[u8; 4], (String, CarryRule)>,
    zip: Vec<(String, String, CarryRule)>,
}

enum Claim {
    EntryKey(String, String),
    ManifestKey(String),
    Kind(OpaqueArray, String),
    Block([u8; 4]),
    Zip(String),
}

/// The field names a DTO type deserializes, in declaration order. Read
/// from serde's own field list, so it follows the DTO as it changes.
fn fields_of<T: serde::de::DeserializeOwned>() -> &'static [&'static str] {
    use serde::de::{self, Visitor};
    use std::cell::Cell;
    struct Grab<'a>(&'a Cell<Option<&'static [&'static str]>>);
    impl<'de> de::Deserializer<'de> for Grab<'_> {
        type Error = de::value::Error;
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("field list only"))
        }
        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            self.0.set(Some(fields));
            Err(de::Error::custom("field list only"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map enum identifier ignored_any
        }
    }
    let cell = Cell::new(None);
    let _ = T::deserialize(Grab(&cell));
    cell.get().unwrap_or(&[])
}

/// The keys the baseline DTO of `array`'s entries defines.
fn entry_fields(array: &str) -> &'static [&'static str] {
    use crate::serialize as s;
    match array {
        "materials" => fields_of::<s::MaterialDto>(),
        "objects" => fields_of::<s::ObjectDto>(),
        "groups" => fields_of::<s::GroupDto>(),
        "components" => fields_of::<s::ComponentDto>(),
        "instances" => fields_of::<s::InstanceDto>(),
        "sketches" => fields_of::<s::SketchDto>(),
        "guides" => fields_of::<s::GuideDto>(),
        "tags" => fields_of::<s::TagDto>(),
        "annotations" => fields_of::<s::AnnotationDto>(),
        "scenes" => fields_of::<s::SceneDto>(),
        _ => &[],
    }
}

/// The top-level keys the baseline defines, in the order the writer emits
/// them.
fn manifest_fields() -> &'static [&'static str] {
    fields_of::<Manifest>()
}

/// The zip entry names a baseline writer emits, as prefixes; a claimed
/// prefix may not overlap them.
const BASELINE_ENTRY_PREFIXES: &[&str] = &["manifest.json", "geometry/", "textures/"];

/// Whether `claim` is written in one of the five forms of D8, whatever it
/// names: `block:`, `entry:`, `manifest.`, `guides#` or `annotations#`, or
/// an entry array's name and a dot. A claim in any other form comes from a
/// build with a form this one does not know: the file needs that build,
/// as for an unknown rule (D10).
fn claim_form_known(claim: &str) -> bool {
    ["block:", "entry:", "manifest.", "guides#", "annotations#"]
        .iter()
        .any(|p| claim.starts_with(p))
        || claim
            .split_once('.')
            .is_some_and(|(array, _)| ENTRY_ARRAYS.contains(&array))
}

/// One claim in the forms of D8, or `None` for anything else, including a
/// claim that names a key, kind or path the baseline defines.
fn parse_claim(claim: &str) -> Option<Claim> {
    if let Some(tag) = claim.strip_prefix("block:") {
        let b = tag.as_bytes();
        return (b.len() == 4 && b.iter().all(u8::is_ascii_graphic))
            .then(|| Claim::Block([b[0], b[1], b[2], b[3]]));
    }
    if let Some(prefix) = claim.strip_prefix("entry:") {
        let overlaps = BASELINE_ENTRY_PREFIXES
            .iter()
            .any(|b| b.starts_with(prefix) || prefix.starts_with(b));
        return (!prefix.is_empty() && !overlaps).then(|| Claim::Zip(prefix.to_string()));
    }
    if let Some(key) = claim.strip_prefix("manifest.") {
        let baseline = manifest_fields().contains(&key) || key == "features" || key == "needs_hew";
        return (!key.is_empty() && !baseline).then(|| Claim::ManifestKey(key.to_string()));
    }
    if let Some((array, kind)) = claim.split_once('#') {
        let a = OpaqueArray::of(array)?;
        return (!kind.is_empty() && !a.baseline_kind(kind))
            .then(|| Claim::Kind(a, kind.to_string()));
    }
    if let Some((array, key)) = claim.split_once('.') {
        return (ENTRY_ARRAYS.contains(&array)
            && !key.is_empty()
            && !entry_fields(array).contains(&key))
        .then(|| Claim::EntryKey(array.to_string(), key.to_string()));
    }
    None
}

/// Reads and validates the `features` table (D7). A rule this build does
/// not know, or a claim in a form it does not know, is
/// `UnsupportedVersion` naming the highest such feature's `since` (D10);
/// it is checked first, so a declaration from a newer build is never
/// misread as malformed. A claim in a known form that names a baseline
/// key, kind or path stays `MalformedManifest`.
fn parse_features(
    src: &str,
    root: &spans::Node,
    format_version: u32,
) -> Result<(BTreeMap<String, FeatureDecl>, Claims), LoadError> {
    let mut decls = BTreeMap::new();
    let mut claims = Claims::default();
    let Some(table) = root.get("features") else {
        return Ok((decls, claims));
    };
    let spans::Kind::Obj(members) = &table.kind else {
        return Err(malformed("features is not an object"));
    };
    let parsed: Vec<(&spans::Member, Value)> = members
        .iter()
        .map(|m| {
            serde_json::from_str::<Value>(m.value.text(src))
                .map(|v| (m, v))
                .map_err(|e| malformed(format!("feature '{}': {e}", m.key)))
        })
        .collect::<Result<_, _>>()?;

    // A rule, or a claim form, this build does not know: the file needs a
    // newer Hew.
    let mut unknown_rule: Option<Option<(Since, String)>> = None;
    for (_, v) in &parsed {
        let rule_unknown = v
            .get("rule")
            .and_then(Value::as_str)
            .is_some_and(|rule| CarryRule::from_token(rule).is_none());
        let form_unknown = v
            .get("claims")
            .and_then(Value::as_array)
            .is_some_and(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .any(|c| !claim_form_known(c))
            });
        if !rule_unknown && !form_unknown {
            continue;
        }
        let since = v
            .get("since")
            .and_then(Value::as_str)
            .and_then(|s| Since::parse(s).map(|p| (p, s.to_string())));
        let best = unknown_rule.get_or_insert(None);
        if since.as_ref().map(|s| s.0) > best.as_ref().map(|b| b.0) {
            *best = since;
        }
    }
    if let Some(best) = unknown_rule {
        return Err(LoadError::UnsupportedVersion {
            found: format_version,
            needs_hew: best.map(|b| b.1),
        });
    }

    let mut seen_claims = BTreeSet::new();
    for (m, v) in parsed {
        let name = &m.key;
        let bad = |why: &str| malformed(format!("feature '{name}': {why}"));
        if !valid_feature_name(name) {
            return Err(bad("the name is not lowercase ASCII with hyphens"));
        }
        if decls.contains_key(name) {
            return Err(bad("declared twice"));
        }
        let obj = v.as_object().ok_or_else(|| bad("not an object"))?;
        let since_text = obj
            .get("since")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("no since"))?;
        let release = Since::parse(since_text).ok_or_else(|| bad("since is not a release"))?;
        let rule = obj
            .get("rule")
            .and_then(Value::as_str)
            .and_then(CarryRule::from_token)
            .ok_or_else(|| bad("no rule"))?;
        let approx = match obj.get("approx") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad("approx is not a bool")),
        };
        let list = obj
            .get("claims")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| bad("no claims"))?;
        let mut claim_texts = Vec::with_capacity(list.len());
        for c in list {
            let text = c.as_str().ok_or_else(|| bad("a claim is not a string"))?;
            if !seen_claims.insert(text.to_string()) {
                return Err(bad(&format!("claim '{text}' is claimed twice")));
            }
            let entry = (name.clone(), rule);
            match parse_claim(text)
                .ok_or_else(|| bad(&format!("claim '{text}' is in no known form")))?
            {
                Claim::EntryKey(a, k) => {
                    claims.entry.insert((a, k), entry);
                }
                Claim::ManifestKey(k) => {
                    claims.manifest.insert(k, entry);
                }
                Claim::Kind(a, k) => {
                    claims.kind.insert((a, k), entry);
                }
                Claim::Block(t) => {
                    claims.block.insert(t, entry);
                }
                Claim::Zip(p) => claims.zip.push((p, name.clone(), rule)),
            }
            claim_texts.push(text.to_string());
        }
        decls.insert(
            name.clone(),
            FeatureDecl {
                name: name.clone(),
                since: since_text.to_string(),
                release,
                rule,
                approx,
                claims: claim_texts,
                known: known_feature(name).is_some(),
                raw: m.value.text(src).to_string(),
            },
        );
    }
    Ok((decls, claims))
}

/// One key the typed parse left out.
struct Found {
    path: Vec<PathStep>,
    key: String,
    key_raw: String,
    raw: String,
    /// Where the member's value ends in the source, for the probe in
    /// [`known_below_top`].
    end: usize,
}

/// Every key of `node` (the span tree) that `val` (the typed manifest,
/// serialized back) lacks, at any depth.
fn diff(
    src: &str,
    node: &spans::Node,
    val: &Value,
    path: &mut Vec<PathStep>,
    out: &mut Vec<Found>,
) {
    match (&node.kind, val) {
        (spans::Kind::Obj(members), Value::Object(map)) => {
            // A key written twice keeps its last value in the typed parse
            // (a map; a struct refuses the duplicate outright), as in
            // every baseline reader: the shadowed member is not data.
            let last: BTreeMap<&str, usize> = members
                .iter()
                .enumerate()
                .map(|(i, m)| (m.key.as_str(), i))
                .collect();
            for (i, m) in members.iter().enumerate() {
                if last[m.key.as_str()] != i && map.contains_key(&m.key) {
                    continue;
                }
                match map.get(&m.key) {
                    Some(v) => {
                        path.push(PathStep::Key(m.key.clone()));
                        diff(src, &m.value, v, path, out);
                        path.pop();
                    }
                    None => out.push(Found {
                        path: path.clone(),
                        key: m.key.clone(),
                        key_raw: m.key_raw(src).to_string(),
                        raw: m.value.text(src).to_string(),
                        end: m.value.end,
                    }),
                }
            }
        }
        (spans::Kind::Arr(items), Value::Array(values)) => {
            for (i, (n, v)) in items.iter().zip(values).enumerate() {
                path.push(PathStep::Index(i));
                diff(src, n, v, path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

/// The field `f` sits in: its path with the indices dropped, and its key.
fn field_of(f: &Found) -> (Vec<Option<String>>, String) {
    let field = f
        .path
        .iter()
        .map(|p| match p {
            PathStep::Key(k) => Some(k.clone()),
            PathStep::Index(_) => None,
        })
        .collect();
    (field, f.key.clone())
}

/// Which of `probes` (one found key per field, [`field_of`]) the typed
/// parse reads where it sits, though the typed manifest serialized it as
/// absent (a known field the writer skips when unset). Probed by writing
/// the member twice: a derived struct refuses a field it knows written
/// twice and ignores a key it does not. The members are probed together,
/// one parse of the whole manifest for the lot; a refused set is halved
/// until each refusal is pinned to its member. Keys a newer build added
/// are the common case and pass in that one parse, and the fields the
/// typed parse knows are few, so the parses stay few however many keys a
/// file carries.
fn known_below_top(src: &str, probes: &[&Found]) -> BTreeSet<usize> {
    let refuses = |set: &[usize]| {
        let mut at: Vec<usize> = set.to_vec();
        at.sort_by_key(|&i| probes[i].end);
        let mut probe = String::with_capacity(src.len() + 64 * at.len());
        let mut from = 0;
        for &i in &at {
            let f = probes[i];
            probe.push_str(&src[from..f.end]);
            probe.push_str(&format!(",\"{}\":{}", f.key_raw, f.raw));
            from = f.end;
        }
        probe.push_str(&src[from..]);
        serde_json::from_str::<Manifest>(&probe).is_err()
    };
    let mut known = BTreeSet::new();
    let mut work = vec![(0..probes.len()).collect::<Vec<usize>>()];
    while let Some(set) = work.pop() {
        if set.is_empty() || !refuses(&set) {
            continue;
        }
        if set.len() == 1 {
            known.insert(set[0]);
            continue;
        }
        let (a, b) = set.split_at(set.len() / 2);
        work.push(b.to_vec());
        work.push(a.to_vec());
    }
    known
}

/// Reads a container-34 manifest (D2, D7 to D9, D17): the `features`
/// table, opaque guide and annotation entries of claimed kinds, and every
/// key the typed manifest does not define, at any depth. Returns the typed
/// manifest of the rest and the carried data.
///
/// An unknown key on an entry is the entry's (its feature's rule, or
/// `tied` with no claim); a top-level key, or one inside a top-level
/// sub-object such as `camera`, is the document's (`keep`). Unknown keys
/// inside `roots` and `consumed` have no owner that survives a save and are
/// dropped, as every unknown key was before.
pub(crate) fn read_manifest_34(
    src: &str,
    format_version: u32,
) -> Result<(Manifest, CarryLoad), LoadError> {
    let root = spans::parse(src).map_err(malformed)?;
    if !matches!(root.kind, spans::Kind::Obj(_)) {
        return Err(malformed("the manifest is not an object"));
    }
    let (features, claims) = parse_features(src, &root, format_version)?;
    let mut table = CarryTable {
        features,
        ..CarryTable::default()
    };

    // Opaque entries: lifted out whole before the typed parse.
    let mut replace: Vec<(usize, usize, String)> = Vec::new();
    for array in [OpaqueArray::Guides, OpaqueArray::Annotations] {
        let Some(arr) = root.get(array.key()) else {
            continue;
        };
        let mut kept: Vec<&str> = Vec::new();
        let mut lifted = false;
        for item in arr.items() {
            let kind = item.get("kind").and_then(|k| k.string(src));
            let claim = kind
                .filter(|k| !array.baseline_kind(k))
                .and_then(|k| claims.kind.get(&(array, k)));
            let Some((feature, _)) = claim else {
                kept.push(item.text(src));
                continue;
            };
            let sid = item
                .get("sid")
                .and_then(|s| s.text(src).parse::<u64>().ok())
                .ok_or_else(|| malformed(format!("an opaque {} entry has no sid", array.key())))?;
            let raw = item.text(src);
            serde_json::from_str::<serde::de::IgnoredAny>(raw)
                .map_err(|e| malformed(format!("opaque {} entry: {e}", array.key())))?;
            if !table.opaque_sids.insert(sid) {
                return Err(malformed(format!("duplicate sid {sid} on opaque entries")));
            }
            table.push(
                CarryKey::Document,
                OwnerKind::Document,
                CarriedItem {
                    feature: Some(feature.clone()),
                    rule: CarryRule::Keep,
                    data: CarriedData::Entry {
                        array,
                        sid,
                        raw: raw.to_string(),
                    },
                },
            );
            lifted = true;
        }
        if lifted {
            replace.push((arr.start, arr.end, format!("[{}]", kept.join(","))));
        }
    }
    let rest: std::borrow::Cow<'_, str> = if replace.is_empty() {
        std::borrow::Cow::Borrowed(src)
    } else {
        replace.sort_by_key(|r| r.0);
        let mut out = String::with_capacity(src.len());
        let mut at = 0;
        for (s, e, text) in &replace {
            out.push_str(&src[at..*s]);
            out.push_str(text);
            at = *e;
        }
        out.push_str(&src[at..]);
        std::borrow::Cow::Owned(out)
    };

    let manifest: Manifest = serde_json::from_str(&rest).map_err(|e| malformed(e.to_string()))?;
    let rest_root = if replace.is_empty() {
        root
    } else {
        spans::parse(&rest).map_err(malformed)?
    };
    let typed = serde_json::to_value(&manifest).map_err(|e| malformed(e.to_string()))?;
    let mut found = Vec::new();
    diff(&rest, &rest_root, &typed, &mut Vec::new(), &mut found);

    // Below the top level and below an entry's own keys, a key the typed
    // parse reads but serializes as absent (`camera.image_width: null`) is
    // baseline data, not newer data. One probe per field: a file with the
    // same omitted field on every entry probes it once.
    let nested = |f: &Found| match f.path.first() {
        None => false,
        Some(PathStep::Key(a)) if ENTRY_ARRAYS.contains(&a.as_str()) => f.path.len() > 2,
        Some(_) => true,
    };
    let mut fields: BTreeMap<(Vec<Option<String>>, String), usize> = BTreeMap::new();
    let mut probes: Vec<&Found> = Vec::new();
    for f in found.iter().filter(|f| nested(f)) {
        fields.entry(field_of(f)).or_insert_with(|| {
            probes.push(f);
            probes.len() - 1
        });
    }
    let known = known_below_top(&rest, &probes);
    let known_fields: BTreeSet<(Vec<Option<String>>, String)> = fields
        .into_iter()
        .filter(|(_, i)| known.contains(i))
        .map(|(field, _)| field)
        .collect();
    drop(probes);

    let mut seen: BTreeSet<(CarryKey, Vec<PathStep>, String)> = BTreeSet::new();
    for f in found {
        if nested(&f) && known_fields.contains(&field_of(&f)) {
            continue;
        }
        let (key, owner, path, feature, rule) = match f.path.first() {
            None => {
                // A baseline key the typed manifest did not write back (an
                // empty list, a default value) is not carried data.
                if f.key == "features"
                    || f.key == "needs_hew"
                    || manifest_fields().contains(&f.key.as_str())
                {
                    continue;
                }
                let feature = claims.manifest.get(&f.key).map(|c| c.0.clone());
                (
                    CarryKey::Document,
                    OwnerKind::Document,
                    Vec::new(),
                    feature,
                    CarryRule::Keep,
                )
            }
            Some(PathStep::Key(array)) if ENTRY_ARRAYS.contains(&array.as_str()) => {
                let Some(PathStep::Index(i)) = f.path.get(1) else {
                    continue;
                };
                let owner = OwnerKind::of_array(array).expect("an entry array");
                let Some(sid) = rest_root
                    .get(array)
                    .and_then(|a| a.items().get(*i))
                    .and_then(|e| e.get("sid"))
                    .and_then(|s| s.text(&rest).parse::<u64>().ok())
                else {
                    continue;
                };
                let sub = f.path[2..].to_vec();
                if sub.is_empty() && entry_fields(array).contains(&f.key.as_str()) {
                    continue;
                }
                let (feature, declared) = match claims.entry.get(&(array.clone(), f.key.clone())) {
                    Some((name, rule)) if sub.is_empty() => (Some(name.clone()), *rule),
                    _ => (None, CarryRule::Tied),
                };
                (
                    CarryKey::Sid(sid),
                    owner,
                    sub,
                    feature,
                    owner.apply(declared),
                )
            }
            Some(PathStep::Key(top)) if top == "roots" || top == "consumed" => continue,
            Some(_) => (
                CarryKey::Document,
                OwnerKind::Document,
                f.path.clone(),
                None,
                CarryRule::Keep,
            ),
        };
        if !seen.insert((key, path.clone(), f.key.clone())) {
            return Err(malformed(format!("key '{}' appears twice", f.key)));
        }
        table.push(
            key,
            owner,
            CarriedItem {
                feature,
                rule,
                data: CarriedData::Key {
                    path,
                    key: f.key,
                    key_raw: f.key_raw,
                    raw: f.raw,
                },
            },
        );
    }
    Ok((manifest, CarryLoad { table, claims }))
}

// ═══════════════════════════════════════════════════════════ fingerprints

#[cfg(feature = "format-probe")]
thread_local! {
    static COST: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// Counts what carrying costs on this thread: manifest builds taken for
/// fingerprints, and texture images hashed (format-probe builds only).
#[cfg_attr(not(feature = "format-probe"), allow(unused_variables))]
fn note_cost(builds: u64, images: u64) {
    #[cfg(feature = "format-probe")]
    COST.with(|c| {
        let (b, i) = c.get();
        c.set((b + builds, i + images));
    });
}

/// `(manifest builds for fingerprints, texture images hashed)` on this
/// thread so far: what the specs hold the cost of `newer_data` and of a
/// fingerprint to (D13, D21). Test-only, under `format-probe`.
#[cfg(feature = "format-probe")]
#[doc(hidden)]
pub fn carry_cost_counts() -> (u64, u64) {
    COST.with(std::cell::Cell::get)
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a 64, continued from `hash`.
fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// The fingerprints (D13) of the owners `wanted`, from a document's built
/// manifest: FNV-1a 64 over each entry as this build writes it, with every
/// dense id replaced by the `sid` it refers to and name, tags, hidden
/// state, `locked`, the `hew.library` attribute namespace (the Library
/// stamp, written outside the undo history, so the stamp never costs an
/// owner its data and never keeps an undo from restoring it; an edit a
/// Save to Library makes, such as turning a linked set into a component,
/// still counts) and carried data left out. An object's also covers its
/// buffer encoded at version 11 with no blocks, its materials given as
/// their rank among the sorted sids of the materials it uses, plus that
/// sorted list. Texture and PBR map paths (which hold a dense index) are
/// replaced by a hash of the image bytes. Owners not in the built
/// manifest (deleted) have none.
pub(crate) fn fingerprints(
    data: &DocSaveData,
    built: &BuiltDocument,
    wanted: &BTreeSet<u64>,
) -> BTreeMap<u64, u64> {
    let m = &built.manifest;
    let sids =
        |v: Vec<Option<u64>>| -> Vec<u64> { v.into_iter().map(|s| s.unwrap_or(0)).collect() };
    let mats = sids(m.materials.iter().map(|d| d.sid).collect());
    let objs = sids(m.objects.iter().map(|d| d.sid).collect());
    let grps = sids(m.groups.iter().map(|d| d.sid).collect());
    let comps = sids(m.components.iter().map(|d| d.sid).collect());
    let insts = sids(m.instances.iter().map(|d| d.sid).collect());
    // A texture's image is hashed only when a material that uses it is
    // fingerprinted, once per call.
    let images: BTreeMap<&str, &[u8]> = built
        .texture_entries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let hashed: std::cell::RefCell<BTreeMap<String, u64>> = Default::default();
    let image_hash = |path: &str| -> u64 {
        if let Some(&h) = hashed.borrow().get(path) {
            return h;
        }
        let h = images.get(path).map_or(0, |b| {
            note_cost(0, 1);
            fnv(FNV_OFFSET, b)
        });
        hashed.borrow_mut().insert(path.to_string(), h);
        h
    };

    let swap = |v: &mut Value, key: &str, table: &[u64]| {
        if let Some(x) = v.get_mut(key) {
            *x = x
                .as_u64()
                .and_then(|i| table.get(usize::try_from(i).ok()?))
                .map_or(Value::Null, |s| Value::from(*s));
        }
    };
    let swap_node = |v: &mut Value| {
        let table: &[u64] = match v.get("kind").and_then(Value::as_str) {
            Some("object") => &objs,
            Some("group") => &grps,
            Some("instance") => &insts,
            _ => &[],
        };
        swap(v, "id", table);
    };
    fn strip(v: &mut Value) {
        if let Some(o) = v.as_object_mut() {
            for k in ["id", "name", "tags", "hidden", "locked"] {
                o.remove(k);
            }
            // The Library stamp is written outside the history; an entry
            // whose only attributes were the stamp hashes as one with no
            // `attrs` key at all.
            if let Some(Value::Object(attrs)) = o.get_mut("attrs") {
                attrs.remove(LIBRARY_ATTR_NS);
                if attrs.is_empty() {
                    o.remove("attrs");
                }
            }
        }
    }
    // Only the texture and PBR map paths are swapped: an `asset` key inside
    // the attribute dictionaries is user data and is hashed as written.
    fn assets(v: &mut Value, image_hash: &dyn Fn(&str) -> u64) {
        let swap_asset = |m: Option<&mut Value>| {
            if let Some(x) = m.and_then(|m| m.get_mut("asset"))
                && let Some(p) = x.as_str()
            {
                *x = Value::from(image_hash(p));
            }
        };
        swap_asset(v.get_mut("texture"));
        if let Some(pbr) = v.get_mut("pbr") {
            for slot in [
                "metallic_map",
                "roughness_map",
                "normal_map",
                "occlusion_map",
            ] {
                swap_asset(pbr.get_mut(slot));
            }
        }
    }
    let hash = |tag: &str, v: &Value| -> u64 {
        let h = fnv(FNV_OFFSET, tag.as_bytes());
        fnv(
            h,
            &serde_json::to_vec(v).expect("a manifest entry serializes"),
        )
    };

    let mut out = BTreeMap::new();
    let mut each = |tag: &str, sid: Option<u64>, v: Value, f: &dyn Fn(&mut Value)| {
        let Some(sid) = sid.filter(|s| wanted.contains(s)) else {
            return;
        };
        let mut v = v;
        f(&mut v);
        strip(&mut v);
        out.insert(sid, hash(tag, &v));
    };
    fn val<T: serde::Serialize>(x: &T) -> Value {
        serde_json::to_value(x).expect("a manifest entry serializes")
    }

    for d in &m.materials {
        each("material", d.sid, val(d), &|v| assets(v, &image_hash));
    }
    for d in &m.groups {
        each("group", d.sid, val(d), &|v| {
            if let Some(ms) = v.get_mut("members").and_then(Value::as_array_mut) {
                ms.iter_mut().for_each(swap_node);
            }
            swap(v, "owner", &comps);
        });
    }
    for d in &m.components {
        each("component", d.sid, val(d), &|v| {
            if let Some(ms) = v.get_mut("members").and_then(Value::as_array_mut) {
                ms.iter_mut().for_each(swap_node);
            }
        });
    }
    for d in &m.instances {
        each("instance", d.sid, val(d), &|v| {
            swap(v, "def", &comps);
            swap(v, "owner", &comps);
            swap(v, "material", &mats);
        });
    }
    for d in &m.sketches {
        each("sketch", d.sid, val(d), &|v| {
            swap(v, "owner", &comps);
            swap(v, "owner_object", &objs);
            swap(v, "owner_group", &grps);
        });
    }
    for d in &m.guides {
        each("guide", d.sid, val(d), &|_| {});
    }
    for d in &m.annotations {
        each("annotation", d.sid, val(d), &|v| {
            for end in ["a", "b"] {
                if let Some(node) = v.get_mut(end).and_then(|a| a.get_mut("node")) {
                    swap_node(node);
                }
            }
        });
    }

    // Objects: the entry plus the buffer.
    let world = data.world_objects.len();
    let material_sid = |mid: MaterialId| {
        data.sids
            .get(&EntityRef::Material(mid))
            .copied()
            .unwrap_or(0)
    };
    for (i, d) in m.objects.iter().enumerate() {
        let Some(sid) = d.sid.filter(|s| wanted.contains(s)) else {
            continue;
        };
        let obj: &Object = if i < world {
            &data.world_objects[i].1
        } else {
            &data.def_objects[i - world].1
        };
        let mut v = val(d);
        swap(&mut v, "base_material", &mats);
        if let Some(blends) = v.get_mut("blends").and_then(Value::as_array_mut) {
            for b in blends {
                if let Some(faces) = b.get_mut("consumed").and_then(Value::as_array_mut) {
                    for f in faces {
                        swap(f, "material", &mats);
                        swap(f, "back_material", &mats);
                    }
                }
            }
        }
        if let Some(o) = v.as_object_mut() {
            o.remove("geometry");
        }
        strip(&mut v);
        let used = std::cell::RefCell::new(BTreeSet::new());
        obj.encode_version(
            &|mid: MaterialId| {
                used.borrow_mut().insert(material_sid(mid));
                0
            },
            GEOMETRY_FORMAT_VERSION,
        );
        let used: Vec<u64> = used.into_inner().into_iter().collect();
        let buffer = obj.encode_version(
            &|mid: MaterialId| {
                used.binary_search(&material_sid(mid))
                    .map_or(u32::MAX - 1, |r| r as u32)
            },
            GEOMETRY_FORMAT_VERSION,
        );
        let mut h = hash("object", &v);
        h = fnv(h, &[0xff]);
        h = fnv(h, &buffer);
        for s in &used {
            h = fnv(h, &s.to_le_bytes());
        }
        out.insert(sid, h);
    }
    out
}

/// The live owners of a built manifest: every `sid` it writes.
fn live_sids(m: &Manifest) -> BTreeSet<u64> {
    let mut s = BTreeSet::new();
    s.extend(m.materials.iter().filter_map(|d| d.sid));
    s.extend(m.objects.iter().filter_map(|d| d.sid));
    s.extend(m.groups.iter().filter_map(|d| d.sid));
    s.extend(m.components.iter().filter_map(|d| d.sid));
    s.extend(m.instances.iter().filter_map(|d| d.sid));
    s.extend(m.sketches.iter().filter_map(|d| d.sid));
    s.extend(m.guides.iter().filter_map(|d| d.sid));
    s.extend(m.tags.iter().filter_map(|d| d.sid));
    s.extend(m.annotations.iter().filter_map(|d| d.sid));
    s.extend(m.scenes.iter().map(|d| d.sid));
    s
}

// ═══════════════════════════════════════════════════════════ writing

/// Which items of `table` a save of the built document writes (D15): an
/// owner's items while it is live, `tied` ones only while its fingerprint
/// equals the one taken at load. Returns them with their owner key.
fn emitted<'t>(
    table: &'t CarryTable,
    data: &DocSaveData,
    built: &BuiltDocument,
) -> Vec<(CarryKey, &'t CarriedItem)> {
    let live = live_sids(&built.manifest);
    let wanted: BTreeSet<u64> = table
        .rows
        .iter()
        .filter_map(|(k, r)| match k {
            CarryKey::Sid(s) if r.has_tied() && live.contains(s) => Some(*s),
            _ => None,
        })
        .collect();
    let now = if wanted.is_empty() {
        BTreeMap::new()
    } else {
        fingerprints(data, built, &wanted)
    };
    let mut out = Vec::new();
    for (key, row) in &table.rows {
        let tied_ok = match key {
            CarryKey::Document => true,
            CarryKey::Sid(s) => {
                if !live.contains(s) {
                    continue;
                }
                row.load_fingerprint.is_some() && now.get(s) == row.load_fingerprint.as_ref()
            }
        };
        for item in &row.items {
            if item.rule != CarryRule::Tied || tied_ok {
                out.push((*key, item));
            }
        }
    }
    out
}

/// Writes the built document with whatever carried data a save emits now
/// (D3, D15): with none, exactly the baseline writer's bytes; with some,
/// container 34 with `needs_hew`, the `features` table, the carried keys
/// and entries spliced into the manifest text, version-12 buffers for the
/// objects with blocks, and the claimed zip entries after the baseline
/// ones in path order.
pub(crate) fn write_document(
    table: &CarryTable,
    data: &DocSaveData,
    built: BuiltDocument,
) -> Vec<u8> {
    let baseline =
        serde_json::to_vec_pretty(&built.manifest).expect("manifest serialization must not fail");
    let mut items = emitted(table, data, &built);
    if !items.is_empty() {
        // The container follows what the splice will actually write (D3):
        // an item whose target is gone from this output (a key under axes
        // reset to identity, so the writer omits `axes`) or whose key the
        // writer now emits itself takes nothing, and does not count.
        let src = std::str::from_utf8(&baseline).expect("serde_json writes UTF-8");
        let root = spans::parse(src).expect("this build's own manifest parses");
        let mut landing = Landing {
            src,
            root: &root,
            table,
            manifest: &built.manifest,
            entries: BTreeMap::new(),
            object_sids: None,
        };
        items.retain(|(key, item)| landing.lands(*key, item));
    }
    // The sides and picks this build writes from its own records; a
    // carried `blend_sides` or `blend_picks` on the same object (a
    // leftover) gives way to them.
    let own = own_blend_keys(data, &built.manifest, blend_sides_text);
    let own_picks = own_blend_keys(data, &built.manifest, blend_picks_text);
    if !own.is_empty() || !own_picks.is_empty() {
        items.retain(|(key, item)| match (key, &item.data) {
            (CarryKey::Sid(s), CarriedData::Key { path, key: k, .. }) if path.is_empty() => {
                !(k == BLEND_SIDES_KEY && own.iter().any(|(o, _)| o == s)
                    || k == BLEND_PICKS_KEY && own_picks.iter().any(|(o, _)| o == s))
            }
            _ => true,
        });
    }
    // The axes this build writes from its Objects; a carried `texture_axes`
    // (a leftover) on the same object gives way to them.
    let own_axes = own_texture_axes(data, &built.manifest);
    if !own_axes.is_empty() {
        items.retain(|(key, item)| match (key, &item.data) {
            (CarryKey::Sid(s), CarriedData::Key { path, key: k, .. }) => {
                !(path.is_empty() && k == TEXTURE_AXES_KEY && own_axes.iter().any(|(o, _)| o == s))
            }
            _ => true,
        });
    }
    if items.is_empty() && own.is_empty() && own_picks.is_empty() && own_axes.is_empty() {
        return serialize::write_container(
            &baseline,
            &built.geometry_buffers,
            &built.texture_entries,
            &[],
        );
    }
    let BuiltDocument {
        mut manifest,
        mut geometry_buffers,
        texture_entries,
    } = built;
    manifest.format_version = MANIFEST_MAX_READ;

    // Blocks: re-encode the buffers of the objects that keep any.
    let mut blocks: BTreeMap<u64, Vec<GeometryBlock>> = BTreeMap::new();
    let mut zips: Vec<(String, Vec<u8>)> = Vec::new();
    let mut top: Vec<Member> = Vec::new();
    let mut nested_doc: Vec<(Vec<PathStep>, Member)> = Vec::new();
    let mut entry_keys: Vec<(&'static str, u64, Vec<PathStep>, Member)> = Vec::new();
    let mut opaque: BTreeMap<OpaqueArray, Vec<(u64, String)>> = BTreeMap::new();
    let mut features: BTreeSet<&str> = BTreeSet::new();
    for (key, item) in &items {
        if let Some(f) = item.feature.as_deref() {
            features.insert(f);
        }
        match (&item.data, key) {
            (CarriedData::Block(b), CarryKey::Sid(s)) => {
                blocks.entry(*s).or_default().push(b.clone())
            }
            (CarriedData::Block(_), CarryKey::Document) => {}
            (CarriedData::Zip { path, bytes }, _) => zips.push((path.clone(), bytes.clone())),
            (CarriedData::Entry { array, sid, raw }, _) => {
                opaque.entry(*array).or_default().push((*sid, raw.clone()));
            }
            (
                CarriedData::Key {
                    path,
                    key: k,
                    key_raw,
                    raw,
                },
                owner,
            ) => {
                let member = Member {
                    key: k.clone(),
                    key_raw: key_raw.clone(),
                    raw: raw.clone(),
                };
                match owner {
                    CarryKey::Document if path.is_empty() => top.push(member),
                    CarryKey::Document => nested_doc.push((path.clone(), member)),
                    CarryKey::Sid(s) => {
                        let Some(array) = table.rows.get(owner).and_then(|r| r.owner.array())
                        else {
                            continue;
                        };
                        entry_keys.push((array, *s, path.clone(), member));
                    }
                }
            }
        }
    }
    if !blocks.is_empty() {
        let material_dense: BTreeMap<MaterialId, u32> = data
            .materials
            .iter()
            .enumerate()
            .map(|(i, (mid, _))| (*mid, i as u32))
            .collect();
        let dense = |mid: MaterialId| material_dense[&mid];
        let world = data.world_objects.len();
        for (i, d) in manifest.objects.iter().enumerate() {
            let Some(list) = d.sid.and_then(|s| blocks.get_mut(&s)) else {
                continue;
            };
            list.sort_by_key(|b| b.tag);
            let obj: &Object = if i < world {
                &data.world_objects[i].1
            } else {
                &data.def_objects[i - world].1
            };
            geometry_buffers[i] = obj.encode_with_blocks(&dense, GEOMETRY_FORMAT_VERSION, list);
        }
    }

    for (def, key, list) in [
        (&BLEND_SIDES, BLEND_SIDES_KEY, own),
        (&BLEND_PICKS, BLEND_PICKS_KEY, own_picks),
    ] {
        if !list.is_empty() {
            features.insert(def.name);
        }
        for (sid, raw) in list {
            entry_keys.push((
                "objects",
                sid,
                Vec::new(),
                Member {
                    key: key.to_string(),
                    key_raw: key.to_string(),
                    raw,
                },
            ));
        }
    }

    if !own_axes.is_empty() {
        features.insert(TEXTURE_AXES.name);
    }
    for (sid, raw) in own_axes {
        entry_keys.push((
            "objects",
            sid,
            Vec::new(),
            Member {
                key: TEXTURE_AXES_KEY.to_string(),
                key_raw: TEXTURE_AXES_KEY.to_string(),
                raw,
            },
        ));
    }

    // Top-level post-baseline keys: the carried ones, `features` and
    // `needs_hew`, in ascending key order (D12).
    if !features.is_empty() {
        let mut text = String::from("{");
        for (i, name) in features.iter().enumerate() {
            if i > 0 {
                text.push(',');
            }
            // A declaration read from the file goes back as it was; one
            // this build writes for the first time is its registry entry.
            let decl = match table.features.get(*name) {
                Some(d) => d.raw.clone(),
                None => known_feature(name).map(declaration).unwrap_or_default(),
            };
            text.push_str(&serde_json::to_string(name).expect("a name serializes"));
            text.push(':');
            text.push_str(&decl);
        }
        text.push('}');
        top.push(Member {
            key: "features".to_string(),
            key_raw: "features".to_string(),
            raw: text,
        });
    }
    top.push(Member {
        key: "needs_hew".to_string(),
        key_raw: "needs_hew".to_string(),
        raw: format!("\"{NEEDS_HEW_CONTAINER_34}\""),
    });

    let json = String::from_utf8(
        serde_json::to_vec_pretty(&manifest).expect("manifest serialization must not fail"),
    )
    .expect("serde_json writes UTF-8");
    let json = splice(&json, &top, &nested_doc, &entry_keys, &opaque);

    zips.sort_by(|a, b| a.0.cmp(&b.0));
    serialize::write_container(json.as_bytes(), &geometry_buffers, &texture_entries, &zips)
}

/// What [`Landing::lands`] asks of one save's baseline output `src`
/// (parsed as `root`), with each lookup built once on first use, so a save
/// of many carried items finds each owner without a scan of its array.
struct Landing<'a> {
    src: &'a str,
    root: &'a spans::Node,
    table: &'a CarryTable,
    manifest: &'a Manifest,
    /// Per entry array, its entries by sid (the first one of a sid).
    entries: BTreeMap<&'static str, BTreeMap<u64, &'a spans::Node>>,
    /// The sids of the objects the output writes.
    object_sids: Option<BTreeSet<u64>>,
}

impl<'a> Landing<'a> {
    /// Whether a save writes `item` (owned by `key`) into the baseline
    /// output: a key only where its target object is in the output and
    /// does not already hold that key, as [`splice`] does; a block only on
    /// an object the output writes. Opaque entries and zip entries always
    /// land.
    fn lands(&mut self, key: CarryKey, item: &CarriedItem) -> bool {
        let open = |target: Option<&spans::Node>, k: &str| {
            target.is_some_and(|t| match &t.kind {
                spans::Kind::Obj(members) => !members.iter().any(|m| m.key == k),
                _ => false,
            })
        };
        match (&item.data, key) {
            (CarriedData::Entry { .. } | CarriedData::Zip { .. }, _) => true,
            (CarriedData::Block(_), CarryKey::Document) => false,
            (CarriedData::Block(_), CarryKey::Sid(s)) => {
                let manifest = self.manifest;
                self.object_sids
                    .get_or_insert_with(|| manifest.objects.iter().filter_map(|d| d.sid).collect())
                    .contains(&s)
            }
            (CarriedData::Key { path, key: k, .. }, CarryKey::Document) => {
                open(resolve_path(self.root, path), k)
            }
            (CarriedData::Key { path, key: k, .. }, CarryKey::Sid(s)) => {
                let Some(array) = self.table.rows.get(&key).and_then(|r| r.owner.array()) else {
                    return false;
                };
                let (src, root) = (self.src, self.root);
                let by_sid = self.entries.entry(array).or_insert_with(|| {
                    let mut by_sid = BTreeMap::new();
                    for e in root.get(array).map(spans::Node::items).unwrap_or_default() {
                        if let Some(sid) =
                            e.get("sid").and_then(|n| n.text(src).parse::<u64>().ok())
                        {
                            by_sid.entry(sid).or_insert(e);
                        }
                    }
                    by_sid
                });
                open(by_sid.get(&s).and_then(|e| resolve_path(e, path)), k)
            }
        }
    }
}

/// The node `path` names below `node`, if the output holds it.
fn resolve_path<'n>(mut node: &'n spans::Node, path: &[PathStep]) -> Option<&'n spans::Node> {
    for step in path {
        node = match step {
            PathStep::Key(k) => node.get(k)?,
            PathStep::Index(i) => node.items().get(*i)?,
        };
    }
    Some(node)
}

/// A carried member to splice into an object.
struct Member {
    key: String,
    key_raw: String,
    raw: String,
}

/// The indentation of the line holding byte `pos`.
fn indent_at(src: &str, pos: usize) -> &str {
    let line = src[..pos].rfind('\n').map_or(0, |i| i + 1);
    let n = src[line..].bytes().take_while(|b| *b == b' ').count();
    &src[line..line + n]
}

/// Splices carried members and opaque entries into pretty manifest text
/// written by this build. Each target object gets its members after its
/// own, in ascending key order, at its members' indentation; a member whose
/// key the object already has (a baseline key the writer emitted) is
/// skipped, so a key can never appear twice. A target that no longer
/// exists in the output takes nothing.
fn splice(
    src: &str,
    top: &[Member],
    nested_doc: &[(Vec<PathStep>, Member)],
    entry_keys: &[(&'static str, u64, Vec<PathStep>, Member)],
    opaque: &BTreeMap<OpaqueArray, Vec<(u64, String)>>,
) -> String {
    let root = spans::parse(src).expect("this build's own manifest parses");
    // (start, end, order, text): an insertion has start == end.
    let mut edits: Vec<(usize, usize, u8, String)> = Vec::new();

    let resolve = resolve_path;
    fn append(
        src: &str,
        obj: &spans::Node,
        members: Vec<&Member>,
        order: u8,
        edits: &mut Vec<(usize, usize, u8, String)>,
    ) {
        let spans::Kind::Obj(existing) = &obj.kind else {
            return;
        };
        let mut members: Vec<&Member> = members
            .into_iter()
            .filter(|m| !existing.iter().any(|e| e.key == m.key))
            .collect();
        if members.is_empty() {
            return;
        }
        members.sort_by(|a, b| a.key.cmp(&b.key));
        members.dedup_by(|a, b| a.key == b.key);
        if let Some(first) = existing.first() {
            let indent = indent_at(src, first.key_start);
            let mut text = String::new();
            for m in members {
                text.push_str(&format!(",\n{indent}\"{}\": {}", m.key_raw, m.raw));
            }
            let at = existing.last().expect("non-empty").value.end;
            edits.push((at, at, order, text));
        } else {
            let base = indent_at(src, obj.start);
            let body: Vec<String> = members
                .iter()
                .map(|m| format!("{base}  \"{}\": {}", m.key_raw, m.raw))
                .collect();
            edits.push((
                obj.start,
                obj.end,
                order,
                format!("{{\n{}\n{base}}}", body.join(",\n")),
            ));
        }
    }

    // Keys on entries, grouped by target object.
    let mut by_sid: BTreeMap<(&str, u64), &spans::Node> = BTreeMap::new();
    for array in ENTRY_ARRAYS {
        if let Some(a) = root.get(array) {
            for e in a.items() {
                if let Some(s) = e.get("sid").and_then(|s| s.text(src).parse::<u64>().ok()) {
                    by_sid.insert((array, s), e);
                }
            }
        }
    }
    let mut groups: BTreeMap<(usize, usize), (&spans::Node, Vec<&Member>)> = BTreeMap::new();
    for (array, sid, path, m) in entry_keys {
        if let Some(target) = by_sid.get(&(*array, *sid)).and_then(|e| resolve(e, path)) {
            groups
                .entry((target.start, target.end))
                .or_insert((target, Vec::new()))
                .1
                .push(m);
        }
    }
    for (path, m) in nested_doc {
        if let Some(target) = resolve(&root, path) {
            groups
                .entry((target.start, target.end))
                .or_insert((target, Vec::new()))
                .1
                .push(m);
        }
    }
    for (_, (target, members)) in groups {
        append(src, target, members, 0, &mut edits);
    }

    // Opaque entries: after the baseline entries of their array, by sid.
    let fields = manifest_fields();
    for (array, entries) in opaque {
        let mut entries = entries.clone();
        entries.sort_by_key(|e| e.0);
        match root.get(array.key()) {
            Some(arr) if !arr.items().is_empty() => {
                let last = arr.items().last().expect("non-empty");
                let indent = indent_at(src, last.start);
                let text: String = entries
                    .iter()
                    .map(|(_, raw)| format!(",\n{indent}{raw}"))
                    .collect();
                edits.push((last.end, last.end, 1, text));
            }
            Some(arr) => {
                let base = indent_at(src, arr.start);
                let body: Vec<String> = entries
                    .iter()
                    .map(|(_, r)| format!("{base}  {r}"))
                    .collect();
                edits.push((
                    arr.start,
                    arr.end,
                    1,
                    format!("[\n{}\n{base}]", body.join(",\n")),
                ));
            }
            None => {
                let body: Vec<String> = entries.iter().map(|(_, r)| format!("    {r}")).collect();
                let member = format!("\"{}\": [\n{}\n  ]", array.key(), body.join(",\n"));
                let next = fields
                    .iter()
                    .skip_while(|k| **k != array.key())
                    .skip(1)
                    .find_map(|k| root.member(k));
                match next {
                    Some(m) => edits.push((m.key_start, m.key_start, 1, format!("{member},\n  "))),
                    None => {
                        let at = root.members().last().map_or(root.end - 1, |m| m.value.end);
                        edits.push((at, at, 1, format!(",\n  {member}")));
                    }
                }
            }
        }
    }

    // Top-level post-baseline keys last, after everything at the root.
    append(src, &root, top.iter().collect(), 2, &mut edits);

    edits.sort_by_key(|e| (e.0, e.2));
    let mut out = String::with_capacity(src.len() + edits.iter().map(|e| e.3.len()).sum::<usize>());
    let mut at = 0;
    for (s, e, _, text) in edits {
        out.push_str(&src[at..s]);
        out.push_str(&text);
        at = e;
    }
    out.push_str(&src[at..]);
    out
}

// ═══════════════════════════════════════════════════════════ the document

impl Document {
    /// The carried data from a newer build (D14). Empty for a document
    /// that was not loaded from a container-34 file.
    pub fn carry(&self) -> &CarryTable {
        &self.carry
    }

    /// The carried data, for the leftover cleanup.
    pub(crate) fn carry_mut(&mut self) -> &mut CarryTable {
        Arc::make_mut(&mut self.carry)
    }

    /// The document as a save builds it, without a document id: what
    /// fingerprints are taken from.
    fn carry_build(&self) -> (DocSaveData, BuiltDocument) {
        note_cost(1, 0);
        let data = self.save_data(
            env!("CARGO_PKG_VERSION"),
            MANIFEST_FORMAT_VERSION,
            GEOMETRY_FORMAT_VERSION,
            false,
        );
        let built = serialize::build_document(&data);
        (data, built)
    }

    /// The fingerprints (D13) of the owners `sids` as the document stands
    /// now, by sid. An owner that is not live (deleted, or no such sid)
    /// has none. One call builds the whole manifest once, so ask for every
    /// owner needed at once.
    pub fn carry_fingerprints_now(&self, sids: &BTreeSet<u64>) -> BTreeMap<u64, u64> {
        if sids.is_empty() {
            return BTreeMap::new();
        }
        let (data, built) = self.carry_build();
        fingerprints(&data, &built, sids)
    }

    /// [`Document::carry_fingerprints_now`] for one owner.
    pub fn carry_fingerprint_now(&self, sid: u64) -> Option<u64> {
        self.carry_fingerprints_now(&BTreeSet::from([sid]))
            .get(&sid)
            .copied()
    }

    /// Takes the load fingerprint of every row with `tied` data, the only
    /// rows a fingerprint decides for (D15), and seeds `touched`'s memo
    /// with them, so the first query after load builds nothing unless an
    /// edit since names a `tied` owner (D21). A file with no `tied` data
    /// builds nothing here. Called once, at the end of [`Document::load`].
    pub(crate) fn take_load_fingerprints(&mut self) {
        let wanted: BTreeSet<u64> = self
            .carry
            .rows
            .iter()
            .filter_map(|(k, r)| match k {
                CarryKey::Sid(s) if r.owner.fingerprinted() && r.has_tied() => Some(*s),
                _ => None,
            })
            .collect();
        let now = self.carry_fingerprints_now(&wanted);
        let table = self.carry_mut();
        for (key, row) in table.rows.iter_mut() {
            if let CarryKey::Sid(s) = key {
                row.load_fingerprint = now.get(s).copied();
            }
        }
        let (epoch, newest_named) = self.ring_cursor_now();
        *self.touched_memo.lock() = Some(TouchedEntry {
            epoch,
            newest_named,
            now: wanted.iter().map(|&s| (s, now.get(&s).copied())).collect(),
        });
    }

    /// The save bytes with carried data (D15, D16) and the blend sides and
    /// picks this build writes: the baseline writer's output when there is
    /// none of these, else the container D3 picks.
    pub(crate) fn save_carrying(
        &self,
        app_version: &'static str,
        include_document_id: bool,
    ) -> Vec<u8> {
        let data = self.save_data(
            app_version,
            MANIFEST_FORMAT_VERSION,
            GEOMETRY_FORMAT_VERSION,
            include_document_id,
        );
        if self.carry.is_empty() && !writes_blend_keys(&data) && texture_axes_rows(&data).is_empty()
        {
            return serialize::encode_document(data);
        }
        let built = serialize::build_document(&data);
        write_document(&self.carry, &data, built)
    }

    /// [`Document::load`] that also returns the report (D22).
    pub fn load_with_report(bytes: &[u8]) -> Result<(Document, NewerData), LoadError> {
        let doc = Document::load(bytes)?;
        let report = doc.newer_data();
        Ok((doc, report))
    }

    /// The same facts as the load report, now (D21, D22): each carried
    /// feature this build does not know, grouped by name and applied rule
    /// with its owner count (unclaimed data has no name), and `touched`,
    /// the owners whose `tied` data a save now would not write; and the
    /// leftovers (D27).
    pub fn newer_data(&self) -> NewerData {
        let table = &self.carry;
        if table.is_empty() {
            return NewerData::default();
        }
        let mut groups: BTreeMap<(Option<&str>, CarryRule), BTreeSet<CarryKey>> = BTreeMap::new();
        for (key, row) in &table.rows {
            for item in &row.items {
                let decl = item.feature.as_deref().and_then(|f| table.features.get(f));
                if decl.is_some_and(|d| d.known) {
                    continue;
                }
                groups
                    .entry((item.feature.as_deref(), item.rule))
                    .or_default()
                    .insert(*key);
            }
        }
        let readonly_owners = groups
            .iter()
            .filter(|((_, rule), _)| *rule == CarryRule::Readonly)
            .flat_map(|(_, owners)| owners.iter())
            .collect::<BTreeSet<_>>()
            .len() as u32;
        let features = groups
            .into_iter()
            .map(|((name, rule), owners)| {
                let decl = name.and_then(|n| table.features.get(n));
                NewerFeature {
                    name: name.map(str::to_string),
                    since: decl.map(|d| d.since.clone()),
                    rule,
                    approx: decl.is_some_and(|d| d.approx),
                    owners: owners.len() as u32,
                }
            })
            .collect();

        NewerData {
            features,
            leftovers: self.leftovers_now(),
            touched: self.carry_touched(),
            readonly_owners,
        }
    }

    /// The owners with `tied` data, by sid.
    fn tied_owners(&self) -> BTreeSet<u64> {
        self.carry
            .rows
            .iter()
            .filter_map(|(k, r)| match k {
                CarryKey::Sid(s) if r.has_tied() => Some(*s),
                _ => None,
            })
            .collect()
    }

    /// How many of `tied` a save would not write `tied` data for, given
    /// each one's fingerprint now (`None` for an owner that is not live).
    fn count_touched(&self, tied: &BTreeSet<u64>, now: impl Fn(u64) -> Option<u64>) -> u32 {
        tied.iter()
            .filter(|&&s| {
                let row = &self.carry.rows[&CarryKey::Sid(s)];
                row.load_fingerprint.is_none() || now(s) != row.load_fingerprint
            })
            .count() as u32
    }

    /// `touched` (D21), re-fingerprinting every `tied` owner: the answer
    /// [`Document::newer_data`] narrows with the change ring, and its
    /// fallback. Public for the specs that hold the two equal.
    ///
    /// While an editing session is open the answer is taken on
    /// [`Document::session_closed`], the view every save to disk writes: a
    /// session surfaces a definition's members and hides the placement it
    /// entered, which moves fingerprints a save would not see, so the live
    /// document would count owners whose data the save keeps.
    #[doc(hidden)]
    pub fn carry_touched_full(&self) -> u32 {
        let tied = self.tied_owners();
        if tied.is_empty() {
            return 0;
        }
        if let std::borrow::Cow::Owned(closed) = self.session_closed() {
            return closed.carry_touched_full();
        }
        let now = self.carry_fingerprints_now(&tied);
        self.count_touched(&tied, |s| now.get(&s).copied())
    }

    /// `touched` (D21): the owners whose `tied` data a save now would not
    /// write, live or deleted. Every fingerprint costs a build of the whole
    /// manifest, so the answer is kept between queries with a cursor into
    /// the change ring, and only the owners the records since the cursor
    /// name are fingerprinted again. The newest record read is read again
    /// next time, since two paths rewrite a record after its commit. A
    /// record marked `full`, an entry into or out of an editing session, a
    /// ring that no longer reaches the cursor, or a document that is not
    /// the one the memo was taken on (a clone, a snapshot put back)
    /// re-fingerprints every `tied` owner ([`Document::carry_touched_full`]).
    ///
    /// While an editing session is open the memo is left alone and the
    /// answer is [`Document::carry_touched_full`] on the closed view; the
    /// session's close is a record that names everything, so the memo is
    /// taken whole again after it.
    fn carry_touched(&self) -> u32 {
        let tied = self.tied_owners();
        if tied.is_empty() {
            return 0;
        }
        if let std::borrow::Cow::Owned(closed) = self.session_closed() {
            return closed.carry_touched_full();
        }
        let mut memo = self.touched_memo.lock();
        let narrowed = memo
            .take()
            .filter(|e| tied.iter().all(|s| e.now.contains_key(s)))
            .and_then(|mut e| {
                let (dirty, cursor) = self.ring_named_since(&e)?;
                let ask: BTreeSet<u64> = dirty.intersection(&tied).copied().collect();
                if !ask.is_empty() {
                    let fresh = self.carry_fingerprints_now(&ask);
                    for s in ask {
                        e.now.insert(s, fresh.get(&s).copied());
                    }
                }
                (e.epoch, e.newest_named) = cursor;
                Some(e)
            });
        let entry = match narrowed {
            Some(e) => e,
            None => {
                let fresh = self.carry_fingerprints_now(&tied);
                let (epoch, newest_named) = self.ring_cursor_now();
                TouchedEntry {
                    epoch,
                    newest_named,
                    now: tied.iter().map(|&s| (s, fresh.get(&s).copied())).collect(),
                }
            }
        };
        let touched = self.count_touched(&tied, |s| entry.now.get(&s).copied().flatten());
        *memo = Some(entry);
        touched
    }

    /// The sids `record` names: added, removed and modified entities and
    /// the entities whose attributes it wrote. `None` when it names
    /// everything (`full`) or opens or closes an editing session.
    fn record_named(&self, record: &crate::changes::ChangeRecord) -> Option<BTreeSet<u64>> {
        let c = &record.changes;
        if c.full || record.bookkeeping {
            return None;
        }
        let mut out: BTreeSet<u64> = c
            .added
            .iter()
            .chain(&c.removed)
            .chain(&c.modified)
            .map(|r| r.sid)
            .collect();
        for a in &c.attrs {
            if let Some(o) = &a.object {
                out.insert(o.sid);
            }
            if let Some(crate::document::AttrTarget::Entity(e)) = &a.target
                && let Some(s) = self.sid_of(e)
            {
                out.insert(s);
            }
        }
        Some(out)
    }

    /// The cursor for a memo taken now: the newest record's epoch and what
    /// it names (`None`: everything), or the document's epoch with nothing
    /// named when the ring is empty.
    fn ring_cursor_now(&self) -> RingCursor {
        match self.change_ring.records.last() {
            Some(r) => (r.epoch, self.record_named(r)),
            None => (self.document_epoch(), Some(BTreeSet::new())),
        }
    }

    /// What the records since `entry`'s cursor name, and the cursor to
    /// keep: the record at the cursor is read again and contributes what
    /// it names now beyond what it named when it was read. `None` when the
    /// answer must be taken whole: the ring no longer reaches the cursor,
    /// or a record read for the first time names everything.
    fn ring_named_since(&self, entry: &TouchedEntry) -> Option<(BTreeSet<u64>, RingCursor)> {
        let records = self
            .change_ring
            .since_epoch(entry.epoch.saturating_sub(1))?;
        let mut dirty = BTreeSet::new();
        let mut cursor = (entry.epoch, entry.newest_named.clone());
        for r in records {
            let named = self.record_named(r);
            match (&named, r.epoch == entry.epoch, &entry.newest_named) {
                // The cursor's own record, read before: only what it names
                // beyond that is new. One that named everything was taken
                // whole then.
                (Some(now), true, Some(then)) => dirty.extend(now.difference(then).copied()),
                (_, true, None) => {}
                (Some(now), _, _) => dirty.extend(now.iter().copied()),
                (None, _, _) => return None,
            }
            cursor = (r.epoch, named);
        }
        Some((dirty, cursor))
    }

    /// Runs the `validate` hook of every known feature on its carried
    /// items, once, after the model is built (D27). An item that fails is
    /// not an error: it becomes a leftover under `keep`. A `block:` item
    /// that fails is [`LoadError::Geometry`], because a block that no
    /// longer matches its object's faces is never metadata to clean up.
    pub(crate) fn validate_carried(&mut self) -> Result<(), LoadError> {
        let mut failed: Vec<(CarryKey, usize)> = Vec::new();
        let mut objects: Option<SidObjects> = None;
        for (key, row) in &self.carry.rows {
            let owner = match key {
                CarryKey::Sid(s) => Some(*s),
                CarryKey::Document => None,
            };
            for (i, item) in row.items.iter().enumerate() {
                let Some(def) = item
                    .feature
                    .as_deref()
                    .filter(|f| self.carry.features.get(*f).is_some_and(|d| d.known))
                    .and_then(known_feature)
                else {
                    continue;
                };
                let Some(validate) = def.validate else {
                    continue;
                };
                let objects = objects.get_or_insert_with(|| SidObjects::of(self));
                if validate(self, objects, owner, item) {
                    continue;
                }
                if matches!(item.data, CarriedData::Block(_)) {
                    return Err(LoadError::Geometry(serialize::DecodeError::Corrupt {
                        offset: 0,
                        what: "a geometry block failed its feature's validation",
                    }));
                }
                failed.push((*key, i));
            }
        }
        if failed.is_empty() {
            return Ok(());
        }
        let table = self.carry_mut();
        for (key, i) in failed {
            if let Some(row) = table.rows.get_mut(&key) {
                row.items[i].rule = CarryRule::Keep;
            }
            table.leftovers.insert((key, i));
        }
        Ok(())
    }

    /// The leftovers (D27), in row then item order.
    fn leftovers_now(&self) -> Vec<Leftover> {
        self.carry
            .leftovers
            .iter()
            .filter_map(|(key, i)| {
                let item = self.carry.rows.get(key)?.items.get(*i)?;
                let name = item.feature.as_deref()?;
                let def = known_feature(name);
                Some(Leftover {
                    feature: name.to_string(),
                    label_key: def.map_or("", |d| d.label_key),
                    owner_sid: match key {
                        CarryKey::Sid(s) => Some(*s),
                        CarryKey::Document => None,
                    },
                })
            })
            .collect()
    }

    /// Removes every leftover (D27) and marks the document changed. Not
    /// undoable: the table is not part of the undo history. Returns how
    /// many items were removed; with none, the document is untouched.
    pub fn discard_leftovers(&mut self) -> u32 {
        if self.carry.leftovers.is_empty() {
            return 0;
        }
        let table = self.carry_mut();
        let leftovers = std::mem::take(&mut table.leftovers);
        let mut removed = 0u32;
        // Highest index first, so an index still names its item.
        for (key, i) in leftovers.into_iter().rev() {
            let Some(row) = table.rows.get_mut(&key) else {
                continue;
            };
            if i >= row.items.len() {
                continue;
            }
            if let CarriedData::Entry { sid, .. } = row.items.remove(i).data {
                table.opaque_sids.remove(&sid);
            }
            removed += 1;
        }
        table.rows.retain(|_, row| !row.items.is_empty());
        self.mark_changed_not_undoable();
        removed
    }
}

// ═══════════════════════════════════════════════════════════ blend sides

/// One object's `blend_sides`: each record id with its sides, ascending.
pub(crate) type BlendSidesList = Vec<(u32, Vec<bool>)>;

/// `objects[].blend_sides` as written: an array of `{ "id", "a" }`
/// objects, `id` a record id, the ids strictly ascending, `a` an array of
/// sides each 0 or 1. `None` for anything else.
fn parse_blend_sides(raw: &str) -> Option<BlendSidesList> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let mut out: BlendSidesList = Vec::new();
    for e in v.as_array()? {
        let e = e.as_object()?;
        if e.len() != 2 {
            return None;
        }
        let id = u32::try_from(e.get("id")?.as_u64()?).ok()?;
        if out.last().is_some_and(|(last, _)| *last >= id) {
            return None;
        }
        let a = e
            .get("a")?
            .as_array()?
            .iter()
            .map(|x| match x.as_u64()? {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            })
            .collect::<Option<Vec<bool>>>()?;
        out.push((id, a));
    }
    Some(out)
}

/// [`BLEND_SIDES`]'s `validate`: the item is the key itself on an object
/// entry, it reads as [`parse_blend_sides`] reads it, and each id names a
/// record of that object whose profile has two distinct sides, with one
/// side for each of its segments.
fn validate_blend_sides(
    doc: &Document,
    objects: &SidObjects,
    owner: Option<u64>,
    item: &CarriedItem,
) -> bool {
    let CarriedData::Key { path, key, raw, .. } = &item.data else {
        return false;
    };
    if !path.is_empty() || key != BLEND_SIDES_KEY {
        return false;
    }
    let Some(obj) = owner
        .and_then(|s| objects.id(s))
        .and_then(|o| doc.object(o))
    else {
        return false;
    };
    let Some(list) = parse_blend_sides(raw) else {
        return false;
    };
    let records = obj.blend_records();
    list.iter().all(|(id, a)| {
        records
            .get(&crate::topo::BlendId(*id))
            .is_some_and(|r| r.spec.has_sides() && r.spec.edges.len() == a.len())
    })
}

/// `obj`'s `blend_sides` text, compact, or `None` when no record it writes
/// has sides: an entry for every written record that holds them, in
/// ascending id.
fn blend_sides_text(obj: &Object) -> Option<String> {
    let present: BTreeSet<crate::topo::BlendId> = obj
        .faces()
        .values()
        .filter_map(|f| f.blend.map(|t| t.id))
        .collect();
    let entries: Vec<String> = obj
        .blend_records()
        .iter()
        .filter(|(id, _)| present.contains(id))
        .filter_map(|(id, r)| {
            let a = r.spec.sides.as_ref()?;
            (r.spec.has_sides() && a.len() == r.spec.edges.len()).then(|| {
                let bits: Vec<&str> = a.iter().map(|&s| if s { "1" } else { "0" }).collect();
                format!("{{\"id\":{},\"a\":[{}]}}", id.0, bits.join(","))
            })
        })
        .collect();
    (!entries.is_empty()).then(|| format!("[{}]", entries.join(",")))
}

/// The `blend_sides` or `blend_picks` (as `text` writes it) this build
/// writes from the records, by the `sid` of each object entry of
/// `manifest` that has some.
fn own_blend_keys(
    data: &DocSaveData,
    manifest: &Manifest,
    text: fn(&Object) -> Option<String>,
) -> Vec<(u64, String)> {
    let world = data.world_objects.len();
    manifest
        .objects
        .iter()
        .enumerate()
        .filter_map(|(i, d)| {
            let obj: &Object = if i < world {
                &data.world_objects.get(i)?.1
            } else {
                &data.def_objects.get(i - world)?.1
            };
            Some((d.sid?, text(obj)?))
        })
        .collect()
}

/// Whether any object a save writes has records with sides or with a pick
/// that is written.
fn writes_blend_keys(data: &DocSaveData) -> bool {
    data.world_objects
        .iter()
        .map(|(_, o)| o)
        .chain(data.def_objects.iter().map(|(_, o, _)| o))
        .any(|o| blend_sides_text(o).is_some() || blend_picks_text(o).is_some())
}

// ═══════════════════════════════════════════════════════════ blend picks

/// One object's `blend_picks`: each record id with its pick, ascending.
pub(crate) type BlendPicksList = Vec<(u32, crate::blend::StoredPick)>;

/// One segment as written: `[[x,y,z],[x,y,z]]`, every number finite.
fn parse_pick_segment(v: &Value) -> Option<(Point3, Point3)> {
    let ends = v.as_array()?;
    if ends.len() != 2 {
        return None;
    }
    let point = |p: &Value| -> Option<Point3> {
        let c = p.as_array()?;
        if c.len() != 3 {
            return None;
        }
        let x = c
            .iter()
            .map(|n| n.as_f64().filter(|f| f.is_finite()))
            .collect::<Option<Vec<f64>>>()?;
        Some(Point3::new(x[0], x[1], x[2]))
    };
    Some((point(&ends[0])?, point(&ends[1])?))
}

/// `objects[].blend_picks` as written: an array of objects whose members
/// are `id` and one or both of `f` and `x`, nothing else; `id` a record id,
/// the ids strictly ascending; `f` and `x` each a non-empty array of
/// segments (see [`parse_pick_segment`]). `None` for anything else.
fn parse_blend_picks(raw: &str) -> Option<BlendPicksList> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let mut out: BlendPicksList = Vec::new();
    for e in v.as_array()? {
        let e = e.as_object()?;
        if e.keys().any(|k| !matches!(k.as_str(), "id" | "f" | "x")) {
            return None;
        }
        let id = u32::try_from(e.get("id")?.as_u64()?).ok()?;
        if out.last().is_some_and(|(last, _)| *last >= id) {
            return None;
        }
        let list = |key: &str| -> Option<Vec<(Point3, Point3)>> {
            match e.get(key) {
                None => Some(Vec::new()),
                Some(l) => {
                    let l = l.as_array()?;
                    if l.is_empty() {
                        return None;
                    }
                    l.iter().map(parse_pick_segment).collect()
                }
            }
        };
        let (follow, exact) = (list("f")?, list("x")?);
        if follow.is_empty() && exact.is_empty() {
            return None;
        }
        out.push((id, crate::blend::StoredPick { follow, exact }));
    }
    Some(out)
}

/// [`BLEND_PICKS`]'s `validate`: the item is the key itself on an object
/// entry, it reads as [`parse_blend_picks`] reads it, and each id names a
/// record of that object.
fn validate_blend_picks(
    doc: &Document,
    objects: &SidObjects,
    owner: Option<u64>,
    item: &CarriedItem,
) -> bool {
    let CarriedData::Key { path, key, raw, .. } = &item.data else {
        return false;
    };
    if !path.is_empty() || key != BLEND_PICKS_KEY {
        return false;
    }
    let Some(obj) = owner
        .and_then(|s| objects.id(s))
        .and_then(|o| doc.object(o))
    else {
        return false;
    };
    let Some(list) = parse_blend_picks(raw) else {
        return false;
    };
    let records = obj.blend_records();
    list.iter()
        .all(|(id, _)| records.contains_key(&crate::topo::BlendId(*id)))
}

/// Whether `pick` says nothing `edges` does not: no exact segment, and the
/// follow segments the same set as `edges` (either end order, within the
/// point tolerance, repeats ignored). Such a pick is not written; it reads
/// back as no pick, which rebuilds alike.
pub(crate) fn pick_is_redundant(
    pick: &crate::blend::StoredPick,
    edges: &[(Point3, Point3)],
) -> bool {
    let close = |p: Point3, q: Point3| (p - q).length() <= crate::tol::POINT_MERGE;
    let same = |a: &(Point3, Point3), b: &(Point3, Point3)| {
        close(a.0, b.0) && close(a.1, b.1) || close(a.0, b.1) && close(a.1, b.0)
    };
    pick.exact.is_empty()
        && pick.follow.iter().all(|s| edges.iter().any(|e| same(s, e)))
        && edges.iter().all(|e| pick.follow.iter().any(|s| same(s, e)))
}

/// One segment as `[[x,y,z],[x,y,z]]`, the numbers written as `serde_json`
/// writes them (so they read back to the same bits); `None` for a
/// non-finite one, which the format cannot hold.
fn pick_segment_text(s: &(Point3, Point3)) -> Option<String> {
    let all = [s.0.x, s.0.y, s.0.z, s.1.x, s.1.y, s.1.z];
    if !all.iter().all(|f| f.is_finite()) {
        return None;
    }
    serde_json::to_string(&[[s.0.x, s.0.y, s.0.z], [s.1.x, s.1.y, s.1.z]]).ok()
}

/// `obj`'s `blend_picks` text, compact, or `None` when no record it writes
/// has a pick worth writing: an entry for every written record whose pick
/// is not redundant ([`pick_is_redundant`]), in ascending id, `f` before
/// `x`, an empty list left out. A pick with a non-finite point, or with no
/// segment at all, is not written (it reads back as no pick).
fn blend_picks_text(obj: &Object) -> Option<String> {
    let present: BTreeSet<crate::topo::BlendId> = obj
        .faces()
        .values()
        .filter_map(|f| f.blend.map(|t| t.id))
        .collect();
    let entries: Vec<String> = obj
        .blend_records()
        .iter()
        .filter(|(id, _)| present.contains(id))
        .filter_map(|(id, r)| {
            let pick = r.spec.pick.as_ref()?;
            if pick.follow.is_empty() && pick.exact.is_empty()
                || pick_is_redundant(pick, &r.spec.edges)
            {
                return None;
            }
            let list = |segs: &[(Point3, Point3)]| -> Option<Vec<String>> {
                segs.iter().map(pick_segment_text).collect()
            };
            let (f, x) = (list(&pick.follow)?, list(&pick.exact)?);
            let mut entry = format!("{{\"id\":{}", id.0);
            for (key, segs) in [("f", f), ("x", x)] {
                if !segs.is_empty() {
                    entry.push_str(&format!(",\"{key}\":[{}]", segs.join(",")));
                }
            }
            entry.push('}');
            Some(entry)
        })
        .collect();
    (!entries.is_empty()).then(|| format!("[{}]", entries.join(",")))
}

// ════════════════════════════════════════════════════════ texture axes

/// [`TEXTURE_AXES`]'s `validate`: the item is the key itself on an object
/// entry and reads as `TextureAxes::parse` reads it.
fn validate_texture_axes(
    _doc: &Document,
    objects: &SidObjects,
    owner: Option<u64>,
    item: &CarriedItem,
) -> bool {
    let CarriedData::Key { path, key, raw, .. } = &item.data else {
        return false;
    };
    path.is_empty()
        && key == TEXTURE_AXES_KEY
        && owner.and_then(|s| objects.id(s)).is_some()
        && crate::texture_axes::TextureAxes::parse(raw).is_some()
}

/// The `texture_axes` text of each object a save writes, by its place in
/// the manifest's `objects`: every one that shows a texture through axes a
/// file without the key would not give it.
fn texture_axes_rows(data: &DocSaveData) -> Vec<(usize, String)> {
    let textured: BTreeSet<MaterialId> = data
        .materials
        .iter()
        .filter(|(_, m)| m.texture.is_some())
        .map(|(id, _)| *id)
        .collect();
    if textured.is_empty() {
        return Vec::new();
    }
    let placements: Vec<_> = data
        .instances
        .iter()
        .map(|&(_, def, _, _, _, owner, m)| (def, owner, m))
        .collect();
    let given = crate::document::texture_axes::textured_definitions(&placements, &textured);
    data.world_objects
        .iter()
        .map(|(_, o)| (o, false))
        .chain(
            data.def_objects
                .iter()
                .map(|(_, o, def)| (o, given.contains(def))),
        )
        .enumerate()
        .filter_map(|(i, (o, inherits))| {
            let text = o.texture_axes().to_text()?;
            crate::document::texture_axes::shows_axes(o, &textured, inherits).then_some((i, text))
        })
        .collect()
}

/// [`texture_axes_rows`] by the `sid` of each object entry of `manifest`.
fn own_texture_axes(data: &DocSaveData, manifest: &Manifest) -> Vec<(u64, String)> {
    texture_axes_rows(data)
        .into_iter()
        .filter_map(|(i, text)| Some((manifest.objects.get(i)?.sid?, text)))
        .collect()
}

/// The declaration this build writes for a feature it knows.
fn declaration(def: &FeatureDef) -> String {
    let claims: Vec<String> = def
        .claims
        .iter()
        .map(|c| serde_json::to_string(c).expect("a claim serializes"))
        .collect();
    format!(
        "{{\"since\":\"{}\",\"rule\":\"{}\",{}\"claims\":[{}]}}",
        def.since,
        def.rule.token(),
        if def.approx { "\"approx\":true," } else { "" },
        claims.join(",")
    )
}

impl CarryTable {
    /// Takes out every `blend-sides` item that passed its `validate` (D3 of
    /// the feature: the model owns the data in a build that knows it), by
    /// the `sid` of the object that owns it. A leftover stays, and so does
    /// every item of a load that reads the feature as unknown.
    pub(crate) fn take_blend_sides(&mut self) -> Vec<(u64, BlendSidesList)> {
        self.take_owned(&BLEND_SIDES, parse_blend_sides)
    }

    /// Takes out every `blend-picks` item that passed its `validate`, as
    /// [`CarryTable::take_blend_sides`] does for the sides.
    pub(crate) fn take_blend_picks(&mut self) -> Vec<(u64, BlendPicksList)> {
        self.take_owned(&BLEND_PICKS, parse_blend_picks)
    }

    /// Takes out every `hefty-texture-axes` item that passed its
    /// `validate`, as [`CarryTable::take_blend_sides`] does for the sides.
    pub(crate) fn take_texture_axes(&mut self) -> Vec<(u64, crate::texture_axes::TextureAxes)> {
        self.take_owned(&TEXTURE_AXES, crate::texture_axes::TextureAxes::parse)
    }

    /// Takes out every item of `def`, a feature this build moves into its
    /// model at load, that passed its `validate` and reads as `parse`
    /// reads it, by the `sid` of the object that owns it.
    fn take_owned<T>(&mut self, def: &FeatureDef, parse: fn(&str) -> Option<T>) -> Vec<(u64, T)> {
        if known_feature(def.name).is_none()
            || !self.features.get(def.name).is_some_and(|d| d.known)
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        let keys: Vec<CarryKey> = self.rows.keys().copied().collect();
        for key in keys {
            let CarryKey::Sid(sid) = key else {
                continue;
            };
            let row = self.rows.get_mut(&key).expect("a key of the table");
            let mut i = row.items.len();
            while i > 0 {
                i -= 1;
                let item = &row.items[i];
                if item.feature.as_deref() != Some(def.name) || self.leftovers.contains(&(key, i)) {
                    continue;
                }
                let CarriedData::Key { raw, .. } = &item.data else {
                    continue;
                };
                let Some(list) = parse(raw) else {
                    continue;
                };
                out.push((sid, list));
                row.items.remove(i);
                // A leftover later in the row moves down one.
                self.leftovers = std::mem::take(&mut self.leftovers)
                    .into_iter()
                    .map(|(k, j)| {
                        if k == key && j > i {
                            (k, j - 1)
                        } else {
                            (k, j)
                        }
                    })
                    .collect();
            }
        }
        self.rows.retain(|_, row| !row.items.is_empty());
        out
    }
}

/// Resets the load mask when a masked load ends, however it ends.
#[cfg(feature = "format-probe")]
struct MaskGuard;

#[cfg(feature = "format-probe")]
impl Drop for MaskGuard {
    fn drop(&mut self) {
        MASK.with(|m| m.borrow_mut().clear());
    }
}

#[cfg(feature = "format-probe")]
impl Document {
    /// Loads as a build that does not know the features named in `mask`
    /// (D28): their data is carried as a newer build's would be, under the
    /// rule the file declares, with no `validate` run and no leftover.
    /// Rust-only; the mask holds for this call on this thread.
    pub fn load_masked(bytes: &[u8], mask: &[&str]) -> Result<Document, LoadError> {
        MASK.with(|m| *m.borrow_mut() = mask.iter().map(|n| n.to_string()).collect());
        let _guard = MaskGuard;
        Document::load(bytes)
    }
}

// ═══════════════════════════════════════════════════════════ spans

/// An ordered JSON tree with the byte span of every node, so carried text
/// is cut out and spliced back verbatim. Structure only: the typed parse
/// validates the text it accepts.
mod spans {
    /// A value and the bytes it covers.
    #[derive(Debug, Clone)]
    pub(super) struct Node {
        pub start: usize,
        pub end: usize,
        pub kind: Kind,
    }

    #[derive(Debug, Clone)]
    pub(super) enum Kind {
        Obj(Vec<Member>),
        Arr(Vec<Node>),
        Str,
        Other,
    }

    /// An object member: its decoded key, where the key's opening quote
    /// is, and its value.
    #[derive(Debug, Clone)]
    pub(super) struct Member {
        pub key: String,
        pub key_start: usize,
        pub key_end: usize,
        pub value: Node,
    }

    impl Member {
        /// The key as written, between its quotes.
        pub fn key_raw<'a>(&self, src: &'a str) -> &'a str {
            &src[self.key_start + 1..self.key_end - 1]
        }
    }

    impl Node {
        pub fn member(&self, key: &str) -> Option<&Member> {
            match &self.kind {
                Kind::Obj(m) => m.iter().find(|m| m.key == key),
                _ => None,
            }
        }
        pub fn get(&self, key: &str) -> Option<&Node> {
            self.member(key).map(|m| &m.value)
        }
        pub fn members(&self) -> &[Member] {
            match &self.kind {
                Kind::Obj(m) => m,
                _ => &[],
            }
        }
        pub fn items(&self) -> &[Node] {
            match &self.kind {
                Kind::Arr(a) => a,
                _ => &[],
            }
        }
        pub fn text<'a>(&self, src: &'a str) -> &'a str {
            &src[self.start..self.end]
        }
        /// The decoded value of a string node.
        pub fn string(&self, src: &str) -> Option<String> {
            match self.kind {
                Kind::Str => serde_json::from_str(self.text(src)).ok(),
                _ => None,
            }
        }
    }

    /// serde_json's own recursion limit: it accepts nesting up to one
    /// below this.
    const MAX_DEPTH: usize = 128;

    struct P<'a> {
        b: &'a [u8],
        src: &'a str,
        i: usize,
        depth: usize,
    }

    impl P<'_> {
        fn ws(&mut self) {
            while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }
        fn err(&self, what: &str) -> String {
            format!("manifest: {what} at byte {}", self.i)
        }
        fn string(&mut self) -> Result<(usize, usize), String> {
            if self.b.get(self.i) != Some(&b'"') {
                return Err(self.err("expected a string"));
            }
            let start = self.i;
            self.i += 1;
            loop {
                match self.b.get(self.i) {
                    None => return Err(self.err("unterminated string")),
                    Some(b'\\') => self.i += 2,
                    Some(b'"') => {
                        self.i += 1;
                        return Ok((start, self.i));
                    }
                    Some(_) => self.i += 1,
                }
            }
        }
        fn expect(&mut self, c: u8) -> Result<(), String> {
            self.ws();
            if self.b.get(self.i) == Some(&c) {
                self.i += 1;
                Ok(())
            } else {
                Err(self.err(&format!("expected '{}'", c as char)))
            }
        }
        fn value(&mut self) -> Result<Node, String> {
            self.ws();
            let start = self.i;
            match self.b.get(self.i) {
                Some(b'{') => {
                    self.enter()?;
                    self.i += 1;
                    let mut members = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                    } else {
                        loop {
                            self.ws();
                            let (ks, ke) = self.string()?;
                            let raw = &self.src[ks..ke];
                            let key = if raw.contains('\\') {
                                serde_json::from_str::<String>(raw).map_err(|e| e.to_string())?
                            } else {
                                raw[1..raw.len() - 1].to_string()
                            };
                            self.expect(b':')?;
                            let value = self.value()?;
                            members.push(Member {
                                key,
                                key_start: ks,
                                key_end: ke,
                                value,
                            });
                            self.ws();
                            match self.b.get(self.i) {
                                Some(b',') => self.i += 1,
                                Some(b'}') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return Err(self.err("expected ',' or '}'")),
                            }
                        }
                    }
                    self.depth -= 1;
                    Ok(Node {
                        start,
                        end: self.i,
                        kind: Kind::Obj(members),
                    })
                }
                Some(b'[') => {
                    self.enter()?;
                    self.i += 1;
                    let mut items = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                    } else {
                        loop {
                            items.push(self.value()?);
                            self.ws();
                            match self.b.get(self.i) {
                                Some(b',') => self.i += 1,
                                Some(b']') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return Err(self.err("expected ',' or ']'")),
                            }
                        }
                    }
                    self.depth -= 1;
                    Ok(Node {
                        start,
                        end: self.i,
                        kind: Kind::Arr(items),
                    })
                }
                Some(b'"') => {
                    let (s, e) = self.string()?;
                    Ok(Node {
                        start: s,
                        end: e,
                        kind: Kind::Str,
                    })
                }
                Some(_) => {
                    while let Some(c) = self.b.get(self.i) {
                        if c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.') {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                    if self.i == start {
                        return Err(self.err("unexpected character"));
                    }
                    Ok(Node {
                        start,
                        end: self.i,
                        kind: Kind::Other,
                    })
                }
                None => Err(self.err("unexpected end")),
            }
        }
        fn enter(&mut self) -> Result<(), String> {
            self.depth += 1;
            if self.depth >= MAX_DEPTH {
                return Err(self.err("nesting too deep"));
            }
            Ok(())
        }
    }

    /// Parses `src` into a span tree.
    pub(super) fn parse(src: &str) -> Result<Node, String> {
        let mut p = P {
            b: src.as_bytes(),
            src,
            i: 0,
            depth: 0,
        };
        let n = p.value()?;
        p.ws();
        if p.i != src.len() {
            return Err(p.err("trailing text"));
        }
        Ok(n)
    }
}

#[cfg(test)]
mod probe_wall_tests {
    use super::*;

    /// The features a release writes.
    const RELEASED: &[&str] = &["blend-picks", "blend-sides", "hefty-texture-axes"];

    /// D28 production wall. Without `format-probe` the registry holds the
    /// released features only, no probe is known and `load_masked` does
    /// not exist. (The kernel's own tests always run with the feature,
    /// through the self dev-dependency; `cargo build -p kernel` and the
    /// release builds do not, and compile this arm.)
    #[cfg(not(feature = "format-probe"))]
    #[test]
    fn probes_are_absent_without_the_feature() {
        let names: Vec<_> = FEATURES.iter().map(|f| f.name).collect();
        assert_eq!(names, RELEASED);
        assert!(known_feature("format-probe-ref").is_none());
    }

    /// D28. With the feature, the registry holds the released features and
    /// the probes.
    #[cfg(feature = "format-probe")]
    #[test]
    fn the_registry_holds_the_released_features_and_the_probes() {
        let names: Vec<_> = FEATURES
            .iter()
            .map(|f| f.name)
            .filter(|n| !n.starts_with("format-probe"))
            .collect();
        assert_eq!(names, RELEASED);
        assert!(known_feature(probe::REF_FEATURE).is_some());
    }
}

/// The in-house span parser against `serde_json` on arbitrary JSON:
/// escapes, surrogate pairs and lone surrogates, duplicate keys, deep
/// nesting, odd number forms and odd whitespace. Every span the parser
/// cuts parses under `serde_json` to the value the generic parse gives
/// for it, the spans tile the text exactly, and lifting carried members
/// out ([`diff`]) then splicing them back ([`splice`]) gives the same
/// bytes.
#[cfg(test)]
mod span_props {
    use super::*;
    use proptest::prelude::*;

    fn ws() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec!["", "", "", " ", "\n", "\t", "\r\n", "  \n    "])
    }

    fn number() -> impl Strategy<Value = String> {
        prop_oneof![
            prop::sample::select(vec![
                "0",
                "-0",
                "0.0",
                "-0.0",
                "1e5",
                "1E+2",
                "1e-7",
                "-1.5e-3",
                "2.5E10",
                "1.0e0",
                "18446744073709551615",
                "18446744073709551616",
                "-9223372036854775808",
                "123456789012345678901234567890",
                "1e400",
                "4.9e-324",
                "0.1000000000000000055511151231257827",
            ])
            .prop_map(str::to_string),
            any::<i64>().prop_map(|n| n.to_string()),
            any::<f64>()
                .prop_filter("finite", |f| f.is_finite())
                .prop_map(|f| format!("{f:e}")),
        ]
    }

    /// One piece of a string's text between its quotes.
    fn string_piece() -> impl Strategy<Value = String> {
        prop_oneof![
            4 => "[a-zA-Z0-9 _./:#-]{0,6}",
            2 => any::<char>()
                .prop_filter("no quote, backslash or control", |c| {
                    *c != '"' && *c != '\\' && !c.is_control()
                })
                .prop_map(String::from),
            2 => prop::sample::select(vec![
                "\\\"", "\\\\", "\\/", "\\b", "\\f", "\\n", "\\r", "\\t",
            ])
            .prop_map(str::to_string),
            1 => (0u32..0xD800).prop_map(|u| format!("\\u{u:04x}")),
            1 => (0xE000u32..0x10000).prop_map(|u| format!("\\u{u:04X}")),
            1 => (0xD800u32..0xDC00, 0xDC00u32..0xE000)
                .prop_map(|(h, l)| format!("\\u{h:04x}\\u{l:04X}")),
            // Lone surrogates: serde_json refuses them; the case is skipped.
            1 => prop::sample::select(vec!["\\ud800", "\\uDFFF"]).prop_map(str::to_string),
        ]
    }

    fn string() -> impl Strategy<Value = String> {
        prop::collection::vec(string_piece(), 0..5).prop_map(|p| format!("\"{}\"", p.concat()))
    }

    /// A key from a small pool, so objects often repeat one, or any string.
    fn key() -> impl Strategy<Value = String> {
        prop_oneof![
            3 => prop::sample::select(vec!["\"a\"", "\"b\"", "\"sid\"", "\"\\u0061\"", "\"\""])
                .prop_map(str::to_string),
            1 => string(),
        ]
    }

    fn leaf() -> impl Strategy<Value = String> {
        prop_oneof![
            prop::sample::select(vec!["null", "true", "false"]).prop_map(str::to_string),
            number(),
            string(),
        ]
    }

    /// Arbitrary JSON text (and, rarely, text serde_json refuses).
    fn json() -> impl Strategy<Value = String> {
        leaf().prop_recursive(8, 96, 6, |inner| {
            prop_oneof![
                prop::collection::vec((ws(), inner.clone(), ws()), 0..6).prop_map(|items| {
                    let body: Vec<String> =
                        items.iter().map(|(a, v, b)| format!("{a}{v}{b}")).collect();
                    format!("[{}]", body.join(","))
                }),
                prop::collection::vec((ws(), key(), ws(), ws(), inner, ws()), 0..6).prop_map(
                    |members| {
                        let body: Vec<String> = members
                            .iter()
                            .map(|(a, k, b, c, v, d)| format!("{a}{k}{b}:{c}{v}{d}"))
                            .collect();
                        format!("{{{}}}", body.join(","))
                    }
                ),
            ]
        })
    }

    /// The value a span tree stands for, checking on the way down that
    /// each span parses under serde_json to exactly that value; an object
    /// keeps the last of a repeated key, as serde_json does.
    fn value_of(src: &str, node: &spans::Node) -> Value {
        let v = match &node.kind {
            spans::Kind::Obj(members) => {
                let mut map = serde_json::Map::new();
                for m in members {
                    let key: String = serde_json::from_str(&src[m.key_start..m.key_end])
                        .expect("a key span is a JSON string");
                    assert_eq!(key, m.key, "the decoded key");
                    assert_eq!(m.key_raw(src), &src[m.key_start + 1..m.key_end - 1]);
                    map.insert(key, value_of(src, &m.value));
                }
                Value::Object(map)
            }
            spans::Kind::Arr(items) => {
                Value::Array(items.iter().map(|n| value_of(src, n)).collect())
            }
            spans::Kind::Str | spans::Kind::Other => {
                serde_json::from_str(node.text(src)).expect("a leaf span parses")
            }
        };
        let whole: Value = serde_json::from_str(node.text(src)).expect("every span parses");
        assert_eq!(whole, v, "span {:?}", node.text(src));
        v
    }

    /// The text rebuilt from the spans and the gaps between them: equal
    /// to the source exactly when the spans nest, are in order and cover
    /// what they should.
    fn rebuild(src: &str, node: &spans::Node, out: &mut String) {
        let mut at = node.start;
        match &node.kind {
            spans::Kind::Obj(members) => {
                for m in members {
                    assert!(at <= m.key_start && m.key_end <= m.value.start);
                    out.push_str(&src[at..m.key_start]);
                    out.push_str(&src[m.key_start..m.key_end]);
                    out.push_str(&src[m.key_end..m.value.start]);
                    rebuild(src, &m.value, out);
                    at = m.value.end;
                }
            }
            spans::Kind::Arr(items) => {
                for n in items {
                    assert!(at <= n.start);
                    out.push_str(&src[at..n.start]);
                    rebuild(src, n, out);
                    at = n.end;
                }
            }
            spans::Kind::Str | spans::Kind::Other => {}
        }
        out.push_str(&src[at..node.end]);
    }

    /// A carried key's text between its quotes: begins `zz`, so it is
    /// never one of the base object's keys.
    fn carried_key() -> impl Strategy<Value = String> {
        prop::collection::vec(string_piece(), 0..3).prop_map(|p| format!("zz{}", p.concat()))
    }

    fn members(raw: Vec<(String, String)>) -> Option<Vec<Member>> {
        let mut out: Vec<Member> = Vec::new();
        for (key_raw, raw) in raw {
            let key: String = serde_json::from_str(&format!("\"{key_raw}\"")).ok()?;
            serde_json::from_str::<Value>(&raw).ok()?;
            if out.iter().any(|m| m.key == key) {
                continue;
            }
            out.push(Member { key, key_raw, raw });
        }
        Some(out)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]

        #[test]
        fn every_cut_span_parses_to_the_generic_value(
            text in (ws(), json(), ws()).prop_map(|(a, j, b)| format!("{a}{j}{b}"))
        ) {
            let Ok(generic) = serde_json::from_str::<Value>(&text) else {
                // Not JSON serde_json accepts (a lone surrogate, 1e400):
                // nothing for the span parser to agree with.
                return Ok(());
            };
            let root = spans::parse(&text).expect("valid JSON gives a span tree");
            prop_assert_eq!(value_of(&text, &root), generic);
            let mut rebuilt = text[..root.start].to_string();
            rebuild(&text, &root, &mut rebuilt);
            rebuilt.push_str(&text[root.end..]);
            prop_assert_eq!(rebuilt, text);
        }

        #[test]
        fn cut_then_splice_is_the_identity_on_bytes(
            base in prop::collection::btree_map("[a-y][a-z_]{0,5}", json(), 0..5),
            nest in prop::collection::btree_map("[a-y][a-z_]{0,5}", json(), 0..4),
            top in prop::collection::vec((carried_key(), json()), 0..4),
            nested in prop::collection::vec((carried_key(), json()), 0..4),
        ) {
            // The base object as this build writes it, pretty, with a
            // sub-object (`nest`, as `camera` is) to carry keys into.
            let parse = |m: BTreeMap<String, String>| -> Option<serde_json::Map<String, Value>> {
                m.into_iter()
                    .map(|(k, v)| serde_json::from_str::<Value>(&v).ok().map(|v| (k, v)))
                    .collect()
            };
            let (Some(mut base), Some(nest)) = (parse(base), parse(nest)) else {
                return Ok(());
            };
            base.insert("nest".to_string(), Value::Object(nest));
            let base = Value::Object(base);
            let base_text = serde_json::to_string_pretty(&base).unwrap();
            let (Some(top), Some(nested)) = (members(top), members(nested)) else {
                return Ok(());
            };
            let nest_path = vec![PathStep::Key("nest".to_string())];
            let nested: Vec<(Vec<PathStep>, Member)> =
                nested.into_iter().map(|m| (nest_path.clone(), m)).collect();

            // A file a newer build wrote: the base with carried members.
            let file = splice(&base_text, &top, &nested, &[], &BTreeMap::new());
            let parsed: Value = serde_json::from_str(&file).expect("the splice is JSON");
            for m in &top {
                prop_assert_eq!(&parsed[&m.key], &serde_json::from_str::<Value>(&m.raw).unwrap());
            }
            for (_, m) in &nested {
                prop_assert_eq!(
                    &parsed["nest"][&m.key],
                    &serde_json::from_str::<Value>(&m.raw).unwrap()
                );
            }

            // Cut: what the typed parse (here, the base) lacks, verbatim.
            let root = spans::parse(&file).expect("parses");
            let mut found = Vec::new();
            diff(&file, &root, &base, &mut Vec::new(), &mut found);
            prop_assert_eq!(found.len(), top.len() + nested.len());
            let mut cut_top = Vec::new();
            let mut cut_nested = Vec::new();
            for f in found {
                let original = if f.path.is_empty() {
                    top.iter().find(|m| m.key == f.key)
                } else {
                    prop_assert_eq!(&f.path, &nest_path);
                    nested.iter().map(|(_, m)| m).find(|m| m.key == f.key)
                };
                let original = original.expect("a carried member");
                prop_assert_eq!(&f.key_raw, &original.key_raw);
                prop_assert_eq!(&f.raw, &original.raw);
                let m = Member { key: f.key, key_raw: f.key_raw, raw: f.raw };
                if f.path.is_empty() {
                    cut_top.push(m);
                } else {
                    cut_nested.push((f.path, m));
                }
            }

            // Splice back onto the base: the same bytes.
            let again = splice(&base_text, &cut_top, &cut_nested, &[], &BTreeMap::new());
            prop_assert_eq!(again, file);
        }
    }

    /// Nesting at and past serde_json's limit: the span parser accepts
    /// exactly what serde_json accepts.
    #[test]
    fn nesting_limit_matches_serde_json() {
        for depth in 1..=140 {
            for (open, close) in [("[", "]"), ("{\"k\":", "}")] {
                let text = format!("{}0{}", open.repeat(depth), close.repeat(depth));
                let serde_ok = serde_json::from_str::<Value>(&text).is_ok();
                assert_eq!(
                    spans::parse(&text).is_ok(),
                    serde_ok,
                    "depth {depth} {open}"
                );
            }
        }
    }
}
