//! The pieces of the `skp_sweep` example that cargo tests also use: which
//! files are swept, how one is opened, the edits a person makes, and the
//! comparison of a written file with the document it was written from.

use std::path::{Path, PathBuf};

use kernel::{Document, NodeId};
use skp_export::{SkpSource, Target};

use super::strict::{self, Strict};

/// Whether a file name ends in `.skp`, in any case: a file named exactly
/// `.skp` has no extension to `Path`, but it is one.
fn has_skp_name(name: &str) -> bool {
    name.len() >= 4
        && name.is_char_boundary(name.len() - 4)
        && name[name.len() - 4..].eq_ignore_ascii_case(".skp")
}

/// Every file whose name ends in `.skp` under `p`; SketchUp's re-saves
/// (`*-resaved.skp`) only with `resaved` (then only those).
pub fn walk(p: &Path, out: &mut Vec<PathBuf>, resaved: bool) {
    if p.is_dir() {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            walk(&e.path(), out, resaved);
        }
    } else if let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned())
        && has_skp_name(&name)
        && name.contains("-resaved") == resaved
    {
        out.push(p.to_path_buf());
    }
}

pub fn open(bytes: &[u8]) -> Result<(Document, SkpSource, usize), String> {
    let out = skp_import::import(bytes).map_err(|e| e.to_string())?;
    let warnings = out.warnings.len();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .map_err(|e| format!("ingest: {e:?}"))?;
    doc.forget_history().map_err(|e| format!("{e:?}"))?;
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    Ok((doc, src, warnings))
}

/// What a file reads back as, without what a save back builds on. Each
/// annotation read from a record that matches one of `unread` (see
/// [`Want::with_unread`]) is left out, and that record is used up.
fn reread(bytes: &[u8], unread: &[String]) -> Result<Document, String> {
    let out = skp_import::import(bytes).map_err(|e| e.to_string())?;
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .map_err(|e| format!("ingest: {e:?}"))?;
    doc.forget_history().map_err(|e| format!("{e:?}"))?;
    if !unread.is_empty()
        && let Ok(m) = skpwright::Model::parse(bytes)
    {
        let mut left = unread.to_vec();
        for &(index, origin) in &provenance.annotations {
            let Some((key, def)) = record_key(&m, origin) else {
                continue;
            };
            // Only a record whose definition the saved file places exactly
            // once (and shows) can be one the source held unread.
            if !placed_once(&m, &def) {
                continue;
            }
            if let Some(at) = left.iter().position(|k| *k == key)
                && let Some(Some(id)) = report.annotations.get(index)
            {
                left.swap_remove(at);
                doc.delete_annotation(*id)
                    .map_err(|e| format!("drop annotation: {e:?}"))?;
            }
        }
    }
    Ok(doc)
}

/// What names a dimension or text record of a file apart from where the file
/// keeps it: its content and the name of its definition. `None` for a record
/// among the model's own entities, which no placement count governs. The
/// key comes with the definition's name.
///
/// The key holds the record's tag (by name) and font (by value), since a
/// save renumbers their slots and indices, and the anchors' kinds; it does
/// not hold what a save renumbers (persistent ids, the entities and paths
/// an anchor names).
fn record_key(
    m: &skpwright::Model,
    origin: skp_import::AnnotationOrigin,
) -> Option<(String, String)> {
    use skp_import::AnnotationOrigin as O;
    let def = |di: Option<usize>| -> Option<String> {
        let di = di?;
        m.definitions
            .iter()
            .find(|d| d.map_index == Some(di))
            .map(|d| d.name.clone())
    };
    // A save renumbers the entities an anchor names; what it is anchored to
    // is the same one, found by its definition and the rest of the record.
    let loose = |a: &mut skpwright::Anchor| {
        (a.entity, a.second) = (None, None);
        a.path.clear();
        a.second_path.clear();
    };
    let layer = |slot: u16| m.layer_of(slot).map(|l| l.name.clone());
    let font = |f: Option<usize>| f.and_then(|i| m.fonts.get(i)).map(|f| format!("{f:?}"));
    match origin {
        O::Dimension { index, .. } => {
            let mut r = m.dimensions.get(index)?.clone();
            let name = def(r.def_index)?;
            let (tag, face) = (layer(r.layer), font(r.font));
            (r.pid, r.def_index, r.layer, r.material, r.font) = (0, None, 0, None, None);
            loose(&mut r.start);
            loose(&mut r.end);
            Some((
                format!("dimension in {name} on {tag:?} in {face:?}: {r:?}"),
                name,
            ))
        }
        O::Text { index, .. } => {
            let mut r = m.texts.get(index)?.clone();
            let name = def(r.def_index)?;
            let (tag, face) = (layer(r.layer), font(r.font));
            (r.pid, r.def_index, r.layer, r.material, r.font) = (0, None, 0, None, None);
            loose(&mut r.anchor);
            Some((
                format!("text in {name} on {tag:?} in {face:?}: {r:?}"),
                name,
            ))
        }
        O::RadialDimension { index, .. } => {
            let mut r = m.radial_dimensions.get(index)?.clone();
            let name = def(r.def_index)?;
            let (tag, face) = (layer(r.layer), font(r.font));
            (r.pid, r.def_index, r.layer, r.material, r.font) = (0, None, 0, None, None);
            r.edge = None;
            Some((
                format!("radial dimension in {name} on {tag:?} in {face:?}: {r:?}"),
                name,
            ))
        }
    }
}

