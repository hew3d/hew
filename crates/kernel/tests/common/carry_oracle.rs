//! The carry oracle (future-proof-files D29, work package W5): an in-tree
//! check for `document_fuzz` and `session_fuzz` that newer data a build
//! does not understand is carried exactly as the design says.
//!
//! The harness never reads the kernel's carry table or its fingerprints.
//! It works from public bytes only:
//!
//! - **Injection.** A probe op saves the document, writes probe data into
//!   the saved bytes (keys, blocks, zip entries, opaque entries and the D7
//!   `features` table, by text edits as the W0 kit does), loads them, and
//!   puts the loaded document in place of the one under test. The loaded
//!   document carries the data, so every later op of the stream runs on it.
//! - **Its own digest.** For every entity the harness hashes what the saved
//!   manifest says about it, with each dense id replaced by the `sid` it
//!   names, leaving out the name, tags, hidden state, `locked` flag, the
//!   `hew.library` attribute namespace (the Library stamp) and anything
//!   the baseline does not define; an object adds its geometry
//!   buffer without blocks. Two saves with equal digests mean the entity
//!   was not edited between them.
//! - **The model.** The probe data that was in the file the document was
//!   loaded from, with the digests of that file. After every op the saved
//!   bytes are compared with it ([`check_main`]): `keep` data is there
//!   exactly while its owner is, `tied` data exactly while the owner is
//!   there and its digest is unchanged, `readonly` data while the owner is;
//!   data that is claimed on a document, a scene or a tag follows `keep`
//!   whatever it was declared (D10); no data appears on an owner that did
//!   not carry it (a copy has no row).
//! - **The masked branch.** [`check_branch`] loads the saved bytes as a
//!   build that does not know the probe features, saves without touching
//!   them (the bytes must be those it was given, `app_version` blanked),
//!   applies further ops, saves, compares that save with the first against
//!   the same expectations, and loads it unmasked. Nothing may refuse to
//!   load, and a leftover may exist only for the reference key whose
//!   target is no longer an object of the file.
//! - **The refused set.** [`check_refusals`] holds every node that carries
//!   `readonly` data to the lock oracle's refused set on a clone: each edit
//!   a lock refuses is refused with `NewerNode` or `LockedNode`, and
//!   deleting a loose node succeeds (D20.2).
//! - **Copies.** [`apply_probe`]'s copy op makes a copy by one of the paths
//!   of the design's section 4 and requires that the copy carries nothing.
//!
//! Every function returns `Err(text)` for a violation, so callers can wrap
//! it in whatever failure type the harness uses.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use kernel::{Document, DocumentError, KernelOp, LinkPolicy, NodeId, Transform, Vec3};
use proptest::prelude::*;
use serde_json::Value;

use super::format_scan::{self as raw, Edit, Node};
use super::future_file::v12_buffer;

// ───────────────────────────────────────────────────────────── the probes

/// The registry's probe features: what a build that does not know them
/// reads as unknown (`Document::load_masked`).
pub const MASK: &[&str] = &[
    "format-probe-approx",
    "format-probe-keep",
    "format-probe-readonly",
    "format-probe-ref",
    "format-probe-tied",
];

/// The features in the harness's files that this build owns: it writes
/// `objects[].blend_sides` and `objects[].blend_picks` from its own blend
/// records, so the keys are not carried data here (a copy has them, an
/// edit rewrites them). A build that does not know one carries it, which
/// [`check_owned_branch`] holds.
const SIDES_FEATURE: &str = "blend-sides";
const SIDES_KEY: &str = "blend_sides";
const PICKS_FEATURE: &str = "blend-picks";
const PICKS_KEY: &str = "blend_picks";

/// Each owned feature with the object key it claims.
const OWNED: &[(&str, &str)] = &[(PICKS_FEATURE, PICKS_KEY), (SIDES_FEATURE, SIDES_KEY)];

fn is_owned_key(key: &str) -> bool {
    OWNED.iter().any(|(_, k)| *k == key)
}

const REF_FEATURE: &str = "format-probe-ref";
const REF_KEY: &str = "probe_ref";

/// The arrays whose entries carry a `sid`.
const ARRAYS: &[&str] = &[
    "objects",
    "groups",
    "components",
    "instances",
    "sketches",
    "guides",
    "annotations",
    "materials",
    "tags",
    "scenes",
];

struct Spec {
    name: &'static str,
    since: &'static str,
    rule: &'static str,
    approx: bool,
    claims: &'static [&'static str],
}

/// The features the harness writes. The first two are the registry's
/// released features this build owns, the next five the registry's
/// probes, with the claims `carry_probe.rs` gives them (a file declares
/// what a build that knows the feature would). The last is a feature no
/// build knows, declared `readonly`: on an object, a group or a component
/// it freezes the owner whether or not a mask is in force (a feature the
/// build knows does not freeze, so the registry's own `readonly` probe
/// freezes only in the masked branch); on any other owner kind it must be
/// applied as `tied` (D10).
const SPECS: &[Spec] = &[
    Spec {
        name: PICKS_FEATURE,
        since: "1.6.0",
        rule: "tied",
        approx: false,
        claims: &["objects.blend_picks"],
    },
    Spec {
        name: SIDES_FEATURE,
        since: "1.6.0",
        rule: "tied",
        approx: false,
        claims: &["objects.blend_sides"],
    },
    Spec {
        name: "format-probe-approx",
        since: "1.5.1",
        rule: "tied",
        approx: true,
        claims: &["block:PRAP", "objects.probe_approx"],
    },
    Spec {
        name: "format-probe-keep",
        since: "1.5.1",
        rule: "keep",
        approx: false,
        claims: &[
            "annotations#probe-keep",
            "annotations.probe_keep",
            "components.probe_keep",
            "entry:probe-keep/",
            "groups.probe_keep",
            "guides#probe-keep",
            "guides.probe_keep",
            "instances.probe_keep",
            "manifest.probe_keep",
            "materials.probe_keep",
            "objects.probe_keep",
            "scenes.probe_keep",
            "sketches.probe_keep",
            "tags.probe_keep",
        ],
    },
    Spec {
        name: "format-probe-readonly",
        since: "1.5.1",
        rule: "readonly",
        approx: false,
        claims: &[
            "block:PRRO",
            "components.probe_readonly",
            "groups.probe_readonly",
            "objects.probe_readonly",
        ],
    },
    Spec {
        name: REF_FEATURE,
        since: "1.5.1",
        rule: "keep",
        approx: false,
        claims: &["objects.probe_ref"],
    },
    Spec {
        name: "format-probe-tied",
        since: "1.5.1",
        rule: "tied",
        approx: false,
        claims: &[
            "annotations#probe-tied",
            "annotations.probe_tied",
            "block:PRTI",
            "components.probe_tied",
            "entry:probe-tied/",
            "groups.probe_tied",
            "guides#probe-tied",
            "guides.probe_tied",
            "instances.probe_tied",
            "manifest.probe_tied",
            "materials.probe_tied",
            "objects.probe_tied",
            "scenes.probe_tied",
            "sketches.probe_tied",
            "tags.probe_tied",
        ],
    },
    Spec {
        name: "future-fuzz-readonly",
        since: "9.9.0",
        rule: "readonly",
        approx: false,
        claims: &[
            "block:FZRO",
            "components.fuzz_ro",
            "groups.fuzz_ro",
            "guides.fuzz_ro",
            "instances.fuzz_ro",
            "materials.fuzz_ro",
            "objects.fuzz_ro",
            "sketches.fuzz_ro",
        ],
    },
];

fn spec(name: &str) -> &'static Spec {
    SPECS
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no spec {name}"))
}

fn feature_of_key(key: &str) -> &'static str {
    match key {
        "probe_keep" => "format-probe-keep",
        "probe_tied" => "format-probe-tied",
        "probe_readonly" => "format-probe-readonly",
        "probe_approx" => "format-probe-approx",
        REF_KEY => REF_FEATURE,
        "fuzz_ro" => "future-fuzz-readonly",
        other => panic!("the harness has no key {other}"),
    }
}

fn feature_of_tag(tag: &str) -> &'static str {
    match tag {
        "PRTI" => "format-probe-tied",
        "PRRO" => "format-probe-readonly",
        "PRAP" => "format-probe-approx",
        "FZRO" => "future-fuzz-readonly",
        other => panic!("the harness has no block {other}"),
    }
}

