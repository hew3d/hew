//! A raw reader for `.hew` containers, written to share nothing with the
//! kernel's own reader (future-proof-files W0).
//!
//! It opens the zip, takes `manifest.json` as text and reports what a
//! newer build would have put in: the container number, `needs_hew`, the
//! D7 `features` table, post-baseline keys per entry and at the top level,
//! block tags per geometry buffer, and zip entries no baseline writer
//! emits. It also edits: the future-file kit injects text into a manifest
//! it never parses into a typed structure, so baseline key order and
//! spelling survive byte for byte.
//!
//! This file is a plain module with no `crate::` paths, so two builds
//! include it: `tests/common/mod.rs` (as `common::format_scan`) and
//! `examples/format_inspect.rs` (through `#[path]`).

#![allow(dead_code)]

use std::io::{Cursor, Read, Write};

// ───────────────────────────────────────────────────────────── baseline keys

/// Top-level manifest keys the baseline (manifest 33) defines.
pub const TOP_BASELINE: &[&str] = &[
    "format_version",
    "geometry_version",
    "app",
    "app_version",
    "document_id",
    "materials",
    "objects",
    "groups",
    "components",
    "instances",
    "sketches",
    "roots",
    "consumed",
    "guides",
    "tags",
    "camera",
    "view_style",
    "axes",
    "geo",
    "annotations",
    "attrs",
    "section_plane",
    "scenes",
];

/// The top-level arrays whose entries carry a `sid`, with the keys the
/// baseline DTO of each defines.
pub const ENTRY_BASELINE: &[(&str, &[&str])] = &[
    (
        "objects",
        &[
            "id",
            "sid",
            "attrs",
            "geometry",
            "base_material",
            "name",
            "tags",
            "hidden",
            "blends",
            "imported",
            "locked",
        ],
    ),
    (
        "groups",
        &[
            "id", "sid", "attrs", "members", "name", "tags", "hidden", "owner", "locked",
        ],
    ),
    (
        "components",
        &["id", "sid", "attrs", "members", "name", "locked"],
    ),
    (
        "instances",
        &[
            "id", "sid", "attrs", "def", "pose", "name", "tags", "hidden", "owner", "material",
        ],
    ),
    (
        "sketches",
        &[
            "id",
            "sid",
            "attrs",
            "plane",
            "vertices",
            "edges",
            "regions",
            "curves",
            "owner",
            "owner_object",
            "detached",
            "imported",
            "owner_group",
            "tags",
        ],
    ),
    (
        "guides",
        &[
            "id", "sid", "attrs", "kind", "p", "dir", "tags", "from", "to", "dash",
        ],
    ),
    (
        "annotations",
        &[
            "id",
            "sid",
            "kind",
            "a",
            "b",
            "offset",
            "plane",
            "radial_kind",
            "curve",
            "leader_dir",
            "text",
            "text_override",
            "detached",
            "tags",
        ],
    ),
    (
        "materials",
        &["id", "sid", "attrs", "name", "color", "texture", "pbr"],
    ),
    ("tags", &["path", "sid", "attrs", "hidden"]),
    (
        "scenes",
        &[
            "sid",
            "name",
            "description",
            "camera",
            "hidden_nodes",
            "hidden_tags",
            "section",
            "display",
            "view_style",
            "transition_s",
            "delay_s",
        ],
    ),
];

// ───────────────────────────────────────────────────────────────── the zip

/// Every entry of a zip, in file order.
pub fn read_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        out.push((f.name().map_err(|e| e.to_string())?.to_string(), buf));
    }
    Ok(out)
}

/// A zip written the way the kernel writes its own: every entry stored,
/// zeroed timestamp, mode 0644, Unix. Same options, so a container this
/// builds is byte-comparable with one the kernel builds.
pub fn write_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::<u8>::new()));
    for (name, data) in entries {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644)
            .system(zip::System::Unix);
        zip.start_file(name.as_str(), options).expect("zip entry");
        zip.write_all(data).expect("zip write");
    }
    zip.finish().expect("zip finish").into_inner()
}

/// True for the zip entries a baseline writer emits.
pub fn is_baseline_entry(name: &str) -> bool {
    name == "manifest.json" || name.starts_with("geometry/obj_") || name.starts_with("textures/")
}

