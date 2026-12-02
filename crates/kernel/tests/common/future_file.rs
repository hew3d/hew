//! The future-file test kit (future-proof-files W0).
//!
//! It takes a file the baseline writer saved (`Document::save`, manifest 33
//! and geometry 11) and writes into it what a build from the future would:
//! a D7 `features` table, keys on entries and at the top level, opaque
//! guide and annotation entries of an unknown `kind`, version-12 geometry
//! buffers with blocks (D11), claimed zip entries, `needs_hew`, and a
//! `format_version` of 34 or 35. Every name it uses begins `future-` (or
//! `future_` where a key cannot hold a hyphen cleanly), so no build can
//! know it. The ten fixtures of design section 6 are built here, in code.
//!
//! The kit edits manifest text, not a typed manifest: baseline keys keep
//! their order and spelling, and injected keys follow them in ascending key
//! order (D12), so a file the kit writes is byte for byte what a newer
//! writer following D12 and D17 would write. Nothing here reads a file
//! through the kernel's reader.

#![allow(dead_code)]

use std::collections::BTreeMap;

use kernel::{Document, EntityRef, NodeId, ObjectId, Plane, Point3, Transform, Vec3};

use super::format_scan::{self as raw, Edit};

/// `app_version` of every fixture, and the `since` of every feature the
/// kit declares unless a fixture says otherwise.
pub const FIXTURE_VERSION: &str = "9.9.0";

// ──────────────────────────────────────────────────────────── baseline documents

pub fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

/// A unit box at `x` on the ground, one meter tall.
pub fn board(doc: &mut Document, x: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let c = [
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 1.0, 0.0, 0.0),
        Point3::new(x + 1.0, 1.0, 0.0),
        Point3::new(x, 1.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, 1.0).expect("extrude").0
}

/// A free sketch (a drawn square no solid has consumed) at `x`.
pub fn free_sketch(doc: &mut Document, x: f64) -> kernel::SketchId {
    let s = doc.add_sketch(ground());
    let c = [
        Point3::new(x, 3.0, 0.0),
        Point3::new(x + 1.0, 3.0, 0.0),
        Point3::new(x + 1.0, 4.0, 0.0),
        Point3::new(x, 4.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
    s
}

pub fn shift(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0.0, 0.0))
}

/// The sid of an entity.
pub fn sid(doc: &Document, e: EntityRef) -> u64 {
    doc.sid_of(&e).expect("entity has a sid")
}

/// The live entity with `sid`, if any.
pub fn entity_by_sid(doc: &Document, sid: u64) -> Option<EntityRef> {
    doc.sids().find(|(_, s)| *s == sid).map(|(e, _)| e.clone())
}

pub fn object_by_sid(doc: &Document, sid: u64) -> ObjectId {
    match entity_by_sid(doc, sid) {
        Some(EntityRef::Object(o)) => o,
        other => panic!("sid {sid} is not an object: {other:?}"),
    }
}

pub fn node_by_sid(doc: &Document, sid: u64) -> NodeId {
    match entity_by_sid(doc, sid) {
        Some(EntityRef::Object(o)) => NodeId::Object(o),
        Some(EntityRef::Group(g)) => NodeId::Group(g),
        Some(EntityRef::Instance(i)) => NodeId::Instance(i),
        other => panic!("sid {sid} is not a node: {other:?}"),
    }
}

/// A document that touches every sid-bearing entity kind the kit can inject
/// into: two loose boxes, a group of two boxes, a component (one box)
/// placed three times, a free sketch, a guide line, a material worn by box
/// A, and a tag on box B. Used by the D10 rule table.
pub struct Rich {
    pub doc: Document,
    pub box_a: ObjectId,
    pub box_b: ObjectId,
    pub group: kernel::GroupId,
    pub group_member: ObjectId,
    pub component: kernel::ComponentId,
    pub def_member: ObjectId,
    pub instances: Vec<kernel::InstanceId>,
    pub sketch: kernel::SketchId,
    pub guide: kernel::GuideId,
    pub material: kernel::MaterialId,
}