fn feature_of_path(path: &str) -> &'static str {
    if path.starts_with("probe-keep/") {
        "format-probe-keep"
    } else if path.starts_with("probe-tied/") {
        "format-probe-tied"
    } else {
        panic!("the harness has no zip entry {path}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rule {
    Keep,
    Tied,
    Readonly,
}

fn rule_of(token: &str) -> Rule {
    match token {
        "keep" => Rule::Keep,
        "tied" => Rule::Tied,
        _ => Rule::Readonly,
    }
}

/// D10: the rule a declared rule becomes on an owner of `array`.
fn applied(array: &str, declared: Rule) -> Rule {
    match array {
        "objects" | "groups" | "components" => declared,
        "instances" | "sketches" | "guides" | "materials" | "annotations" => {
            if declared == Rule::Readonly {
                Rule::Tied
            } else {
                declared
            }
        }
        _ => Rule::Keep,
    }
}

// ───────────────────────────────────────────────────────────── the items

/// One piece of probe data in a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemId {
    Key {
        array: String,
        sid: u64,
        key: String,
    },
    Top {
        key: String,
    },
    Block {
        sid: u64,
        tag: String,
    },
    Zip {
        path: String,
    },
    /// A whole guide or annotation entry of an unknown `kind`; its value is
    /// the entry's text.
    Opaque {
        array: String,
        sid: u64,
    },
}

/// Every piece of probe data and its raw text or bytes.
pub type Items = BTreeMap<ItemId, Vec<u8>>;

/// What the harness reads from a saved file.
pub struct Parsed {
    pub container: u64,
    pub items: Items,
    /// Every entry of the sid-bearing arrays, opaque ones included.
    pub live: BTreeSet<(String, u64)>,
    /// The harness's own digest of each non-opaque entry (see the module
    /// comment).
    pub digest: BTreeMap<(String, u64), u64>,
    /// The `sid` of each material, in dense order.
    pub materials: Vec<u64>,
    pub max_sid: u64,
}

fn is_opaque(array: &str, kind: Option<&str>) -> bool {
    match (array, kind) {
        ("guides", Some(k)) => !matches!(k, "line" | "point"),
        ("annotations", Some(k)) => !matches!(k, "linear" | "radial" | "leader"),
        _ => false,
    }
}

fn baseline_of(array: &str) -> &'static [&'static str] {
    raw::ENTRY_BASELINE
        .iter()
        .find(|(a, _)| *a == array)
        .map(|(_, k)| *k)
        .unwrap_or(&[])
}

/// The geometry buffer cut at its block list: the body length, the blocks.
/// The block list is the tail from which a count, tags and lengths parse
/// exactly to the end (the same scan `format_scan::block_tags` makes).
fn split_blocks(buf: &[u8]) -> (usize, Vec<(String, Vec<u8>)>) {
    if raw::buffer_version(buf).is_none_or(|v| v < 12) {
        return (buf.len(), Vec::new());
    }
    fn try_at(buf: &[u8], p: usize) -> Option<Vec<(String, Vec<u8>)>> {
        let count = u32::from_le_bytes(buf.get(p..p + 4)?.try_into().ok()?) as usize;
        if count == 0 || count > 64 {
            return None;
        }
        let mut at = p + 4;
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        for _ in 0..count {
            let tag: [u8; 4] = buf.get(at..at + 4)?.try_into().ok()?;
            if !tag.iter().all(|b| b.is_ascii_graphic()) {
                return None;
            }
            let tag = String::from_utf8(tag.to_vec()).ok()?;
            if out.last().is_some_and(|(prev, _)| *prev >= tag) {
                return None;
            }
            let len = u64::from_le_bytes(buf.get(at + 4..at + 12)?.try_into().ok()?) as usize;
            let payload = buf.get(at + 12..at.checked_add(12)?.checked_add(len)?)?;
            at += 12 + len;
            out.push((tag, payload.to_vec()));
        }
        (at == buf.len()).then_some(out)
    }
    (8..buf.len().saturating_sub(3))
        .find_map(|p| try_at(buf, p).map(|b| (p, b)))
        .unwrap_or((buf.len(), Vec::new()))
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// The array a `{kind, id}` node reference names.
fn array_of_kind(kind: &str) -> Option<&'static str> {
    ARRAYS.iter().copied().find(|a| {
        a.strip_suffix('s')
            .is_some_and(|k| k == kind || (kind == "component" && *a == "components"))
    })
}

type Dense = BTreeMap<&'static str, BTreeMap<u64, u64>>;

fn map_dense(v: &mut Value, dense: &Dense, array: &str) {
    if let Some(n) = v.as_u64()
        && let Some(sid) = dense.get(array).and_then(|m| m.get(&n))
    {
        *v = Value::from(*sid);
    }
}

fn walk(v: &mut Value, dense: &Dense) {
    match v {
        Value::Object(m) => {
            let target = m
                .get("kind")
                .and_then(Value::as_str)
                .and_then(array_of_kind);
            if let (Some(array), true) = (target, m.contains_key("id"))
                && let Some(id) = m.get_mut("id")
            {
                map_dense(id, dense, array);
            }
            for child in m.values_mut() {
                walk(child, dense);
            }
        }
        Value::Array(a) => {
            for child in a {
                walk(child, dense);
            }
        }
        _ => {}
    }
}

/// The dense-id fields of design section 4, by array and key.
const DENSE_FIELDS: &[(&str, &str, &str)] = &[
    ("objects", "base_material", "materials"),
    ("groups", "owner", "components"),
    ("instances", "def", "components"),
    ("instances", "owner", "components"),
    ("instances", "material", "materials"),
    ("sketches", "owner", "components"),
    ("sketches", "owner_object", "objects"),
    ("sketches", "owner_group", "groups"),
];

/// The geometry buffer body with each dense material id (a face's, its
/// back's, the base) replaced by the `sid` of the material it names, so the
/// digest of an object does not move when the palette is renumbered (a
/// material added or removed before the ones it uses). The buffer is
/// decoded and encoded again by the kernel's own codec against a scratch
/// palette; a body it will not decode stays as it is.
fn sid_materials(body: &[u8], dense: Option<&BTreeMap<u64, u64>>) -> Vec<u8> {
    let Some(dense) = dense.filter(|d| !d.is_empty()) else {
        return body.to_vec();
    };
    let mut scratch = Document::new();
    let mut ids: BTreeMap<u32, (kernel::MaterialId, u64)> = BTreeMap::new();
    for (d, sid) in dense {
        let m = scratch.add_material(kernel::Material::solid(
            format!("m{d}"),
            kernel::Rgba8::rgb(1, 2, 3),
        ));
        ids.insert(*d as u32, (m, *sid));
    }
    let Ok(obj) = kernel::Object::decode(body, &|d| ids.get(&d).map(|(m, _)| *m)) else {
        return body.to_vec();
    };
    obj.encode(&|m| {
        ids.values()
            .find(|(id, _)| *id == m)
            .map_or(u32::MAX - 1, |(_, sid)| *sid as u32)
    })
}