// ──────────────────────────────────────────────────────── ordered JSON spans

/// A node of an ordered JSON tree with the byte span it covers in the text
/// it was parsed from. Object members keep file order.
#[derive(Debug, Clone)]
pub struct Node {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Obj(Vec<(String, Node)>),
    Arr(Vec<Node>),
    Leaf,
}

impl Node {
    pub fn get(&self, key: &str) -> Option<&Node> {
        match &self.kind {
            Kind::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, n)| n),
            _ => None,
        }
    }
    pub fn keys(&self) -> Vec<&str> {
        match &self.kind {
            Kind::Obj(m) => m.iter().map(|(k, _)| k.as_str()).collect(),
            _ => Vec::new(),
        }
    }
    pub fn items(&self) -> &[Node] {
        match &self.kind {
            Kind::Arr(a) => a,
            _ => &[],
        }
    }
    /// The end of the last member of an object.
    pub fn items_end(&self) -> usize {
        match &self.kind {
            Kind::Obj(m) => m.last().map_or(self.end, |(_, n)| n.end),
            _ => self.end,
        }
    }
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn string(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err(format!("expected string at {}", self.i));
        }
        self.i += 1;
        let start = self.i;
        while self.i < self.b.len() {
            match self.b[self.i] {
                b'\\' => self.i += 2,
                b'"' => {
                    let s = std::str::from_utf8(&self.b[start..self.i])
                        .map_err(|e| e.to_string())?
                        .to_string();
                    self.i += 1;
                    return Ok(s);
                }
                _ => self.i += 1,
            }
        }
        Err("unterminated string".into())
    }
    fn value(&mut self) -> Result<Node, String> {
        self.ws();
        let start = self.i;
        match self.b.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut members = Vec::new();
                loop {
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        break;
                    }
                    if !members.is_empty() {
                        if self.b.get(self.i) != Some(&b',') {
                            return Err(format!("expected , at {}", self.i));
                        }
                        self.i += 1;
                        self.ws();
                    }
                    let key = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return Err(format!("expected : at {}", self.i));
                    }
                    self.i += 1;
                    members.push((key, self.value()?));
                }
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Obj(members),
                })
            }
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                        break;
                    }
                    if !items.is_empty() {
                        if self.b.get(self.i) != Some(&b',') {
                            return Err(format!("expected , at {}", self.i));
                        }
                        self.i += 1;
                    }
                    items.push(self.value()?);
                }
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Arr(items),
                })
            }
            Some(b'"') => {
                self.string()?;
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Leaf,
                })
            }
            Some(_) => {
                while self.i < self.b.len() && !b",}] \n\r\t".contains(&self.b[self.i]) {
                    self.i += 1;
                }
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Leaf,
                })
            }
            None => Err("unexpected end".into()),
        }
    }
}

/// Parse JSON text into an ordered span tree.
pub fn parse_spans(text: &str) -> Result<Node, String> {
    let mut p = P {
        b: text.as_bytes(),
        i: 0,
    };
    let n = p.value()?;
    p.ws();
    if p.i != text.len() {
        return Err("trailing text after the manifest".into());
    }
    Ok(n)
}

/// The unquoted text of a string leaf (no escape handling).
pub fn unquote(raw: &str) -> Option<&str> {
    raw.strip_prefix('"')?.strip_suffix('"')
}

// ───────────────────────────────────────────────────────────── geometry blocks

/// The block tags of a version-12 geometry buffer and the buffer's version.
/// The block list is the tail of the buffer, so it is found by scanning for
/// the smallest offset from which a count, tags and lengths parse exactly to
/// the end of the buffer. (The body length is not known without the decoder,
/// which this module does not use.)
pub fn buffer_version(buf: &[u8]) -> Option<u32> {
    if buf.len() < 8 || &buf[0..4] != b"HEWG" {
        return None;
    }
    Some(u32::from_le_bytes(buf[4..8].try_into().unwrap()))
}

