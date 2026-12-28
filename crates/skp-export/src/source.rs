//! The `.skp` a document was opened from or last saved as, and where each
//! of its nodes and definitions came from in it: what a save back to that
//! file builds on (see [`crate::save`]).
//!
//! Change is detected by content: each node and definition is hashed when
//! the file is opened (and again after each save), and a save reuses the
//! file's own records for whatever still hashes the same.

use std::collections::{BTreeMap, BTreeSet};

use kernel::{
    AnnotationId, AttrTarget, ComponentId, Document, EntityRef, NodeId, Object, Point3, SketchId,
};
pub use skp_import::{AnnotationOrigin, Origin};

use crate::Target;

/// A source file and its provenance.
#[derive(Debug, Clone)]
pub struct SkpSource {
    /// The file.
    pub bytes: Vec<u8>,
    /// Node stable id -> where it came from.
    pub nodes: BTreeMap<u64, NodeSource>,
    /// Component definition stable id -> where it came from.
    pub defs: BTreeMap<u64, DefSource>,
    /// How many Objects stood for the file's loose geometry.
    pub loose: usize,
    /// Annotation handle -> the SketchUp text or dimension it was read
    /// from, while the file still holds it as read.
    pub annotations: BTreeMap<u64, AnnotationSource>,
    /// Persistent ids of the file's placements the document never read in
    /// (a group of edges or text only, a component with nothing Hew
    /// imports), which a save back carries as they are. `None` until the
    /// first save works it out from what `nodes` read in; each save hands
    /// it on, since what it writes keeps no record of having read them.
    pub unread: Option<BTreeSet<u32>>,
    /// Tag stable id -> the file layer it stands for, by name: a renamed
    /// tag renames its layer in place, and a layer no tag stands for goes
    /// when nothing written uses it.
    pub layers: BTreeMap<u64, String>,
    /// Scene stable id -> the index of the file scene it stands for: a
    /// save back keeps that scene's page state for it, whatever either
    /// is named now. A file scene some entry names is accounted for, and
    /// no scene of another identity takes it by name.
    pub scenes: BTreeMap<u64, usize>,
    /// Sketch stable id -> its drawing's hash, for the sketches read from
    /// the file's loose edges: kept as those edges while unchanged.
    pub loose_sketches: BTreeMap<u64, u64>,
    /// In a file Hew wrote whose loose geometry is drawn sketches, the
    /// document holds all of that geometry: the open took every face and
    /// edge of it as sketches and built each one, or a save wrote it from
    /// the document. A save back then rewrites it in place; otherwise it
    /// counts as content the document never took
    /// ([`skp_import::has_root_content`]). Meaningless for other files.
    pub root_drawing: bool,
    /// Material stable id -> the file material record it stands for.
    pub materials: BTreeMap<u64, MaterialSource>,
    /// Free sketch stable id -> its tags when the file was opened or last
    /// saved: the record the carry's layers yield by. An edge or face of
    /// the file's drawing still where it was keeps the file's layer for it
    /// only while every sketch that writes it has these tags still; a sketch
    /// retagged in Hew (or one the record does not know) is written on its
    /// own tag. `None` (an older blob) means the tags are unchanged.
    pub sketch_tags: Option<BTreeMap<u64, Vec<Vec<String>>>>,
    /// What the document was last saved as, when `bytes` is not that file
    /// but the one before it (`pids::rebound`). See [`SkpSource::target`].
    pub saved_as: Option<Target>,
}

/// Whether a drawing stands on its own: no group holds it and no solid
/// owns it (those are written with their group or solid).
pub(crate) fn is_free(doc: &Document, s: SketchId) -> bool {
    doc.sketch_owner_group(s).is_none() && doc.sketch_owner_object(s).is_none()
}

/// Every free sketch's tags, by stable id ([`SkpSource::sketch_tags`]).
pub(crate) fn free_sketch_tags(doc: &Document) -> BTreeMap<u64, Vec<Vec<String>>> {
    doc.sketch_ids()
        .into_iter()
        .filter(|&s| is_free(doc, s))
        .filter_map(|s| {
            Some((
                doc.sid_of(&EntityRef::Sketch(s))?,
                doc.sketch_tags(s).to_vec(),
            ))
        })
        .collect()
}

/// The file material record a document material stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialSource {
    /// The identity ([`geometry_hash`] knows a painted face by it) the
    /// document's material had: unchanged geometry the file holds is
    /// painted with the record of the material that has this identity.
    pub identity: u64,
    /// The record's name.
    pub record: String,
}

/// Where one annotation came from, and its content then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationSource {
    pub origin: AnnotationOrigin,
    /// [`annotation_hash`].
    pub hash: u64,
}

/// The live annotation with stable id `sid`, if any.
pub fn annotation_of(doc: &Document, sid: u64) -> Option<AnnotationId> {
    doc.annotation_ids()
        .into_iter()
        .find(|&id| doc.sid_of(&EntityRef::Annotation(id)) == Some(sid))
}

/// Where one node came from, and its content then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSource {
    pub origin: Origin,
    /// An Object's shape and own drawing ([`object_hash`]); 0 for other
    /// nodes.
    pub geometry: u64,
    /// The whole node's hash ([`node_hash`]).
    pub node: u64,
    /// The pids of the file's group placements from the root down to the
    /// node's own placement, last: where in the file the node was read
    /// from or last written. A member of one copy of a group definition
    /// placed several times is told apart from the other copies' by it,
    /// wherever the node has moved in the document since. Empty when not
    /// known (a node with no placement of its own, or an older blob).
    pub path: Vec<u32>,
    /// Where in the file the node's placement sits: its list (the geometry
    /// run holding it) and its position in that list, as the file this
    /// source holds numbers them. A placement is addressed by these; its
    /// pid is data it carries, which another placement may carry too.
    /// `None` when not known (a node a save wrote, a node with no
    /// placement, or an older blob): the placement is then the one that
    /// carries the pid.
    pub at: Option<(usize, usize)>,
}