pub fn rich() -> Rich {
    let mut doc = Document::new();
    let box_a = board(&mut doc, 0.0);
    let box_b = board(&mut doc, 2.0);
    let g1 = board(&mut doc, 4.0);
    let g2 = board(&mut doc, 6.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(g1), NodeId::Object(g2)])
        .expect("group");
    let def_box = board(&mut doc, 8.0);
    let def_box2 = board(&mut doc, 10.0);
    let (component, i1, _) = doc
        .make_component(&[NodeId::Object(def_box), NodeId::Object(def_box2)])
        .expect("component");
    let (i2, _) = doc.place_instance(component, shift(3.0)).expect("place");
    let (i3, _) = doc.place_instance(component, shift(6.0)).expect("place");
    let sketch = free_sketch(&mut doc, 0.0);
    let guide = doc
        .add_guide_line(Point3::new(0.0, 9.0, 0.0), Vec3::new(1.0, 0.0, 0.0))
        .expect("guide");
    let material = doc.add_material(kernel::Material::solid(
        "Future paint",
        kernel::Rgba8::rgb(10, 120, 200),
    ));
    let face = doc
        .object(box_a)
        .expect("live")
        .faces()
        .keys()
        .next()
        .expect("face");
    doc.paint_face(box_a, face, Some(material)).expect("paint");
    doc.add_node_tag(NodeId::Object(box_b), vec!["Future tag".to_string()])
        .expect("tag");
    // add_node_tag does not register the tag; give it a sid.
    doc.set_tag_hidden(vec!["Future tag".to_string()], false);
    let def_member = def_box2;
    Rich {
        doc,
        box_a,
        box_b,
        group,
        group_member: g1,
        component,
        def_member,
        instances: vec![i1, i2, i3],
        sketch,
        guide,
        material,
    }
}

// ──────────────────────────────────────────────────────────────── the kit

/// One declaration of the D7 `features` table.
#[derive(Debug, Clone)]
pub struct Feature {
    pub name: String,
    pub since: String,
    pub rule: String,
    pub approx: bool,
    pub claims: Vec<String>,
}

impl Feature {
    pub fn new(name: &str, rule: &str, claims: &[&str]) -> Feature {
        Feature {
            name: name.to_string(),
            since: FIXTURE_VERSION.to_string(),
            rule: rule.to_string(),
            approx: false,
            claims: claims.iter().map(|s| s.to_string()).collect(),
        }
    }
    pub fn approx(mut self) -> Feature {
        self.approx = true;
        self
    }
    pub fn since(mut self, since: &str) -> Feature {
        self.since = since.to_string();
        self
    }
    fn raw(&self) -> String {
        let claims: Vec<String> = self.claims.iter().map(|c| format!("\"{c}\"")).collect();
        let approx = if self.approx { ",\"approx\":true" } else { "" };
        format!(
            "{{\"since\":\"{}\",\"rule\":\"{}\"{approx},\"claims\":[{}]}}",
            self.since,
            self.rule,
            claims.join(",")
        )
    }
}

/// A saved file under edit.
pub struct Kit {
    zip: Vec<(String, Vec<u8>)>,
    manifest: String,
    edits: Vec<Edit>,
    features: Vec<Feature>,
    /// Raw `features` text, replacing the generated table (for malformed
    /// tables).
    features_raw: Option<String>,
    container: u32,
    needs_hew: Option<String>,
    app_version: String,
    blocks: BTreeMap<usize, Vec<(String, Vec<u8>)>>,
    buffer_versions: BTreeMap<usize, u32>,
    claimed: Vec<(String, Vec<u8>)>,
    next_sid: u64,
}

impl Kit {
    /// Start from bytes the baseline writer produced.
    pub fn from_saved(bytes: &[u8]) -> Kit {
        let zip = raw::read_zip(bytes).expect("a saved file is a zip");
        let manifest = String::from_utf8(
            zip.iter()
                .find(|(n, _)| n == "manifest.json")
                .expect("manifest")
                .1
                .clone(),
        )
        .expect("utf-8 manifest");
        let root = raw::parse_spans(&manifest).expect("manifest parses");
        let mut max = 0;
        for (array, _) in raw::ENTRY_BASELINE {
            if let Some(a) = root.get(array) {
                for e in a.items() {
                    if let Some(s) = e.get("sid").and_then(|n| n.text(&manifest).parse().ok()) {
                        max = max.max(s);
                    }
                }
            }
        }
        Kit {
            zip,
            manifest,
            edits: Vec::new(),
            features: Vec::new(),
            features_raw: None,
            container: 34,
            needs_hew: Some(kernel::NEEDS_HEW_CONTAINER_34.to_string()),
            app_version: FIXTURE_VERSION.to_string(),
            blocks: BTreeMap::new(),
            buffer_versions: BTreeMap::new(),
            claimed: Vec::new(),
            next_sid: max + 1,
        }
    }