pub fn block_tags(buf: &[u8]) -> Vec<[u8; 4]> {
    if buffer_version(buf).is_none_or(|v| v < 12) {
        return Vec::new();
    }
    fn try_at(buf: &[u8], p: usize) -> Option<Vec<[u8; 4]>> {
        let count = u32::from_le_bytes(buf.get(p..p + 4)?.try_into().ok()?) as usize;
        if count == 0 || count > 64 {
            return None;
        }
        let mut at = p + 4;
        let mut tags: Vec<[u8; 4]> = Vec::new();
        for _ in 0..count {
            let tag: [u8; 4] = buf.get(at..at + 4)?.try_into().ok()?;
            if !tag.iter().all(|b| b.is_ascii_graphic()) {
                return None;
            }
            if tags.last().is_some_and(|prev| *prev >= tag) {
                return None;
            }
            let len = u64::from_le_bytes(buf.get(at + 4..at + 12)?.try_into().ok()?);
            at = at
                .checked_add(12)?
                .checked_add(usize::try_from(len).ok()?)?;
            tags.push(tag);
        }
        (at == buf.len()).then_some(tags)
    }
    (8..buf.len().saturating_sub(3))
        .find_map(|p| try_at(buf, p))
        .unwrap_or_default()
}

// ───────────────────────────────────────────────────────────────────── scan