/// The file path ([`NodeSource::path`]) of each node in `nodes` with a
/// placement of its own, from the document tree as it stands: the
/// placements of its ancestor groups as `nodes` records them, then its
/// own. Ancestors with no placement recorded are left out.
pub(crate) fn record_paths(doc: &Document, nodes: &mut BTreeMap<u64, NodeSource>) {
    let mut entities: BTreeMap<u64, NodeId> = BTreeMap::new();
    for (e, sid) in doc.sids() {
        let node = match e {
            EntityRef::Object(id) => NodeId::Object(*id),
            EntityRef::Group(id) => NodeId::Group(*id),
            EntityRef::Instance(id) => NodeId::Instance(*id),
            _ => continue,
        };
        entities.entry(sid).or_insert(node);
    }
    let paths: Vec<(u64, Vec<u32>)> = nodes
        .iter()
        .filter_map(|(&sid, ns)| {
            let pid = match ns.origin {
                Origin::GroupGeometry { pid }
                | Origin::Group { pid }
                | Origin::Instance { pid } => pid,
                _ => return None,
            };
            let node = *entities.get(&sid)?;
            Some((sid, placement_path(doc, node, pid, |s| nodes.get(&s))))
        })
        .collect();
    for (sid, path) in paths {
        if let Some(ns) = nodes.get_mut(&sid) {
            ns.path = path;
        }
    }
}

/// The pids of the group placements `node`'s document ancestors stand for
/// (as `source_of` gives their records), outermost first, then `pid`.
pub(crate) fn placement_path<'a>(
    doc: &Document,
    node: NodeId,
    pid: u32,
    source_of: impl Fn(u64) -> Option<&'a NodeSource>,
) -> Vec<u32> {
    let mut path = vec![pid];
    let mut at = doc.node_parent(node);
    while let Some(g) = at {
        if let Some(Origin::Group { pid: up }) = doc
            .sid_of(&EntityRef::Group(g))
            .and_then(&source_of)
            .map(|n| n.origin)
            && path.first() != Some(&up)
        {
            path.insert(0, up);
        }
        at = doc.node_parent(NodeId::Group(g));
    }
    path
}

/// Where one definition came from (a file definition), and its content
/// then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefSource {
    /// The file definition's name (unique among SketchUp components).
    pub name: String,
    /// Its place among the file's component definitions of that name, in
    /// file order: what tells apart namesakes another writer left. `None`
    /// when not known (an older blob): then only a name no other component
    /// definition has identifies the definition.
    pub nth: Option<usize>,
    /// The paint its placements passed down, when the definition was one
    /// paint variant of a file definition: only in a blob written when an
    /// import split a definition per paint its placements carried. 0 (an
    /// import now keeps a placement's paint as the instance's material).
    pub slot: u16,
    /// [`def_hash`].
    pub hash: u64,
}

impl SkpSource {
    /// True when a save back would write a fresh file over one whose root
    /// content the document never took: nothing came from the file, but the
    /// file's root holds placements, or faces, or Hew drawing the document
    /// did not take whole ([`skp_import::has_root_content`]).
    pub fn drops_file_content(&self, provenance: &skp_import::Provenance) -> bool {
        // Mirrors `!(known || !content)` in `merge::save_in`: change the two
        // together. The import judged the drawing by what it read; a
        // drawing it read whole but the document did not build all of
        // counts too (`root_drawing`).
        let drawing_lost = provenance.drawing_sketches.is_some() && !self.root_drawing;
        self.nodes.is_empty() && self.defs.is_empty() && (provenance.root_content || drawing_lost)
    }