/// The digest of one entry: its saved text without the keys a fingerprint
/// leaves out, each dense id as the sid it names.
fn entry_digest(array: &str, text: &str, dense: &Dense, body: Option<&[u8]>) -> u64 {
    let mut v: Value = serde_json::from_str(text).expect("an entry is JSON");
    let baseline = baseline_of(array);
    if let Value::Object(m) = &mut v {
        m.retain(|k, _| {
            baseline.contains(&k.as_str())
                && !matches!(
                    k.as_str(),
                    "id" | "name" | "tags" | "hidden" | "locked" | "geometry"
                )
        });
        // The Library stamp's namespace is no part of the digest; an entry
        // whose only attributes were the stamp digests as one with none.
        if let Some(Value::Object(attrs)) = m.get_mut("attrs") {
            attrs.remove("hew.library");
            if attrs.is_empty() {
                m.remove("attrs");
            }
        }
        for (a, key, target) in DENSE_FIELDS {
            if *a == array
                && let Some(f) = m.get_mut(*key)
            {
                map_dense(f, dense, target);
            }
        }
        // `objects[].blends[].consumed[]` names the materials of faces it
        // replaced.
        if let Some(Value::Array(blends)) = m.get_mut("blends") {
            for b in blends {
                if let Some(Value::Array(consumed)) = b.get_mut("consumed") {
                    for c in consumed {
                        for key in ["material", "back_material"] {
                            if let Some(f) = c.get_mut(key) {
                                map_dense(f, dense, "materials");
                            }
                        }
                    }
                }
            }
        }
    }
    walk(&mut v, dense);
    let mut bytes = serde_json::to_string(&v).unwrap().into_bytes();
    if let Some(body) = body {
        bytes.extend_from_slice(body);
    }
    hash_of(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let zip = raw::read_zip(bytes)?;
    let manifest = &zip
        .iter()
        .find(|(n, _)| n == "manifest.json")
        .ok_or("no manifest")?
        .1;
    let text = std::str::from_utf8(manifest).map_err(|e| e.to_string())?;
    let root = raw::parse_spans(text)?;
    let num = |n: &Node| n.text(text).parse::<u64>().ok();
    let container = root
        .get("format_version")
        .and_then(num)
        .ok_or("no integer format_version")?;

    let mut dense: Dense = BTreeMap::new();
    for array in ARRAYS {
        if let Some(arr) = root.get(array) {
            for e in arr.items() {
                if let (Some(id), Some(sid)) =
                    (e.get("id").and_then(num), e.get("sid").and_then(num))
                {
                    dense.entry(array).or_default().insert(id, sid);
                }
            }
        }
    }

    let mut out = Parsed {
        container,
        items: Items::new(),
        live: BTreeSet::new(),
        digest: BTreeMap::new(),
        materials: Vec::new(),
        max_sid: 0,
    };
    for array in ARRAYS {
        let Some(arr) = root.get(array) else { continue };
        let baseline = baseline_of(array);
        for e in arr.items() {
            let Some(sid) = e.get("sid").and_then(num) else {
                continue;
            };
            out.max_sid = out.max_sid.max(sid);
            out.live.insert((array.to_string(), sid));
            if *array == "materials" {
                out.materials.push(sid);
            }
            let kind = e.get("kind").and_then(|n| raw::unquote(n.text(text)));
            if is_opaque(array, kind) {
                out.items.insert(
                    ItemId::Opaque {
                        array: array.to_string(),
                        sid,
                    },
                    e.text(text).as_bytes().to_vec(),
                );
                continue;
            }
            for key in e.keys() {
                if !baseline.contains(&key) && !(*array == "objects" && is_owned_key(key)) {
                    out.items.insert(
                        ItemId::Key {
                            array: array.to_string(),
                            sid,
                            key: key.to_string(),
                        },
                        e.get(key).unwrap().text(text).as_bytes().to_vec(),
                    );
                }
            }
            let mut body: Option<Vec<u8>> = None;
            if *array == "objects"
                && let Some(path) = e.get("geometry").and_then(|n| raw::unquote(n.text(text)))
                && let Some((_, buf)) = zip.iter().find(|(n, _)| n == path)
            {
                let (end, blocks) = split_blocks(buf);
                let mut b = buf[..end].to_vec();
                if b.len() >= 8 {
                    b[4..8].copy_from_slice(&11u32.to_le_bytes());
                }
                body = Some(sid_materials(&b, dense.get("materials")));
                for (tag, payload) in blocks {
                    out.items.insert(ItemId::Block { sid, tag }, payload);
                }
            }
            out.digest.insert(
                (array.to_string(), sid),
                entry_digest(array, e.text(text), &dense, body.as_deref()),
            );
        }
    }
    for key in root.keys() {
        if !raw::TOP_BASELINE.contains(&key) && key != "features" && key != "needs_hew" {
            out.items.insert(
                ItemId::Top {
                    key: key.to_string(),
                },
                root.get(key).unwrap().text(text).as_bytes().to_vec(),
            );
        }
    }
    for (name, bytes) in &zip {
        if !raw::is_baseline_entry(name) {
            out.items
                .insert(ItemId::Zip { path: name.clone() }, bytes.clone());
        }
    }
    Ok(out)
}

// ────────────────────────────────────────────────────────────── rendering

/// The text span of member `key` of the object `obj`, from the comma that
/// precedes it to the end of its value.
fn member_range(text: &str, obj: &Node, key: &str) -> (usize, usize) {
    let value = obj.get(key).expect("member");
    let key_at = text[..value.start]
        .rfind(&format!("\"{key}\""))
        .expect("key text");
    let comma = text[..key_at]
        .trim_end()
        .strip_suffix(',')
        .map(str::len)
        .expect("a post-baseline key follows a comma");
    (comma, value.end)
}

/// Writes `items` into `bytes` as a newer build would have, removing
/// whatever probe data `bytes` held first. `push` are new opaque entries
/// (array, entry text); `items` must list every opaque entry the file
/// has or will have (their text is not rewritten).
fn render(bytes: &[u8], items: &Items, push: &[(String, String)]) -> Result<Vec<u8>, String> {
    let zip = raw::read_zip(bytes)?;
    let mut text = String::from_utf8(
        zip.iter()
            .find(|(n, _)| n == "manifest.json")
            .ok_or("no manifest")?
            .1
            .clone(),
    )
    .map_err(|e| e.to_string())?;

    // Strip every post-baseline member (never from an opaque entry: its
    // keys are all post-baseline).
    let root = raw::parse_spans(&text)?;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for key in root.keys() {
        if !raw::TOP_BASELINE.contains(&key) {
            ranges.push(member_range(&text, &root, key));
        }
    }
    for (array, baseline) in raw::ENTRY_BASELINE {
        let Some(arr) = root.get(array) else { continue };
        for e in arr.items() {
            let kind = e.get("kind").and_then(|n| raw::unquote(n.text(&text)));
            if is_opaque(array, kind) {
                continue;
            }
            for key in e.keys() {
                if !baseline.contains(&key) && !is_owned_key(key) {
                    ranges.push(member_range(&text, e, key));
                }
            }
        }
    }
    ranges.sort_unstable_by_key(|r| std::cmp::Reverse(r.0));
    for (start, end) in ranges {
        text.replace_range(start..end, "");
    }

    // The zip, without blocks and claimed entries.
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, buf) in &zip {
        if !raw::is_baseline_entry(name) {
            continue;
        }
        if name.starts_with("geometry/") && raw::buffer_version(buf).is_some_and(|v| v >= 12) {
            let (end, _) = split_blocks(buf);
            let mut b = buf[..end].to_vec();
            b[4..8].copy_from_slice(&11u32.to_le_bytes());
            entries.push((name.clone(), b));
        } else {
            entries.push((name.clone(), buf.clone()));
        }
    }

    // The features table: each feature that has data here.
    let mut used: BTreeSet<&'static str> = BTreeSet::new();
    for (id, val) in items {
        used.insert(match id {
            ItemId::Key { key, .. } | ItemId::Top { key } => feature_of_key(key),
            ItemId::Block { tag, .. } => feature_of_tag(tag),
            ItemId::Zip { path } => feature_of_path(path),
            ItemId::Opaque { .. } => {
                let v: Value = serde_json::from_slice(val).map_err(|e| e.to_string())?;
                match v["kind"].as_str() {
                    Some("probe-keep") => "format-probe-keep",
                    Some("probe-tied") => "format-probe-tied",
                    other => return Err(format!("the harness has no opaque kind {other:?}")),
                }
            }
        });
    }

    let mut owned = false;
    for (feature, key) in OWNED {
        if root
            .get("objects")
            .is_some_and(|a| a.items().iter().any(|e| e.keys().contains(key)))
        {
            used.insert(feature);
            owned = true;
        }
    }
    let has_data = !items.is_empty() || owned;
    let mut edits = vec![Edit::FormatVersion(if has_data { 34 } else { 33 })];
    if has_data {
        edits.push(Edit::TopKey {
            key: "needs_hew".to_string(),
            raw: format!("\"{}\"", kernel::NEEDS_HEW_CONTAINER_34),
        });
        let table: Vec<String> = used
            .iter()
            .map(|name| {
                let s = spec(name);
                let claims: Vec<String> = s.claims.iter().map(|c| format!("\"{c}\"")).collect();
                let approx = if s.approx { ",\"approx\":true" } else { "" };
                format!(
                    "\"{}\":{{\"since\":\"{}\",\"rule\":\"{}\"{approx},\"claims\":[{}]}}",
                    s.name,
                    s.since,
                    s.rule,
                    claims.join(",")
                )
            })
            .collect();
        edits.push(Edit::TopKey {
            key: "features".to_string(),
            raw: format!("{{{}}}", table.join(",")),
        });
    }
    for (array, entry) in push {
        edits.push(Edit::PushEntry {
            array: array.clone(),
            raw: entry.clone(),
        });
    }
    let stripped = raw::parse_spans(&text)?;
    let index_of = |array: &str, sid: u64| -> Result<usize, String> {
        stripped
            .get(array)
            .ok_or(format!("no array {array}"))?
            .items()
            .iter()
            .position(|e| e.get("sid").and_then(|n| n.text(&text).parse::<u64>().ok()) == Some(sid))
            .ok_or(format!("no {array} entry {sid}"))
    };
    let mut blocks: BTreeMap<u64, Vec<(String, Vec<u8>)>> = BTreeMap::new();
    let mut claimed: Vec<(String, Vec<u8>)> = Vec::new();
    for (id, val) in items {
        match id {
            ItemId::Key { array, sid, key } => edits.push(Edit::EntryKey {
                array: array.clone(),
                index: index_of(array, *sid)?,
                key: key.clone(),
                raw: String::from_utf8(val.clone()).map_err(|e| e.to_string())?,
            }),
            ItemId::Top { key } => edits.push(Edit::TopKey {
                key: key.clone(),
                raw: String::from_utf8(val.clone()).map_err(|e| e.to_string())?,
            }),
            ItemId::Block { sid, tag } => blocks
                .entry(*sid)
                .or_default()
                .push((tag.clone(), val.clone())),
            ItemId::Zip { path } => claimed.push((path.clone(), val.clone())),
            ItemId::Opaque { .. } => {}
        }
    }
    let text = raw::inject(&text, &edits);

    let manifest = raw::parse_spans(&text)?;
    for (sid, list) in blocks {
        let i = index_of("objects", sid)?;
        let path = manifest.get("objects").unwrap().items()[i]
            .get("geometry")
            .and_then(|n| raw::unquote(n.text(&text)))
            .ok_or("object without a geometry path")?
            .to_string();
        let slot = entries
            .iter_mut()
            .find(|(n, _)| *n == path)
            .ok_or("object buffer missing")?;
        slot.1 = v12_buffer(&slot.1, &list);
    }
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, buf) in entries {
        if name == "manifest.json" {
            out.push((name, text.clone().into_bytes()));
        } else {
            out.push((name, buf));
        }
    }
    claimed.sort_by(|a, b| a.0.cmp(&b.0));
    out.extend(claimed);
    Ok(raw::write_zip(&out))
}