#[derive(Debug, Clone)]
pub struct EntryScan {
    pub array: String,
    pub index: usize,
    pub sid: Option<u64>,
    /// Keys the baseline does not define, in file order.
    pub post_keys: Vec<String>,
    pub kind: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BufferScan {
    pub object_index: usize,
    pub sid: Option<u64>,
    pub path: String,
    pub version: u32,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Scan {
    pub container: u64,
    pub geometry_version: Option<u64>,
    pub needs_hew: Option<String>,
    /// Raw text of each declaration in the `features` table, in file order.
    pub features: Vec<(String, String)>,
    /// Top-level keys the baseline does not define, in file order.
    pub top_post_keys: Vec<String>,
    /// Every entry of a sid-bearing array that has post-baseline keys.
    pub entries: Vec<EntryScan>,
    pub buffers: Vec<BufferScan>,
    /// Zip entries no baseline writer emits, with their sizes.
    pub claimed_entries: Vec<(String, usize)>,
    pub zip_names: Vec<String>,
}

impl Scan {
    pub fn post_keys_of(&self, array: &str, index: usize) -> Vec<String> {
        self.entries
            .iter()
            .find(|e| e.array == array && e.index == index)
            .map(|e| e.post_keys.clone())
            .unwrap_or_default()
    }
    pub fn buffer(&self, object_index: usize) -> Option<&BufferScan> {
        self.buffers.iter().find(|b| b.object_index == object_index)
    }
    pub fn feature_names(&self) -> Vec<&str> {
        self.features.iter().map(|(n, _)| n.as_str()).collect()
    }

    /// The text `format-inspect` prints.
    pub fn render(&self) -> String {
        let mut s = String::new();
        s += &format!("container: {}\n", self.container);
        s += &format!(
            "geometry_version (manifest): {}\n",
            self.geometry_version
                .map_or("absent".to_string(), |v| v.to_string())
        );
        s += &format!(
            "needs_hew: {}\n",
            self.needs_hew.as_deref().unwrap_or("absent")
        );
        s += "features:\n";
        if self.features.is_empty() {
            s += "  (none)\n";
        }
        for (name, decl) in &self.features {
            s += &format!("  {name}: {decl}\n");
        }
        s += &format!("top-level post-baseline keys: {:?}\n", self.top_post_keys);
        s += "post-baseline keys per sid:\n";
        if self.entries.is_empty() {
            s += "  (none)\n";
        }
        for e in &self.entries {
            s += &format!(
                "  sid {} ({}[{}]{}): {:?}\n",
                e.sid.map_or("-".to_string(), |v| v.to_string()),
                e.array,
                e.index,
                e.kind
                    .as_ref()
                    .map_or(String::new(), |k| format!(" kind={k}")),
                e.post_keys
            );
        }
        s += "geometry buffers:\n";
        for b in &self.buffers {
            s += &format!(
                "  objects[{}] sid {} {} v{} blocks {:?}\n",
                b.object_index,
                b.sid.map_or("-".to_string(), |v| v.to_string()),
                b.path,
                b.version,
                b.tags
            );
        }
        s += "claimed zip entries:\n";
        if self.claimed_entries.is_empty() {
            s += "  (none)\n";
        }
        for (name, n) in &self.claimed_entries {
            s += &format!("  {name} ({n} bytes)\n");
        }
        s
    }
}

/// Read a `.hew` container's raw structure. Never goes through the kernel.
pub fn scan(bytes: &[u8]) -> Result<Scan, String> {
    let entries = read_zip(bytes)?;
    let manifest_bytes = &entries
        .iter()
        .find(|(n, _)| n == "manifest.json")
        .ok_or("no manifest.json")?
        .1;
    let text = std::str::from_utf8(manifest_bytes).map_err(|e| e.to_string())?;
    let root = parse_spans(text)?;

    let int = |key: &str| root.get(key).and_then(|n| n.text(text).parse::<u64>().ok());
    let container = int("format_version").ok_or("no integer format_version")?;
    let needs_hew = root
        .get("needs_hew")
        .and_then(|n| unquote(n.text(text)))
        .map(str::to_string);
    let features = match root.get("features").map(|n| &n.kind) {
        Some(Kind::Obj(m)) => m
            .iter()
            .map(|(k, n)| (k.clone(), n.text(text).to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let top_post_keys = root
        .keys()
        .into_iter()
        .filter(|k| !TOP_BASELINE.contains(k))
        .map(str::to_string)
        .collect();

    let mut out_entries = Vec::new();
    let mut buffers = Vec::new();
    for (array, baseline) in ENTRY_BASELINE {
        let Some(arr) = root.get(array) else { continue };
        for (index, e) in arr.items().iter().enumerate() {
            let post: Vec<String> = e
                .keys()
                .into_iter()
                .filter(|k| !baseline.contains(k))
                .map(str::to_string)
                .collect();
            let sid = e.get("sid").and_then(|n| n.text(text).parse::<u64>().ok());
            let kind = e
                .get("kind")
                .and_then(|n| unquote(n.text(text)))
                .map(str::to_string);
            if !post.is_empty() || (kind.is_some() && !is_baseline_kind(array, kind.as_deref())) {
                out_entries.push(EntryScan {
                    array: array.to_string(),
                    index,
                    sid,
                    post_keys: post,
                    kind: kind.clone(),
                });
            }
            if *array == "objects"
                && let Some(path) = e.get("geometry").and_then(|n| unquote(n.text(text)))
                && let Some((_, buf)) = entries.iter().find(|(n, _)| n == path)
            {
                buffers.push(BufferScan {
                    object_index: index,
                    sid,
                    path: path.to_string(),
                    version: buffer_version(buf).unwrap_or(0),
                    tags: block_tags(buf)
                        .iter()
                        .map(|t| String::from_utf8_lossy(t).into_owned())
                        .collect(),
                });
            }
        }
    }

    Ok(Scan {
        container,
        geometry_version: int("geometry_version"),
        needs_hew,
        features,
        top_post_keys,
        entries: out_entries,
        buffers,
        claimed_entries: entries
            .iter()
            .filter(|(n, _)| !is_baseline_entry(n))
            .map(|(n, b)| (n.clone(), b.len()))
            .collect(),
        zip_names: entries.iter().map(|(n, _)| n.clone()).collect(),
    })
}

/// Guide and annotation `kind` values the baseline defines.
fn is_baseline_kind(array: &str, kind: Option<&str>) -> bool {
    match (array, kind) {
        ("guides", Some(k)) => matches!(k, "line" | "point"),
        ("annotations", Some(k)) => matches!(k, "linear" | "radial" | "leader"),
        _ => true,
    }
}

// ───────────────────────────────────────────────────────────── text injection

/// One edit to the manifest text, applied by [`inject`].
#[derive(Debug, Clone)]
pub enum Edit {
    /// Replace the integer after `"format_version":`.
    FormatVersion(u32),
    /// Append a key to the top-level object (after every existing key).
    TopKey { key: String, raw: String },
    /// Append a key to entry `index` of a top-level array.
    EntryKey {
        array: String,
        index: usize,
        key: String,
        raw: String,
    },
    /// Append a key to a top-level sub-object such as `camera` or `geo`.
    SubKey {
        parent: String,
        key: String,
        raw: String,
    },
    /// Append a whole entry to a top-level array.
    PushEntry { array: String, raw: String },
}

fn indent_of(text: &str, member_start: usize) -> String {
    let line_start = text[..member_start].rfind('\n').map_or(0, |i| i + 1);
    text[line_start..member_start]
        .chars()
        .take_while(|c| *c == ' ')
        .collect()
}

/// Insert `member` as the new last member of the object at `obj`.
fn append_member(text: &mut String, obj: &Node, member: &str) {
    let Kind::Obj(m) = &obj.kind else {
        panic!("not an object")
    };
    let last_end = m
        .last()
        .expect("a pretty-printed object has a member")
        .1
        .end;
    let first_key_start = text[obj.start + 1..]
        .find('"')
        .map(|i| obj.start + 1 + i)
        .unwrap();
    let indent = indent_of(text, first_key_start);
    text.insert_str(last_end, &format!(",\n{indent}{member}"));
}

fn path_node<'a>(root: &'a Node, array: &str, index: usize) -> &'a Node {
    &root
        .get(array)
        .unwrap_or_else(|| panic!("no array {array}"))
        .items()[index]
}

/// Apply edits to manifest text. Keys added to one target are appended in
/// ascending key order whatever order they were listed in, which is the
/// order a newer writer emits (design D12 rule 2).
pub fn inject(text: &str, edits: &[Edit]) -> String {
    let mut text = text.to_string();
    // Format version first: same width or not, spans are re-parsed after.
    for e in edits {
        if let Edit::FormatVersion(v) = e {
            let root = parse_spans(&text).unwrap();
            let n = root.get("format_version").expect("format_version");
            text.replace_range(n.start..n.end, &v.to_string());
        }
    }
    // Entries pushed onto arrays (in listed order), then keys, ascending.
    for e in edits {
        if let Edit::PushEntry { array, raw } = e {
            let root = parse_spans(&text).unwrap();
            let Some(arr) = root.get(array) else {
                // The writer omits an empty array; the first entry brings it
                // back at its place among the baseline keys.
                let at = TOP_BASELINE
                    .iter()
                    .skip_while(|k| *k != array)
                    .skip(1)
                    .find_map(|k| text.find(&format!("\n  \"{k}\":")).map(|i| i + 3));
                let member = format!("\"{array}\": [\n    {raw}\n  ]");
                match at {
                    Some(i) => text.insert_str(i, &format!("{member},\n  ")),
                    None => {
                        let end = root.items_end();
                        text.insert_str(end, &format!(",\n  {member}"));
                    }
                }
                continue;
            };
            match arr.items().last() {
                Some(last) => {
                    let indent = indent_of(&text, last.start);
                    text.insert_str(last.end, &format!(",\n{indent}{raw}"));
                }
                None => {
                    // `[]` → a one-entry array at the array's indentation.
                    let key_indent = {
                        let key_pos = text[..arr.start].rfind('"').unwrap();
                        let key_pos = text[..key_pos].rfind('"').unwrap();
                        indent_of(&text, key_pos)
                    };
                    text.replace_range(
                        arr.start..arr.end,
                        &format!("[\n{key_indent}  {raw}\n{key_indent}]"),
                    );
                }
            }
        }
    }
    let mut keyed: Vec<(&Edit, String)> = Vec::new();
    for e in edits {
        match e {
            Edit::TopKey { key, .. } => keyed.push((e, format!("\0top\0{key}"))),
            Edit::EntryKey {
                array, index, key, ..
            } => keyed.push((e, format!("{array}\0{index:08}\0{key}"))),
            Edit::SubKey { parent, key, .. } => keyed.push((e, format!("\0sub\0{parent}\0{key}"))),
            _ => {}
        }
    }
    keyed.sort_by(|a, b| a.1.cmp(&b.1));
    for (e, _) in keyed {
        let root = parse_spans(&text).unwrap();
        match e {
            Edit::TopKey { key, raw } => {
                let member = format!("\"{key}\": {raw}");
                append_member(&mut text, &root, &member);
            }
            Edit::EntryKey {
                array,
                index,
                key,
                raw,
            } => {
                let member = format!("\"{key}\": {raw}");
                let node = path_node(&root, array, *index).clone();
                append_member(&mut text, &node, &member);
            }
            Edit::SubKey { parent, key, raw } => {
                let member = format!("\"{key}\": {raw}");
                let node = root
                    .get(parent)
                    .unwrap_or_else(|| panic!("no sub-object {parent}"))
                    .clone();
                append_member(&mut text, &node, &member);
            }
            _ => {}
        }
    }
    text
}