    /// The provenance of a document just built by importing `bytes`:
    /// `provenance` from the importer, `report` from `Document::ingest`.
    pub fn after_open(
        bytes: Vec<u8>,
        doc: &Document,
        provenance: &skp_import::Provenance,
        report: &kernel::ImportReport,
    ) -> SkpSource {
        let gs = GroupSketches::of(doc);
        let mut origins: BTreeMap<u64, Vec<Origin>> = BTreeMap::new();
        for &(k, o) in &provenance.nodes {
            origins.entry(k).or_default().push(o);
        }
        let sites: BTreeMap<u64, (usize, usize)> = provenance
            .sites
            .iter()
            .map(|&(k, list, pos)| (k, (list, pos)))
            .collect();
        let mut nodes = BTreeMap::new();
        let mut loose = 0;
        for (key, built) in &report.keys {
            for &node in built {
                let origin = origins.get(key).and_then(|os| {
                    os.iter().copied().find(|o| {
                        matches!(
                            (node, o),
                            (
                                NodeId::Object(_),
                                Origin::Loose
                                    | Origin::GroupGeometry { .. }
                                    | Origin::GroupOwnGeometry { .. }
                                    | Origin::DefinitionGeometry { .. },
                            ) | (NodeId::Group(_), Origin::Group { .. })
                                | (
                                    NodeId::Instance(_),
                                    Origin::Instance { .. } | Origin::Image { .. }
                                )
                        )
                    })
                });
                let (Some(origin), Some(sid)) = (origin, doc.sid_of(&entity(node))) else {
                    continue;
                };
                if origin == Origin::Loose {
                    loose += 1;
                }
                nodes.insert(
                    sid,
                    NodeSource {
                        origin,
                        geometry: match node {
                            NodeId::Object(o) => object_hash(doc, &gs, o),
                            _ => 0,
                        },
                        node: node_hash(doc, &gs, node),
                        path: Vec::new(),
                        at: sites.get(key).copied(),
                    },
                );
            }
        }
        record_paths(doc, &mut nodes);
        let mut defs = BTreeMap::new();
        for (recipe, name, nth, slot) in &provenance.defs {
            let Some(Some(cid)) = report.defs.get(*recipe) else {
                continue;
            };
            if let Some(sid) = doc.sid_of(&EntityRef::Component(*cid)) {
                defs.insert(
                    sid,
                    DefSource {
                        name: name.clone(),
                        nth: Some(*nth),
                        slot: *slot,
                        hash: def_hash(doc, &gs, *cid),
                    },
                );
            }
        }
        let mut annotations = BTreeMap::new();
        for &(index, origin) in &provenance.annotations {
            if let Some(Some(id)) = report.annotations.get(index)
                && let Some(sid) = doc.sid_of(&EntityRef::Annotation(*id))
            {
                annotations.insert(
                    sid,
                    AnnotationSource {
                        origin,
                        hash: annotation_hash(doc, *id),
                    },
                );
            }
        }
        let layers = provenance
            .tags
            .iter()
            .filter_map(|(path, name)| {
                Some((doc.sid_of(&EntityRef::Tag(path.clone()))?, name.clone()))
            })
            .collect();
        let scenes = provenance
            .scenes
            .iter()
            .filter_map(|&(recipe, file)| {
                Some((report.scenes.get(recipe).copied().flatten()?, file))
            })
            .collect();
        let loose_sketches = provenance
            .loose_sketches
            .iter()
            .filter_map(|&i| {
                let id = (*report.sketches.get(i)?)?;
                let sid = doc.sid_of(&EntityRef::Sketch(id))?;
                Some((sid, sketch_hash(doc, id)?))
            })
            .collect();
        // The drawing read whole from the root, and every sketch of it
        // built.
        let root_drawing = provenance.drawing_sketches.as_ref().is_some_and(|ix| {
            ix.iter()
                .all(|&i| report.sketches.get(i).is_some_and(Option::is_some))
        });
        let materials = doc
            .material_ids()
            .into_iter()
            .filter_map(|id| {
                Some((
                    doc.sid_of(&EntityRef::Material(id))?,
                    MaterialSource {
                        identity: material_hash(doc, Some(id)),
                        record: doc.material(id)?.name.clone(),
                    },
                ))
            })
            .collect();
        // A file read in part, by a face it could not form, is no document's
        // own at any level: nothing is bound to it, so a save back writes
        // afresh ([`SkpSource::drops_file_content`]).
        let (nodes, defs, loose) = if provenance.incomplete {
            (BTreeMap::new(), BTreeMap::new(), 0)
        } else {
            (nodes, defs, loose)
        };
        SkpSource {
            bytes,
            nodes,
            defs,
            loose,
            annotations,
            unread: None,
            layers,
            scenes,
            loose_sketches,
            root_drawing,
            materials,
            sketch_tags: Some(free_sketch_tags(doc)),
            saved_as: None,
        }
    }

    /// The SketchUp version of the document's file, as last opened or saved.
    pub fn target(&self) -> Target {
        self.saved_as
            .unwrap_or_else(|| crate::target_of(&self.bytes))
    }

    /// The source as one opaque blob (for crash recovery): a magic line,
    /// the provenance as JSON, then the file.
    pub fn to_blob(&self) -> Vec<u8> {
        let nodes: Vec<serde_json::Value> = self
            .nodes
            .iter()
            .map(|(sid, n)| {
                let (kind, a, b) = origin_parts(n.origin);
                serde_json::json!([
                    sid,
                    kind,
                    a,
                    b,
                    n.geometry.to_string(),
                    n.node.to_string(),
                    n.path,
                    n.at
                ])
            })
            .collect();
        let defs: Vec<serde_json::Value> = self
            .defs
            .iter()
            .map(|(sid, d)| serde_json::json!([sid, d.name, d.slot, d.hash.to_string(), d.nth]))
            .collect();
        let annotations: Vec<serde_json::Value> = self
            .annotations
            .iter()
            .map(|(sid, a)| {
                let (kind, index, pid) = annotation_origin_parts(a.origin);
                serde_json::json!([sid.to_string(), kind, index, pid, a.hash.to_string()])
            })
            .collect();
        let layers: Vec<serde_json::Value> = self
            .layers
            .iter()
            .map(|(sid, name)| serde_json::json!([sid, name]))
            .collect();
        let scenes: Vec<serde_json::Value> = self
            .scenes
            .iter()
            .map(|(sid, file)| serde_json::json!([sid, file]))
            .collect();
        let loose_sketches: Vec<serde_json::Value> = self
            .loose_sketches
            .iter()
            .map(|(sid, hash)| serde_json::json!([sid, hash.to_string()]))
            .collect();
        let materials: Vec<serde_json::Value> = self
            .materials
            .iter()
            .map(|(sid, m)| serde_json::json!([sid, m.identity.to_string(), m.record]))
            .collect();
        let mut json = serde_json::json!({
            "materials": materials,
            "nodes": nodes,
            "defs": defs,
            "loose": self.loose,
            "annotations": annotations,
            "unread": self.unread,
            "layers": layers,
            "scenes": scenes,
            "loose_sketches": loose_sketches,
            "root_drawing": self.root_drawing,
        });
        // Optional: left out when unknown, as an older blob has it.
        if let Some(tags) = &self.sketch_tags {
            json["sketch_tags"] = tags
                .iter()
                .map(|(sid, paths)| serde_json::json!([sid, paths]))
                .collect();
        }
        // Optional: left out when `bytes` is the document's file.
        if let Some(target) = self.saved_as {
            json["saved_as"] = crate::target_name(target).into();
        }
        let json = json.to_string();
        let mut out = Vec::with_capacity(MAGIC.len() + 8 + json.len() + self.bytes.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(json.len() as u64).to_le_bytes());
        out.extend_from_slice(json.as_bytes());
        out.extend_from_slice(&self.bytes);
        out
    }