    /// The saved manifest's sid at `array[index]`.
    pub fn sid(&self, array: &str, index: usize) -> u64 {
        let root = raw::parse_spans(&self.manifest).unwrap();
        root.get(array)
            .unwrap_or_else(|| panic!("no array {array}"))
            .items()[index]
            .get("sid")
            .and_then(|n| n.text(&self.manifest).parse().ok())
            .unwrap_or_else(|| panic!("{array}[{index}] has no sid"))
    }

    /// The dense index in `array` of the entry with `sid`.
    pub fn index_of(&self, array: &str, sid: u64) -> usize {
        let root = raw::parse_spans(&self.manifest).unwrap();
        root.get(array)
            .unwrap_or_else(|| panic!("no array {array}"))
            .items()
            .iter()
            .position(|e| {
                e.get("sid")
                    .and_then(|n| n.text(&self.manifest).parse().ok())
                    == Some(sid)
            })
            .unwrap_or_else(|| panic!("no {array} entry with sid {sid}"))
    }

    pub fn container(mut self, n: u32) -> Kit {
        self.container = n;
        self
    }
    pub fn needs_hew(mut self, v: Option<&str>) -> Kit {
        self.needs_hew = v.map(str::to_string);
        self
    }
    pub fn feature(mut self, f: Feature) -> Kit {
        self.features.push(f);
        self
    }
    /// Replace the whole `features` value with raw JSON text.
    pub fn features_raw(mut self, raw: &str) -> Kit {
        self.features_raw = Some(raw.to_string());
        self
    }
    /// A key on `array[index]`; `raw` is JSON text, written verbatim.
    pub fn entry_key(mut self, array: &str, index: usize, key: &str, raw: &str) -> Kit {
        self.edits.push(Edit::EntryKey {
            array: array.to_string(),
            index,
            key: key.to_string(),
            raw: raw.to_string(),
        });
        self
    }
    /// A top-level key; `raw` is JSON text, written verbatim.
    pub fn top_key(mut self, key: &str, raw: &str) -> Kit {
        self.edits.push(Edit::TopKey {
            key: key.to_string(),
            raw: raw.to_string(),
        });
        self
    }
    /// A key on a top-level sub-object (`camera`, `geo`, ...).
    pub fn sub_key(mut self, parent: &str, key: &str, raw: &str) -> Kit {
        self.edits.push(Edit::SubKey {
            parent: parent.to_string(),
            key: key.to_string(),
            raw: raw.to_string(),
        });
        self
    }
    /// An opaque guide entry of an unknown `kind`. Returns its sid.
    pub fn opaque_guide(mut self, kind: &str) -> (Kit, u64) {
        let sid = self.next_sid;
        self.next_sid += 1;
        self.edits.push(Edit::PushEntry {
            array: "guides".to_string(),
            raw: format!("{{\"sid\":{sid},\"kind\":\"{kind}\",\"payload\":[1,2,3]}}"),
        });
        (self, sid)
    }
    /// An opaque annotation entry of an unknown `kind`. Returns its sid.
    pub fn opaque_annotation(mut self, kind: &str) -> (Kit, u64) {
        let sid = self.next_sid;
        self.next_sid += 1;
        self.edits.push(Edit::PushEntry {
            array: "annotations".to_string(),
            raw: format!("{{\"sid\":{sid},\"kind\":\"{kind}\",\"payload\":{{\"n\":7}}}}"),
        });
        (self, sid)
    }
    /// A block on `objects[object_index]`'s buffer, which becomes version 12.
    pub fn block(mut self, object_index: usize, tag: &str, payload: &[u8]) -> Kit {
        assert_eq!(tag.len(), 4);
        self.blocks
            .entry(object_index)
            .or_default()
            .push((tag.to_string(), payload.to_vec()));
        self
    }
    /// Force `objects[object_index]`'s buffer header to `version` (the body
    /// is left as saved).
    pub fn buffer_version(mut self, object_index: usize, version: u32) -> Kit {
        self.buffer_versions.insert(object_index, version);
        self
    }
    /// A claimed zip entry.
    pub fn zip_entry(mut self, path: &str, bytes: &[u8]) -> Kit {
        self.claimed.push((path.to_string(), bytes.to_vec()));
        self
    }