/// `bytes` with the manifest's `app_version` blanked, for comparing files
/// two builds saved.
pub fn blank_app_version(bytes: &[u8]) -> Vec<u8> {
    let Ok(mut zip) = raw::read_zip(bytes) else {
        return bytes.to_vec();
    };
    for (name, data) in &mut zip {
        if name == "manifest.json"
            && let Ok(text) = std::str::from_utf8(data)
            && let Some(at) = text.find("\"app_version\": \"")
        {
            let from = at + "\"app_version\": \"".len();
            if let Some(len) = text[from..].find('"') {
                let mut t = text.to_string();
                t.replace_range(from..from + len, "");
                *data = t.into_bytes();
            }
        }
    }
    raw::write_zip(&zip)
}

// ─────────────────────────────────────────────────────── the expectations

/// What `new` must hold of the probe data `old` held, by the D29 rules, and
/// nothing else besides.
pub fn expect(old: &Parsed, new: &Parsed) -> Result<(), String> {
    for (id, val) in &old.items {
        // `Some(true)` must be there, `Some(false)` must be gone, `None`
        // the harness cannot tell (no owner rule says so now: a renumbered
        // palette no longer moves an object's digest, see
        // [`sid_materials`]).
        let (what, expected): (String, Option<bool>) = match id {
            ItemId::Key { array, sid, key } => {
                let rule = applied(array, rule_of(spec(feature_of_key(key)).rule));
                (
                    format!("{array} {sid} key {key} ({rule:?})"),
                    owner_expect(old, new, array, *sid, rule),
                )
            }
            ItemId::Block { sid, tag } => {
                let rule = rule_of(spec(feature_of_tag(tag)).rule);
                (
                    format!("object {sid} block {tag} ({rule:?})"),
                    owner_expect(old, new, "objects", *sid, rule),
                )
            }
            ItemId::Top { key } => (format!("top key {key}"), Some(true)),
            ItemId::Zip { path } => (format!("zip entry {path}"), Some(true)),
            ItemId::Opaque { array, sid } => (format!("opaque {array} {sid}"), Some(true)),
        };
        let now = new.items.get(id);
        match (expected, now) {
            (Some(true), None) => return Err(format!("{what} was lost")),
            (Some(false), Some(_)) => return Err(format!("{what} survived")),
            (Some(true) | None, Some(v)) => {
                // Opaque entries are re-emitted whole; their text is
                // compared as JSON, not as bytes.
                let same = match id {
                    ItemId::Opaque { .. } => {
                        serde_json::from_slice::<Value>(v).ok()
                            == serde_json::from_slice::<Value>(val).ok()
                    }
                    _ => v == val,
                };
                if !same {
                    return Err(format!(
                        "{what} came back changed: {:?} became {:?}",
                        String::from_utf8_lossy(val),
                        String::from_utf8_lossy(v)
                    ));
                }
            }
            _ => {}
        }
    }
    for id in new.items.keys() {
        if !old.items.contains_key(id) {
            return Err(format!(
                "{id:?} appeared; no owner carried it (a copy has no row)"
            ));
        }
    }
    Ok(())
}

fn owner_expect(old: &Parsed, new: &Parsed, array: &str, sid: u64, rule: Rule) -> Option<bool> {
    let owner = (array.to_string(), sid);
    let live = new.live.contains(&owner);
    match rule {
        Rule::Keep | Rule::Readonly => Some(live),
        Rule::Tied => {
            if !live {
                Some(false)
            } else {
                Some(old.digest.get(&owner) == new.digest.get(&owner))
            }
        }
    }
}

/// A leftover (D27) may exist only for the reference key, and only when its
/// target is no longer an object of the file; and one must exist then.
fn check_leftovers(doc: &Document, p: &Parsed) -> Result<(), String> {
    let target_of = |v: &[u8]| String::from_utf8_lossy(v).trim().parse::<u64>().ok();
    let gone = |v: &[u8]| match target_of(v) {
        Some(t) => !p.live.contains(&("objects".to_string(), t)),
        None => true,
    };
    let mut expected: BTreeSet<u64> = BTreeSet::new();
    for (id, v) in &p.items {
        if let ItemId::Key { array, sid, key } = id
            && array == "objects"
            && key == REF_KEY
            && gone(v)
        {
            expected.insert(*sid);
        }
    }
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    for l in &doc.newer_data().leftovers {
        if l.feature != REF_FEATURE {
            return Err(format!("a leftover for feature {}", l.feature));
        }
        let Some(owner) = l.owner_sid else {
            return Err("a reference leftover with no owner".to_string());
        };
        let Some(v) = p.items.get(&ItemId::Key {
            array: "objects".to_string(),
            sid: owner,
            key: REF_KEY.to_string(),
        }) else {
            return Err(format!(
                "a leftover for owner {owner}, which has no reference key"
            ));
        };
        if !gone(v) {
            return Err(format!(
                "a leftover for owner {owner} whose target {} is live",
                String::from_utf8_lossy(v)
            ));
        }
        seen.insert(owner);
    }
    if seen != expected {
        return Err(format!(
            "leftovers {seen:?} where the references with a missing target are {expected:?}"
        ));
    }
    Ok(())
}

// ───────────────────────────────────────────────────────────── the model

thread_local! {
    /// The probe data of the file the document under test was loaded from.
    static MODEL: RefCell<Option<Parsed>> = const { RefCell::new(None) };
}

/// Forget the model: a case starts with a document that carries nothing.
pub fn reset() {
    MODEL.with(|m| *m.borrow_mut() = None);
}

/// Whether the document under test has been given probe data.
pub fn active() -> bool {
    MODEL.with(|m| m.borrow().is_some())
}

/// Where the gate wants the files this run wrote (`HEW_CARRY_GATE_OUT`).
fn gate_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("HEW_CARRY_GATE_OUT").map(std::path::PathBuf::from)
}