    /// [`SkpSource::to_blob`] read back; `None` for anything else.
    pub fn from_blob(blob: &[u8]) -> Option<SkpSource> {
        let rest = blob.strip_prefix(MAGIC)?;
        let len = u64::from_le_bytes(rest.get(..8)?.try_into().ok()?) as usize;
        let json = std::str::from_utf8(rest.get(8..8usize.checked_add(len)?)?).ok()?;
        let bytes = rest.get(8 + len..)?.to_vec();
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let num = |x: &serde_json::Value| -> Option<u64> {
            x.as_u64().or_else(|| x.as_str()?.parse().ok())
        };
        let mut nodes = BTreeMap::new();
        for n in v.get("nodes")?.as_array()? {
            let n = n.as_array()?;
            let origin = origin_of(n.get(1)?.as_str()?, num(n.get(2)?)?, num(n.get(3)?)?)?;
            nodes.insert(
                num(n.first()?)?,
                NodeSource {
                    origin,
                    geometry: num(n.get(4)?)?,
                    node: num(n.get(5)?)?,
                    // Absent from a blob written before paths were kept.
                    path: match n.get(6).and_then(|p| p.as_array()) {
                        Some(p) => p
                            .iter()
                            .map(|x| u32::try_from(num(x)?).ok())
                            .collect::<Option<_>>()?,
                        None => Vec::new(),
                    },
                    // Absent (or null) in a blob written before placements
                    // were addressed by site, or when not known.
                    at: match n.get(7).and_then(|p| p.as_array()) {
                        Some(p) => Some((
                            usize::try_from(num(p.first()?)?).ok()?,
                            usize::try_from(num(p.get(1)?)?).ok()?,
                        )),
                        None => None,
                    },
                },
            );
        }
        let mut defs = BTreeMap::new();
        for d in v.get("defs")?.as_array()? {
            let d = d.as_array()?;
            defs.insert(
                num(d.first()?)?,
                DefSource {
                    name: d.get(1)?.as_str()?.to_string(),
                    // Absent (or null) in a blob written without paint
                    // variants; a variant's slot is still honored.
                    slot: match d.get(2) {
                        None | Some(serde_json::Value::Null) => 0,
                        Some(n) => u16::try_from(num(n)?).ok()?,
                    },
                    hash: num(d.get(3)?)?,
                    // Absent (or null) in a blob written before namesakes
                    // were told apart.
                    nth: match d.get(4) {
                        None | Some(serde_json::Value::Null) => None,
                        Some(n) => Some(usize::try_from(num(n)?).ok()?),
                    },
                },
            );
        }
        let mut annotations = BTreeMap::new();
        // Absent from a blob written before annotations were read.
        for a in v
            .get("annotations")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let a = a.as_array()?;
            let index = usize::try_from(num(a.get(2)?)?).ok()?;
            let pid = u32::try_from(num(a.get(3)?)?).ok()?;
            let origin = match a.get(1)?.as_str()? {
                "text" => AnnotationOrigin::Text { index, pid },
                "dimension" => AnnotationOrigin::Dimension { index, pid },
                "radial_dimension" => AnnotationOrigin::RadialDimension { index, pid },
                _ => return None,
            };
            annotations.insert(
                num(a.first()?)?,
                AnnotationSource {
                    origin,
                    hash: num(a.get(4)?)?,
                },
            );
        }
        let mut layers = BTreeMap::new();
        for l in v
            .get("layers")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let l = l.as_array()?;
            layers.insert(num(l.first()?)?, l.get(1)?.as_str()?.to_string());
        }
        let mut scenes = BTreeMap::new();
        // Absent from a blob written before scenes were tracked by identity.
        for l in v
            .get("scenes")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let l = l.as_array()?;
            scenes.insert(num(l.first()?)?, usize::try_from(num(l.get(1)?)?).ok()?);
        }
        let mut loose_sketches = BTreeMap::new();
        for l in v
            .get("loose_sketches")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let l = l.as_array()?;
            loose_sketches.insert(num(l.first()?)?, num(l.get(1)?)?);
        }
        let mut materials = BTreeMap::new();
        // Absent from a blob written before materials were tracked.
        for m in v
            .get("materials")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let m = m.as_array()?;
            materials.insert(
                num(m.first()?)?,
                MaterialSource {
                    identity: num(m.get(1)?)?,
                    record: m.get(2)?.as_str()?.to_string(),
                },
            );
        }
        Some(SkpSource {
            materials,
            bytes,
            nodes,
            defs,
            loose: usize::try_from(num(v.get("loose")?)?).ok()?,
            annotations,
            // Absent (or null) until a save worked it out.
            unread: match v.get("unread") {
                Some(serde_json::Value::Array(u)) => Some(
                    u.iter()
                        .map(|p| u32::try_from(num(p)?).ok())
                        .collect::<Option<_>>()?,
                ),
                _ => None,
            },
            layers,
            scenes,
            loose_sketches,
            // Absent from a blob written before it was kept: counting the
            // drawing as the file's own content is the safe reading.
            root_drawing: v
                .get("root_drawing")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            // Absent from a blob written before the carry: tags unchanged.
            sketch_tags: match v.get("sketch_tags") {
                Some(serde_json::Value::Array(list)) => {
                    let mut tags = BTreeMap::new();
                    for t in list {
                        let t = t.as_array()?;
                        let paths = t
                            .get(1)?
                            .as_array()?
                            .iter()
                            .map(|p| {
                                p.as_array()?
                                    .iter()
                                    .map(|s| Some(s.as_str()?.to_string()))
                                    .collect::<Option<Vec<String>>>()
                            })
                            .collect::<Option<Vec<Vec<String>>>>()?;
                        tags.insert(num(t.first()?)?, paths);
                    }
                    Some(tags)
                }
                _ => None,
            },
            saved_as: v
                .get("saved_as")
                .and_then(serde_json::Value::as_str)
                .and_then(crate::target_from_name),
        })
    }
}