    /// Write the file.
    pub fn finish(self) -> Vec<u8> {
        let mut edits = self.edits.clone();
        edits.push(Edit::FormatVersion(self.container));
        if self.container >= 34 {
            if let Some(n) = &self.needs_hew {
                edits.push(Edit::TopKey {
                    key: "needs_hew".to_string(),
                    raw: format!("\"{n}\""),
                });
            }
            let table = match &self.features_raw {
                Some(r) => Some(r.clone()),
                None if self.features.is_empty() => None,
                None => {
                    let mut fs = self.features.clone();
                    fs.sort_by(|a, b| a.name.cmp(&b.name));
                    let body: Vec<String> = fs
                        .iter()
                        .map(|f| format!("\"{}\":{}", f.name, f.raw()))
                        .collect();
                    Some(format!("{{{}}}", body.join(",")))
                }
            };
            if let Some(t) = table {
                edits.push(Edit::TopKey {
                    key: "features".to_string(),
                    raw: t,
                });
            }
        }
        let mut manifest = raw::inject(&self.manifest, &edits);
        // The manifest names the release that wrote the file.
        manifest = manifest.replacen(
            &format!("\"app_version\": \"{}\"", env!("CARGO_PKG_VERSION")),
            &format!("\"app_version\": \"{}\"", self.app_version),
            1,
        );
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, bytes) in &self.zip {
            if name == "manifest.json" {
                out.push((name.clone(), manifest.clone().into_bytes()));
                continue;
            }
            let mut bytes = bytes.clone();
            if let Some(i) = name
                .strip_prefix("geometry/obj_")
                .and_then(|s| s.strip_suffix(".bin"))
                .and_then(|s| s.parse::<usize>().ok())
            {
                if let Some(blocks) = self.blocks.get(&i) {
                    bytes = v12_buffer(&bytes, blocks);
                }
                if let Some(v) = self.buffer_versions.get(&i) {
                    bytes[4..8].copy_from_slice(&v.to_le_bytes());
                }
            }
            out.push((name.clone(), bytes));
        }
        let mut claimed = self.claimed.clone();
        claimed.sort_by(|a, b| a.0.cmp(&b.0));
        out.extend(claimed);
        raw::write_zip(&out)
    }
}

/// `body` (a version-11 buffer as the baseline writer wrote it) with its
/// header set to version 12 and `blocks` appended in D11 layout. Blocks are
/// sorted by tag.
pub fn v12_buffer(body: &[u8], blocks: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut b = blocks.to_vec();
    b.sort_by(|x, y| x.0.cmp(&y.0));
    let mut buf = body.to_vec();
    buf[4..8].copy_from_slice(&12u32.to_le_bytes());
    buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
    for (tag, payload) in &b {
        buf.extend_from_slice(tag.as_bytes());
        buf.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        buf.extend_from_slice(payload);
    }
    buf
}

/// The ways a version-12 block list can be wrong (D11), each as the buffer
/// bytes: `body` is a valid version-11 buffer.
pub fn v12_violation(body: &[u8], which: &str) -> Vec<u8> {
    let mut buf = body.to_vec();
    buf[4..8].copy_from_slice(&12u32.to_le_bytes());
    let block = |buf: &mut Vec<u8>, tag: &[u8; 4], len_field: u64, payload: &[u8]| {
        buf.extend_from_slice(tag);
        buf.extend_from_slice(&len_field.to_le_bytes());
        buf.extend_from_slice(payload);
    };
    match which {
        // Count says two, one block follows.
        "count-too-high" => {
            buf.extend_from_slice(&2u32.to_le_bytes());
            block(&mut buf, b"AAAA", 3, b"abc");
        }
        // Count says one, two blocks follow: trailing bytes after the last.
        "count-too-low" => {
            buf.extend_from_slice(&1u32.to_le_bytes());
            block(&mut buf, b"AAAA", 3, b"abc");
            block(&mut buf, b"BBBB", 3, b"abc");
        }
        // The length reaches past the end.
        "length-overruns" => {
            buf.extend_from_slice(&1u32.to_le_bytes());
            block(&mut buf, b"AAAA", 100, b"abc");
        }
        // The length stops short, leaving payload bytes where a tag belongs.
        "length-too-short" => {
            buf.extend_from_slice(&1u32.to_le_bytes());
            block(&mut buf, b"AAAA", 1, b"abc");
        }
        // Tags descend.
        "tags-descend" => {
            buf.extend_from_slice(&2u32.to_le_bytes());
            block(&mut buf, b"BBBB", 1, b"x");
            block(&mut buf, b"AAAA", 1, b"x");
        }
        // The same tag twice.
        "tag-duplicated" => {
            buf.extend_from_slice(&2u32.to_le_bytes());
            block(&mut buf, b"AAAA", 1, b"x");
            block(&mut buf, b"AAAA", 1, b"y");
        }
        // A valid list followed by one stray byte.
        "trailing-byte" => {
            buf.extend_from_slice(&1u32.to_le_bytes());
            block(&mut buf, b"AAAA", 1, b"x");
            buf.push(0);
        }
        // Nothing at all after the body: not even a count.
        "no-count" => {}
        // A half count.
        "short-count" => buf.extend_from_slice(&[1, 0]),
        other => panic!("unknown violation {other}"),
    }
    buf
}