/// Every placement of the definition named `def` in `m`'s composed scene,
/// each with whether it or a container above it is hidden.
fn placements_of(m: &skpwright::Model, def: &str) -> Vec<bool> {
    fn walk(nodes: &[skpwright::Node], def: &str, hidden: bool, out: &mut Vec<bool>) {
        for n in nodes {
            let h = hidden || n.hidden;
            if n.definition.as_deref() == Some(def) {
                out.push(h);
            }
            walk(&n.children, def, h, out);
        }
    }
    let mut out = Vec::new();
    walk(&m.scene(), def, false, &mut out);
    out
}

/// Whether the definition named `def` has exactly one placement in `m`,
/// shown: the one case in which the importer reads a dimension or text
/// held in it. Counted from the file's composed scene (nested placements
/// included), not from the importer's tables.
pub fn placed_once(m: &skpwright::Model, def: &str) -> bool {
    placements_of(m, def) == [false]
}

/// Whether a record's own dictionaries mark it as one Hew wrote (the `hew`
/// dictionary's `annotation` entry): Hew reads those through its own path.
fn is_hews(m: &skpwright::Model, origin: skp_import::AnnotationOrigin) -> bool {
    use skp_import::AnnotationOrigin as O;
    let owner = match origin {
        O::Dimension { index, .. } => skpwright::Owner::Dimension(index),
        O::Text { index, .. } => skpwright::Owner::Text(index),
        O::RadialDimension { index, .. } => skpwright::Owner::RadialDimension(index),
    };
    m.dictionaries
        .iter()
        .filter(|a| a.owner == owner)
        .flat_map(|a| &a.dictionaries)
        .any(|d| d.name == "hew" && d.entries.iter().any(|(k, _)| k == "annotation"))
}

/// A document's strict digest (see [`strict`]), kept to be compared with
/// another's.
pub struct Want(Strict, Vec<String>);

impl Want {
    pub fn of(doc: &Document) -> Want {
        Want(strict::digest(doc), Vec::new())
    }

    /// `self`, which also forgives the annotations a save of an edit of
    /// `source` brings to light: each dimension or text record that the
    /// source file held in a definition and did not show (the importer
    /// reads one only when exactly one placement reaches its definition)
    /// may be read from the saved file once an edit leaves that definition
    /// placed once. Such an annotation is accepted when it comes from a
    /// record of the same content in the definition of the same name, and
    /// once per record the source left unread, and only while that
    /// definition has exactly one placement in the saved file; any other
    /// extra annotation, and any doubled one, is still a difference.
    pub fn with_unread(mut self, source: &[u8]) -> Want {
        if let Ok(out) = skp_import::import(source)
            && let Ok(m) = skpwright::Model::parse(source)
        {
            use skp_import::AnnotationOrigin as O;
            let shown: std::collections::BTreeSet<O> =
                out.provenance.annotations.iter().map(|&(_, o)| o).collect();
            let all = (0..m.dimensions.len())
                .map(|index| O::Dimension { index, pid: 0 })
                .chain((0..m.texts.len()).map(|index| O::Text { index, pid: 0 }))
                .chain(
                    (0..m.radial_dimensions.len())
                        .map(|index| O::RadialDimension { index, pid: 0 }),
                );
            let pid = |o: O| match o {
                O::Dimension { index, .. } => O::Dimension {
                    index,
                    pid: m.dimensions[index].pid,
                },
                O::Text { index, .. } => O::Text {
                    index,
                    pid: m.texts[index].pid,
                },
                O::RadialDimension { index, .. } => O::RadialDimension {
                    index,
                    pid: m.radial_dimensions[index].pid,
                },
            };
            // Unread because its definition is placed more than once: not
            // one Hew wrote (Hew reads those itself), not hidden, and not
            // one the importer showed. A record left out for another reason
            // (an anchor that does not resolve, a hidden container) would
            // not be read after an edit either.
            self.1 = all
                .map(pid)
                .filter(|o| !shown.contains(o) && !is_hews(&m, *o))
                .filter_map(|o| record_key(&m, o))
                .filter(|(_, def)| {
                    let p = placements_of(&m, def);
                    p.len() > 1 && p.iter().all(|h| !h)
                })
                .map(|(key, _)| key)
                .collect();
        }
        self
    }
}