// Version 2: annotations are keyed by their stable id (a version 1 blob
// keyed them by a runtime handle, which a reload renumbers).
const MAGIC: &[u8] = b"HEW-SKP-SOURCE 2\n";

fn origin_parts(o: Origin) -> (&'static str, u64, u64) {
    match o {
        Origin::Loose => ("loose", 0, 0),
        Origin::GroupGeometry { pid } => ("group_geometry", pid.into(), 0),
        Origin::GroupOwnGeometry { pid } => ("group_own_geometry", pid.into(), 0),
        Origin::Group { pid } => ("group", pid.into(), 0),
        Origin::Instance { pid } => ("instance", pid.into(), 0),
        Origin::Image { pid } => ("image", pid.into(), 0),
        Origin::DefinitionGeometry { definition, slot } => {
            ("definition_geometry", definition as u64, slot.into())
        }
    }
}

fn annotation_origin_parts(o: AnnotationOrigin) -> (&'static str, usize, u32) {
    match o {
        AnnotationOrigin::Text { index, pid } => ("text", index, pid),
        AnnotationOrigin::Dimension { index, pid } => ("dimension", index, pid),
        AnnotationOrigin::RadialDimension { index, pid } => ("radial_dimension", index, pid),
    }
}

fn origin_of(kind: &str, a: u64, b: u64) -> Option<Origin> {
    let pid = || u32::try_from(a).ok();
    Some(match kind {
        "loose" => Origin::Loose,
        "group_geometry" => Origin::GroupGeometry { pid: pid()? },
        "group_own_geometry" => Origin::GroupOwnGeometry { pid: pid()? },
        "group" => Origin::Group { pid: pid()? },
        "instance" => Origin::Instance { pid: pid()? },
        "image" => Origin::Image { pid: pid()? },
        "definition_geometry" => Origin::DefinitionGeometry {
            definition: usize::try_from(a).ok()?,
            slot: u16::try_from(b).ok()?,
        },
        _ => return None,
    })
}

pub(crate) fn entity(node: NodeId) -> EntityRef {
    match node {
        NodeId::Object(id) => EntityRef::Object(id),
        NodeId::Group(id) => EntityRef::Group(id),
        NodeId::Instance(id) => EntityRef::Instance(id),
    }
}

// ── Content hashes ────────────────────────────────────────────────────────
// FNV-1a over a canonical byte form: deterministic, order-independent where
// order carries no meaning (faces, edges, members), exact (bit patterns,
// never rounded) so any edit at all reads as a change.

struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn eat(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn u64(&mut self, v: u64) {
        self.eat(&v.to_le_bytes());
    }
    fn f(&mut self, v: f64) {
        self.u64((v + 0.0).to_bits());
    }
    fn str(&mut self, s: &str) {
        self.u64(s.len() as u64);
        self.eat(s.as_bytes());
    }
}

/// A material by identity, not content: a save maps the document's
/// materials onto the file's by name and writes their colors there, so a
/// recolored material is not a change to the geometry painted with it.
pub(crate) fn material_hash(doc: &Document, m: Option<kernel::MaterialId>) -> u64 {
    let mut h = Fnv::new();
    match m.and_then(|id| doc.materials().get(id).map(|mat| (id, mat))) {
        Some((id, mat)) => {
            h.str(&mat.name);
            // Same-named materials are told apart by their order among
            // those.
            let ordinal = doc
                .materials()
                .iter()
                .take_while(|(other, _)| *other != id)
                .filter(|(_, o)| o.name == mat.name)
                .count();
            // The first of a name hashes as it always has, so hashes
            // stored in existing files stay valid.
            if ordinal > 0 {
                h.u64(ordinal as u64);
            } else if mat.name.is_empty() {
                // (An empty name alone would hash as no material does.)
                h.u64(u64::MAX);
            }
        }
        None => h.u64(0),
    }
    h.0
}