/// The reduced stream the previous-release gate runs (W6): `Some(cases)`
/// when `HEW_CARRY_GATE_OUT` names an output directory. Every file the
/// stream saves while probe data is in play is written there as
/// `<hash>.hew`. `HEW_CARRY_GATE_CASES` sets the case count (default 24).
pub fn gate_cases() -> Option<u32> {
    gate_dir()?;
    Some(
        std::env::var("HEW_CARRY_GATE_CASES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(24),
    )
}

fn gate_dump(bytes: &[u8]) {
    let Some(dir) = gate_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{:016x}.hew", hash_of(bytes)));
    if !path.exists() {
        let _ = std::fs::write(path, bytes);
    }
}

/// The main check, after any op: the document's saved bytes against the
/// model (D15), and the refused set on its read-only nodes. A document
/// that was never given probe data passes.
pub fn check_main(doc: &Document) -> Result<(), String> {
    if !doc.session_stack().is_empty() {
        return Ok(());
    }
    if !active() {
        // The previous-release gate also reads the files with blend sides
        // or picks.
        if gate_dir().is_some() {
            let bytes = doc.save();
            if !owned_in(&bytes)?.is_empty() {
                gate_dump(&bytes);
            }
        }
        return Ok(());
    }
    let bytes = doc.save();
    let now = parse(&bytes)?;
    MODEL.with(|m| expect(m.borrow().as_ref().unwrap(), &now))?;
    Document::load(&bytes).map_err(|e| format!("a file carrying probe data was refused: {e}"))?;
    gate_dump(&bytes);
    check_refusals(doc, &now, false)
}

/// The masked branch (see the module comment). `extra` applies further ops
/// to the masked document.
pub fn check_branch(
    doc: &Document,
    extra: &mut dyn FnMut(&mut Document) -> Result<(), String>,
) -> Result<(), String> {
    if !doc.session_stack().is_empty() {
        return Ok(());
    }
    check_owned_branch(doc, extra)?;
    if !active() {
        return Ok(());
    }
    let bytes = doc.save();
    let before = parse(&bytes)?;
    if before.items.is_empty() {
        return Ok(());
    }
    let mut masked = Document::load_masked(&bytes, MASK)
        .map_err(|e| format!("a masked load of a file carrying probe data was refused: {e}"))?;
    let resaved = masked.save();
    if blank_app_version(&resaved) != blank_app_version(&bytes) {
        let (a, b) = (parse(&bytes)?, parse(&resaved)?);
        return Err(format!(
            "an untouched masked round trip changed the file (items before {:?}, after {:?})",
            a.items.keys().collect::<Vec<_>>(),
            b.items.keys().collect::<Vec<_>>()
        ));
    }
    masked.set_torture_mode(true);
    // Masked, every `readonly` probe freezes its owner.
    check_refusals(&masked, &before, true)?;
    extra(&mut masked)?;
    if !masked.session_stack().is_empty() {
        // A save is taken between sessions only.
        return Ok(());
    }
    let after_bytes = masked.save();
    let after = parse(&after_bytes)?;
    expect(&before, &after).map_err(|e| format!("after a masked edit: {e}"))?;
    let unmasked = Document::load(&after_bytes)
        .map_err(|e| format!("the masked save was refused on an unmasked load: {e}"))?;
    check_leftovers(&unmasked, &after)?;
    gate_dump(&bytes);
    gate_dump(&after_bytes);
    Ok(())
}

/// The `objects` entries of `bytes`, parsed.
fn object_entries(bytes: &[u8]) -> Result<Vec<Value>, String> {
    let zip = raw::read_zip(bytes)?;
    let manifest = &zip
        .iter()
        .find(|(n, _)| n == "manifest.json")
        .ok_or("no manifest")?
        .1;
    let v: Value = serde_json::from_slice(manifest).map_err(|e| e.to_string())?;
    Ok(v.get("objects")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

/// The owned features (blend sides, blend picks) some object entry of
/// `bytes` has.
fn owned_in(bytes: &[u8]) -> Result<Vec<&'static str>, String> {
    let entries = object_entries(bytes)?;
    Ok(OWNED
        .iter()
        .filter(|(_, key)| entries.iter().any(|e| e.get(*key).is_some()))
        .map(|(feature, _)| *feature)
        .collect())
}

/// The `blend_picks` of each object entry of `bytes` that has one, by its
/// `sid`.
fn saved_picks(bytes: &[u8]) -> Result<BTreeMap<u64, Value>, String> {
    Ok(object_entries(bytes)?
        .iter()
        .filter_map(|e| Some((e.get("sid")?.as_u64()?, e.get(PICKS_KEY)?.clone())))
        .collect())
}

/// The blend picks a save writes come back from a load: the loaded
/// document saves the same `blend_picks` on the same objects, with no
/// leftover for them.
fn check_picks_round_trip(bytes: &[u8]) -> Result<(), String> {
    let picks = saved_picks(bytes)?;
    if picks.is_empty() {
        return Ok(());
    }
    let back =
        Document::load(bytes).map_err(|e| format!("a file with blend picks was refused: {e}"))?;
    if back
        .newer_data()
        .leftovers
        .iter()
        .any(|l| l.feature == PICKS_FEATURE)
    {
        return Err("blend picks this build wrote are a leftover on its own load".to_string());
    }
    let again = saved_picks(&back.save())?;
    if again != picks {
        return Err(format!(
            "blend picks changed through a load: {picks:?} became {again:?}"
        ));
    }
    Ok(())
}

/// The blend picks `doc` saves round-trip ([`check_picks_round_trip`]);
/// then a file with blend sides or picks in the hands of a build that does
/// not know one of them, for each such feature in the file: untouched, its
/// save is the same file; after `extra`'s edits the build that does know
/// them loads that save with no leftover for it (an edited object has
/// dropped the key, an untouched one's still fits).
fn check_owned_branch(
    doc: &Document,
    extra: &mut dyn FnMut(&mut Document) -> Result<(), String>,
) -> Result<(), String> {
    let bytes = doc.save();
    check_picks_round_trip(&bytes)?;
    for feature in owned_in(&bytes)? {
        let mut masked = Document::load_masked(&bytes, &[feature])
            .map_err(|e| format!("a load without {feature} was refused: {e}"))?;
        if blank_app_version(&masked.save()) != blank_app_version(&bytes) {
            return Err(format!(
                "an untouched round trip without {feature} changed the file"
            ));
        }
        masked.set_torture_mode(true);
        extra(&mut masked)?;
        if !masked.session_stack().is_empty() {
            continue;
        }
        let after = masked.save();
        let back = Document::load(&after)
            .map_err(|e| format!("the save of a build without {feature} was refused: {e}"))?;
        if let Some(l) = back
            .newer_data()
            .leftovers
            .iter()
            .find(|l| l.feature == feature)
        {
            return Err(format!(
                "{feature} saved by a build without it no longer fits object {:?}",
                l.owner_sid
            ));
        }
        if active() || gate_dir().is_some() {
            gate_dump(&after);
        }
    }
    Ok(())
}

// ──────────────────────────────────────────────────────── the refused set

fn node_of_sid(doc: &Document, sid: u64) -> Option<NodeId> {
    doc.sids()
        .find(|(_, s)| *s == sid)
        .and_then(|(e, _)| match e {
            kernel::EntityRef::Object(o) => doc.object(*o).map(|_| NodeId::Object(*o)),
            kernel::EntityRef::Group(g) => doc.group_members(*g).map(|_| NodeId::Group(*g)),
            kernel::EntityRef::Instance(i) => doc.instance_def(*i).map(|_| NodeId::Instance(*i)),
            _ => None,
        })
}

fn refused_with_freeze(r: Result<(), DocumentError>) -> Result<(), String> {
    match r {
        Err(DocumentError::NewerNode { .. } | DocumentError::LockedNode { .. }) => Ok(()),
        Err(e) => Err(format!("refused with {e:?}")),
        Ok(()) => Err("allowed".to_string()),
    }
}

/// Every node of `p` that carries `readonly` data is frozen, refuses what
/// the lock oracle's refused set holds with `NewerNode` or `LockedNode`,
/// and a loose one can be deleted.
pub fn check_refusals(doc: &Document, p: &Parsed, masked: bool) -> Result<(), String> {
    // What freezes depends on the build: the registry's `readonly` probe
    // is a feature this build knows unless it is masked.
    let freezes = |name: &str| {
        matches!(name, "fuzz_ro" | "FZRO") || (masked && matches!(name, "probe_readonly" | "PRRO"))
    };
    let mut readonly: Vec<(String, u64)> = Vec::new();
    for id in p.items.keys() {
        match id {
            ItemId::Key { array, sid, key }
                if freezes(key) && (array == "objects" || array == "groups") =>
            {
                readonly.push((array.clone(), *sid));
            }
            ItemId::Block { sid, tag } if freezes(tag) => {
                readonly.push(("objects".to_string(), *sid));
            }
            _ => {}
        }
    }
    readonly.sort();
    readonly.dedup();
    let user_locked = kernel_any_user_lock(doc);
    for (array, sid) in readonly.into_iter().take(3) {
        let Some(node) = node_of_sid(doc, sid) else {
            continue;
        };
        if doc.node_frozen(node).is_none() {
            return Err(format!(
                "{array} {sid} carries readonly data and is not frozen"
            ));
        }
        let hash = doc.state_hash();
        type Op = Box<dyn Fn(&mut Document) -> Result<(), DocumentError>>;
        let mut ops: Vec<(&str, Op)> = vec![
            (
                "rename",
                Box::new(move |d| d.set_node_name(node, Some("x".into())).map(|_| ())),
            ),
            (
                "tag",
                Box::new(move |d| d.add_node_tag(node, vec!["t".into()]).map(|_| ())),
            ),
            (
                "cut",
                Box::new(move |d| d.cut_selection(&[node]).map(|_| ())),
            ),
            (
                "make component",
                Box::new(move |d| d.make_component(&[node]).map(|_| ())),
            ),
            ("rescale", Box::new(|d| d.rescale_document(2.0).map(|_| ()))),
        ];
        let shift = Transform::translation(Vec3::new(1.0, 0.0, 0.0));
        match node {
            NodeId::Object(o) => {
                ops.push((
                    "move",
                    Box::new(move |d| d.transform_object(o, &shift).map(|_| ())),
                ));
                if let Some(face) = doc.object(o).and_then(|obj| obj.faces().keys().next()) {
                    ops.push((
                        "push/pull",
                        Box::new(move |d| {
                            d.apply_object_op(
                                o,
                                KernelOp::PushPull {
                                    face,
                                    distance: 0.5,
                                },
                            )
                            .map(|_| ())
                        }),
                    ));
                }
            }
            NodeId::Group(g) => {
                ops.push((
                    "move",
                    Box::new(move |d| d.transform_group(g, &shift).map(|_| ())),
                ));
            }
            NodeId::Instance(_) => {}
        }
        // A definition's member is not a world operand: the structural and
        // transform ops refuse it with their own error (`Unknown*`) before
        // they look at freezes (the edit still must not succeed).
        let member = matches!(node, NodeId::Object(o) if doc.object_owner_component(o).is_some());
        for (what, op) in ops {
            let mut clone = doc.clone();
            let r = op(&mut clone);
            let not_world = matches!(
                &r,
                Err(e) if format!("{e:?}").starts_with("Unknown")
            );
            if (member || not_world) && what != "rescale" && r.is_err() {
                continue;
            }
            refused_with_freeze(r)
                .map_err(|e| format!("{what} of the read-only {array} {sid}: {e}"))?;
            if clone.state_hash() != hash {
                return Err(format!(
                    "{what} of the read-only {array} {sid} changed the document"
                ));
            }
        }
        // Delete: allowed on a loose node when no user lock is anywhere
        // (D20.2); otherwise refused only for a frozen reason.
        let mut clone = doc.clone();
        let loose = doc.node_parent(node).is_none()
            && match node {
                NodeId::Object(o) => doc.object_owner_component(o).is_none(),
                _ => true,
            };
        match clone.delete_node(node) {
            Ok(_) => {}
            Err(DocumentError::NewerNode { .. } | DocumentError::LockedNode { .. })
                if !loose || user_locked => {}
            // Not a world node (a definition's member): its own error.
            Err(e) if !loose || format!("{e:?}").starts_with("Unknown") => {}
            Err(e) => {
                return Err(format!(
                    "delete of the loose read-only {array} {sid} was refused: {e:?}"
                ));
            }
        }
    }
    // A placement of a read-only definition: no explode.
    for id in p.items.keys() {
        let ItemId::Key { array, sid, key } = id else {
            continue;
        };
        if array != "components" || !freezes(key) {
            continue;
        }
        let Some(def) = doc
            .sids()
            .find(|(_, s)| *s == *sid)
            .and_then(|(e, _)| match e {
                kernel::EntityRef::Component(c) => Some(*c),
                _ => None,
            })
        else {
            continue;
        };
        if let Some(inst) = doc
            .instance_ids()
            .into_iter()
            .find(|i| doc.instance_def(*i) == Some(def))
        {
            let mut clone = doc.clone();
            refused_with_freeze(clone.explode_instance(inst).map(|_| ())).map_err(|e| {
                format!("explode of a placement of the read-only component {sid}: {e}")
            })?;
        }
    }
    Ok(())
}

fn kernel_any_user_lock(doc: &Document) -> bool {
    all_live_nodes(doc)
        .into_iter()
        .any(|n| doc.node_frozen_by_lock(n).is_some())
}

fn all_live_nodes(doc: &Document) -> Vec<NodeId> {
    let mut v: Vec<NodeId> = doc
        .live_object_ids()
        .into_iter()
        .map(NodeId::Object)
        .collect();
    v.extend(doc.group_ids().into_iter().map(NodeId::Group));
    v.extend(doc.instance_ids().into_iter().map(NodeId::Instance));
    v
}

// ──────────────────────────────────────────────────────────────── the ops

/// A fuzz op on the document's carried data. Selectors resolve against what
/// the document holds when the op runs.
#[derive(Debug, Clone)]
pub enum ProbeOp {
    /// Write one probe item: an owner (or the document, when `owner` falls
    /// past the last one) and which of its feature choices; `v` varies the
    /// value.
    Set { owner: usize, what: usize, v: u32 },
    /// Remove one item the file carries.
    Clear { sel: usize },
    /// Copy a node that carries probe data by one of the design's
    /// duplication paths, and require the copy to be plain.
    Copy { sel: usize, path: u8 },
    /// Edit a node that carries probe data: a push/pull or a move (the
    /// geometry changes), a rename or a tag (it does not), or a delete
    /// followed by an undo, or the deletion of the target of a reference
    /// (`how` 5, left deleted; 6, then undone). The main check then holds
    /// the saved bytes to the digest rule.
    Touch { sel: usize, how: u8 },
}

pub fn arb_probe_op() -> impl Strategy<Value = ProbeOp> {
    prop_oneof![
        6 => (any::<usize>(), any::<usize>(), any::<u32>())
            .prop_map(|(owner, what, v)| ProbeOp::Set { owner, what, v }),
        1 => any::<usize>().prop_map(|sel| ProbeOp::Clear { sel }),
        2 => (any::<usize>(), any::<u8>()).prop_map(|(sel, path)| ProbeOp::Copy { sel, path }),
        // Rename, delete with undo and the deletion of a reference's target
        // are the touches that carry the most rules; they come up most.
        4 => (
            any::<usize>(),
            prop_oneof![
                1 => Just(0u8),
                1 => Just(1u8),
                3 => Just(2u8),
                1 => Just(3u8),
                3 => Just(4u8),
                2 => Just(5u8),
                2 => Just(6u8),
            ],
        )
            .prop_map(|(sel, how)| ProbeOp::Touch { sel, how }),
    ]
}

fn raw_value(v: u32) -> String {
    match v % 4 {
        0 => format!("{{\"v\":{v}}}"),
        1 => format!("[{v}, {{\"n\": \"x\\u00e9\\\"\"}}, 1.50]"),
        2 => format!("\"s{v}\""),
        _ => format!("{{ \"a\" : {v} ,\"b\":[ ] }}"),
    }
}

/// The feature choices of an owner kind: (key or block tag, is a block).
fn choices(array: &str) -> &'static [(&'static str, bool)] {
    match array {
        "objects" => &[
            ("probe_keep", false),
            ("probe_tied", false),
            ("probe_readonly", false),
            ("probe_approx", false),
            (REF_KEY, false),
            ("PRTI", true),
            ("PRRO", true),
            ("PRAP", true),
            ("fuzz_ro", false),
            ("FZRO", true),
        ],
        "groups" | "components" => &[
            ("probe_keep", false),
            ("probe_tied", false),
            ("probe_readonly", false),
            ("fuzz_ro", false),
        ],
        "instances" | "sketches" | "guides" | "materials" => &[
            ("probe_keep", false),
            ("probe_tied", false),
            ("fuzz_ro", false),
        ],
        _ => &[("probe_keep", false), ("probe_tied", false)],
    }
}