pub const V12_VIOLATIONS: &[&str] = &[
    "count-too-high",
    "count-too-low",
    "length-overruns",
    "length-too-short",
    "tags-descend",
    "tag-duplicated",
    "trailing-byte",
    "no-count",
    "short-count",
];

// ──────────────────────────────────────────────────────────────── fixtures

/// A fixture file and the sids of the entities it names.
pub struct Fixture {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    pub sids: BTreeMap<&'static str, u64>,
}

impl Fixture {
    pub fn sid(&self, role: &str) -> u64 {
        *self
            .sids
            .get(role)
            .unwrap_or_else(|| panic!("fixture {} has no role {role}", self.name))
    }
}

fn dense_object(doc: &Document, kit: &Kit, o: ObjectId) -> usize {
    kit.index_of("objects", sid(doc, EntityRef::Object(o)))
}

/// Two loose boxes; `keep` key on box A; `keep` top-level key; an opaque
/// guide.
pub fn keep() -> Fixture {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let kit = Kit::from_saved(&doc.save());
    let ai = dense_object(&doc, &kit, a);
    let (kit, guide_sid) = kit
        .feature(Feature::new(
            "future-keep-key",
            "keep",
            &["objects.future_keep"],
        ))
        .feature(Feature::new(
            "future-keep-doc",
            "keep",
            &["manifest.future_keep_doc"],
        ))
        .feature(Feature::new(
            "future-keep-guide",
            "keep",
            &["guides#future-guide"],
        ))
        .entry_key(
            "objects",
            ai,
            "future_keep",
            "{\"note\":\"on box A\",\"n\":[1,2,{\"deep\":true}]}",
        )
        .top_key("future_keep_doc", "{\"doc\":\"level\"}")
        .opaque_guide("future-guide");
    Fixture {
        name: "keep",
        sids: BTreeMap::from([
            ("box_a", sid(&doc, EntityRef::Object(a))),
            ("box_b", sid(&doc, EntityRef::Object(b))),
            ("guide", guide_sid),
        ]),
        bytes: kit.finish(),
    }
}

/// Three loose boxes, each with a `tied` key and a `tied` block; a claimed
/// zip entry.
pub fn tied() -> Fixture {
    let mut doc = Document::new();
    let boxes = [
        board(&mut doc, 0.0),
        board(&mut doc, 2.0),
        board(&mut doc, 4.0),
    ];
    let mut kit = Kit::from_saved(&doc.save())
        .feature(Feature::new(
            "future-tied",
            "tied",
            &["objects.future_tied", "block:FTIE"],
        ))
        .feature(Feature::new("future-zip", "keep", &["entry:future/"]))
        .zip_entry("future/tied.bin", b"future zip entry payload");
    let mut sids = BTreeMap::new();
    for (n, o) in boxes.iter().enumerate() {
        let i = dense_object(&doc, &kit, *o);
        kit = kit
            .entry_key(
                "objects",
                i,
                "future_tied",
                &format!("{{\"box\":{}}}", n + 1),
            )
            .block(i, "FTIE", format!("tied block of box {}", n + 1).as_bytes());
        sids.insert(
            ["box_1", "box_2", "box_3"][n],
            sid(&doc, EntityRef::Object(*o)),
        );
    }
    Fixture {
        name: "tied",
        sids,
        bytes: kit.finish(),
    }
}