/// An Object's geometry: every face (rings from their least vertex, holes,
/// effective material, UV frame, surface claim) and edge (ends, soft flag,
/// circle claim), and its base material — order-independent.
pub fn geometry_hash(doc: &Document, obj: &Object) -> u64 {
    let he = obj.half_edges();
    let v = obj.vertices();
    let pos = |id: kernel::VertexId| {
        let p = v[id].position;
        [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits())
    };
    let ring = |l: kernel::LoopId| -> Vec<[u64; 3]> {
        let mut r: Vec<[u64; 3]> = obj.loop_half_edges(l).map(|h| pos(he[h].origin)).collect();
        if let Some(i) = r
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| **p)
            .map(|(i, _)| i)
        {
            r.rotate_left(i);
        }
        r
    };
    let mut faces: Vec<u64> = obj
        .faces()
        .iter()
        .map(|(_, f)| {
            let mut h = Fnv::new();
            for p in ring(f.outer_loop) {
                p.iter().for_each(|&c| h.u64(c));
            }
            let mut holes: Vec<Vec<[u64; 3]>> = f.inner_loops.iter().map(|&l| ring(l)).collect();
            holes.sort();
            for hole in holes {
                h.u64(u64::MAX);
                hole.iter().flatten().for_each(|&c| h.u64(c));
            }
            h.u64(material_hash(doc, f.material));
            h.u64(material_hash(doc, f.back_material));
            if let Some(uv) = f.uv_frame {
                for c in [uv.s.x, uv.s.y, uv.s.z, uv.t.x, uv.t.y, uv.t.z, uv.u0, uv.v0] {
                    h.f(c);
                }
            }
            if let Some(kernel::SurfaceRef::Cylinder {
                axis_point,
                axis,
                radius,
            }) = f.surface
            {
                for c in [
                    axis_point.x,
                    axis_point.y,
                    axis_point.z,
                    axis.x,
                    axis.y,
                    axis.z,
                    radius,
                ] {
                    h.f(c);
                }
            }
            // The other classes (never in a source file, so never part of a
            // pre-existing hash) still distinguish an edited face: a kind
            // marker, then the payload in the geometry buffer's order.
            let other: Option<(u64, Vec<f64>)> = match f.surface {
                Some(kernel::SurfaceRef::Sphere { center, radius }) => {
                    Some((2, vec![center.x, center.y, center.z, radius]))
                }
                Some(kernel::SurfaceRef::Torus {
                    center,
                    axis,
                    major_radius,
                    minor_radius,
                }) => Some((
                    3,
                    vec![
                        center.x,
                        center.y,
                        center.z,
                        axis.x,
                        axis.y,
                        axis.z,
                        major_radius,
                        minor_radius,
                    ],
                )),
                Some(kernel::SurfaceRef::Cone {
                    apex,
                    axis,
                    half_angle,
                }) => Some((
                    4,
                    vec![apex.x, apex.y, apex.z, axis.x, axis.y, axis.z, half_angle],
                )),
                Some(kernel::SurfaceRef::Cylinder { .. }) | None => None,
            };
            if let Some((kind, payload)) = other {
                h.u64(u64::MAX - kind);
                payload.into_iter().for_each(|c| h.f(c));
            }
            h.0
        })
        .collect();
    faces.sort_unstable();
    let mut edges: Vec<u64> = obj
        .edges()
        .iter()
        .map(|(_, e)| {
            let mut h = Fnv::new();
            let mut ends = [
                pos(he[e.half_edge].origin),
                pos(he[he[e.half_edge].next].origin),
            ];
            ends.sort();
            ends.iter().flatten().for_each(|&c| h.u64(c));
            h.u64(u64::from(e.soft));
            if e.crease {
                h.u64(u64::MAX);
            }
            if let Some(g) = e.curve {
                for c in [g.center.x, g.center.y, g.center.z, g.radius] {
                    h.f(c);
                }
            }
            h.0
        })
        .collect();
    edges.sort_unstable();
    let mut h = Fnv::new();
    faces.iter().for_each(|&f| h.u64(f));
    h.u64(u64::MAX);
    edges.iter().for_each(|&e| h.u64(e));
    h.u64(material_hash(doc, obj.default_material()));
    h.0
}

/// An Object's geometry ([`geometry_hash`]) and the lines drawn on it. The
/// drawing is mixed in only when there is some, so the hash of a solid
/// without any is what it always was.
pub fn object_hash(doc: &Document, gs: &GroupSketches, id: kernel::ObjectId) -> u64 {
    let shape = doc.object(id).map_or(0, |o| geometry_hash(doc, o));
    let mut drawn: Vec<u64> = gs
        .of_object(id)
        .iter()
        .filter_map(|&s| sketch_hash(doc, s))
        .collect();
    if drawn.is_empty() {
        return shape;
    }
    drawn.sort_unstable();
    let mut h = Fnv::new();
    h.u64(shape);
    h.str("drawing");
    drawn.iter().for_each(|&s| h.u64(s));
    h.0
}

fn attrs_hash(doc: &Document, e: EntityRef, h: &mut Fnv) {
    h.str(&format!(
        "{:?}",
        doc.attr_get(&AttrTarget::Entity(e)).ok().flatten()
    ));
}

/// A whole node: an Object's geometry, a group's members, an instance's
/// definition and pose — with the node's name, tags, hidden state and
/// attributes, and its members' all the way down.
pub fn node_hash(doc: &Document, gs: &GroupSketches, node: NodeId) -> u64 {
    let mut h = Fnv::new();
    for path in doc.node_tags(node) {
        h.str(&path.join("\u{1f}"));
    }
    h.u64(u64::from(doc.node_user_hidden(node)));
    attrs_hash(doc, entity(node), &mut h);
    match node {
        NodeId::Object(id) => {
            h.str(doc.object_name(id).unwrap_or(""));
            h.u64(object_hash(doc, gs, id));
        }
        NodeId::Group(id) => {
            h.str(doc.group_name(id).unwrap_or(""));
            let mut members: Vec<u64> = doc
                .group_members(id)
                .unwrap_or_default()
                .into_iter()
                .map(|m| member_hash(doc, gs, m))
                .collect();
            members.sort_unstable();
            members.iter().for_each(|&m| h.u64(m));
            // The group's own drawing.
            let mut sketches: Vec<u64> = gs
                .of_group(id)
                .iter()
                .filter_map(|&s| sketch_hash(doc, s))
                .collect();
            sketches.sort_unstable();
            h.u64(u64::MAX);
            sketches.iter().for_each(|&s| h.u64(s));
        }
        NodeId::Instance(id) => {
            h.str(doc.instance_name(id).unwrap_or(""));
            if let Some(d) = doc.instance_def(id) {
                h.u64(def_hash(doc, gs, d));
            }
            if let Some(p) = doc.instance_pose(id) {
                p.to_affine().iter().for_each(|&c| h.f(c));
            }
            // The placement's own paint: repainting a placement (its
            // member faces take it where they have none of their own) is a
            // change to the node.
            h.u64(u64::MAX - 1);
            h.u64(material_hash(doc, doc.instance_material(id).flatten()));
        }
    }
    h.0
}