/// Applies a probe op to the document under test. A set or a clear
/// replaces the document with one loaded from the edited bytes and resets
/// the model; a copy leaves the document in place.
pub fn apply_probe(doc: &mut Document, op: &ProbeOp) -> Result<(), String> {
    if !doc.session_stack().is_empty() {
        return Ok(());
    }
    let bytes = doc.save();
    let p = parse(&bytes)?;
    let mut items = p.items.clone();
    let mut push: Vec<(String, String)> = Vec::new();
    match op {
        ProbeOp::Set { owner, what, v } => {
            let owners: Vec<&(String, u64)> = p
                .live
                .iter()
                .filter(|o| {
                    !items.contains_key(&ItemId::Opaque {
                        array: o.0.clone(),
                        sid: o.1,
                    })
                })
                .collect();
            let o = owner % (owners.len() + 1);
            if o == owners.len() {
                // The document: a top-level key, a zip entry, or an
                // opaque guide or annotation.
                match what % 8 {
                    0 | 1 => {
                        let key = if what % 8 == 0 {
                            "probe_keep"
                        } else {
                            "probe_tied"
                        };
                        items.insert(
                            ItemId::Top {
                                key: key.to_string(),
                            },
                            raw_value(*v).into_bytes(),
                        );
                    }
                    2 | 3 => {
                        let dir = if what % 8 == 2 {
                            "probe-keep"
                        } else {
                            "probe-tied"
                        };
                        items.insert(
                            ItemId::Zip {
                                path: format!("{dir}/f{}.bin", v % 3),
                            },
                            format!("zip payload {v}").into_bytes(),
                        );
                    }
                    n => {
                        let kind = if n % 2 == 0 {
                            "probe-keep"
                        } else {
                            "probe-tied"
                        };
                        let array = if n < 6 { "guides" } else { "annotations" };
                        let sid = p.max_sid + 1 + push.len() as u64;
                        let entry = format!(
                            "{{\"sid\":{sid},\"kind\":\"{kind}\",\"payload\":[{},2,3]}}",
                            v % 10
                        );
                        items.insert(
                            ItemId::Opaque {
                                array: array.to_string(),
                                sid,
                            },
                            entry.clone().into_bytes(),
                        );
                        push.push((array.to_string(), entry));
                    }
                }
            } else {
                let (array, sid) = owners[o].clone();
                let list = choices(&array);
                let (name, is_block) = list[what % list.len()];
                if is_block {
                    items.insert(
                        ItemId::Block {
                            sid,
                            tag: name.to_string(),
                        },
                        format!("block {name} {v}").into_bytes(),
                    );
                } else {
                    let value = if name == REF_KEY {
                        let objs: Vec<u64> = p
                            .live
                            .iter()
                            .filter(|(a, _)| a == "objects")
                            .map(|(_, s)| *s)
                            .collect();
                        if v % 3 == 0 || objs.is_empty() {
                            (900_000 + u64::from(*v % 7)).to_string()
                        } else {
                            objs[*v as usize % objs.len()].to_string()
                        }
                    } else {
                        raw_value(*v)
                    };
                    items.insert(
                        ItemId::Key {
                            array,
                            sid,
                            key: name.to_string(),
                        },
                        value.into_bytes(),
                    );
                }
            }
        }
        ProbeOp::Clear { sel } => {
            let ids: Vec<ItemId> = items
                .keys()
                .filter(|k| !matches!(k, ItemId::Opaque { .. }))
                .cloned()
                .collect();
            if ids.is_empty() {
                return Ok(());
            }
            items.remove(&ids[sel % ids.len()]);
        }
        ProbeOp::Copy { sel, path } => return copy_path(doc, &p, *sel, *path),
        ProbeOp::Touch { sel, how } => return touch(doc, &p, *sel, *how),
    }
    if items == p.items && push.is_empty() {
        return Ok(());
    }
    let edited = render(&bytes, &items, &push)?;
    let expected = parse(&edited)?;
    let mut loaded = Document::load(&edited)
        .map_err(|e| format!("a file carrying probe data was refused ({op:?}): {e}"))?;
    let resaved = loaded.save();
    let now = parse(&resaved)?;
    // The injected data came through the loader and the writer untouched.
    expect(&expected, &now).map_err(|e| format!("after loading injected data: {e}"))?;
    if now.items.len() != expected.items.len() {
        return Err("the loader dropped or invented data".to_string());
    }
    gate_dump(&edited);
    loaded.set_torture_mode(true);
    *doc = loaded;
    MODEL.with(|m| *m.borrow_mut() = Some(now));
    Ok(())
}