/// A `readonly` loose box; a group holding a `readonly` box and a plain
/// box; a plain box.
pub fn readonly() -> Fixture {
    let mut doc = Document::new();
    let loose = board(&mut doc, 0.0);
    let in_group_ro = board(&mut doc, 2.0);
    let in_group_plain = board(&mut doc, 4.0);
    let plain = board(&mut doc, 6.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(in_group_ro), NodeId::Object(in_group_plain)])
        .expect("group");
    let mut kit = Kit::from_saved(&doc.save()).feature(Feature::new(
        "future-readonly",
        "readonly",
        &["objects.future_ro", "block:FROR"],
    ));
    for o in [loose, in_group_ro] {
        let i = dense_object(&doc, &kit, o);
        kit = kit
            .entry_key("objects", i, "future_ro", "{\"ro\":true}")
            .block(i, "FROR", b"read-only block");
    }
    Fixture {
        name: "readonly",
        sids: BTreeMap::from([
            ("loose", sid(&doc, EntityRef::Object(loose))),
            ("group", sid(&doc, EntityRef::Group(group))),
            ("group_ro", sid(&doc, EntityRef::Object(in_group_ro))),
            ("group_plain", sid(&doc, EntityRef::Object(in_group_plain))),
            ("plain", sid(&doc, EntityRef::Object(plain))),
        ]),
        bytes: kit.finish(),
    }
}

/// A component with `readonly` data, placed three times.
pub fn readonly_def() -> Fixture {
    let mut doc = Document::new();
    let b = board(&mut doc, 0.0);
    let (component, i1, _) = doc.make_component(&[NodeId::Object(b)]).expect("component");
    let (i2, _) = doc.place_instance(component, shift(3.0)).expect("place");
    let (i3, _) = doc.place_instance(component, shift(6.0)).expect("place");
    let kit = Kit::from_saved(&doc.save());
    let ci = kit.index_of("components", sid(&doc, EntityRef::Component(component)));
    let kit = kit
        .feature(Feature::new(
            "future-ro-def",
            "readonly",
            &["components.future_ro_def"],
        ))
        .entry_key("components", ci, "future_ro_def", "{\"def\":true}");
    Fixture {
        name: "readonly-def",
        sids: BTreeMap::from([
            ("component", sid(&doc, EntityRef::Component(component))),
            ("instance_1", sid(&doc, EntityRef::Instance(i1))),
            ("instance_2", sid(&doc, EntityRef::Instance(i2))),
            ("instance_3", sid(&doc, EntityRef::Instance(i3))),
        ]),
        bytes: kit.finish(),
    }
}

/// A `readonly` box and a `tied` box, both `approx`.
pub fn approx() -> Fixture {
    let mut doc = Document::new();
    let ro = board(&mut doc, 0.0);
    let tied = board(&mut doc, 2.0);
    let kit = Kit::from_saved(&doc.save());
    let (ri, ti) = (dense_object(&doc, &kit, ro), dense_object(&doc, &kit, tied));
    let kit = kit
        .feature(Feature::new("future-approx-ro", "readonly", &["objects.future_aro"]).approx())
        .feature(Feature::new("future-approx-tied", "tied", &["objects.future_atied"]).approx())
        .entry_key("objects", ri, "future_aro", "{\"shape\":\"smooth\"}")
        .entry_key("objects", ti, "future_atied", "{\"shape\":\"smooth\"}");
    Fixture {
        name: "approx",
        sids: BTreeMap::from([
            ("readonly_box", sid(&doc, EntityRef::Object(ro))),
            ("tied_box", sid(&doc, EntityRef::Object(tied))),
        ]),
        bytes: kit.finish(),
    }
}