/// The live sketches each group holds and each Object owns, in id order, built once from the
/// document: asking the document for one group's sketches walks every
/// group's, so a save that asked for each group's would be quadratic in
/// the groups.
#[derive(Default)]
pub struct GroupSketches {
    by_group: BTreeMap<kernel::GroupId, Vec<kernel::SketchId>>,
    by_object: BTreeMap<kernel::ObjectId, Vec<kernel::SketchId>>,
}

impl GroupSketches {
    pub fn of(doc: &Document) -> Self {
        let mut out = GroupSketches::default();
        // The drawing at the root and the drawing inside definitions: a
        // group in a component holds sketches the component owns.
        let in_definitions = doc
            .component_ids()
            .into_iter()
            .flat_map(|c| doc.def_member_sketches(c).unwrap_or_default());
        for s in doc.sketch_ids().into_iter().chain(in_definitions) {
            if let Some(g) = doc.sketch_owner_group(s) {
                out.by_group.entry(g).or_default().push(s);
            } else if let Some(o) = doc.sketch_owner_object(s) {
                out.by_object.entry(o).or_default().push(s);
            }
        }
        out.by_group.values_mut().for_each(|v| v.sort_unstable());
        out.by_object.values_mut().for_each(|v| v.sort_unstable());
        out
    }

    /// The live sketches `group` holds.
    pub fn of_group(&self, group: kernel::GroupId) -> &[kernel::SketchId] {
        self.by_group.get(&group).map_or(&[], Vec::as_slice)
    }

    /// The live sketches `object` owns: the lines drawn on it.
    pub fn of_object(&self, object: kernel::ObjectId) -> &[kernel::SketchId] {
        self.by_object.get(&object).map_or(&[], Vec::as_slice)
    }
}

/// A member of a group or definition: the whole node, and its lock (its
/// own, or its definition's for an instance). A member's placement is
/// written by its container, so a group or definition whose member was
/// locked or unlocked counts as changed, and a save back rewrites it with
/// the document's locks instead of keeping the file's (OW-1). The lock is
/// mixed in only when set, so the hash of anything unlocked is what it
/// always was.
fn member_hash(doc: &Document, gs: &GroupSketches, node: NodeId) -> u64 {
    let h = node_hash(doc, gs, node);
    if doc.node_locked(node) {
        let mut l = Fnv::new();
        l.u64(h);
        l.str("locked");
        l.0
    } else {
        h
    }
}

/// An annotation's content and tags: any edit reads as a change. 0 for a
/// stale handle.
pub fn annotation_hash(doc: &Document, id: AnnotationId) -> u64 {
    let Some(a) = doc.annotation(id) else {
        return 0;
    };
    let mut h = Fnv::new();
    // The derived Debug form prints every f64 exactly (shortest round-trip).
    h.str(&format!("{a:?}"));
    for t in doc.annotation_tags(id) {
        h.u64(t.len() as u64);
        for seg in t {
            h.str(seg);
        }
    }
    h.0
}

/// A definition: its name, attributes, members (each a whole node, with
/// its lock) and drawn sketches.
pub fn def_hash(doc: &Document, gs: &GroupSketches, def: ComponentId) -> u64 {
    let mut h = Fnv::new();
    h.str(doc.component_name(def).unwrap_or(""));
    attrs_hash(doc, EntityRef::Component(def), &mut h);
    let mut members: Vec<u64> = doc
        .def_member_nodes(def)
        .unwrap_or_default()
        .into_iter()
        .map(|m| member_hash(doc, gs, m))
        .collect();
    members.sort_unstable();
    members.iter().for_each(|&m| h.u64(m));
    let mut sketches: Vec<u64> = doc
        .def_member_sketches(def)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| sketch_hash(doc, s))
        .collect();
    sketches.sort_unstable();
    sketches.iter().for_each(|&s| h.u64(s));
    h.0
}