/// The nodes of `doc` that carry probe data in `p`.
fn carriers(doc: &Document, p: &Parsed) -> Vec<NodeId> {
    let mut nodes: Vec<NodeId> = Vec::new();
    for id in p.items.keys() {
        if let ItemId::Key { sid, .. } | ItemId::Block { sid, .. } = id
            && let Some(n) = node_of_sid(doc, *sid)
            && !nodes.contains(&n)
        {
            nodes.push(n);
        }
    }
    nodes
}

/// The touch op (see [`ProbeOp::Touch`]). Refusals are legal answers.
fn touch(doc: &mut Document, p: &Parsed, sel: usize, how: u8) -> Result<(), String> {
    let nodes = carriers(doc, p);
    if nodes.is_empty() {
        return Ok(());
    }
    let node = nodes[sel % nodes.len()];
    match (how % 7, node) {
        (0, NodeId::Object(o)) => {
            if let Some(face) = doc.object(o).and_then(|obj| obj.faces().keys().next()) {
                let _ = doc.apply_object_op(
                    o,
                    KernelOp::PushPull {
                        face,
                        distance: 0.25,
                    },
                );
            }
        }
        (1, NodeId::Object(o)) => {
            let _ = doc.transform_object(o, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)));
        }
        (1, NodeId::Group(g)) => {
            let _ = doc.transform_group(g, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)));
        }
        (1, NodeId::Instance(i)) => {
            let _ = doc.transform_instance(i, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)));
        }
        (2, n) => {
            let _ = doc.set_node_name(n, Some("touched".to_string()));
        }
        (3, n) => {
            let _ = doc.add_node_tag(n, vec!["touched".to_string()]);
        }
        (h @ (5 | 6), _) => {
            // The target of a reference: gone (and, for 6, back). The
            // reference's owner keeps its data (`keep`); a leftover is only
            // for the unmasked load of a file whose target is missing.
            let targets: Vec<u64> = p
                .items
                .iter()
                .filter_map(|(id, v)| match id {
                    ItemId::Key { key, .. } if key == REF_KEY => {
                        String::from_utf8_lossy(v).trim().parse().ok()
                    }
                    _ => None,
                })
                .collect();
            let Some(target) = targets
                .get(sel % targets.len().max(1))
                .and_then(|t| node_of_sid(doc, *t))
            else {
                return Ok(());
            };
            if doc.delete_node(target).is_ok() {
                let gone = parse(&doc.save())?;
                expect(p, &gone).map_err(|e| format!("with a reference's target deleted: {e}"))?;
                if h == 6 {
                    let _ = doc.undo();
                }
            }
        }
        (_, n) => {
            if doc.delete_node(n).is_ok() {
                // The data is not written while the owner is deleted, and
                // is written again once undo restores it.
                let gone = parse(&doc.save())?;
                expect(p, &gone).map_err(|e| format!("with the owner deleted: {e}"))?;
                let _ = doc.undo();
            }
        }
    }
    Ok(())
}

/// The sids that own a row of the carry table. A copy path may give no sid
/// a row it did not have (a `tied` row copied would not show in the saved
/// bytes, its fingerprint never matching, so the table is read here).
fn row_sids(doc: &Document) -> BTreeSet<u64> {
    doc.carry()
        .rows()
        .filter_map(|(k, _)| match k {
            kernel::carry::CarryKey::Sid(s) => Some(*s),
            kernel::carry::CarryKey::Document => None,
        })
        .collect()
}

/// The number of copy paths [`copy_path`] runs.
const COPY_PATHS: u8 = 14;

/// The copy op: a copy made by one of the duplication paths of section 4
/// holds no row. Same-document copies run on the document itself and the
/// main check sees any data on a new sid (and the table must hold no row it
/// did not hold before); the cross-document ones assert on the copy's own
/// bytes.
fn copy_path(doc: &mut Document, p: &Parsed, sel: usize, path: u8) -> Result<(), String> {
    let mut nodes = carriers(doc, p);
    if nodes.is_empty() {
        nodes = all_live_nodes(doc);
    }
    if nodes.is_empty() {
        return Ok(());
    }
    let node = nodes[sel % nodes.len()];
    let shift = Transform::translation(Vec3::new(0.5, 0.5, 0.0));
    let policy = if sel.is_multiple_of(2) {
        LinkPolicy::Independent
    } else {
        LinkPolicy::Linked
    };
    let rows_before = row_sids(doc);
    let plain_item = |item: &Document, what: &str| -> Result<(), String> {
        if !item.carry().is_empty() {
            return Err(format!("{what} holds rows"));
        }
        let carried = parse(&item.save())?;
        if !carried.items.is_empty() {
            return Err(format!(
                "{what} carries {:?}",
                carried.items.keys().collect::<Vec<_>>()
            ));
        }
        Ok(())
    };
    let opts = |origin: Option<String>| kernel::InsertOptions {
        pose: Transform::IDENTITY,
        provenance: None,
        origin,
        drawing: kernel::DrawingInsert::Skip,
        hidden_objects: Default::default(),
    };
    match path % COPY_PATHS {
        0 => {
            let _ = doc.duplicate_node(node, &shift, LinkPolicy::Independent);
        }
        1 => {
            let _ = doc.duplicate_node(node, &shift, LinkPolicy::Linked);
        }
        2 => {
            if let NodeId::Instance(i) = node {
                let _ = doc.make_unique(i);
            }
        }
        3 => {
            if let NodeId::Instance(i) = node {
                let _ = doc.explode_instance(i);
            }
        }
        4 | 5 => {
            if let Ok(item) = doc.extract_item(&[node], path % COPY_PATHS == 5) {
                plain_item(&item, "an extracted selection")?;
            }
        }
        6 => {
            let mut fresh = Document::new();
            if fresh.insert_document(doc, &opts(None)).is_ok() {
                plain_item(&fresh, "a document inserted into another")?;
            }
        }
        7 => {
            let n = std::num::NonZeroU32::new(1 + (sel % 2) as u32).unwrap();
            let _ = doc.duplicate_nodes_array(&[node], &shift, n, policy);
        }
        8 => {
            let second = Transform::translation(Vec3::new(-0.5, 1.0, 0.0));
            let _ = doc.duplicate_nodes_placements(&[node], &[shift, second], policy);
        }
        9 => {
            // The mixed form, over the whole selection a user could make:
            // every carrier at once.
            let _ = doc.duplicate_mixed_placements(&nodes, &[], &[shift], policy);
        }
        10 => {
            if let NodeId::Instance(i) = node {
                let _ = doc.unlink_copies(&[i]);
            }
        }
        11 => {
            let instances: Vec<kernel::InstanceId> = nodes
                .iter()
                .filter_map(|n| match n {
                    NodeId::Instance(i) => Some(*i),
                    _ => None,
                })
                .collect();
            if !instances.is_empty() {
                let _ = doc.explode_instances(&instances);
            }
        }
        12 => {
            // Copy and paste in the same document: the clipboard item,
            // inserted back with the same origin so a definition is linked.
            if let Ok(item) = doc.extract_clipboard_item(&[node], "carry-oracle") {
                plain_item(&item, "a clipboard item")?;
                let _ = doc.insert_document(&item, &opts(Some("carry-oracle".to_string())));
            }
        }
        _ => {
            // A library-style insert of an extracted, wrapped item into the
            // same document.
            if let Ok(item) = doc.extract_item(&[node], true) {
                plain_item(&item, "a wrapped item")?;
                let _ = doc.insert_document(&item, &opts(None));
            }
        }
    }
    if !doc.session_stack().is_empty() {
        return Ok(());
    }
    let after = row_sids(doc);
    if let Some(new) = after.difference(&rows_before).next() {
        return Err(format!(
            "copy path {} gave sid {new} a row (rows {rows_before:?} became {after:?})",
            path % COPY_PATHS
        ));
    }
    Ok(())
}