/// `tied` data on a guide and on a material; `readonly` data on a free
/// sketch.
pub fn others() -> Fixture {
    let mut doc = Document::new();
    let b = board(&mut doc, 0.0);
    let guide = doc
        .add_guide_line(Point3::new(0.0, 9.0, 0.0), Vec3::new(1.0, 0.0, 0.0))
        .expect("guide");
    let material = doc.add_material(kernel::Material::solid(
        "Future paint",
        kernel::Rgba8::rgb(10, 120, 200),
    ));
    let sketch = free_sketch(&mut doc, 5.0);
    let kit = Kit::from_saved(&doc.save());
    let gi = kit.index_of("guides", sid(&doc, EntityRef::Guide(guide)));
    let mi = kit.index_of("materials", sid(&doc, EntityRef::Material(material)));
    let si = kit.index_of("sketches", sid(&doc, EntityRef::Sketch(sketch)));
    let kit = kit
        .feature(Feature::new(
            "future-tied-guide",
            "tied",
            &["guides.future_tg"],
        ))
        .feature(Feature::new(
            "future-tied-material",
            "tied",
            &["materials.future_tm"],
        ))
        .feature(Feature::new(
            "future-ro-sketch",
            "readonly",
            &["sketches.future_rs"],
        ))
        .entry_key("guides", gi, "future_tg", "{\"g\":1}")
        .entry_key("materials", mi, "future_tm", "{\"m\":1}")
        .entry_key("sketches", si, "future_rs", "{\"s\":1}");
    Fixture {
        name: "others",
        sids: BTreeMap::from([
            ("box", sid(&doc, EntityRef::Object(b))),
            ("guide", sid(&doc, EntityRef::Guide(guide))),
            ("material", sid(&doc, EntityRef::Material(material))),
            ("sketch", sid(&doc, EntityRef::Sketch(sketch))),
        ]),
        bytes: kit.finish(),
    }
}

/// Container 34, an unknown key on a box, no `features` entry for it.
pub fn unclaimed() -> Fixture {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let kit = Kit::from_saved(&doc.save());
    let ai = dense_object(&doc, &kit, a);
    let kit = kit.entry_key("objects", ai, "future_unclaimed", "{\"x\":{\"y\":[true]}}");
    Fixture {
        name: "unclaimed",
        sids: BTreeMap::from([
            ("box_a", sid(&doc, EntityRef::Object(a))),
            ("box_b", sid(&doc, EntityRef::Object(b))),
        ]),
        bytes: kit.finish(),
    }
}

/// `format_version` 35, `needs_hew` 9.9.0.
pub fn container_35() -> Fixture {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let kit = Kit::from_saved(&doc.save())
        .container(35)
        .needs_hew(Some("9.9.0"));
    Fixture {
        name: "container-35",
        sids: BTreeMap::from([("box_a", sid(&doc, EntityRef::Object(a)))]),
        bytes: kit.finish(),
    }
}

/// Container 34, one buffer at version 13.
pub fn geometry_13() -> Fixture {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let kit = Kit::from_saved(&doc.save());
    let ai = dense_object(&doc, &kit, a);
    let kit = kit.buffer_version(ai, 13);
    Fixture {
        name: "geometry-13",
        sids: BTreeMap::from([
            ("box_a", sid(&doc, EntityRef::Object(a))),
            ("box_b", sid(&doc, EntityRef::Object(b))),
        ]),
        bytes: kit.finish(),
    }
}

/// The probe feature `format-probe-ref` (W4 registers it under
/// `format-probe`): a `keep` key `probe_ref` holding another object's sid.
pub const PROBE_REF_FEATURE: &str = "format-probe-ref";
pub const PROBE_REF_KEY: &str = "probe_ref";
/// The sid `leftover.hew` names; no entity in the file has it.
pub const LEFTOVER_MISSING_SID: u64 = 99_999;

/// Probe reference key on box A naming a `sid` that is not in the file.
pub fn leftover() -> Fixture {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0);
    let b = board(&mut doc, 2.0);
    let kit = Kit::from_saved(&doc.save());
    let ai = dense_object(&doc, &kit, a);
    let kit = kit
        .feature(Feature::new(
            PROBE_REF_FEATURE,
            "keep",
            &["objects.probe_ref"],
        ))
        .entry_key(
            "objects",
            ai,
            PROBE_REF_KEY,
            &LEFTOVER_MISSING_SID.to_string(),
        );
    Fixture {
        name: "leftover",
        sids: BTreeMap::from([
            ("box_a", sid(&doc, EntityRef::Object(a))),
            ("box_b", sid(&doc, EntityRef::Object(b))),
        ]),
        bytes: kit.finish(),
    }
}

/// All ten fixtures of design section 6, in the table's order.
pub fn all() -> Vec<Fixture> {
    vec![
        keep(),
        tied(),
        readonly(),
        readonly_def(),
        approx(),
        others(),
        unclaimed(),
        container_35(),
        geometry_13(),
        leftover(),
    ]
}

/// Write every fixture to `dir` as `<name>.hew`.
pub fn write_all(dir: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut paths = Vec::new();
    for f in all() {
        let p = dir.join(format!("{}.hew", f.name));
        std::fs::write(&p, &f.bytes)?;
        paths.push(p);
    }
    Ok(paths)
}