/// A sketch's drawing: its segments, as unordered pairs of positions, the
/// loops that have a face (a loop given its face by drawing over an edge
/// writes a face where the file had edges alone, so it reads as a change)
/// and its tags (a tag rename or delete changes the layer its edges go on,
/// so it reads as a change). `None` for a stale handle.
pub fn sketch_hash(doc: &Document, id: SketchId) -> Option<u64> {
    let sk = doc.sketch(id)?;
    let bits = |p: Point3| [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits());
    let mut segs: Vec<[u64; 6]> = sk
        .edges()
        .iter()
        .map(|(_, e)| {
            let a = sk.vertices()[e.from].position;
            let b = sk.vertices()[e.to].position;
            let mut s = [bits(a), bits(b)];
            s.sort();
            [s[0][0], s[0][1], s[0][2], s[1][0], s[1][1], s[1][2]]
        })
        .collect();
    segs.sort_unstable();
    let mut sh = Fnv::new();
    segs.iter().flatten().for_each(|&c| sh.u64(c));
    // A faced loop as the sorted set of its ring's points: the same loop
    // whichever vertex the ring starts at.
    let mut faced: Vec<Vec<[u64; 3]>> = sk
        .regions()
        .values()
        .filter(|r| !r.faceless)
        .map(|r| {
            let mut ring: Vec<[u64; 3]> = r
                .outer
                .iter()
                .map(|&v| bits(sk.vertices()[v].position))
                .collect();
            ring.sort_unstable();
            ring
        })
        .collect();
    faced.sort_unstable();
    for ring in &faced {
        sh.u64(ring.len() as u64);
        ring.iter().flatten().for_each(|&c| sh.u64(c));
    }
    for t in doc.sketch_tags(id) {
        sh.str(&t.join("\u{1f}"));
    }
    Some(sh.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repaint of a placement changes its hash (and so the hash of a
    /// group holding it); a repaint of a definition changes the members'
    /// objects, which were already hashed.
    #[test]
    fn repainting_a_placement_changes_its_hash() {
        use kernel::{Material, Plane, Point3, Rgba8};
        let mut doc = Document::new();
        let ground = Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .unwrap();
        let s = doc.add_sketch(ground);
        let c = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        for i in 0..4 {
            doc.sketch_mut(s)
                .unwrap()
                .add_segment(c[i], c[(i + 1) % 4])
                .unwrap();
        }
        let region = doc.extrudable_regions(s).unwrap()[0];
        doc.extrude_region(s, region, 1.0).unwrap();
        let object = *doc.live_object_ids().last().unwrap();
        let (_, instance, _) = doc.make_component(&[NodeId::Object(object)]).unwrap();
        let red = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 0, 0)));
        let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(0, 0, 200)));
        let node = NodeId::Instance(instance);

        let plain = node_hash(&doc, &GroupSketches::of(&doc), node);
        doc.set_instance_material(instance, Some(red)).unwrap();
        let painted_red = node_hash(&doc, &GroupSketches::of(&doc), node);
        assert_ne!(plain, painted_red, "painting a placement is a change");
        doc.set_instance_material(instance, Some(blue)).unwrap();
        assert_ne!(
            painted_red,
            node_hash(&doc, &GroupSketches::of(&doc), node),
            "so is repainting it"
        );
        doc.set_instance_material(instance, None).unwrap();
        assert_eq!(
            plain,
            node_hash(&doc, &GroupSketches::of(&doc), node),
            "clearing it restores the hash"
        );
    }

    /// Two palette materials with one name are different materials: a
    /// repaint from one to the other is a change.
    #[test]
    fn same_named_materials_hash_apart() {
        use kernel::{Material, Rgba8};
        let mut doc = Document::new();
        let a = doc.add_material(Material::solid("Red", Rgba8::rgb(200, 0, 0)));
        let b = doc.add_material(Material::solid("Red", Rgba8::rgb(120, 0, 0)));
        assert_ne!(material_hash(&doc, Some(a)), material_hash(&doc, Some(b)));
        assert_ne!(material_hash(&doc, Some(a)), material_hash(&doc, None));
        let unnamed = doc.add_material(Material::solid(String::new(), Rgba8::rgb(1, 2, 3)));
        let second = doc.add_material(Material::solid(String::new(), Rgba8::rgb(4, 5, 6)));
        let hashes = [Some(unnamed), Some(second), None].map(|m| material_hash(&doc, m));
        assert_ne!(hashes[0], hashes[2]);
        assert_ne!(hashes[1], hashes[2]);
        assert_ne!(hashes[0], hashes[1]);
    }

    #[test]
    fn a_blob_reads_back() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            7,
            NodeSource {
                origin: Origin::GroupGeometry { pid: 42 },
                geometry: u64::MAX - 3,
                node: 99,
                path: vec![90000, 7, 42],
                at: Some((3, 1)),
            },
        );
        nodes.insert(
            8,
            NodeSource {
                origin: Origin::Loose,
                geometry: 1,
                node: 2,
                path: Vec::new(),
                at: None,
            },
        );
        let mut defs = BTreeMap::new();
        defs.insert(
            9,
            DefSource {
                name: "Chair".into(),
                nth: Some(1),
                slot: 3,
                hash: u64::MAX,
            },
        );
        let mut annotations = BTreeMap::new();
        annotations.insert(
            u64::MAX - 7,
            AnnotationSource {
                origin: AnnotationOrigin::Dimension {
                    index: 41,
                    pid: 150_283,
                },
                hash: u64::MAX,
            },
        );
        let s = SkpSource {
            bytes: vec![1, 2, 3, 0, 255],
            nodes,
            defs,
            loose: 1,
            annotations,
            unread: Some([4807, 52_979].into()),
            layers: [(7u64, "Walls".to_string())].into(),
            scenes: [(11u64, 2usize), (12, 0)].into(),
            loose_sketches: [(9u64, 77u64)].into(),
            root_drawing: true,
            materials: [(
                13u64,
                MaterialSource {
                    identity: u64::MAX - 1,
                    record: "Brick#1".into(),
                },
            )]
            .into(),
            sketch_tags: Some(
                [
                    (21u64, vec![vec!["Site".to_string()]]),
                    (22, Vec::new()),
                    (23, vec![vec!["A".into(), "B".into()], vec!["C".into()]]),
                ]
                .into(),
            ),
            saved_as: Some(Target::Release(skpwright::Release::R8)),
        };
        let back = SkpSource::from_blob(&s.to_blob()).expect("reads");
        assert_eq!(back.sketch_tags, s.sketch_tags);
        assert_eq!(back.saved_as, s.saved_as);
        let unknown = SkpSource {
            sketch_tags: None,
            ..s.clone()
        };
        let back_unknown = SkpSource::from_blob(&unknown.to_blob()).expect("reads");
        assert_eq!(back_unknown.sketch_tags, None);
        assert_eq!(back.bytes, s.bytes);
        assert_eq!(back.nodes, s.nodes);
        assert_eq!(back.defs, s.defs);
        assert_eq!(back.layers, s.layers);
        assert_eq!(back.scenes, s.scenes);
        assert_eq!(back.loose_sketches, s.loose_sketches);
        assert_eq!(back.root_drawing, s.root_drawing);
        assert_eq!(back.materials, s.materials);
        assert_eq!(back.annotations, s.annotations);
        assert_eq!(back.unread, s.unread);
        assert_eq!(back.loose, 1);
        assert!(SkpSource::from_blob(&[1, 2, 3]).is_none());
    }
}