// ──────────────────────────────────────────────────── the oracle's own specs

#[cfg(test)]
mod self_test {
    use super::*;
    use crate::common::future_file as ff;

    fn doc_with(op: &[ProbeOp]) -> Document {
        let mut doc = Document::new();
        ff::board(&mut doc, 0.0);
        ff::board(&mut doc, 2.0);
        ff::board(&mut doc, 4.0);
        reset();
        for o in op {
            apply_probe(&mut doc, o).expect("a probe op applies");
        }
        doc
    }

    fn set(owner: usize, what: usize, v: u32) -> ProbeOp {
        ProbeOp::Set { owner, what, v }
    }

    #[test]
    fn injected_data_survives_and_is_checked() {
        // Owners are listed in (array, sid) order: objects 1, 3, 5.
        let doc = doc_with(&[
            set(0, 0, 1), // keep key on box 1
            set(1, 1, 2), // tied key on box 2
            set(2, 5, 3), // tied block on box 3
            set(99, 0, 4),
        ]);
        assert!(active());
        check_main(&doc).unwrap();
        check_branch(&doc, &mut |_| Ok(())).unwrap();
    }

    #[test]
    fn a_dropped_tied_item_is_seen_and_an_edit_drops_it() {
        let mut doc = doc_with(&[set(1, 1, 2), set(1, 0, 5)]);
        check_main(&doc).unwrap();
        let old = parse(&doc.save()).unwrap();
        assert_eq!(old.items.len(), 2);
        // An oracle that does not see a tied item lost when it should stay.
        let mut lost = parse(&doc.save()).unwrap();
        lost.items
            .retain(|id, _| !matches!(id, ItemId::Key { key, .. } if key == "probe_tied"));
        assert!(expect(&old, &lost).unwrap_err().contains("lost"));
        // And one that does not see data survive when it should be gone.
        let mut doc2 = doc.clone();
        let o = doc2.live_object_ids()[1];
        let f = doc2.object(o).unwrap().faces().keys().next().unwrap();
        doc2.apply_object_op(
            o,
            KernelOp::PushPull {
                face: f,
                distance: 0.5,
            },
        )
        .unwrap();
        let after = parse(&doc2.save()).unwrap();
        assert!(
            !after
                .items
                .keys()
                .any(|k| matches!(k, ItemId::Key { key, .. } if key == "probe_tied"))
        );
        assert!(
            after
                .items
                .keys()
                .any(|k| matches!(k, ItemId::Key { key, .. } if key == "probe_keep"))
        );
        expect(&old, &after).unwrap();
        assert!(
            expect(&old, &old_with_tied_kept(&old, &after))
                .unwrap_err()
                .contains("survived")
        );
        check_main(&doc2).unwrap();
        // Undone to the loaded state, the tied item is written again.
        doc2.undo().unwrap();
        check_main(&doc2).unwrap();
        assert_eq!(parse(&doc2.save()).unwrap().items.len(), 2);
        // A rename keeps it (digest ignores names).
        let n = NodeId::Object(doc.live_object_ids()[1]);
        doc.set_node_name(n, Some("renamed".into())).unwrap();
        check_main(&doc).unwrap();
        assert_eq!(parse(&doc.save()).unwrap().items.len(), 2);
    }

    fn old_with_tied_kept(old: &Parsed, after: &Parsed) -> Parsed {
        Parsed {
            container: after.container,
            items: old.items.clone(),
            live: after.live.clone(),
            digest: after.digest.clone(),
            materials: after.materials.clone(),
            max_sid: after.max_sid,
        }
    }

    #[test]
    fn readonly_nodes_hold_the_refused_set() {
        // An unknown readonly key and block, and the registry's readonly
        // probe and block (frozen only when masked).
        let doc = doc_with(&[set(0, 8, 7), set(1, 9, 8), set(2, 2, 9), set(2, 6, 10)]);
        check_main(&doc).unwrap();
        let p = parse(&doc.save()).unwrap();
        assert!(
            p.items
                .keys()
                .any(|k| matches!(k, ItemId::Block { tag, .. } if tag == "FZRO"))
        );
        let n = NodeId::Object(doc.live_object_ids()[0]);
        assert!(doc.node_frozen(n).is_some());
        let n = NodeId::Object(doc.live_object_ids()[2]);
        assert!(
            doc.node_frozen(n).is_none(),
            "a known feature does not freeze"
        );
        check_branch(&doc, &mut |m| {
            let n = NodeId::Object(m.live_object_ids()[2]);
            assert!(m.node_frozen(n).is_some(), "masked, it does");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_leftover_is_seen_for_a_missing_target_only() {
        // v % 3 == 0 -> a target that is not in the file.
        let doc = doc_with(&[set(0, 4, 3)]);
        let bytes = doc.save();
        let p = parse(&bytes).unwrap();
        let loaded = Document::load(&bytes).unwrap();
        check_leftovers(&loaded, &p).unwrap();
        assert_eq!(loaded.newer_data().leftovers.len(), 1);
        // A live target is no leftover.
        let doc = doc_with(&[set(0, 4, 1)]);
        let bytes = doc.save();
        let loaded = Document::load(&bytes).unwrap();
        check_leftovers(&loaded, &parse(&bytes).unwrap()).unwrap();
    }

    #[test]
    fn a_renumbered_palette_does_not_move_an_objects_digest() {
        // Two materials, the object wears the second; the first goes unused
        // and is purged, so the second's dense id moves from 1 to 0 and the
        // object's buffer holds a different number. The tied check stays on
        // and sees the data stay.
        let mut doc = Document::new();
        let o = ff::board(&mut doc, 0.0);
        let first = doc.add_material(kernel::Material::solid(
            "first",
            kernel::Rgba8::rgb(200, 10, 10),
        ));
        let second = doc.add_material(kernel::Material::solid(
            "second",
            kernel::Rgba8::rgb(10, 200, 10),
        ));
        let _ = first;
        let face = doc.object(o).unwrap().faces().keys().next().unwrap();
        doc.paint_face(o, face, Some(second)).unwrap();
        reset();
        // Owners are listed in (array, sid) order: the two materials, then
        // the box.
        apply_probe(&mut doc, &set(2, 1, 2)).expect("a tied key on the box");
        let old = parse(&doc.save()).unwrap();
        assert_eq!(old.materials.len(), 2);
        let _ = doc.purge_unused();
        let new = parse(&doc.save()).unwrap();
        assert_eq!(new.materials.len(), 1, "the palette changed");
        let key = old
            .live
            .iter()
            .find(|o| o.0 == "objects")
            .cloned()
            .expect("the box");
        assert_eq!(
            old.digest.get(&key),
            new.digest.get(&key),
            "the digest follows the material's sid, not its number"
        );
        assert!(
            new.items
                .keys()
                .any(|k| matches!(k, ItemId::Key { key, .. } if key == "probe_tied")),
            "the tied data stayed"
        );
        expect(&old, &new).unwrap();
        check_main(&doc).unwrap();
    }

    #[test]
    fn copies_by_every_path_carry_nothing() {
        let mut doc = doc_with(&[set(0, 0, 1), set(1, 1, 2), set(1, 2, 3)]);
        for path in 0..COPY_PATHS {
            let p = parse(&doc.save()).unwrap();
            apply_probe(&mut doc, &ProbeOp::Copy { sel: 1, path }).unwrap();
            check_main(&doc).unwrap();
            let _ = p;
        }
    }
}