/// The sweep's strict comparison of two documents: one line per way `got`
/// is not `want`, and none when it is. It is stricter than [`super::near`]
/// and [`super::DocD`] equality, which the test suites keep;
/// `checker_specs.rs` states what it forgives.
pub fn compare(want: &Document, got: &Document) -> Vec<String> {
    differs(&Want::of(want), &Want::of(got))
}

/// How many images a file embeds, as skpwright counts them.
pub fn images_in(bytes: &[u8]) -> Option<usize> {
    skpwright::Model::parse(bytes).ok().map(|m| m.images.len())
}

pub fn check(what: &str, bytes: &[u8], target: Target, want: &Want, problems: &mut Vec<String>) {
    check_counting(what, bytes, target, want, problems);
}

/// [`check`], also returning how many images the file embeds (`None` when
/// it does not parse).
pub fn check_counting(
    what: &str,
    bytes: &[u8],
    target: Target,
    want: &Want,
    problems: &mut Vec<String>,
) -> Option<usize> {
    let images = match skpwright::Model::parse(bytes) {
        Err(e) => {
            problems.push(format!("{what}: does not parse: {e:?}"));
            return None;
        }
        Ok(m) => {
            let d: Vec<_> = m
                .diagnostics
                .iter()
                .filter(|d| d.is_desync())
                .take(3)
                .collect();
            if !d.is_empty() {
                problems.push(format!("{what}: desyncs {d:?}"));
            }
            m.images.len()
        }
    };
    if matches!(target, Target::Release(_))
        && let Err(e) = skpwright::verify(bytes)
    {
        problems.push(format!("{what}: stream grammar: {e:?}"));
    }
    let back = match reread(bytes, &want.1) {
        Ok(d) => d,
        Err(e) => {
            problems.push(format!("{what}: does not reimport: {e}"));
            return Some(images);
        }
    };
    // Each document and digest is let go as soon as it has been used.
    let got = Want::of(&back);
    drop(back);
    for d in strict::differences(&want.0, &got.0, no_section_fill(target)) {
        problems.push(format!("{what}: {d}"));
    }
    Some(images)
}

pub fn differs(want: &Want, got: &Want) -> Vec<String> {
    strict::differences(&want.0, &got.0, false)
}

/// Whether the target is a release whose display-settings block has no
/// section-fill byte (release 17 and older; the fill is stored from 18 on).
fn no_section_fill(target: Target) -> bool {
    matches!(target, Target::Release(r) if r.number() <= 17)
}

/// One thing [`edit`] does to a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditStep {
    MoveObject,
    DeleteObject,
    MovePlacement,
    DeletePlacement,
    DrawBox,
    FadeMaterial,
    HideTag,
}

impl EditStep {
    /// The step's name in an output row.
    pub fn name(self) -> &'static str {
        match self {
            EditStep::MoveObject => "move-object",
            EditStep::DeleteObject => "delete-object",
            EditStep::MovePlacement => "move-placement",
            EditStep::DeletePlacement => "delete-placement",
            EditStep::DrawBox => "draw-box",
            EditStep::FadeMaterial => "fade-material",
            EditStep::HideTag => "hide-tag",
        }
    }
}

/// What [`edit`] could not do.
#[derive(Debug, Default)]
pub struct EditReport {
    /// The steps the document refused, each with its reason.
    pub skipped: Vec<(EditStep, String)>,
}

impl EditReport {
    /// What a file's output row says about its edits; empty when every
    /// step was done.
    pub fn note(&self) -> String {
        self.skipped
            .iter()
            .map(|(step, why)| format!(" skipped={}({why})", step.name()))
            .collect()
    }
}

/// The edits a person makes: move a solid up, delete another, move one
/// placement (a group or a component) and delete another, draw a new box,
/// make a material translucent, hide a tag.
///
/// Only what is not locked is edited, and a step the document refuses is
/// left out and named in the report: it is not a failure of the file.
pub fn edit(doc: &mut Document) -> EditReport {
    use kernel::{Plane, Point3, Transform, Vec3};
    let mut report = EditReport::default();
    let mut skip = |step: EditStep, why: String| report.skipped.push((step, why));

    // Solids: the first unlocked one up, the second unlocked one deleted.
    // (Loose geometry, "Model", has no object identity in the file: which
    // Objects it reads back as follows from its faces, so a deletion can
    // join what was split. The acceptance set's `ld-layers` case edits
    // loose geometry.)
    let solids: Vec<kernel::ObjectId> = doc
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Object(o) if doc.object_name(o) != Some("Model") && !doc.node_locked(n) => {
                Some(o)
            }
            _ => None,
        })
        .collect();
    if let Some(&o) = solids.first()
        && let Err(e) = doc.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, 0.5)))
    {
        skip(EditStep::MoveObject, e.to_string());
    }
    if let Some(&o) = solids.get(1)
        && let Err(e) = doc.delete_node(NodeId::Object(o))
    {
        skip(EditStep::DeleteObject, e.to_string());
    }

    // Placements: one moved, another deleted, each the first the document
    // accepts. (A group holding a locked Object is not itself locked, and
    // the document refuses to move or delete it.)
    let placements = |doc: &Document| -> Vec<NodeId> {
        doc.top_level_nodes()
            .into_iter()
            .filter(|&n| !matches!(n, NodeId::Object(_)) && !doc.node_locked(n))
            .collect()
    };
    // Off every axis a guide or a drawn line might run along.
    let aside = Transform::translation(Vec3::new(0.3, 0.2, 0.5));
    let mut moved = None;
    let mut refused = None;
    let candidates = placements(doc);
    for &n in &candidates {
        let r = match n {
            NodeId::Group(g) => doc.transform_group(g, &aside),
            NodeId::Instance(i) => doc.transform_instance(i, &aside),
            NodeId::Object(_) => continue,
        };
        match r {
            Ok(_) => {
                moved = Some(n);
                break;
            }
            Err(e) => refused = Some(e.to_string()),
        }
    }
    if moved.is_none()
        && let Some(why) = refused
    {
        skip(EditStep::MovePlacement, why);
    }
    let mut refused = None;
    let mut deleted = false;
    for &n in candidates.iter().filter(|&&n| Some(n) != moved) {
        match doc.delete_node(n) {
            Ok(_) => {
                deleted = true;
                break;
            }
            Err(e) => refused = Some(e.to_string()),
        }
    }
    if !deleted && let Some(why) = refused {
        skip(EditStep::DeletePlacement, why);
    }

    // A new box.
    let drawn = (|| -> Result<(), String> {
        let s = doc.add_sketch(
            Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        );
        doc.begin_sketch_gesture(s).map_err(|e| e.to_string())?;
        {
            let sk = doc.sketch_mut(s).ok_or("the sketch is not editable")?;
            let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
            let ring = [
                p(-300.0, -300.0),
                p(-299.0, -300.0),
                p(-299.0, -299.0),
                p(-300.0, -299.0),
            ];
            for k in 0..4 {
                sk.add_segment(ring[k], ring[(k + 1) % 4])
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
        doc.end_sketch_gesture(s).map_err(|e| e.to_string())?;
        let region = *doc
            .extrudable_regions(s)
            .map_err(|e| e.to_string())?
            .first()
            .ok_or("the square closes no region")?;
        doc.extrude_region(s, region, 1.0)
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(why) = drawn {
        skip(EditStep::DrawBox, why);
    }

    // A translucent material, a hidden tag.
    let solid = doc
        .materials()
        .iter()
        .find(|(_, m)| m.texture.is_none() && m.color.a == 255)
        .map(|(id, _)| id);
    if let Some(mid) = solid
        && let Err(e) = doc.set_material_alpha(mid, 128)
    {
        skip(EditStep::FadeMaterial, e.to_string());
    }
    let first_tag = doc.tag_meta().map(|(p, _)| p.to_vec()).next();
    if let Some(path) = first_tag {
        doc.set_tag_hidden(path, true);
    }
    report
}
