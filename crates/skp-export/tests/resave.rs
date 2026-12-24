// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Saving back over the `.skp` a document was opened from: an unchanged
//! open-and-save keeps the file's structure — every definition and its
//! geometry as the file has it (soft edges, curves, texture placements,
//! faces' layers and back materials), placements and their ids, materials,
//! layers, scenes, styles and dictionaries — and an edit changes what it
//! touches and nothing else. Each source is opened as the app opens one
//! (`skp_import::import`, `ingest`, `forget_history`,
//! `SkpSource::after_open`).

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use common::digest;
use kernel::{Document, NodeId};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Model, Owner};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../skp-import/tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn all_fixtures() -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skp-import/tests/fixtures");
    let mut out = Vec::new();
    for dir in [root.clone(), root.join("2026")] {
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "skp"))
            .collect();
        names.sort();
        for p in names {
            let label = p.strip_prefix(&root).unwrap().display().to_string();
            out.push((label, std::fs::read(&p).unwrap()));
        }
    }
    out
}

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> Option<(Document, SkpSource)> {
    let out = skp_import::import(bytes).ok()?;
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    Some((doc, src))
}

fn container(bytes: &[u8]) -> Target {
    skp_export::target_of(bytes)
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

// ── A structural digest of a file ─────────────────────────────────────────

#[derive(Debug, PartialEq)]
struct FileD {
    /// Name, kind -> (vertices, edges, faces, soft, curves, textured faces,
    /// back-painted faces, placements), per definition; the root's under
    /// "" (its placements by pid).
    runs: BTreeMap<(String, String), Vec<usize>>,
    /// The root's placements by what they place (ids can change: a 2017
    /// file reuses ids inside definitions, and a root placement holding
    /// one takes a fresh id on any rewrite).
    root_placed: Vec<String>,
    /// Root placement ids no other entity of the file shares.
    root_pids: BTreeSet<u32>,
    materials: Vec<String>,
    layers: Vec<(String, bool)>,
    scenes: Vec<String>,
    styles: usize,
    /// Owner kind, dictionary name — `hew` aside (a save writes its own).
    dictionaries: BTreeMap<(String, String), usize>,
    texts: usize,
    dimensions: usize,
    sections: usize,
}

fn file_digest(m: &Model) -> FileD {
    let mut runs = BTreeMap::new();
    let name_of = |map: usize| {
        m.definitions
            .iter()
            .find(|d| d.map_index == Some(map))
            .map(|d| (d.name.clone(), format!("{:?}", d.kind)))
            .unwrap_or_default()
    };
    let mut root_pids = BTreeSet::new();
    let mut root_placed = Vec::new();
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for r in &m.geometry {
        for pid in r
            .mesh
            .vertex_pids
            .iter()
            .chain(r.mesh.edges.iter().map(|e| &e.pid))
            .chain(r.mesh.faces.iter().map(|f| &f.pid))
            .chain(r.placed.iter().map(|p| &p.pid))
        {
            *counts.entry(*pid).or_insert(0) += 1;
        }
    }
    for r in &m.geometry {
        let key = match r.def_index {
            Some(map) => name_of(map),
            None => {
                root_pids.extend(r.placed.iter().map(|p| p.pid).filter(|p| counts[p] == 1));
                root_placed.extend(r.placed.iter().map(|p| {
                    let (n, k) = name_of(p.defref as usize);
                    // Group definitions take names the writer may choose.
                    if k == "Group" { "group".to_string() } else { n }
                }));
                root_placed.sort();
                (String::new(), "root".into())
            }
        };
        // Group definitions repeat names ("Group#3"); fold them by name.
        let counts = vec![
            r.mesh.vertices.len(),
            r.mesh.edges.len(),
            r.mesh.faces.len(),
            r.mesh.edges.iter().filter(|e| e.soft).count(),
            r.curves.len(),
            r.mesh.faces.iter().filter(|f| f.texture.is_some()).count(),
            r.mesh
                .faces
                .iter()
                .filter(|f| f.back_material.is_some())
                .count(),
            r.placed.len(),
        ];
        runs.entry(key)
            .and_modify(|c: &mut Vec<usize>| {
                for (a, b) in c.iter_mut().zip(&counts) {
                    *a += b
                }
            })
            .or_insert(counts);
    }
    let mut dictionaries = BTreeMap::new();
    for a in &m.dictionaries {
        let kind = format!("{:?}", a.owner)
            .split('(')
            .next()
            .unwrap()
            .to_string();
        for d in &a.dictionaries {
            if d.name != "hew" {
                *dictionaries
                    .entry((kind.clone(), d.name.clone()))
                    .or_insert(0) += 1;
            }
        }
    }
    FileD {
        runs,
        root_placed,
        root_pids,
        // A solid's color alpha is derived from its opacity on write
        // (Skpwright `docs/WRITING.md`); SketchUp reads both the same way.
        materials: m
            .materials
            .iter()
            .map(|x| {
                let mut x = x.clone();
                if let skpwright::Material::Solid { rgba, .. } = &mut x {
                    rgba[3] = 0;
                }
                format!("{x:?}").chars().take(160).collect()
            })
            .collect(),
        layers: m
            .layers
            .iter()
            .map(|l| (l.name.clone(), l.visible))
            .collect(),
        scenes: m
            .scenes
            .iter()
            .map(|s| {
                format!(
                    "{} {:?} {:?} {}",
                    s.name,
                    s.saved,
                    s.style,
                    s.hidden_entities.len()
                )
            })
            .collect(),
        styles: m.styles.len(),
        dictionaries,
        texts: m.texts.len(),
        dimensions: m.dimensions.len(),
        sections: m.geometry.iter().map(|r| r.sections.len()).sum(),
    }
}

fn first_diff(a: &FileD, b: &FileD) -> String {
    let mut out = String::new();
    macro_rules! cmp {
        ($f:ident) => {
            if a.$f != b.$f {
                out += &format!("{}: {:?}\n  != {:?}\n", stringify!($f), a.$f, b.$f);
            }
        };
    }
    cmp!(runs);
    cmp!(root_placed);
    // Every id the file held alone, it still holds.
    if !a.root_pids.is_subset(&b.root_pids) {
        out += &format!(
            "root ids lost: {:?}\n",
            a.root_pids.difference(&b.root_pids).collect::<Vec<_>>()
        );
    }
    cmp!(materials);
    cmp!(layers);
    cmp!(scenes);
    cmp!(styles);
    cmp!(dictionaries);
    cmp!(texts);
    cmp!(dimensions);
    cmp!(sections);
    out.chars().take(4000).collect()
}

#[test]
fn an_unchanged_save_keeps_the_file() {
    let mut failures = Vec::new();
    let mut n = 0;
    for (label, bytes) in all_fixtures() {
        let Some((doc, src)) = open(&bytes) else {
            continue;
        };
        let target = container(&bytes);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let before = Model::parse(&bytes).unwrap();
        let after = Model::parse(&saved.export.bytes).unwrap();
        n += 1;
        if after.diagnostics.iter().any(|d| d.is_desync()) {
            failures.push(format!("{label}: the save reads with desyncs"));
            continue;
        }
        let (a, b) = (file_digest(&before), file_digest(&after));
        let d = first_diff(&a, &b);
        if !d.is_empty() {
            failures.push(format!("{label}:\n{d}"));
        }
        // And it opens as the same document.
        let (back, _) = open(&saved.export.bytes).unwrap();
        let (x, y) = (digest(&doc), digest(&back));
        if x != y {
            let mut why = String::new();
            macro_rules! f {
                ($f:ident) => {
                    if x.$f != y.$f {
                        let (p, q) = (format!("{:?}", x.$f), format!("{:?}", y.$f));
                        let at = p.chars().zip(q.chars()).take_while(|(a, b)| a == b).count();
                        why += &format!(
                            " {} differs at {at}: ...{}... vs ...{}...",
                            stringify!($f),
                            p.chars()
                                .skip(at.saturating_sub(150))
                                .take(300)
                                .collect::<String>(),
                            q.chars()
                                .skip(at.saturating_sub(150))
                                .take(300)
                                .collect::<String>()
                        );
                    }
                };
            }
            f!(roots);
            f!(tags);
            f!(guides);
            f!(section);
            f!(camera);
            f!(scenes);
            f!(sketches);
            f!(attrs);
            failures.push(format!("{label}: reopens as another document:{why}"));
        }
    }
    assert!(n >= 40, "{n}");
    assert!(
        failures.is_empty(),
        "{} of {n}:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_second_unchanged_save_writes_the_same_model() {
    for name in ["house.skp", "2026/house.skp", "feature-pack.skp"] {
        let bytes = fixture(name);
        let (doc, src) = open(&bytes).unwrap();
        let target = container(&bytes);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        let (a, b) = (
            file_digest(&Model::parse(&first.export.bytes).unwrap()),
            file_digest(&Model::parse(&second.export.bytes).unwrap()),
        );
        let d = first_diff(&a, &b);
        assert!(d.is_empty(), "{name}:\n{d}");
    }
}

/// The top-level Object called `name`.
fn object_named(doc: &Document, name: &str) -> kernel::ObjectId {
    doc.visible_object_ids()
        .into_iter()
        .find(|&o| doc.object_name(o) == Some(name))
        .unwrap_or_else(|| panic!("no object '{name}'"))
}

#[test]
fn moving_one_object_rewrites_only_that_object() {
    let bytes = fixture("house.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let wall = object_named(&doc, "Back Wall");
    doc.transform_object(
        wall,
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.5, 0.0)),
    )
    .unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let before = file_digest(&Model::parse(&bytes).unwrap());
    let after_model = Model::parse(&saved.export.bytes).unwrap();
    let after = file_digest(&after_model);
    // Every definition but the wall's keeps its content; the wall's group
    // definition is written anew (one new group definition).
    assert_eq!(before.materials, after.materials);
    assert_eq!(before.layers, after.layers);
    assert_eq!(before.scenes, after.scenes);
    assert!(
        before.root_pids.is_subset(&after.root_pids),
        "unshared ids are kept"
    );
    let (back, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(digest(&doc), digest(&back), "the move is in the file");
}

#[test]
fn deleting_and_adding_objects_lands_in_the_file() {
    let bytes = fixture("2026/house.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let wall = object_named(&doc, "Back Wall");
    doc.delete_node(NodeId::Object(wall)).unwrap();
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap(),
    );
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let p = |x: f64, y: f64| kernel::Point3::new(x, y, 0.0);
        for (a, b) in [
            ((20.0, 20.0), (21.0, 20.0)),
            ((21.0, 20.0), (21.0, 21.0)),
            ((21.0, 21.0), (20.0, 21.0)),
            ((20.0, 21.0), (20.0, 20.0)),
        ] {
            sk.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, 0.5).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let (back, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(digest(&doc), digest(&back));
    let before = file_digest(&Model::parse(&bytes).unwrap());
    let after = file_digest(&Model::parse(&saved.export.bytes).unwrap());
    assert_eq!(before.scenes.len(), after.scenes.len());
    assert_eq!(
        before.root_pids.len(),
        after.root_pids.len(),
        "one gone, one new"
    );
    assert_ne!(before.root_pids, after.root_pids);
}

#[test]
fn a_material_opacity_and_a_tag_visibility_change_in_place() {
    let bytes = fixture("house.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let (mid, m) = doc
        .materials()
        .iter()
        .find(|(_, m)| m.texture.is_none() && m.color.a == 255)
        .map(|(id, m)| (id, m.clone()))
        .unwrap();
    doc.set_material_alpha(mid, 128).unwrap();
    let tag = doc.tag_meta().next().map(|(p, _)| p.to_vec()).unwrap();
    let was_hidden = doc.tag_hidden(&tag);
    doc.set_tag_hidden(tag.clone(), !was_hidden);
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let rec = after
        .materials
        .iter()
        .find(|x| matches!(x, skpwright::Material::Solid { name, .. } if *name == m.name))
        .unwrap();
    assert!(
        matches!(rec, skpwright::Material::Solid { opacity, .. } if (*opacity - 128.0 / 255.0).abs() < 1e-3),
        "{rec:?}"
    );
    let layer = after.layers.iter().find(|l| l.name == tag[0]).unwrap();
    assert_eq!(layer.visible, was_hidden);
    let before = file_digest(&Model::parse(&bytes).unwrap());
    let after = file_digest(&after);
    assert_eq!(before.runs, after.runs, "no geometry rewritten");
}

#[test]
fn a_file_without_provenance_is_written_whole() {
    // A source whose provenance is empty (a raw file) cannot tell what is
    // unchanged: the save writes the document as it stands, never doubling
    // content.
    let bytes = fixture("house.skp");
    let (doc, src) = open(&bytes).unwrap();
    let bare = SkpSource {
        bytes: src.bytes.clone(),
        nodes: Default::default(),
        defs: Default::default(),
        loose: 0,
        annotations: Default::default(),
        unread: None,
        layers: BTreeMap::new(),
        scenes: BTreeMap::new(),
        loose_sketches: BTreeMap::new(),
        root_drawing: false,
        materials: BTreeMap::new(),
        sketch_tags: None,
        saved_as: None,
    };
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&bare),
    )
    .unwrap();
    let (back, _) = open(&saved.export.bytes).unwrap();
    // Written whole, poses are baked in and taken out again: a micron of
    // rounding, as in the round-trip suite.
    let (a, b) = (
        format!("{:?}", digest(&doc)),
        format!("{:?}", digest(&back)),
    );
    assert!(
        a == b || common::near(&a, &b),
        "the document doubled or changed"
    );
}

#[test]
fn a_source_drops_file_content_only_when_the_document_took_none_of_it() {
    let (_, full) = open(&fixture("house.skp")).unwrap();
    let empty = SkpSource {
        nodes: Default::default(),
        defs: Default::default(),
        ..full.clone()
    };
    let provenance = |root_content| skp_import::Provenance {
        root_content,
        ..Default::default()
    };
    assert!(empty.drops_file_content(&provenance(true)));
    assert!(!empty.drops_file_content(&provenance(false)));
    assert!(!full.nodes.is_empty());
    let nodes_only = SkpSource {
        defs: Default::default(),
        ..full.clone()
    };
    assert!(!nodes_only.drops_file_content(&provenance(true)));
}

#[test]
fn a_save_back_never_builds_on_a_file_whose_content_was_all_rejected() {
    // The corner of the box opposite the origin moved onto the origin: read
    // without complaint, refused by the kernel. What the open reports as
    // dropped, the exporter writes over.
    let mut bytes = fixture("box.skp");
    bytes[73_918..73_942].fill(0);
    let out = skp_import::import(&bytes).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let (doc, src) = open(&bytes).unwrap();
    assert!(src.drops_file_content(&out.provenance));
    let target = Target::Release(skpwright::Release::R2017);
    let over = save(&doc, target, env(), Some(&src)).unwrap();
    let alone = save(&doc, target, env(), None).unwrap();
    assert!(
        over.export.bytes == alone.export.bytes,
        "the save back built on the file"
    );
}

#[test]
fn a_save_back_never_builds_on_a_file_read_in_part() {
    // What the open reports as read in part, the exporter writes afresh:
    // the save over such a source is the save with no source at all.
    let mut bytes = fixture("feature-pack.skp");
    bytes[125_002..125_066].fill(0);
    let out = skp_import::import(&bytes).unwrap();
    assert_eq!(
        out.warnings.first().map(String::as_str),
        Some(skp_import::INCOMPLETE_NOTE)
    );
    let (doc, src) = open(&bytes).unwrap();
    let target = Target::Release(skpwright::Release::R2017);
    let over = save(&doc, target, env(), Some(&src)).unwrap();
    let alone = save(&doc, target, env(), None).unwrap();
    assert!(
        over.export.bytes == alone.export.bytes,
        "the save back built on the damaged file"
    );
}

/// A segment on the ground, end to end.
type Segment = ((f64, f64), (f64, f64));

/// A new document holding only free drawing and guides: `region` a closed
/// rectangle on the ground, `lines` two open segments, `guides` a guide
/// line and a guide point.
fn drawing_only(shape: &str) -> Document {
    let mut doc = Document::new();
    let p = |x: f64, y: f64| kernel::Point3::new(x, y, 0.0);
    let segments: &[Segment] = if shape.contains("region") {
        &[
            ((0.0, 0.0), (2.0, 0.0)),
            ((2.0, 0.0), (2.0, 1.0)),
            ((2.0, 1.0), (0.0, 1.0)),
            ((0.0, 1.0), (0.0, 0.0)),
        ]
    } else if shape.contains("lines") {
        &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))]
    } else {
        &[]
    };
    if !segments.is_empty() {
        let s = doc.add_sketch(
            kernel::Plane::from_point_normal(
                kernel::Point3::ORIGIN,
                kernel::Vec3::new(0.0, 0.0, 1.0),
            )
            .unwrap(),
        );
        doc.begin_sketch_gesture(s).unwrap();
        let sk = doc.sketch_mut(s).unwrap();
        for &(a, b) in segments {
            sk.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
        }
        doc.end_sketch_gesture(s).unwrap();
    }
    if shape.contains("guides") {
        doc.add_guide_line(p(0.0, 3.0), kernel::Vec3::new(1.0, 0.0, 0.0))
            .unwrap();
        doc.add_guide_point(kernel::Point3::new(1.0, 1.0, 1.0))
            .unwrap();
    }
    doc
}

#[test]
fn a_hew_file_of_drawing_alone_is_the_documents_own_and_built_on() {
    // Hew writes a document's free drawing as the file's loose faces and
    // edges, marked as drawing, and an open takes all of it back as
    // sketches. Nothing in such a file is left out of the document, so it
    // is not reported as dropped, and a save back builds on it: the file's
    // own units stay over the display units a fresh file would take.
    for shape in ["region", "lines", "guides", "region+guides"] {
        for target in [
            Target::Release(skpwright::Release::R2017),
            Target::ByContent,
        ] {
            let doc = drawing_only(shape);
            let bytes = save(&doc, target, env(), None).unwrap().export.bytes;
            let out = skp_import::import(&bytes).unwrap();
            assert!(out.warnings.is_empty(), "{shape}: {:?}", out.warnings);
            let (back, src) = open(&bytes).unwrap();
            assert!(
                !src.drops_file_content(&out.provenance),
                "{shape} {target:?}: reported as content the document never took"
            );
            let over = skp_export::save_in(
                &back,
                target,
                env(),
                Some(&src),
                skp_export::SaveUnits::New(skp_export::DisplayUnits::Millimeters),
            )
            .unwrap();
            let units = Model::parse(&over.export.bytes).unwrap().units;
            assert_ne!(
                units.length_unit, 2,
                "{shape} {target:?}: the save back wrote a fresh file"
            );
            let (again, _) = open(&over.export.bytes).unwrap();
            assert_eq!(
                (again.sketch_ids().len(), again.guide_ids().len()),
                (doc.sketch_ids().len(), doc.guide_ids().len()),
                "{shape} {target:?}: the save back doubled or lost the drawing"
            );
        }
    }
}

#[test]
fn a_file_of_one_loose_face_without_hews_mark_is_the_documents_own() {
    // The same rectangle with Hew's model dictionary gone, as a file saved
    // again by SketchUp: its loose face is read as geometry, which the
    // document takes, so the file is still its own.
    let doc = drawing_only("region");
    let target = Target::Release(skpwright::Release::R2017);
    let bytes = save(&doc, target, env(), None).unwrap().export.bytes;
    let mut model = Model::parse(&bytes).unwrap();
    model.dictionaries.retain(|a| a.owner != Owner::Model);
    let bytes =
        skpwright::StreamDocument::from_model_with(&model, skpwright::Release::R2017, env())
            .unwrap()
            .write();
    let out = skp_import::import(&bytes).unwrap();
    let (back, src) = open(&bytes).unwrap();
    assert!(
        back.sketch_ids().len() + back.live_object_ids().len() > 0,
        "the face was read"
    );
    assert!(!src.drops_file_content(&out.provenance));
}

/// `doc` saved as a fresh `.skp` for `target`, then `edit` made to the
/// file's model and written again with Hew's dictionaries kept, as a
/// SketchUp save of the file would.
fn hew_file_edited(doc: &Document, target: Target, edit: impl Fn(&mut Model)) -> Vec<u8> {
    let bytes = save(doc, target, env(), None).unwrap().export.bytes;
    let mut model = Model::parse(&bytes).unwrap();
    edit(&mut model);
    match target {
        Target::Release(r) if r.container() == skpwright::Container::Stream => {
            skpwright::StreamDocument::from_model_with(&model, r, env())
                .unwrap()
                .write()
        }
        Target::Release(r) => {
            model
                .to_archive_with(skpwright::ArchiveTarget::Release(r), env())
                .unwrap()
                .0
        }
        Target::ByContent => skpwright::Document::from_model_with(&model, env())
            .unwrap()
            .write()
            .unwrap(),
    }
}

/// The file's root list of loose geometry.
fn root_mesh(model: &mut Model) -> &mut skpwright::Mesh {
    &mut model
        .geometry
        .iter_mut()
        .find(|r| r.def_index.is_none())
        .unwrap()
        .mesh
}

/// A fresh persistent id for `mesh`.
fn next_pid(mesh: &skpwright::Mesh) -> u32 {
    mesh.vertex_pids
        .iter()
        .copied()
        .chain(mesh.faces.iter().map(|f| f.pid))
        .chain(mesh.edges.iter().map(|e| e.pid))
        .max()
        .unwrap_or(0)
        + 1
}

/// Add a vertex at `p` (metres) to `mesh`; its index.
fn add_vertex(mesh: &mut skpwright::Mesh, p: [f64; 3]) -> u32 {
    let pid = next_pid(mesh);
    mesh.vertices.push(p);
    mesh.vertex_pids.push(pid);
    if !mesh.vertices_in.is_empty() {
        mesh.vertices_in.push(p.map(|v| v / 0.0254));
    }
    (mesh.vertices.len() - 1) as u32
}

/// The vertex of `mesh` at `p` (metres).
fn vertex_at(mesh: &skpwright::Mesh, p: [f64; 3]) -> u32 {
    mesh.vertices
        .iter()
        .position(|v| (0..3).all(|k| (v[k] - p[k]).abs() < 1e-9))
        .unwrap() as u32
}

/// Add the closed face through `ring` (vertex indices) to `mesh`, with
/// an edge along each side that has none.
fn add_face(mesh: &mut skpwright::Mesh, ring: &[u32], normal: [f64; 3]) {
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        if !mesh
            .edges
            .iter()
            .any(|e| (e.v0, e.v1) == (a, b) || (e.v0, e.v1) == (b, a))
        {
            let pid = next_pid(mesh);
            mesh.edges.push(skpwright::MeshEdge {
                pid,
                v0: a,
                v1: b,
                ..Default::default()
            });
        }
    }
    let pid = next_pid(mesh);
    mesh.faces.push(skpwright::MeshFace {
        pid,
        outer: ring.to_vec(),
        normal,
        ..Default::default()
    });
}

/// The file `bytes` (written for `target`) opens unbound: the document
/// left part of its root out, so the open reports it dropped, and the
/// exporter writes a fresh file over it rather than build on it.
fn assert_not_the_documents_own(label: &str, bytes: &[u8], target: Target) {
    let out = skp_import::import(bytes).unwrap();
    let (doc, src) = open(bytes).unwrap();
    assert!(
        src.drops_file_content(&out.provenance),
        "{label}: the file is the document's own though the document left part of it out \
         (warnings {:?})",
        out.warnings
    );
    let over = save(&doc, target, env(), Some(&src)).unwrap();
    let alone = save(&doc, target, env(), None).unwrap();
    assert!(
        over.export.bytes == alone.export.bytes,
        "{label}: the save back built on the file"
    );
}

/// The file `bytes` opens bound: nothing in it is left out.
fn assert_the_documents_own(label: &str, bytes: &[u8]) {
    let out = skp_import::import(bytes).unwrap();
    assert!(out.warnings.is_empty(), "{label}: {:?}", out.warnings);
    let (_, src) = open(bytes).unwrap();
    assert!(
        !src.drops_file_content(&out.provenance),
        "{label}: reported as content the document never took"
    );
}

const BOTH: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

#[test]
fn a_hew_drawing_push_pulled_into_a_box_elsewhere_is_not_the_documents_own() {
    // The ground rectangle pulled up into a box (as SketchUp would, keeping
    // Hew's model dictionary): its walls and top lie on no recorded sketch
    // plane, so the open reads only the ground drawing and a save in place
    // would lose the box.
    for target in BOTH {
        let doc = drawing_only("region");
        let bytes = hew_file_edited(&doc, target, |_| {});
        assert_the_documents_own(&format!("{target:?} as written"), &bytes);
        let bytes = hew_file_edited(&doc, target, |m| {
            let mesh = root_mesh(m);
            let corners = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]];
            let bottom: Vec<u32> = corners
                .iter()
                .map(|&[x, y]| vertex_at(mesh, [x, y, 0.0]))
                .collect();
            let top: Vec<u32> = corners
                .iter()
                .map(|&[x, y]| add_vertex(mesh, [x, y, 1.0]))
                .collect();
            add_face(mesh, &top, [0.0, 0.0, 1.0]);
            let sides = [
                [0.0, -1.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0, 0.0, 0.0],
            ];
            for k in 0..4 {
                let j = (k + 1) % 4;
                add_face(mesh, &[bottom[k], bottom[j], top[j], top[k]], sides[k]);
            }
        });
        assert_not_the_documents_own(&format!("{target:?} box"), &bytes, target);
    }
}

#[test]
fn a_hew_drawing_painted_elsewhere_is_not_the_documents_own() {
    // A paint on either side of a drawn region's face: a sketch holds no
    // paint, so a save in place would strip it.
    for target in BOTH {
        for side in ["front", "back"] {
            let mut doc = drawing_only("region");
            doc.add_material(kernel::Material::solid(
                "Red",
                kernel::Rgba8::rgb(200, 30, 30),
            ));
            let bytes = hew_file_edited(&doc, target, |_| {});
            assert_the_documents_own(&format!("{target:?} {side} as written"), &bytes);
            let bytes = hew_file_edited(&doc, target, |m| {
                let slot = m.material_links.first().expect("the material is written").0;
                let face = &mut root_mesh(m).faces[0];
                if side == "front" {
                    face.front_material = Some(slot);
                } else {
                    face.back_material = Some(slot);
                }
            });
            assert_not_the_documents_own(&format!("{target:?} {side} paint"), &bytes, target);
        }
    }
}

#[test]
fn a_hew_drawing_with_a_vertex_moved_off_its_sketch_is_not_the_documents_own() {
    // Two sketches, so each drawn edge names its sketch: an edge named for
    // the ground sketch whose end was lifted off the ground cannot be
    // drawn there.
    for target in BOTH {
        let mut doc = drawing_only("region");
        let s = doc.add_sketch(
            kernel::Plane::from_point_normal(
                kernel::Point3::new(5.0, 0.0, 0.0),
                kernel::Vec3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        doc.begin_sketch_gesture(s).unwrap();
        {
            let sk = doc.sketch_mut(s).unwrap();
            let p = |y: f64, z: f64| kernel::Point3::new(5.0, y, z);
            for (a, b) in [
                ((0.0, 0.0), (1.0, 0.0)),
                ((1.0, 0.0), (1.0, 1.0)),
                ((1.0, 1.0), (0.0, 1.0)),
                ((0.0, 1.0), (0.0, 0.0)),
            ] {
                sk.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
            }
        }
        doc.end_sketch_gesture(s).unwrap();
        let bytes = hew_file_edited(&doc, target, |_| {});
        assert_the_documents_own(&format!("{target:?} as written"), &bytes);
        let bytes = hew_file_edited(&doc, target, |m| {
            let mesh = root_mesh(m);
            let v = vertex_at(mesh, [2.0, 1.0, 0.0]) as usize;
            mesh.vertices[v][2] = 0.3;
            if let Some(x) = mesh.vertices_in.get_mut(v) {
                x[2] = 0.3 / 0.0254;
            }
        });
        assert_not_the_documents_own(&format!("{target:?} moved vertex"), &bytes, target);
    }
}

#[test]
fn a_hew_drawing_with_a_face_added_off_its_planes_is_not_the_documents_own() {
    // A wall drawn beside the ground rectangle, on a plane the file records
    // no sketch on.
    for target in BOTH {
        let doc = drawing_only("region");
        let bytes = hew_file_edited(&doc, target, |m| {
            let mesh = root_mesh(m);
            let ring: Vec<u32> = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
                .iter()
                .map(|&[x, z]| add_vertex(mesh, [x, -1.0, z]))
                .collect();
            add_face(mesh, &ring, [0.0, -1.0, 0.0]);
        });
        assert_not_the_documents_own(&format!("{target:?} wall"), &bytes, target);
    }
}

#[test]
fn dictionaries_on_reused_placements_survive() {
    let bytes = fixture("feature-pack.skp");
    let before = Model::parse(&bytes).unwrap();
    let (doc, src) = open(&bytes).unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let count = |m: &Model| {
        m.dictionaries
            .iter()
            .filter(|a| matches!(a.owner, Owner::Definition(_) | Owner::Instance(..)))
            .flat_map(|a| a.dictionaries.iter())
            .filter(|d| d.name == "dynamic_attributes")
            .count()
    };
    assert!(count(&before) > 0, "the fixture holds a dynamic component");
    assert_eq!(count(&before), count(&after));
}

#[test]
fn saving_again_does_not_double_annotations() {
    // A document with Hew's own dimensions and texts, written and opened
    // as a .skp: each save writes them once, in place of the last save's.
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native.hew");
    let mut doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let free = |x: f64| kernel::Anchor {
        node: None,
        point: kernel::Point3::new(x, 0.0, 0.0),
    };
    doc.add_leader_text(free(1.0), kernel::Vec3::new(0.1, 0.1, 0.0), "Note".into())
        .unwrap();
    let first = save(&doc, Target::ByContent, env(), None).unwrap();
    let (mut opened, src) = open(&first.export.bytes).unwrap();
    assert_eq!(
        opened.annotation_ids().len(),
        1,
        "the text reads back as Hew's"
    );
    let second = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    let third = save(&opened, Target::ByContent, env(), Some(&second.source)).unwrap();
    for bytes in [&second.export.bytes, &third.export.bytes] {
        assert_eq!(Model::parse(bytes).unwrap().texts.len(), 1);
    }
    // Deleting it in Hew deletes it from the file.
    let id = opened.annotation_ids()[0];
    opened.delete_annotation(id).unwrap();
    let fourth = save(&opened, Target::ByContent, env(), Some(&third.source)).unwrap();
    assert!(Model::parse(&fourth.export.bytes).unwrap().texts.is_empty());
}

#[test]
fn a_definitions_guide_point_is_not_added_again_on_each_save() {
    // A component whose definition holds a guide point: Hew shows it once
    // per placement, in the world. Each save keeps it in the definition
    // and adds none of those placements' copies to the model's own list.
    // (Each save added them all again, so the file grew with every save.)
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let mut model = skp_export::author(&doc).model;
    // A definition placed at the top level (the merge rewrites those
    // placements, so the guide must be read before it does).
    let top: BTreeSet<usize> = model
        .scene()
        .iter()
        .filter_map(|n| model.geometry[n.run?].def_index)
        .collect();
    let run = model
        .geometry
        .iter()
        .position(|r| r.def_index.is_some_and(|d| top.contains(&d)))
        .expect("a definition placed at the top level");
    model.geometry[run]
        .guide_points
        .push(skpwright::GuidePoint {
            pid: 900_001,
            point_m: [0.01, 0.02, 0.03],
            anchor_m: [0.01, 0.02, 0.03],
            ..Default::default()
        });
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let points = |d: &Document| {
        d.guide_ids()
            .into_iter()
            .filter(|&g| matches!(d.guide(g), Some(kernel::Guide::Point { .. })))
            .count()
    };
    let (opened, mut src) = open(&bytes).unwrap();
    let shown = points(&opened);
    assert!(shown >= 1, "the definition's point shows");
    for generation in 1..=3 {
        let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let in_defs: usize = m
            .geometry
            .iter()
            .filter(|r| r.def_index.is_some())
            .map(|r| r.guide_points.len())
            .sum();
        let at_root: usize = m
            .geometry
            .iter()
            .filter(|r| r.def_index.is_none())
            .map(|r| r.guide_points.len())
            .sum();
        // The zoo's own guide point is the model's one.
        assert_eq!((in_defs, at_root), (1, 1), "save {generation}");
        let (reopened, _) = open(&saved.export.bytes).unwrap();
        assert_eq!(points(&reopened), shown, "save {generation}");
        src = saved.source;
    }
}

#[test]
fn loose_geometry_keeps_its_layers_when_rewritten() {
    // layers.skp: three loose boxes, each on its own layer. Each opens as
    // an Object tagged with its layer; moving one rewrites the loose
    // geometry, and every box's faces stay on their layer (the moved one's
    // through its tag).
    let bytes = fixture("layers.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let loose: Vec<kernel::ObjectId> = doc
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Object(o) => Some(o),
            _ => None,
        })
        .collect();
    let mut tags: Vec<String> = loose
        .iter()
        .map(|&o| doc.node_tags(NodeId::Object(o)).concat().join("/"))
        .collect();
    tags.sort();
    assert_eq!(tags, ["BigLayer", "LittleLayer", "MediumLayer"]);
    let layers_by_z = |bytes: &[u8]| {
        let m = Model::parse(bytes).unwrap();
        let mut out: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
        for r in m.geometry.iter().filter(|r| r.def_index.is_none()) {
            for f in &r.mesh.faces {
                let name = m
                    .layer_of(f.layer)
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                let x = f
                    .outer
                    .iter()
                    .map(|&v| r.mesh.vertices[v as usize][0])
                    .fold(f64::MAX, f64::min);
                out.entry(name)
                    .or_default()
                    .insert((x * 1e3).round() as i64);
            }
        }
        out
    };
    let before = layers_by_z(&bytes);
    doc.transform_object(
        loose[0],
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 1.0)),
    )
    .unwrap();
    let saved = save(&doc, container(&bytes), env(), Some(&src)).unwrap();
    // (Each box's faces by their smallest x: a move up keeps x.)
    assert_eq!(layers_by_z(&saved.export.bytes), before);
    let (back, _) = open(&saved.export.bytes).unwrap();
    let mut back_tags: Vec<String> = back
        .top_level_nodes()
        .into_iter()
        .map(|n| back.node_tags(n).concat().join("/"))
        .collect();
    back_tags.sort();
    assert_eq!(back_tags, tags);
}

#[test]
fn a_textured_materials_average_color_survives_a_save() {
    // SketchUp draws a textured material in its average color with
    // textures off; Hew keeps none of its own, so a save keeps the file's.
    let avg = |bytes: &[u8]| -> BTreeMap<String, Option<[u8; 4]>> {
        Model::parse(bytes)
            .unwrap()
            .materials
            .iter()
            .filter_map(|m| match m {
                skpwright::Material::Textured { name, avg_rgba, .. } => {
                    Some((name.clone(), *avg_rgba))
                }
                _ => None,
            })
            .collect()
    };
    for name in ["house.skp", "2026/house.skp"] {
        let bytes = fixture(name);
        let (doc, src) = open(&bytes).unwrap();
        let saved = save(&doc, container(&bytes), env(), Some(&src)).unwrap();
        let before = avg(&bytes);
        assert!(
            before.values().any(|c| c.is_some_and(|c| c != [255; 4])),
            "{name}"
        );
        assert_eq!(avg(&saved.export.bytes), before, "{name}");
    }
}

#[test]
fn a_loose_objects_new_tag_and_hidden_state_reach_its_faces() {
    // layers.skp's loose boxes, none moved: one retagged, one hidden. Loose
    // geometry has no placement, so its faces carry both.
    let bytes = fixture("layers.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let tagged = |doc: &Document, name: &str| {
        doc.top_level_nodes()
            .into_iter()
            .find(|&n| doc.node_tags(n).concat().join("/") == name)
            .unwrap()
    };
    let big = tagged(&doc, "BigLayer");
    let medium = tagged(&doc, "MediumLayer");
    doc.remove_node_tag(big, &["BigLayer".to_string()]).unwrap();
    doc.add_node_tag(big, vec!["LittleLayer".to_string()])
        .unwrap();
    doc.set_node_user_hidden(medium, true);
    let saved = save(&doc, container(&bytes), env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let root = m.geometry.iter().find(|r| r.def_index.is_none()).unwrap();
    let mut by_layer: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for f in &root.mesh.faces {
        let name = m
            .layer_of(f.layer)
            .map(|l| l.name.clone())
            .unwrap_or_default();
        let e = by_layer.entry(name).or_default();
        e.0 += 1;
        e.1 += usize::from(f.hidden);
    }
    // Six faces a box: the big one joined the little one's layer; the
    // medium one's faces are hidden.
    assert_eq!(by_layer.get("BigLayer"), None, "{by_layer:?}");
    assert_eq!(by_layer.get("LittleLayer"), Some(&(12, 0)), "{by_layer:?}");
    assert_eq!(by_layer.get("MediumLayer"), Some(&(6, 6)), "{by_layer:?}");
    let (back, _) = open(&saved.export.bytes).unwrap();
    let mut tags: Vec<String> = back
        .top_level_nodes()
        .into_iter()
        .map(|n| back.node_tags(n).concat().join("/"))
        .collect();
    tags.sort();
    // (Loose geometry on one layer reads back as one Object.)
    assert_eq!(tags, ["LittleLayer", "MediumLayer"]);
    // The hidden box reopens hidden, the others shown.
    for n in back.top_level_nodes() {
        let medium = back.node_tags(n).concat().join("/") == "MediumLayer";
        assert_eq!(back.node_user_hidden(n), medium);
    }
}

#[test]
fn a_model_guide_on_a_definitions_guide_line_is_kept() {
    // A definition's guide line and a model-level guide on the same world
    // line: the document shows two coincident guides, and each save keeps
    // both in the file (one for the definition, one for the model).
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let mut model = skp_export::author(&doc).model;
    let (run, world) = {
        let tree = model.scene();
        let n = tree
            .iter()
            .find(|n| n.run.is_some_and(|r| model.geometry[r].def_index.is_some()))
            .expect("a top-level placement");
        (n.run.unwrap(), n.world)
    };
    let di = model.geometry[run].def_index;
    let (local_p, local_d) = ([0.01, 0.02, 0.03], [1.0, 0.0, 0.0]);
    model.guides.push(skpwright::Guide {
        def_index: di,
        point_m: local_p,
        direction: local_d,
        pid: 900_002,
        bounds: [-1e30, 1e30],
        layer: 0,
        material: None,
        hidden: false,
        casts_shadows: true,
        receives_shadows: true,
        stipple: 0xFFFF,
    });
    let t = kernel::Transform::from_affine(&world[..12].try_into().unwrap());
    let wp = t.apply_point(kernel::Point3::new(local_p[0], local_p[1], local_p[2]));
    let wd = t
        .apply_vector(kernel::Vec3::new(local_d[0], local_d[1], local_d[2]))
        .normalized()
        .unwrap();
    model.guides.push(skpwright::Guide {
        def_index: None,
        point_m: [wp.x, wp.y, wp.z],
        direction: [wd.x, wd.y, wd.z],
        pid: 900_003,
        bounds: [-1e30, 1e30],
        layer: 0,
        material: None,
        hidden: false,
        casts_shadows: true,
        receives_shadows: true,
        stipple: 0xFFFF,
    });
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let counts = |bytes: &[u8]| {
        let m = Model::parse(bytes).unwrap();
        (
            m.guides.iter().filter(|g| g.def_index.is_some()).count(),
            m.guides.iter().filter(|g| g.def_index.is_none()).count(),
        )
    };
    let before = counts(&bytes);
    let (opened, mut src) = open(&bytes).unwrap();
    for generation in 1..=3 {
        let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
        assert_eq!(counts(&saved.export.bytes), before, "save {generation}");
        src = saved.source;
    }
}

#[test]
fn a_hidden_guide_is_kept_by_a_save_back_and_a_hidden_layers_opens_tagged() {
    // A model-level guide hidden with Edit > Hide: SketchUp does not draw
    // it, Hew does not open it (a Hew guide has no hidden state), and a
    // save back keeps it in the file as it is. One on a hidden layer opens
    // tagged with the layer, hidden through the tag, and a save back keeps
    // the file's record of it on that layer.
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let mut model = skp_export::author(&doc).model;
    let write = |model: &Model| {
        skpwright::Document::from_model(model)
            .unwrap()
            .write()
            .unwrap()
    };
    let count = |bytes: &[u8]| Model::parse(bytes).unwrap().guides.len();
    let plain = write(&model);
    let (shown, lines) = (open(&plain).unwrap().0.guide_ids().len(), count(&plain));
    let guide = |pid: u32, layer: u16, hidden: bool| skpwright::Guide {
        def_index: None,
        point_m: [0.5, 0.25, 0.125],
        direction: [0.0, 0.0, 1.0],
        pid,
        bounds: [-1e30, 1e30],
        layer,
        material: None,
        hidden,
        casts_shadows: true,
        receives_shadows: true,
        stipple: 0xFFFF,
    };
    model.layers.push(skpwright::Layer {
        name: "Rig".to_string(),
        visible: false,
        rgba: [0, 0, 0, 255],
    });
    let slot = model.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
    model.layer_links.push((slot, model.layers.len() - 1));
    model.guides.push(guide(900_004, 0, true));
    model.guides.push(guide(900_005, slot, false));
    let bytes = write(&model);
    assert_eq!(count(&bytes), lines + 2);
    let (opened, mut src) = open(&bytes).unwrap();
    let ids = opened.guide_ids();
    assert_eq!(
        ids.len(),
        shown + 1,
        "the hidden-layer guide opens, the hidden one does not"
    );
    let on_rig = ids
        .iter()
        .copied()
        .find(|&g| opened.guide_tags(g) == [vec!["Rig".to_string()]])
        .expect("tagged with its layer");
    assert!(!opened.guide_shown(on_rig), "hidden through the tag");
    for generation in 1..=2 {
        let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        assert_eq!(m.guides.len(), lines + 2, "save {generation}");
        assert!(
            m.guides
                .iter()
                .any(|g| g.pid == 900_005 && m.layer_of(g.layer).is_some_and(|l| l.name == "Rig")),
            "save {generation}: the file's guide stays on its layer"
        );
        assert!(
            m.guides.iter().any(|g| g.pid == 900_004 && g.hidden),
            "save {generation}"
        );
        src = saved.source;
    }
}

#[test]
fn a_save_back_keeps_the_files_own_units() {
    // The display units are Hew's preference; a SketchUp file's units are
    // its own setting, and a save back over it keeps them.
    for name in ["house.skp", "2026/house.skp"] {
        let bytes = fixture(name);
        let (doc, src) = open(&bytes).unwrap();
        let before = Model::parse(&bytes).unwrap().units;
        assert_ne!(before.length_unit, 2, "{name}: the fixture is not in mm");
        let saved = skp_export::save_in(
            &doc,
            container(&bytes),
            env(),
            Some(&src),
            skp_export::SaveUnits::New(skp_export::DisplayUnits::Millimeters),
        )
        .unwrap();
        let after = Model::parse(&saved.export.bytes).unwrap().units;
        assert_eq!(
            (
                after.length_format,
                after.length_unit,
                after.length_precision
            ),
            (
                before.length_format,
                before.length_unit,
                before.length_precision
            ),
            "{name}"
        );
        // Without a source to build on, the display units; asked for by
        // name, those units over the file's own too.
        for (source, units) in [
            (
                None,
                skp_export::SaveUnits::New(skp_export::DisplayUnits::Millimeters),
            ),
            (
                Some(&src),
                skp_export::SaveUnits::Set(skp_export::DisplayUnits::Millimeters),
            ),
        ] {
            let out = skp_export::save_in(&doc, container(&bytes), env(), source, units).unwrap();
            let u = Model::parse(&out.export.bytes).unwrap().units;
            assert_eq!(u.length_unit, 2, "{name} {units:?}");
            if source.is_some() {
                // Only the length settings change: the file's angle
                // settings and display switches stay its own.
                let rest = |u: &skpwright::Units| {
                    (
                        u.angle_precision,
                        u.angle_snap,
                        u.snap_angle,
                        u.suppress_units_display,
                        u.force_inch_display,
                    )
                };
                assert_eq!(rest(&u), rest(&before), "{name}");
            }
        }
        // Keeping, a file written from the document alone takes a new
        // SketchUp model's units.
        let kept = skp_export::save_in(
            &doc,
            container(&bytes),
            env(),
            None,
            skp_export::SaveUnits::Keep,
        )
        .unwrap();
        let (u, d) = (
            Model::parse(&kept.export.bytes).unwrap().units,
            skpwright::Units::sketchup_default(),
        );
        assert_eq!(
            (
                u.length_format,
                u.length_unit,
                u.length_precision,
                u.length_snap_length
            ),
            (
                d.length_format,
                d.length_unit,
                d.length_precision,
                d.length_snap_length
            ),
            "{name}"
        );
    }
}

#[test]
fn loose_objects_grouped_in_hew_are_saved_in_their_group() {
    for name in ["house.skp", "2026/house.skp"] {
        let bytes = fixture(name);
        let (mut doc, src) = open(&bytes).unwrap();
        let loose: Vec<NodeId> = doc
            .top_level_nodes()
            .into_iter()
            .filter(|&n| matches!(n, NodeId::Object(o) if doc.object_name(o) == Some("Model")))
            .collect();
        assert!(!loose.is_empty(), "{name}: the house has loose geometry");
        doc.group_nodes(&loose).unwrap();
        let saved = save(&doc, container(&bytes), env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes).unwrap();
        let (a, b) = (
            format!("{:?}", digest(&doc)),
            format!("{:?}", digest(&back)),
        );
        assert!(
            a == b || common::near(&a, &b),
            "{name}: the group survives:\n{}",
            where_differ(&a, &b)
        );
    }
}

#[test]
fn a_scene_hiding_a_member_of_an_unchanged_group_keeps_it_hidden() {
    use kernel::SceneProps;
    // A group made in Hew and saved: the file has it, and Hew has its
    // provenance.
    let bytes = fixture("house.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let walls: Vec<NodeId> = ["Front Wall", "Back Wall"]
        .iter()
        .map(|n| NodeId::Object(object_named(&doc, n)))
        .collect();
    doc.group_nodes(&walls).unwrap();
    let first = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let (mut doc, src) = open(&first.export.bytes).unwrap();
    let (g, m) = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(g) => doc.group_members(g)?.first().map(|&m| (g, m)),
            _ => None,
        })
        .expect("the group reopens");
    let _ = g;
    // Hide a member, capture a scene, show it again: the group is as the
    // file has it, and only the scene hides the member.
    doc.set_node_user_hidden(m, true);
    doc.add_scene(
        Some("Member hidden".into()),
        SceneProps::ALL,
        None,
        None,
        None,
    )
    .unwrap();
    doc.set_node_user_hidden(m, false);
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let (back, _) = open(&saved.export.bytes).unwrap();
    let hidden = |d: &Document| {
        d.scenes()
            .iter()
            .find(|s| s.name == "Member hidden")
            .and_then(|s| s.hidden_nodes.as_ref())
            .map_or(0, |h| h.len())
    };
    assert_eq!(hidden(&doc), 1);
    assert_eq!(hidden(&back), 1, "the member stays hidden in the scene");
}

/// The neighborhood where two digests first part.
fn where_differ(a: &str, b: &str) -> String {
    let at = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let win = |s: &str| {
        s.chars()
            .skip(at.saturating_sub(300))
            .take(600)
            .collect::<String>()
    };
    format!("at {at}:\n  {}\n  {}", win(a), win(b))
}

#[test]
fn sketchup_dimensions_stay_the_files_until_changed() {
    // feature-pack.skp: a dimension and two texts of SketchUp's own; Hew
    // reads the dimension and one text.
    let bytes = fixture("feature-pack.skp");
    let source = Model::parse(&bytes).unwrap();
    let pids = |m: &Model| -> (Vec<u32>, Vec<u32>) {
        (
            m.dimensions.iter().map(|d| d.pid).collect(),
            m.texts.iter().map(|t| t.pid).collect(),
        )
    };
    let hew_marked = |m: &Model| {
        m.dictionaries
            .iter()
            .filter(|a| matches!(a.owner, Owner::Dimension(_) | Owner::Text(_)))
            .count()
    };
    let (mut doc, src) = open(&bytes).unwrap();
    assert_eq!(doc.annotation_ids().len(), 2);
    assert_eq!(src.annotations.len(), 2);

    // Untouched: the file's own records stay, none written again, and a
    // reopen reads the same two (no copies beside them).
    let saved = save(&doc, container(&bytes), env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(pids(&m), pids(&source));
    assert_eq!(hew_marked(&m), 0);
    assert_eq!(saved.source.annotations.len(), 2);
    let (again, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(again.annotation_ids().len(), 2);

    // Deleted in Hew: its record goes; the rest stay.
    let dim = doc
        .annotation_ids()
        .into_iter()
        .find(|&a| {
            matches!(
                doc.annotation(a),
                Some(kernel::Annotation::LinearDimension { .. })
            )
        })
        .unwrap();
    doc.delete_annotation(dim).unwrap();
    let saved = save(&doc, container(&bytes), env(), Some(&saved.source)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert!(m.dimensions.is_empty());
    assert_eq!(pids(&m).1, pids(&source).1);
    assert_eq!(saved.source.annotations.len(), 1);
}

#[test]
fn a_placed_image_stays_the_files_moved_with_its_instance() {
    // 2026/feature-pack.skp: one image among the model's own entities.
    let bytes = fixture("2026/feature-pack.skp");
    let source = Model::parse(&bytes).unwrap();
    // Each placed image with its definition's name in place of its index
    // (a writer numbers definitions its own way).
    let images = |m: &Model| -> Vec<(String, skpwright::ImagePlacement)> {
        m.geometry
            .iter()
            .flat_map(|r| r.images.iter().cloned())
            .map(|im| {
                let name = m
                    .definitions
                    .iter()
                    .find(|d| d.map_index == Some(im.defref as usize))
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                (name, skpwright::ImagePlacement { defref: 0, ..im })
            })
            .collect()
    };
    assert_eq!(images(&source).len(), 1);
    let (mut doc, src) = open(&bytes).unwrap();
    let image = doc
        .instance_ids()
        .into_iter()
        .find(|&i| {
            doc.sid_of(&kernel::EntityRef::Instance(i))
                .and_then(|s| src.nodes.get(&s))
                .is_some_and(|n| matches!(n.origin, skp_import::Origin::Image { .. }))
        })
        .expect("the image is an instance");
    let placed = |m: &Model| m.geometry.iter().map(|r| r.placed.len()).sum::<usize>();

    // Untouched: the file's image as it was, nothing written beside it.
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(images(&m), images(&source));
    assert_eq!(placed(&m), placed(&source));
    let (again, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(again.instance_ids().len(), doc.instance_ids().len());

    // Moved: the file's image moves with it.
    doc.transform_instance(
        image,
        &kernel::Transform::translation(kernel::Vec3::new(1.0, 0.0, 0.0)),
    )
    .unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&saved.source)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let (was, now) = (&images(&source)[0].1, &images(&m)[0].1);
    assert_eq!(now.pid, was.pid);
    assert!(
        (now.transform[9] - was.transform[9] - skpwright::INCH).abs() < 1e-6,
        "{now:?}"
    );
    assert_eq!(placed(&m), placed(&source));

    // Deleted: the image goes.
    doc.delete_node(NodeId::Instance(image)).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&saved.source)).unwrap();
    assert!(images(&Model::parse(&saved.export.bytes).unwrap()).is_empty());
}

#[test]
fn a_placement_hew_never_read_in_stays_on_save_back() {
    // box-group.skp with its box moved out among the model's own entities
    // and the group left holding bare edges, which the document never
    // reads in. A save back keeps the group, placed where it was, with
    // its persistent id.
    let mut m = Model::parse(&fixture("box-group.skp")).unwrap();
    let ri = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_some() && !r.mesh.faces.is_empty())
        .expect("the group's geometry");
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut loose = m.geometry[ri].mesh.clone();
    loose.vertex_pids.iter_mut().for_each(|p| *p = 0);
    loose.edges.iter_mut().for_each(|e| e.pid = 0);
    loose.faces.iter_mut().for_each(|f| f.pid = 0);
    m.geometry[root].mesh = loose;
    m.geometry[ri].mesh.faces.clear();
    let bytes = skpwright::StreamDocument::from_model(&m, skpwright::Release::R2017)
        .unwrap()
        .write();
    let source = Model::parse(&bytes).unwrap();
    let placed = |m: &Model| -> Vec<(u32, [f64; 13])> {
        let mut v: Vec<_> = m
            .geometry
            .iter()
            .flat_map(|r| r.placed.iter().map(|p| (p.pid, p.transform)))
            .collect();
        v.sort_by_key(|p| p.0);
        v
    };
    assert_eq!(placed(&source).len(), 1);
    let (doc, src) = open(&bytes).unwrap();
    assert_eq!(doc.live_object_ids().len(), 1, "the box is read in");
    assert!(doc.instance_ids().is_empty(), "the group is not");
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(placed(&m), placed(&source));
}

#[test]
fn a_second_save_after_editing_a_component_neither_doubles_nor_revives_its_members() {
    // nested-3-deep.skp: the outer component holds two middle placements,
    // each holding two of the leaf. A first save keeps the outer component
    // as the file has it; a later edit inside it rewrites its list, which
    // must hold the document's members only: none twice, none deleted back.
    let bytes = fixture("nested-3-deep.skp");
    // Placements as the model shows them, through every placement of each
    // definition (an edited definition's old record stays, unplaced).
    fn count(nodes: &[skpwright::Node]) -> usize {
        nodes.iter().map(|n| 1 + count(&n.children)).sum()
    }
    let placed = |m: &Model| count(&m.scene());
    let before = placed(&Model::parse(&bytes).unwrap());
    let (mut doc, src) = open(&bytes).unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    assert_eq!(placed(&Model::parse(&saved.export.bytes).unwrap()), before);

    // Inside the one world placement of the outer component: move one
    // middle placement, save; delete the other, save.
    let world = doc.instance_ids()[0];
    let middles = |doc: &Document| -> Vec<kernel::InstanceId> {
        doc.session_direct_members()
            .unwrap()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Instance(i) => Some(i),
                _ => None,
            })
            .collect()
    };
    doc.open_explode_session(world).unwrap();
    let inside = middles(&doc);
    assert_eq!(inside.len(), 2);
    doc.transform_instance(
        inside[0],
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 0.1)),
    )
    .unwrap();
    doc.close_explode_session().unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&saved.source),
    )
    .unwrap();
    let edited = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(placed(&edited), before, "moved");
    // The outer definition is rewritten in its place; the middle and the
    // leaf, untouched, stay the file's own: no definition written again
    // under another name, none left behind unplaced.
    let names = |m: &Model| -> Vec<String> {
        let mut v: Vec<String> = m
            .definitions
            .iter()
            .filter(|d| d.kind == skpwright::DefinitionKind::Component)
            .map(|d| d.name.clone())
            .collect();
        v.sort();
        v
    };
    assert_eq!(names(&edited), names(&Model::parse(&bytes).unwrap()));

    let world = doc.instance_ids()[0];
    doc.open_explode_session(world).unwrap();
    let inside = middles(&doc);
    doc.delete_node(NodeId::Instance(inside[1])).unwrap();
    doc.close_explode_session().unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&saved.source),
    )
    .unwrap();
    // One middle placement fewer, and the two leaves inside it.
    assert_eq!(
        placed(&Model::parse(&saved.export.bytes).unwrap()),
        before - 3,
        "deleted"
    );
}

#[test]
fn a_sketchup_dimension_survives_its_geometry_being_rewritten() {
    // box.skp's loose box with a dimension of SketchUp's own between two
    // of its vertices. Moving the box rewrites its geometry, whose vertices
    // then carry new ids: the file's record would name vertices the file no
    // longer holds, so the document's own dimension takes its place.
    let mut m = Model::parse(&fixture("box.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mesh = &m.geometry[root].mesh;
    let (v0, v1) = (mesh.vertex_pids[0], mesh.vertex_pids[1]);
    // Measured along the line between them (frame 1 measures along x).
    let (p, q) = (mesh.vertices[0], mesh.vertices[1]);
    let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let x_axis = d.map(|c| c / len);
    let normal = if x_axis[2].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let at = |entity| skpwright::Anchor {
        kind: 2,
        entity: Some(entity),
        ..Default::default()
    };
    m.dimensions = vec![skpwright::Dimension {
        start: at(v0),
        end: at(v1),
        normal,
        x_axis,
        offset_m: 0.2,
        variant: 1,
        ..Default::default()
    }];
    let bytes = skpwright::StreamDocument::from_model(&m, skpwright::Release::R2017)
        .unwrap()
        .write();
    let (mut doc, src) = open(&bytes).unwrap();
    assert_eq!(doc.annotation_ids().len(), 1, "the dimension opens");

    // Unchanged: the file's record stays.
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(m.dimensions.len(), 1);
    assert_eq!(m.dimensions[0].start.kind, 2);

    // The box moved: the dimension is still there, now the document's.
    let o = doc.visible_object_ids()[0];
    doc.transform_object(
        o,
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 0.5)),
    )
    .unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&saved.source),
    )
    .unwrap();
    assert!(
        saved
            .export
            .writer_notes
            .iter()
            .all(|n| !n.contains("left out")),
        "{:?}",
        saved.export.writer_notes
    );
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(m.dimensions.len(), 1);
    assert_eq!(m.dimensions[0].start.kind, 1);
}

#[test]
fn a_sketchup_dimension_on_a_copy_made_unique_stays_on_that_copy() {
    // dim-second-instance.skp: a dimension SketchUp drew on the second of
    // two placements of one box component. Making that placement unique
    // gives it a definition of its own, whose vertices carry new ids: the
    // file's record would name vertices only the first placement still
    // holds, so the document's own dimension takes its place, where it was.
    let bytes = fixture("dim-second-instance.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let second = doc
        .instance_ids()
        .into_iter()
        .find(|&i| {
            doc.sid_of(&kernel::EntityRef::Instance(i))
                .and_then(|s| src.nodes.get(&s))
                .is_some_and(|n| n.origin == skp_import::Origin::Instance { pid: 4809 })
        })
        .expect("the second placement");
    doc.make_unique(second).unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    assert!(
        saved
            .export
            .writer_notes
            .iter()
            .all(|n| !n.contains("left out")),
        "{:?}",
        saved.export.writer_notes
    );
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(m.dimensions.len(), 1);
    let d = &m.dimensions[0];
    assert_eq!((d.start.kind, d.end.kind), (1, 1));
    let x = |a: &skpwright::Anchor| a.point_m[0] / 0.0254;
    assert!((x(&d.start) - 48.9375).abs() < 1e-6, "{}", x(&d.start));
    assert!((x(&d.end) - 87.6875).abs() < 1e-6, "{}", x(&d.end));
}

#[test]
fn a_sketchup_dimension_where_two_edges_meet_needs_both_edges_kept() {
    // box-group.skp with a copy of its box among the model's own entities,
    // and a dimension from a vertex of the group's box to where an edge of
    // that box meets an edge of the copy. Moving the copy rewrites its edges: the
    // group's edge is still written but the copy's is not, so the file's
    // record would lose its second edge, and the document's own dimension
    // takes its place.
    let mut m = Model::parse(&fixture("box-group.skp")).unwrap();
    let gi = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_some() && !r.mesh.faces.is_empty())
        .unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let group = m.geometry[root].placed[0].pid;
    let mut loose = m.geometry[gi].mesh.clone();
    loose.vertex_pids.iter_mut().for_each(|p| *p = 0);
    loose.edges.iter_mut().for_each(|e| e.pid = 0);
    loose.faces.iter_mut().for_each(|f| f.pid = 0);
    m.geometry[root].mesh = loose;
    let bytes = skpwright::StreamDocument::from_model(&m, skpwright::Release::R2017)
        .unwrap()
        .write();
    // Ids as written: the copy's edges have theirs now.
    let mut m = Model::parse(&bytes).unwrap();
    let gi = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_some() && !r.mesh.faces.is_empty())
        .unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let g = &m.geometry[gi].mesh;
    let first = &g.edges[0];
    let corner = g.vertices[first.v0 as usize];
    let r = &m.geometry[root].mesh;
    let other = r
        .edges
        .iter()
        .find(|e| {
            let (p, q) = (r.vertices[e.v0 as usize], r.vertices[e.v1 as usize]);
            let along = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
            (along(p, corner) || along(q, corner))
                && !(along(p, g.vertices[first.v1 as usize])
                    || along(q, g.vertices[first.v1 as usize]))
        })
        .expect("a copy's edge meeting the group's edge at its corner");
    let anchor = |kind, entity, path: Vec<u32>| skpwright::Anchor {
        kind,
        entity: Some(entity),
        path,
        ..Default::default()
    };
    // Measured along the group's edge (frame 1 measures along x).
    let q = g.vertices[first.v1 as usize];
    let d = [q[0] - corner[0], q[1] - corner[1], q[2] - corner[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let x_axis = d.map(|c| c / len);
    let normal = if x_axis[2].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    // From a vertex of the group's box, which stays as it is.
    let start = anchor(2, g.vertex_pids[first.v1 as usize], vec![group]);
    m.dimensions = vec![skpwright::Dimension {
        start,
        end: skpwright::Anchor {
            second: Some(other.pid),
            ..anchor(9, first.pid, vec![group])
        },
        normal,
        x_axis,
        variant: 1,
        ..Default::default()
    }];
    let bytes = skpwright::StreamDocument::from_model(&m, skpwright::Release::R2017)
        .unwrap()
        .write();
    let (mut doc, src) = open(&bytes).unwrap();
    assert_eq!(doc.annotation_ids().len(), 1, "the dimension opens");
    let copy = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Object(o) => Some(o),
            _ => None,
        })
        .expect("the copy");
    doc.transform_object(
        copy,
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 0.5)),
    )
    .unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    assert!(
        saved
            .export
            .writer_notes
            .iter()
            .all(|n| !n.contains("left out")),
        "{:?}",
        saved.export.writer_notes
    );
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(m.dimensions.len(), 1);
    assert_eq!(m.dimensions[0].end.kind, 1);
}

#[test]
fn an_image_inside_a_group_stays_the_files_when_the_group_is_rewritten() {
    // image-in-group.skp: feature-pack's picture inside a group. Moving
    // the picture rewrites the group's list; the picture is written back
    // as the file's image (its id and definition), at the new place.
    for name in ["2026/image-in-group.skp", "image-in-group.skp"] {
        let bytes = fixture(name);
        let target = container(&bytes);
        let source = Model::parse(&bytes).unwrap();
        let images = |m: &Model| -> Vec<skpwright::ImagePlacement> {
            m.geometry
                .iter()
                .flat_map(|r| r.images.iter().cloned())
                .collect()
        };
        let was = images(&source);
        assert_eq!(was.len(), 1, "{name}");
        let (mut doc, src) = open(&bytes).unwrap();
        let image = doc
            .instance_ids()
            .into_iter()
            .find(|&i| {
                doc.sid_of(&kernel::EntityRef::Instance(i))
                    .and_then(|s| src.nodes.get(&s))
                    .is_some_and(|n| matches!(n.origin, skp_import::Origin::Image { .. }))
            })
            .unwrap_or_else(|| panic!("{name}: the image is an instance"));
        assert!(
            doc.node_parent(NodeId::Instance(image)).is_some(),
            "{name}: inside the group"
        );
        doc.transform_instance(
            image,
            &kernel::Transform::translation(kernel::Vec3::new(0.0, 2.0, 0.0)),
        )
        .unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let now = images(&m);
        assert_eq!(
            now.len(),
            1,
            "{name}: still one image, no component in its place"
        );
        assert_eq!(now[0].pid, was[0].pid, "{name}");
        // Its definition is the file's image definition (a 2026 writer
        // numbers definitions anew, so by name and kind).
        let def_of = |m: &Model, defref: u32| {
            m.definitions
                .iter()
                .find(|d| d.map_index == Some(defref as usize))
                .map(|d| (d.kind, d.name.clone()))
        };
        assert_eq!(
            def_of(&m, now[0].defref),
            def_of(&source, was[0].defref),
            "{name}"
        );
        assert_eq!(
            def_of(&m, now[0].defref).map(|d| d.0),
            Some(skpwright::DefinitionKind::Image)
        );
        assert!(
            (now[0].transform[10] - was[0].transform[10] - 2.0 * skpwright::INCH).abs() < 1e-6,
            "{name}: moved 2 m along y: {:?}",
            now[0].transform
        );
        // It is still inside the group's list, not the root's.
        let run = m.geometry.iter().find(|r| !r.images.is_empty()).unwrap();
        assert!(
            run.def_index.is_some(),
            "{name}: the image stays in the group"
        );
        // Opened again, the picture is back where it was moved to.
        let (again, _) = open(&saved.export.bytes).unwrap();
        assert_eq!(
            again.instance_ids().len(),
            doc.instance_ids().len(),
            "{name}"
        );
    }
}

#[test]
fn a_group_of_lines_stays_the_files_and_goes_with_its_group() {
    // lines-group.skp: a group holding only edges, with a dimension and a
    // label of its own. An unchanged save keeps the group's list as it
    // is; deleting the group in Hew removes the lines from the file.
    for name in ["2026/lines-group.skp", "lines-group.skp"] {
        let bytes = fixture(name);
        let target = container(&bytes);
        let lines = |m: &Model| -> Vec<usize> {
            m.geometry
                .iter()
                .filter(|r| r.def_index.is_some() && r.mesh.faces.is_empty())
                .map(|r| r.mesh.edges.len())
                .filter(|&n| n > 0)
                .collect()
        };
        let source = Model::parse(&bytes).unwrap();
        assert_eq!(lines(&source), vec![5], "{name}");
        let (mut doc, src) = open(&bytes).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        assert_eq!(lines(&m), vec![5], "{name}: unchanged, kept");
        assert_eq!(
            (m.dimensions.len(), m.texts.len()),
            (source.dimensions.len(), source.texts.len()),
            "{name}: its dimension and label stay the file's"
        );
        // Opened again: the same group of lines.
        let (again, _) = open(&saved.export.bytes).unwrap();
        let g = again
            .group_ids()
            .into_iter()
            .find(|&g| again.group_name(g) == Some("Lines"))
            .unwrap();
        assert_eq!(again.group_member_sketches(g).len(), 1, "{name}");

        let group = doc
            .group_ids()
            .into_iter()
            .find(|&g| doc.group_name(g) == Some("Lines"))
            .unwrap();
        doc.delete_node(NodeId::Group(group)).unwrap();
        let saved = save(&doc, target, env(), Some(&saved.source)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        assert!(
            lines(&m).is_empty(),
            "{name}: the lines went with the group: {:?}",
            lines(&m)
        );
    }
}

/// Drawing added at the root beside the file's loose geometry: the list
/// is marked as drawing, so the loose solids are written as groups and
/// come back as they were.
#[test]
fn drawing_added_at_the_root_keeps_the_loose_solids() {
    let bytes = fixture("layers.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let loose_before = doc.top_level_nodes().len();
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap(),
    );
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(
            kernel::Point3::new(20.0, 20.0, 0.0),
            kernel::Point3::new(21.0, 20.0, 0.0),
        )
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes).unwrap();
        assert_eq!(back.top_level_nodes().len(), loose_before, "{target:?}");
        assert_eq!(digest(&doc), digest(&back), "{target:?}");
    }
}

/// A drafting sketch's tag is its edges' layer in the file, and comes back
/// as the sketch's tag: edges of one plane on two layers open as two
/// sketches, each tagged with its layer, and an untagged sketch's edges
/// stay on the default layer.
#[test]
fn a_sketchs_tag_is_its_edges_layer_and_comes_back() {
    let ground =
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap();
    let line = |x: f64, tags: Vec<Vec<String>>| kernel::ImportSketch {
        plane: ground,
        def: None,
        group: None,
        segments: vec![[
            kernel::Point3::new(x, 0.0, 0.0),
            kernel::Point3::new(x, 1.0, 0.0),
        ]],
        curves: Vec::new(),
        filled: Vec::new(),
        tags,
        imported: false,
    };
    let site = vec!["Site".to_string()];
    let digging = vec!["Digging plan".to_string()];
    let scene = kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: vec![
            kernel::ImportTag {
                path: site.clone(),
                hidden: true,
            },
            kernel::ImportTag {
                path: digging.clone(),
                hidden: false,
            },
        ],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra {
            sketches: vec![
                line(0.0, Vec::new()),
                line(1.0, vec![site.clone()]),
                line(2.0, vec![digging.clone()]),
            ],
            ..Default::default()
        },
    };
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).unwrap();
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let saved = save(&doc, target, env(), None).unwrap();
        let model = Model::parse(&saved.export.bytes).unwrap();
        let mut layers: Vec<String> = model
            .geometry
            .iter()
            .filter(|r| r.def_index.is_none())
            .flat_map(|r| r.mesh.edges.iter())
            .map(|e| {
                model
                    .layer_of(e.layer)
                    .map(|l| l.name.clone())
                    .unwrap_or_default()
            })
            .collect();
        layers.sort();
        assert_eq!(layers, ["Digging plan", "Layer0", "Site"], "{target:?}");

        let (back, _) = open(&saved.export.bytes).unwrap();
        let mut tags: Vec<Vec<Vec<String>>> = back
            .sketch_ids()
            .into_iter()
            .map(|s| back.sketch_tags(s).to_vec())
            .collect();
        tags.sort();
        assert_eq!(
            tags,
            vec![Vec::new(), vec![digging.clone()], vec![site.clone()]],
            "{target:?}"
        );
        assert!(back.tag_hidden(&site), "{target:?}");
        assert_eq!(digest(&doc).sketches, digest(&back).sketches, "{target:?}");

        // Deleting the tag in Hew and saving back takes the layer off the
        // edges (the sketch reads as changed), so it does not come back.
        let (mut edited, src) = open(&saved.export.bytes).unwrap();
        edited.delete_tag(&site).unwrap();
        let resaved = save(&edited, target, env(), Some(&src)).unwrap();
        let (again, _) = open(&resaved.export.bytes).unwrap();
        assert!(
            again
                .sketch_ids()
                .into_iter()
                .all(|s| again.sketch_tags(s) != [site.clone()]),
            "{target:?}"
        );
        assert!(
            !again.tag_meta().any(|(p, _)| p == site.as_slice()),
            "{target:?}"
        );
    }
}

/// A root-level image put into a group in Hew is written into that
/// group's list, not left where the file had it.
#[test]
fn a_root_image_grouped_in_hew_is_written_into_its_group() {
    let bytes = fixture("feature-pack.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let image = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i).and_then(|d| doc.component_name(d)) == Some("Image"))
        .expect("the file's image");
    doc.group_nodes(&[NodeId::Instance(image)]).unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let model = Model::parse(&saved.export.bytes).unwrap();
    let root = model
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    assert!(
        model.geometry[root].images.is_empty(),
        "the image left the root list"
    );
    assert_eq!(
        model.geometry.iter().map(|r| r.images.len()).sum::<usize>(),
        1,
        "and is written once, in the group"
    );
    let (back, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(digest(&doc), digest(&back));
}

/// A tag renamed keeps its layer (and what the file hung on it) even
/// when a new tag has taken its old name.
#[test]
fn a_renamed_tag_keeps_its_layer_when_a_new_tag_takes_its_old_name() {
    let bytes = fixture("layers.skp");
    let (mut doc, src) = open(&bytes).unwrap();
    let mut paths: Vec<Vec<String>> = doc.tag_meta().map(|(p, _)| p.to_vec()).collect();
    paths.sort();
    let old = paths[0].clone();
    let renamed = vec![format!("{} renamed", old[0])];
    doc.rename_tag(&old, renamed.clone()).unwrap();
    // A new box carries a new tag spelled like the old one.
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap(),
    );
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let p = |x: f64, y: f64| kernel::Point3::new(x, y, 0.0);
        for (a, b) in [
            ((20.0, 20.0), (21.0, 20.0)),
            ((21.0, 20.0), (21.0, 21.0)),
            ((21.0, 21.0), (20.0, 21.0)),
            ((20.0, 21.0), (20.0, 20.0)),
        ] {
            sk.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let (new_box, _) = doc.extrude_region(s, region, 0.5).unwrap();
    doc.set_tag_hidden(old.clone(), false);
    doc.add_node_tag(NodeId::Object(new_box), old.clone())
        .unwrap();
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let before = file_digest(&Model::parse(&bytes).unwrap());
    let after = file_digest(&Model::parse(&saved.export.bytes).unwrap());
    assert_eq!(
        after.layers.len(),
        before.layers.len() + 1,
        "{:?}",
        after.layers
    );
    // The old layer, renamed, keeps its position; the new tag's layer is
    // appended after it.
    let old_at = before
        .layers
        .iter()
        .position(|(n, _)| *n == old[0])
        .unwrap();
    assert_eq!(after.layers[old_at].0, renamed[0], "{:?}", after.layers);
    assert_eq!(after.layers.last().unwrap().0, old[0], "{:?}", after.layers);
    let (back, _) = open(&saved.export.bytes).unwrap();
    assert_eq!(digest(&doc), digest(&back));
}

/// Deleting a group whose definition held the file's dimension and text
/// records: the definition is pruned with its records, and the document's
/// annotations (anchored to points, so they outlive the group) are written
/// fresh at the root rather than kept in a list that is gone.
#[test]
fn annotations_kept_in_a_deleted_groups_definition_are_written_again() {
    for name in ["lines-group.skp", "2026/lines-group.skp"] {
        let bytes = fixture(name);
        let (mut doc, src) = open(&bytes).unwrap();
        let before = doc.annotation_ids().len();
        assert_eq!(before, 2, "{name}: the dimension and the label");
        let group = doc
            .group_ids()
            .into_iter()
            .find(|&g| doc.group_name(g) == Some("Lines"))
            .unwrap();
        doc.delete_node(NodeId::Group(group)).unwrap();
        assert_eq!(
            doc.annotation_ids().len(),
            before,
            "{name}: point anchors stay"
        );
        let target = container(&bytes);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let model = Model::parse(&saved.export.bytes).unwrap();
        assert_eq!(
            model.dimensions.len() + model.texts.len(),
            2,
            "{name}: both records are in the file"
        );
        assert!(
            model.dimensions.iter().all(|d| d.def_index.is_none())
                && model.texts.iter().all(|t| t.def_index.is_none()),
            "{name}: at the root, not in the pruned definition"
        );
        let (back, _) = open(&saved.export.bytes).unwrap();
        assert_eq!(back.annotation_ids().len(), 2, "{name}");
        assert_eq!(digest(&doc), digest(&back), "{name}");
    }
}

#[test]
fn a_loop_with_no_face_writes_its_edges_alone() {
    // A closed loop of drawing that has no face (a wire frame opened from
    // SketchUp, say) goes back as edges alone; one given its face by
    // drawing over an edge goes back as a face.
    use kernel::{Plane, Point3, Vec3};
    let mut doc = Document::new();
    let ground = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(ground);
    {
        let sk = doc.sketch_mut(s).unwrap();
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
            (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
            (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).unwrap();
        }
        sk.make_regions_faceless();
    }
    let faces = |doc: &Document| {
        let model = skp_export::author(doc).model;
        let bytes = skpwright::Document::from_model(&model)
            .unwrap()
            .write()
            .unwrap();
        Model::parse(&bytes)
            .unwrap()
            .geometry
            .iter()
            .map(|r| r.topology.faces)
            .sum::<usize>()
    };
    assert_eq!(faces(&doc), 0, "no face for a loop with none");
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
        .unwrap();
    assert_eq!(faces(&doc), 1, "drawn over, the loop has a face to write");
}

#[test]
fn a_guides_first_tag_is_its_layer_in_a_write() {
    use kernel::{ImportGuide, ImportScene, ImportTag, Point3, Vec3};
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: vec![ImportGuide::Line {
            dash: kernel::GuideDash::default(),
            origin: Point3::ORIGIN,
            direction: Vec3::new(1.0, 0.0, 0.0),
            tags: vec![vec!["Rig".to_string()]],
            span: kernel::GuideSpan::INFINITE,
        }],
        tags: vec![ImportTag {
            path: vec!["Rig".to_string()],
            hidden: true,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, Vec::new()).unwrap();
    let model = skp_export::author(&doc).model;
    assert_eq!(model.guides.len(), 1);
    let layer = model.layer_of(model.guides[0].layer).expect("a layer");
    assert_eq!(layer.name, "Rig");
    assert!(!layer.visible, "the hidden tag is a hidden layer");
}

#[test]
fn a_tag_deleted_in_hew_moves_the_files_guide_off_its_layer() {
    // A file guide on layer "Rig" opens tagged "Rig"; deleting the tag in
    // Hew untags the guide, and the save back writes the file's record of
    // it on the default layer, so SketchUp shows it as Hew does.
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let mut model = skp_export::author(&doc).model;
    model.layers.push(skpwright::Layer {
        name: "Rig".to_string(),
        visible: true,
        rgba: [0, 0, 0, 255],
    });
    let slot = model.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
    model.layer_links.push((slot, model.layers.len() - 1));
    model.guides.push(skpwright::Guide {
        def_index: None,
        point_m: [0.5, 0.25, 0.125],
        direction: [0.0, 0.0, 1.0],
        pid: 900_006,
        bounds: [-1e30, 1e30],
        layer: slot,
        material: None,
        hidden: false,
        casts_shadows: true,
        receives_shadows: true,
        stipple: 0xFFFF,
    });
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let (mut opened, src) = open(&bytes).unwrap();
    let rig = opened
        .guide_ids()
        .into_iter()
        .find(|&g| opened.guide_tags(g) == [vec!["Rig".to_string()]])
        .expect("opened tagged");
    opened.delete_tag(&[String::from("Rig")]).unwrap();
    assert!(opened.guide_tags(rig).is_empty());
    let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let g = m
        .guides
        .iter()
        .find(|g| g.pid == 900_006)
        .expect("the file's guide is kept");
    assert_eq!(g.layer, 0, "and moved to the default layer");
}

#[test]
fn a_guide_segment_and_a_ray_open_with_their_stretch_and_save_back_as_they_were() {
    // SketchUp's Tape Measure makes guides that start at a point (a ray)
    // or run between two (a segment), and shows only that stretch. Two
    // collinear half-inch segments in a definition (a furniture model's
    // tick marks) and a model-level ray: each opens with its own stretch,
    // a save back keeps each once with its bounds, and a fresh write
    // writes the bounds Hew holds.
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let mut model = skp_export::author(&doc).model;
    let run = {
        let tree = model.scene();
        tree.iter()
            .find(|n| n.run.is_some_and(|r| model.geometry[r].def_index.is_some()))
            .expect("a top-level placement")
            .run
            .unwrap()
    };
    let di = model.geometry[run].def_index;
    let guide = |def_index, point_m, direction, bounds, pid| skpwright::Guide {
        def_index,
        point_m,
        direction,
        pid,
        bounds,
        layer: 0,
        material: None,
        hidden: false,
        casts_shadows: true,
        receives_shadows: true,
        stipple: 0xFFFF,
    };
    model.guides.push(guide(
        di,
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.5],
        900_010,
    ));
    model.guides.push(guide(
        di,
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.5],
        900_011,
    ));
    model.guides.push(guide(
        None,
        [0.1, 0.2, 0.3],
        [0.0, 0.0, 1.0],
        [0.0, 1e30],
        900_012,
    ));
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let (opened, mut src) = open(&bytes).unwrap();
    let spans: Vec<kernel::GuideSpan> = opened
        .guide_ids()
        .iter()
        .filter_map(|&g| match *opened.guide(g)? {
            kernel::Guide::Line { span, .. } if !span.is_infinite() => Some(span),
            _ => None,
        })
        .collect();
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert!(
        spans.iter().any(|s| s.from == Some(0.0) && s.to.is_none()),
        "the ray starts at its point and runs on: {spans:?}"
    );
    let segments: Vec<f64> = spans.iter().filter_map(|s| Some(s.to? - s.from?)).collect();
    assert_eq!(segments.len(), 2);
    let bounds_of = |bytes: &[u8]| {
        let mut b: Vec<[i64; 2]> = Model::parse(bytes)
            .unwrap()
            .guides
            .iter()
            .filter(|g| g.pid >= 900_010 || g.bounds != [-1e30, 1e30])
            .map(|g| g.bounds.map(|x| (x * 1e6).round() as i64))
            .collect();
        b.sort_unstable();
        b
    };
    let before = bounds_of(&bytes);
    assert_eq!(before.len(), 3);
    for generation in 1..=3 {
        let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
        assert_eq!(
            bounds_of(&saved.export.bytes),
            before,
            "save {generation} keeps each guide once, with its bounds"
        );
        src = saved.source;
    }
    // A fresh write (no source) writes the ray Hew holds with its bounds.
    let fresh = save(&opened, Target::ByContent, env(), None).unwrap();
    let rays: Vec<[f64; 2]> = Model::parse(&fresh.export.bytes)
        .unwrap()
        .guides
        .iter()
        .filter(|g| g.def_index.is_none() && g.bounds[1] >= 1e29 && g.bounds[0].abs() < 1e-9)
        .map(|g| g.bounds)
        .collect();
    assert_eq!(rays.len(), 1, "the ray is written as a ray");
    let (reopened, _) = open(&fresh.export.bytes).unwrap();
    let respans = reopened
        .guide_ids()
        .iter()
        .filter(|&&g| {
            matches!(reopened.guide(g), Some(kernel::Guide::Line { span, .. }) if !span.is_infinite())
        })
        .count();
    assert_eq!(respans, 3, "every stretch comes back from Hew's own write");
}

// ── Every release saves back in its own ───────────────────────────────────

/// A file of any release `skpwright` lists (the 14 stream releases and the
/// seven container years) opens and saves back in that release (the header's own version, `target_of`), twice over, keeping
/// the Object count: written by `skpwright`'s own writer for each release,
/// then opened as the app opens a file.
#[test]
fn every_release_saves_back_in_its_own() {
    let native = Document::load(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native.hew"))
            .unwrap(),
    )
    .unwrap();
    for release in skpwright::Release::ALL
        .into_iter()
        .chain(skpwright::Release::ARCHIVE)
    {
        let n = release.number();
        let first = skp_export::export(&native, Target::Release(release), env())
            .unwrap_or_else(|e| panic!("release {n}: {e}"));
        let mut bytes = first.bytes;
        for round in 1..=2 {
            let target = skp_export::target_of(&bytes);
            assert_eq!(
                target,
                Target::Release(release),
                "release {n} round {round}"
            );
            let (doc, src) = open(&bytes).unwrap_or_else(|| panic!("release {n}: opens"));
            let objects = doc.live_object_ids().len();
            let saved = save(&doc, target, env(), Some(&src))
                .unwrap_or_else(|e| panic!("release {n} round {round}: {e}"));
            let (version, _) = skpwright::header_info(&saved.export.bytes).unwrap();
            assert_eq!(
                skpwright::Release::of_version(&version),
                Some(release),
                "release {n} round {round}: {version}"
            );
            assert!(
                saved
                    .export
                    .writer_notes
                    .iter()
                    .all(|w| !w.contains("is not one Skpwright writes")),
                "{:?}",
                saved.export.writer_notes
            );
            let (again, _) =
                open(&saved.export.bytes).unwrap_or_else(|| panic!("release {n}: reopens"));
            assert_eq!(
                again.live_object_ids().len(),
                objects,
                "release {n} round {round}"
            );
            bytes = saved.export.bytes;
        }
    }
}

/// A real file of release 2013 saves back as release 2013, not 2017.
#[test]
fn a_release_2013_file_saves_back_as_2013() {
    let bytes = fixture("box-v2013.skp");
    let target = skp_export::target_of(&bytes);
    assert_eq!(target, Target::Release(skpwright::Release::R2013));
    let (doc, src) = open(&bytes).unwrap();
    let saved = save(&doc, target, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(m.release(), Some(skpwright::Release::R2013));
}

/// A stream file of a release `skpwright` does not list is read and saved
/// back as the nearest release it writes, and the writer's notes say so.
#[test]
fn an_unlisted_release_file_saves_as_the_nearest_with_a_note() {
    let mut bytes = fixture("box.skp");
    assert_eq!(bytes[36..44], [0x7b, 0, 0x31, 0, 0x37, 0, 0x2e, 0]);
    bytes[38] = b'2';
    bytes[40] = b'3';
    let target = skp_export::target_of(&bytes);
    assert_eq!(target, Target::Release(skpwright::Release::R2020));
    let (doc, src) = open(&bytes).expect("an unlisted release is read");
    let saved = save(&doc, target, env(), Some(&src)).unwrap();
    assert!(
        saved
            .export
            .writer_notes
            .iter()
            .any(|n| n.contains("SketchUp 2023") && n.contains("saved as SketchUp 2020")),
        "{:?}",
        saved.export.writer_notes
    );
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(m.release(), Some(skpwright::Release::R2020));
}

#[test]
fn a_guides_dash_opens_and_is_written_by_a_save_back_and_a_fresh_write() {
    // A file guide stippled dash-dot-dash opens with that dash, a save back
    // keeps it, and a fresh write gives each document guide its own dash
    // (short dashes for one Hew draws, as Hew draws it).
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    let mut model = skp_export::author(&doc).model;
    model.guides.push(skpwright::Guide {
        def_index: None,
        point_m: [0.5, 0.25, 0.125],
        direction: [0.0, 0.0, 1.0],
        pid: 900_010,
        bounds: [-1e30, 1e30],
        layer: 0,
        material: None,
        hidden: false,
        casts_shadows: true,
        receives_shadows: true,
        stipple: 0x1C47,
    });
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let (mut opened, src) = open(&bytes).unwrap();
    let dashes = |d: &Document| -> Vec<u16> {
        d.guide_ids()
            .into_iter()
            .filter(|&g| matches!(d.guide(g), Some(kernel::Guide::Line { .. })))
            .map(|g| d.guide_dash(g).mask())
            .collect()
    };
    assert!(dashes(&opened).contains(&0x1C47), "the file's dash opens");
    let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let kept = m.guides.iter().find(|g| g.pid == 900_010).expect("kept");
    assert_eq!(kept.stipple, 0x1C47, "a save back keeps the file's dash");

    // A guide Hew draws writes short dashes; a fresh write carries each.
    opened
        .add_guide_line(kernel::Point3::ORIGIN, kernel::Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let fresh = skp_export::author(&opened).model;
    let mut written: Vec<u16> = fresh.guides.iter().map(|g| g.stipple).collect();
    written.sort_unstable();
    let mut held = dashes(&opened);
    held.sort_unstable();
    assert_eq!(written, held, "a fresh write gives each guide its dash");
    assert!(written.contains(&0x3333) && written.contains(&0x1C47));
    // And the save back writes the one Hew drew with its dash.
    let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert!(m.guides.iter().any(|g| g.stipple == 0x3333));
}

#[test]
fn a_match_photo_camera_keeps_its_image_width_ratio_and_2d_state_through_a_save_back() {
    // A camera set to an image's width and ratio, in two-point perspective
    // and zoomed: it opens with the width (in meters) and ratio, a save
    // back writes them and the 2D state unchanged, and a camera the user
    // moved is written as a plain camera (zero width and ratio, no 2D).
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let mut doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    doc.set_camera_state(kernel::CameraState::framed(
        kernel::CameraProjection::Perspective,
        35.0,
        kernel::Point3::new(4.0, -6.0, 3.0),
        kernel::Point3::new(0.0, 0.0, 0.0),
        kernel::Vec3::new(0.0, 0.0, 1.0),
    ));
    let mut model = skp_export::author(&doc).model;
    let cam = model.camera.as_mut().expect("a camera is written");
    cam.perspective = true;
    cam.fov_deg = 35.0;
    cam.image_width = 1000.0;
    cam.aspect_ratio = 1.5;
    cam.two_point_perspective = true;
    cam.scale_2d = 2.0;
    cam.offset_2d = [0.25, -0.125];
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let (mut opened, src) = open(&bytes).unwrap();
    let held = opened.camera_state().expect("a camera");
    assert!((held.image_width.unwrap() - 25.4).abs() < 1e-9);
    assert_eq!(held.aspect_ratio, Some(1.5));
    // KB-27: with a ratio the file's 35 degrees is across the frame; Hew
    // holds the vertical angle and writes the across-frame one back.
    let vertical = 2.0 * ((35f64.to_radians() / 2.0).tan() / 1.5).atan().to_degrees();
    assert!((held.fov_deg - vertical).abs() < 1e-9, "{}", held.fov_deg);

    let back = |d: &Document| {
        let saved = save(d, Target::ByContent, env(), Some(&src)).unwrap();
        Model::parse(&saved.export.bytes).unwrap().camera.unwrap()
    };
    // The app records its (unmoved) view at the save.
    opened.set_camera_state(kernel::CameraState {
        image_width: None,
        aspect_ratio: None,
        ..held
    });
    let c = back(&opened);
    assert!((c.image_width - 1000.0).abs() < 1e-6, "{}", c.image_width);
    assert_eq!(c.aspect_ratio, 1.5);
    assert!((c.fov_deg - 35.0).abs() < 1e-9, "{}", c.fov_deg);
    assert!(c.two_point_perspective);
    assert_eq!((c.scale_2d, c.offset_2d), (2.0, [0.25, -0.125]));

    // Orbited: a plain camera.
    opened.set_camera_state(kernel::CameraState {
        eye: held.eye + kernel::Vec3::new(0.5, 0.0, 0.0),
        image_width: None,
        aspect_ratio: None,
        ..held
    });
    let c = back(&opened);
    assert_eq!((c.image_width, c.aspect_ratio), (0.0, 0.0));
    assert!(!c.two_point_perspective);
    assert_eq!((c.scale_2d, c.offset_2d), (1.0, [0.0, 0.0]));

    // A fresh write of a document holding a width writes it in inches.
    opened.set_camera_state(held);
    let fresh = skp_export::author(&opened).model.camera.unwrap();
    assert!((fresh.image_width - 1000.0).abs() < 1e-6);
    assert_eq!(fresh.aspect_ratio, 1.5);
}

#[test]
fn a_hew_written_camera_with_a_ratio_reopens_at_its_angle_old_file_or_new() {
    // Hew writes the angle across the frame beside a ratio and marks the
    // file so; a file an earlier Hew wrote stored the vertical angle there
    // with no mark, and opens with that angle as it is.
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let mut doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    doc.set_camera_state(kernel::CameraState {
        aspect_ratio: Some(1.5),
        ..kernel::CameraState::framed(
            kernel::CameraProjection::Perspective,
            35.0,
            kernel::Point3::new(4.0, -6.0, 3.0),
            kernel::Point3::new(0.0, 0.0, 0.0),
            kernel::Vec3::new(0.0, 0.0, 1.0),
        )
    });
    let reopened = |model: &Model| {
        let bytes = skpwright::Document::from_model(model)
            .unwrap()
            .write()
            .unwrap();
        open(&bytes).unwrap().0.camera_state().expect("a camera")
    };
    let across = 2.0 * ((35f64.to_radians() / 2.0).tan() * 1.5).atan().to_degrees();

    // Today's writer: across the frame in the file, 35 degrees back.
    let model = skp_export::author(&doc).model;
    let cam = model.camera.as_ref().expect("a camera is written");
    assert!((cam.fov_deg - across).abs() < 1e-9, "{}", cam.fov_deg);
    let held = reopened(&model);
    assert!((held.fov_deg - 35.0).abs() < 1e-9, "{}", held.fov_deg);
    assert_eq!(held.aspect_ratio, Some(1.5));

    // An earlier Hew's file: the vertical angle, no mark.
    let mut old = model.clone();
    old.camera.as_mut().unwrap().fov_deg = 35.0;
    for a in old
        .dictionaries
        .iter_mut()
        .filter(|a| a.owner == Owner::Model)
    {
        for d in a.dictionaries.iter_mut().filter(|d| d.name == "hew") {
            let before = d.entries.len();
            d.entries.retain(|(k, _)| k != "fov_across");
            assert_eq!(d.entries.len() + 1, before, "the writer marks the file");
        }
    }
    let held = reopened(&old);
    assert!((held.fov_deg - 35.0).abs() < 1e-9, "{}", held.fov_deg);

    // A save back over the old file writes today's form, marked.
    let bytes = skpwright::Document::from_model(&old)
        .unwrap()
        .write()
        .unwrap();
    let (opened, src) = open(&bytes).unwrap();
    let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    let back = Model::parse(&saved.export.bytes).unwrap();
    let c = back.camera.as_ref().unwrap();
    assert!((c.fov_deg - across).abs() < 1e-9, "{}", c.fov_deg);
    let held = reopened(&back);
    assert!((held.fov_deg - 35.0).abs() < 1e-9, "{}", held.fov_deg);
}

#[test]
fn a_files_section_and_guide_display_settings_open_and_a_save_back_keeps_every_one() {
    // A file's style: a red cut outline 5 px wide, a filled cut, a green
    // active plane, blue guides, hidden geometry and objects, and a section
    // plane with a name and a symbol. Hew holds the cut, fill and guide
    // colors; the hidden settings, the plane's name and the display bits
    // have no Hew counterpart and stay the file's.
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoo.hew");
    let mut doc = Document::load(&std::fs::read(p).unwrap()).unwrap();
    doc.set_view_style(Some(kernel::ViewStyle {
        background: [10, 20, 30],
        sky: None,
        ground: None,
        axes: true,
        section: Default::default(),
        guides_color: None,
        guides_hidden: None,
    }));
    doc.set_section_plane(kernel::SectionPlaneState {
        origin: kernel::Point3::new(0.0, 0.0, 0.5),
        normal: kernel::Vec3::new(0.0, 0.0, 1.0),
        active: true,
    })
    .unwrap();
    let mut model = skp_export::author(&doc).model;
    let r = model.rendering.as_mut().expect("a style is written");
    r.section_cut_color = [200, 0, 0, 255];
    r.section_cut_width = 5;
    r.section_fill = Some(true);
    r.section_fill_color = Some([0, 0, 200, 128]);
    r.active_section_color = [0, 200, 0, 255];
    r.guides_color = [0, 0, 255, 255];
    r.guides_hidden = true;
    r.hidden_geometry = true;
    r.hidden_objects = true;
    r.section_display = 2;
    let sp = model
        .geometry
        .iter_mut()
        .find_map(|g| g.sections.first_mut())
        .expect("the cut is written as a plane");
    sp.name = "Cut A".to_string();
    sp.symbol = "A".to_string();
    let bytes = skpwright::Document::from_model(&model)
        .unwrap()
        .write()
        .unwrap();
    let (opened, src) = open(&bytes).unwrap();
    let style = opened.view_style().expect("the file's style opens");
    assert_eq!(style.section.cut_color, Some([200, 0, 0]));
    assert_eq!(style.section.cut_width, Some(5));
    assert_eq!(style.section.fill, Some(true));
    assert_eq!(style.section.fill_color, Some([0, 0, 200]));
    assert_eq!(style.section.active_color, Some([0, 200, 0]));
    assert_eq!(style.guides_color, Some([0, 0, 255]));
    assert_eq!(style.guides_hidden, Some(true));

    // A save back keeps all of it, the plane's name and symbol included.
    let saved = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let r = m.rendering.expect("the style is kept");
    assert_eq!(r.section_cut_color, [200, 0, 0, 255]);
    assert_eq!(r.section_cut_width, 5);
    assert_eq!(r.section_fill, Some(true));
    assert_eq!(
        r.section_fill_color,
        Some([0, 0, 200, 128]),
        "alpha is kept"
    );
    assert_eq!(r.active_section_color, [0, 200, 0, 255]);
    assert_eq!(r.guides_color, [0, 0, 255, 255]);
    assert!(r.guides_hidden);
    assert!(r.hidden_geometry && r.hidden_objects, "no Hew counterpart");
    assert_eq!(r.section_display, 2);
    let planes: Vec<_> = m.geometry.iter().flat_map(|g| g.sections.iter()).collect();
    assert_eq!(planes.len(), 1);
    assert_eq!(
        (planes[0].name.as_str(), planes[0].symbol.as_str()),
        ("Cut A", "A")
    );

    // A fresh write of the document writes the colors Hew holds.
    let fresh = skp_export::author(&opened).model.rendering.unwrap();
    assert_eq!(fresh.section_cut_color, [200, 0, 0, 255]);
    assert_eq!(fresh.section_cut_width, 5);
    assert_eq!(fresh.guides_color, [0, 0, 255, 255]);
    assert!(fresh.guides_hidden);
}

/// `m` with the dictionaries `dicts` put on `owners`, written and re-read.
fn with_dictionaries(m: &mut Model, owners: Vec<(Owner, &str)>) -> Vec<u8> {
    for (owner, name) in owners {
        m.dictionaries.push(skpwright::Attributes {
            owner,
            dictionaries: vec![skpwright::Dictionary {
                name: name.into(),
                entries: vec![("k".into(), skpwright::Value::Int(1))],
                flag: 0,
                children: Vec::new(),
            }],
        });
    }
    // One file per call: tests run side by side in one process.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("hew-resave-{}-{n}.skp", std::process::id()));
    m.write(&file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    bytes
}

fn dictionary_names(m: &Model, pick: impl Fn(&Owner) -> bool) -> Vec<(Owner, String)> {
    m.dictionaries
        .iter()
        .filter(|a| pick(&a.owner))
        .flat_map(|a| {
            a.dictionaries
                .iter()
                .filter(|d| d.name != "hew")
                .map(|d| (a.owner, d.name.clone()))
        })
        .collect()
}

#[test]
fn removing_a_root_image_drops_its_dictionaries_and_renumbers_the_later_ones() {
    let mut m = Model::parse(&fixture("2026/feature-pack.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| !r.images.is_empty())
        .unwrap();
    // A second placement of the same image after the file's own.
    let mut second = m.geometry[root].images[0].clone();
    second.pid = m
        .geometry
        .iter()
        .flat_map(|r| {
            r.images
                .iter()
                .map(|i| i.pid)
                .chain(r.placed.iter().map(|p| p.pid))
        })
        .max()
        .unwrap()
        + 1000;
    m.geometry[root].images.push(second);
    let bytes = with_dictionaries(
        &mut m,
        vec![
            (Owner::Image(root, 0), "first"),
            (Owner::Image(root, 1), "second"),
        ],
    );
    let read = Model::parse(&bytes).unwrap();
    assert_eq!(read.geometry[root].images.len(), 2);
    let first_pid = read.geometry[root].images[0].pid;
    let second_pid = read.geometry[root].images[1].pid;

    let (mut doc, src) = open(&bytes).unwrap();
    let image = doc
        .instance_ids()
        .into_iter()
        .find(|&i| {
            doc.sid_of(&kernel::EntityRef::Instance(i))
                .and_then(|s| src.nodes.get(&s))
                .is_some_and(
                    |n| matches!(n.origin, skp_import::Origin::Image { pid } if pid == first_pid),
                )
        })
        .expect("the first image is an instance");
    doc.delete_node(NodeId::Instance(image)).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let run = after
        .geometry
        .iter()
        .position(|r| !r.images.is_empty())
        .unwrap();
    assert_eq!(after.geometry[run].images.len(), 1);
    assert_eq!(after.geometry[run].images[0].pid, second_pid);
    let names = dictionary_names(&after, |o| matches!(o, Owner::Image(..)));
    assert_eq!(names, vec![(Owner::Image(run, 0), "second".to_string())]);
}

#[test]
fn removing_a_run_renumbers_the_later_runs_vertex_dictionaries() {
    // The group "Lines" is a definition run of its own; deleting it takes
    // the run away and moves every later run's keys down.
    let mut m = Model::parse(&fixture("2026/lines-group.skp")).unwrap();
    let runs: Vec<usize> = (0..m.geometry.len())
        .filter(|&i| {
            m.geometry[i].def_index.is_some() && !m.geometry[i].mesh.vertex_pids.is_empty()
        })
        .collect();
    // Each run's vertex dictionary is named by the run's vertex count.
    let count = |m: &Model, i: usize| m.geometry[i].mesh.vertex_pids.len();
    let named: Vec<(Owner, String)> = runs
        .iter()
        .map(|&i| (Owner::Vertex(i, 0), format!("v{}", count(&m, i))))
        .collect();
    let owners = named.iter().map(|(o, n)| (*o, n.as_str())).collect();
    let bytes = with_dictionaries(&mut m, owners);
    let before = Model::parse(&bytes).unwrap();
    let (mut doc, src) = open(&bytes).unwrap();
    let group = doc
        .group_ids()
        .into_iter()
        .find(|&g| doc.group_name(g) == Some("Lines"))
        .unwrap();
    doc.delete_node(NodeId::Group(group)).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    assert!(after.geometry.len() < before.geometry.len(), "a run went");
    let names = dictionary_names(&after, |o| matches!(o, Owner::Vertex(..)));
    assert!(!names.is_empty());
    assert!(
        names.len() < runs.len(),
        "the removed run's dictionary went: {names:?}"
    );
    for (owner, name) in &names {
        let Owner::Vertex(k, 0) = owner else {
            panic!("{owner:?}")
        };
        assert_eq!(name, &format!("v{}", count(&after, *k)), "{names:?}");
    }
}

// ── Guides inside definitions ───────────────────────
//
// A SketchUp file holds guides inside definitions; Hew shows each one in
// the world, once per shown placement. A save back keeps a definition's
// guide in the definition only while the document still shows it at every
// pose; otherwise the document's guide is written at the model level.
// Whatever the save does, the reopened document's guides are the
// document's guides before the save: the same set, each once, compared by
// kind, geometry, first tag and dash.

#[derive(Clone, Copy, Debug, PartialEq)]
enum GdKind {
    Line,
    Point,
}

const GD_KINDS: [GdKind; 2] = [GdKind::Line, GdKind::Point];

/// The guide's comparable form: kind, key points, first tag, dash.
#[derive(Debug, Clone)]
struct GdSig {
    kind: &'static str,
    pts: Vec<[f64; 3]>,
    tag: String,
    dash: u16,
}

fn gd_sig(doc: &Document, id: kernel::GuideId) -> GdSig {
    use kernel::Guide;
    let tag = doc
        .guide_tags(id)
        .first()
        .map(|p| p.join("|"))
        .unwrap_or_default();
    let dash = doc.guide_dash(id).mask();
    let arr = |p: kernel::Point3| [p.x, p.y, p.z];
    match *doc.guide(id).unwrap() {
        Guide::Point { position } => GdSig {
            kind: "point",
            pts: vec![arr(position)],
            tag,
            dash: 0,
        },
        Guide::Line {
            origin,
            direction,
            span,
        } => {
            let at = |t: f64| arr(origin + direction * t);
            match (span.from, span.to) {
                (None, None) => {
                    // The line is its foot nearest the world origin and its
                    // direction with a fixed sign.
                    let d = [direction.x, direction.y, direction.z];
                    let o = arr(origin);
                    let t: f64 = (0..3).map(|k| -o[k] * d[k]).sum();
                    let foot = [o[0] + t * d[0], o[1] + t * d[1], o[2] + t * d[2]];
                    let first = d.iter().find(|v| v.abs() > 1e-9).copied().unwrap_or(1.0);
                    let s = if first < 0.0 { -1.0 } else { 1.0 };
                    GdSig {
                        kind: "line",
                        pts: vec![foot, [d[0] * s, d[1] * s, d[2] * s]],
                        tag,
                        dash,
                    }
                }
                (Some(f), Some(t)) => {
                    let (mut a, mut b) = (at(f), at(t));
                    if a > b {
                        std::mem::swap(&mut a, &mut b);
                    }
                    GdSig {
                        kind: "segment",
                        pts: vec![a, b],
                        tag,
                        dash,
                    }
                }
                (Some(f), None) => GdSig {
                    kind: "ray",
                    pts: vec![at(f), [direction.x, direction.y, direction.z]],
                    tag,
                    dash,
                },
                (None, Some(t)) => GdSig {
                    kind: "ray",
                    pts: vec![at(t), [-direction.x, -direction.y, -direction.z]],
                    tag,
                    dash,
                },
            }
        }
    }
}

fn gd_same(a: &GdSig, b: &GdSig) -> bool {
    // Lengths and positions to 0.01 mm; everything else exactly.
    a.kind == b.kind
        && a.tag == b.tag
        && a.dash == b.dash
        && a.pts.len() == b.pts.len()
        && a.pts
            .iter()
            .zip(&b.pts)
            .all(|(p, q)| (0..3).all(|k| (p[k] - q[k]).abs() < 1e-5))
}

fn gd_sigs(doc: &Document) -> Vec<GdSig> {
    doc.guide_ids()
        .into_iter()
        .map(|g| gd_sig(doc, g))
        .collect()
}

/// `None` when `got` is `want` as a multiset (each guide once); else why not.
fn gd_difference(want: &[GdSig], got: &[GdSig]) -> Option<String> {
    let mut left: Vec<&GdSig> = got.iter().collect();
    let mut missing = Vec::new();
    for w in want {
        match left.iter().position(|g| gd_same(w, g)) {
            Some(i) => {
                left.swap_remove(i);
            }
            None => missing.push(w),
        }
    }
    if missing.is_empty() && left.is_empty() {
        None
    } else {
        Some(format!(
            "{} guides want, {} got; missing {missing:?}; extra {left:?}",
            want.len(),
            got.len()
        ))
    }
}

/// What a file holds: guide lines and guide points inside definitions,
/// and at the model level.
#[derive(Debug, PartialEq, Clone, Copy)]
struct GdCounts {
    def_lines: usize,
    root_lines: usize,
    def_points: usize,
    root_points: usize,
}

fn gd_counts(bytes: &[u8]) -> GdCounts {
    let m = Model::parse(bytes).unwrap();
    GdCounts {
        def_lines: m.guides.iter().filter(|g| g.def_index.is_some()).count(),
        root_lines: m.guides.iter().filter(|g| g.def_index.is_none()).count(),
        def_points: m
            .geometry
            .iter()
            .filter(|r| r.def_index.is_some())
            .map(|r| r.guide_points.len())
            .sum(),
        root_points: m
            .geometry
            .iter()
            .filter(|r| r.def_index.is_none())
            .map(|r| r.guide_points.len())
            .sum(),
    }
}

/// A named 1 m cube with its low corner at (x, 0, 0).
fn gd_cube(doc: &mut Document, x: f64, name: &str) -> NodeId {
    use kernel::{Point3, Vec3};
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    );
    let c = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    doc.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();
    let o = *doc.live_object_ids().last().unwrap();
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    NodeId::Object(o)
}

fn gd_group(doc: &mut Document, members: &[NodeId], name: &str) -> NodeId {
    let (g, _) = doc.group_nodes(members).unwrap();
    doc.set_node_name(NodeId::Group(g), Some(name.into()))
        .unwrap();
    NodeId::Group(g)
}

/// Two groups, G and H, each one cube.
fn gd_doc_groups() -> Document {
    let mut d = Document::new();
    let a = gd_cube(&mut d, 0.0, "A");
    let b = gd_cube(&mut d, 4.0, "B");
    gd_group(&mut d, &[a], "G");
    gd_group(&mut d, &[b], "H");
    d
}

/// One component of one cube, and a group H (so a delete leaves a model).
fn gd_doc_component() -> Document {
    let mut d = Document::new();
    let a = gd_cube(&mut d, 0.0, "A");
    let b = gd_cube(&mut d, 4.0, "B");
    d.make_component(&[a]).unwrap();
    gd_group(&mut d, &[b], "H");
    d
}

/// P { C, B } with C a component of one cube, and a group H.
fn gd_doc_nested_component() -> Document {
    let mut d = Document::new();
    let a = gd_cube(&mut d, 0.0, "A");
    let b = gd_cube(&mut d, 2.0, "B");
    let c = gd_cube(&mut d, 6.0, "C");
    let (_, inst, _) = d.make_component(&[a]).unwrap();
    gd_group(&mut d, &[NodeId::Instance(inst), b], "P");
    gd_group(&mut d, &[c], "H");
    d
}

/// P { G { A }, B } and a group H.
fn gd_doc_nested() -> Document {
    let mut d = Document::new();
    let a = gd_cube(&mut d, 0.0, "A");
    let b = gd_cube(&mut d, 2.0, "B");
    let c = gd_cube(&mut d, 6.0, "C");
    let g = gd_group(&mut d, &[a], "G");
    gd_group(&mut d, &[g, b], "P");
    gd_group(&mut d, &[c], "H");
    d
}

fn gd_def(m: &Model, name: &str) -> usize {
    m.definitions
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("no definition {name}"))
        .map_index
        .unwrap()
}

/// The definition of the file's first component.
fn gd_component_def(m: &Model) -> usize {
    m.definitions
        .iter()
        .find(|d| d.kind == skpwright::DefinitionKind::Component)
        .expect("a component definition")
        .map_index
        .unwrap()
}

/// Another placement of `def` beside the first (shifted `dx` inches along
/// x), at the root, as SketchUp's Move+Copy stores it.
fn gd_copy_placement(m: &mut Model, def: usize, dx: f64, hidden: bool) {
    let root = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index.is_none())
        .unwrap();
    let mut p = root
        .placed
        .iter()
        .find(|p| p.defref as usize == def)
        .unwrap()
        .clone();
    p.pid = 90_000 + root.placed.len() as u32;
    p.guid = String::new();
    p.transform[9] += dx;
    p.hidden = hidden;
    root.placed.push(p);
}

/// Add a guide of `kind` to `def`'s definition (`None`: the model's own),
/// at `local` (metres, in the owner's frame), running along z for a line.
/// A line is dashed, so its dash is something to keep.
fn gd_add(
    m: &mut Model,
    def: Option<usize>,
    kind: GdKind,
    local: [f64; 3],
    pid: u32,
    hidden: bool,
) {
    match kind {
        GdKind::Line => m.guides.push(skpwright::Guide {
            def_index: def,
            point_m: local,
            direction: [0.0, 0.0, 1.0],
            pid,
            bounds: [-1e30, 1e30],
            layer: 0,
            material: None,
            hidden,
            casts_shadows: true,
            receives_shadows: true,
            stipple: 0x3333,
        }),
        GdKind::Point => {
            let run = m
                .geometry
                .iter_mut()
                .find(|r| r.def_index == def)
                .expect("the owner's run");
            run.guide_points.push(skpwright::GuidePoint {
                pid,
                point_m: local,
                anchor_m: local,
                hidden,
                ..Default::default()
            });
        }
    }
}

/// `doc` written for `target` with `edit` made to its file's model, and
/// opened as the app opens one.
fn gd_open(
    doc: &Document,
    target: Target,
    edit: impl Fn(&mut Model),
) -> (Vec<u8>, Document, SkpSource) {
    let bytes = hew_file_edited(doc, target, edit);
    let (d, s) = open(&bytes).unwrap();
    (bytes, d, s)
}

fn gd_group_named(doc: &Document, name: &str) -> kernel::GroupId {
    doc.group_ids()
        .into_iter()
        .find(|&g| doc.group_name(g) == Some(name))
        .unwrap_or_else(|| panic!("no group {name}"))
}

fn gd_shift(dx: f64) -> kernel::Transform {
    kernel::Transform::translation(kernel::Vec3::new(dx, 0.0, 0.0))
}

fn gd_instances(doc: &Document) -> Vec<kernel::InstanceId> {
    doc.top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .collect()
}

/// A stream release before 2018 has no place for a guide's dash, so a
/// guide's dash is not compared there.
fn gd_target_holds_no_dash(target: Target) -> bool {
    matches!(target, Target::Release(r) if r < skpwright::Release::R2018)
}

fn gd_without_dash(v: Vec<GdSig>) -> Vec<GdSig> {
    v.into_iter()
        .map(|mut s| {
            s.dash = 0;
            s
        })
        .collect()
}

/// Saves `doc` over `src` for `target`, reopens the file, and notes in
/// `wrong` how its guides differ from the document's. Returns the save.
fn gd_check(
    label: &str,
    doc: &Document,
    src: &SkpSource,
    target: Target,
    wrong: &mut Vec<String>,
) -> skp_export::Saved {
    let want = gd_sigs(doc);
    let saved = save(doc, target, env(), Some(src)).unwrap();
    let (back, _) = open(&saved.export.bytes).unwrap();
    let (want, have) = if gd_target_holds_no_dash(target) {
        (gd_without_dash(want), gd_without_dash(gd_sigs(&back)))
    } else {
        (want, gd_sigs(&back))
    };
    if let Some(why) = gd_difference(&want, &have) {
        wrong.push(format!("{label}: {why}"));
    }
    saved
}

fn gd_none_wrong(wrong: Vec<String>) {
    assert!(
        wrong.is_empty(),
        "the reopened guides differ from the document's:\n  {}",
        wrong.join("\n  ")
    );
}

const GD_LOCAL: [f64; 3] = [0.25, 0.5, 0.0];

#[test]
fn a_moved_group_leaves_its_guide_where_hew_shows_it() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                let g = gd_def(m, "G");
                gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
            });
            assert_eq!(doc.guide_ids().len(), 1, "{label}: the guide shows once");
            let g = gd_group_named(&doc, "G");
            doc.transform_group(g, &gd_shift(3.0)).unwrap();
            gd_check(&label, &doc, &src, target, &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_deleted_group_leaves_its_guide_at_the_model_level() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                let g = gd_def(m, "G");
                gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
            });
            let g = gd_group_named(&doc, "G");
            doc.delete_node(NodeId::Group(g)).unwrap();
            assert_eq!(doc.guide_ids().len(), 1, "{label}: the guide stays in Hew");
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            // On the file itself: the guide is the model's, none is left
            // in a definition.
            let want = match kind {
                GdKind::Line => GdCounts {
                    def_lines: 0,
                    root_lines: 1,
                    def_points: 0,
                    root_points: 0,
                },
                GdKind::Point => GdCounts {
                    def_lines: 0,
                    root_lines: 0,
                    def_points: 0,
                    root_points: 1,
                },
            };
            let got = gd_counts(&saved.export.bytes);
            if got != want {
                wrong.push(format!("{label}: the file holds {got:?}, want {want:?}"));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn moving_one_of_two_placements_of_a_component_keeps_both_guides() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            for which in 0..2 {
                let label = format!("{target:?} {kind:?} moved {which}");
                let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                    let c = gd_component_def(m);
                    gd_copy_placement(m, c, 200.0, false);
                    gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                });
                let inst = gd_instances(&doc);
                assert_eq!(inst.len(), 2, "{label}");
                assert_eq!(doc.guide_ids().len(), 2, "{label}: one guide each");
                doc.transform_instance(inst[which], &gd_shift(3.0)).unwrap();
                gd_check(&label, &doc, &src, target, &mut wrong);
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn deleting_one_of_two_placements_of_a_component_keeps_both_guides() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            for which in 0..2 {
                let label = format!("{target:?} {kind:?} deleted {which}");
                let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                    let c = gd_component_def(m);
                    gd_copy_placement(m, c, 200.0, false);
                    gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                });
                let inst = gd_instances(&doc);
                assert_eq!(inst.len(), 2, "{label}");
                doc.delete_node(NodeId::Instance(inst[which])).unwrap();
                assert_eq!(doc.guide_ids().len(), 2, "{label}: both guides stay");
                gd_check(&label, &doc, &src, target, &mut wrong);
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_moved_component_placement_leaves_its_guide_where_hew_shows_it() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            let inst = gd_instances(&doc);
            assert_eq!(inst.len(), 1, "{label}");
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            doc.transform_instance(inst[0], &gd_shift(3.0)).unwrap();
            gd_check(&label, &doc, &src, target, &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_deleted_component_placement_leaves_its_guide_at_the_model_level() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            let inst = gd_instances(&doc);
            doc.delete_node(NodeId::Instance(inst[0])).unwrap();
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let c = gd_counts(&saved.export.bytes);
            let at_model = match kind {
                GdKind::Line => c.root_lines,
                GdKind::Point => c.root_points,
            };
            // The definition keeps the guide
            // the source had (one), and shows nothing without a placement.
            if at_model != 1 || c.def_lines + c.def_points != 1 {
                wrong.push(format!(
                    "{label}: the file holds {c:?}, want one at the model and the source's one in the definition"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn moving_the_outer_group_of_a_nested_component_keeps_the_guide() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_nested_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            let p = gd_group_named(&doc, "P");
            doc.transform_group(p, &gd_shift(3.0)).unwrap();
            gd_check(&label, &doc, &src, target, &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn moving_the_outer_group_of_a_nested_definition_keeps_the_guide() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_nested(), target, |m| {
                let g = gd_def(m, "G");
                gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
            });
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            let p = gd_group_named(&doc, "P");
            doc.transform_group(p, &gd_shift(3.0)).unwrap();
            gd_check(&label, &doc, &src, target, &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_guide_erased_at_one_placement_stays_erased_there() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            for erased in 0..2 {
                let label = format!("{target:?} {kind:?} erased {erased}");
                let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                    let c = gd_component_def(m);
                    gd_copy_placement(m, c, 200.0, false);
                    gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                });
                let ids = doc.guide_ids();
                assert_eq!(ids.len(), 2, "{label}");
                doc.delete_guide(ids[erased]).unwrap();
                assert_eq!(doc.guide_ids().len(), 1, "{label}");
                let saved = gd_check(&label, &doc, &src, target, &mut wrong);
                // Nothing in the file shows the erased guide again, and
                // the file does not hold more than the document shows.
                let c = gd_counts(&saved.export.bytes);
                if c.def_lines + c.root_lines + c.def_points + c.root_points != 1 {
                    wrong.push(format!("{label}: the file holds {c:?}, want one guide"));
                }
            }
        }
    }
    gd_none_wrong(wrong);
}

/// Two groups G and H whose guides lie on one line in the world: H's
/// placement is G's, so one local guide in each coincides.
fn gd_coincident(m: &mut Model, kind: GdKind) {
    let (g, h) = {
        let root = m
            .geometry
            .iter_mut()
            .find(|r| r.def_index.is_none())
            .unwrap();
        let first = root.placed[0].transform;
        root.placed[1].transform = first;
        (gd_def_in(&root.placed, 0), gd_def_in(&root.placed, 1))
    };
    gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
    gd_add(m, Some(h), kind, GD_LOCAL, 900_102, false);
}

fn gd_def_in(placed: &[skpwright::PlacedInstance], k: usize) -> usize {
    placed[k].defref as usize
}

#[test]
fn two_coincident_definition_guides_are_one_when_the_document_has_one() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| gd_coincident(m, kind));
            let ids = doc.guide_ids();
            assert_eq!(ids.len(), 2, "{label}: coincident, both show");
            doc.delete_guide(ids[0]).unwrap();
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let c = gd_counts(&saved.export.bytes);
            if c.def_lines + c.root_lines + c.def_points + c.root_points != 1 {
                wrong.push(format!("{label}: the file holds {c:?}, want one guide"));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn two_coincident_definition_guides_both_stay_when_one_group_moves() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| gd_coincident(m, kind));
            assert_eq!(doc.guide_ids().len(), 2, "{label}");
            let g = gd_group_named(&doc, "G");
            doc.transform_group(g, &gd_shift(3.0)).unwrap();
            gd_check(&label, &doc, &src, target, &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn an_unchanged_save_keeps_hidden_guides_and_guides_under_hidden_placements() {
    // Guard: a guide hidden in the file, a guide under a
    // hidden placement and a shown one all stay inside their definitions,
    // none is added at the model level, and the document is the same
    // after each save.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let edit = |m: &mut Model| {
                let (g, h) = (gd_def(m, "G"), gd_def(m, "H"));
                // G's guide is shown; a second one of G's is hidden; H's
                // placement is hidden, so its guide never shows.
                gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
                gd_add(m, Some(g), kind, [0.75, 0.5, 0.0], 900_102, true);
                gd_add(m, Some(h), kind, GD_LOCAL, 900_103, false);
                for p in m
                    .geometry
                    .iter_mut()
                    .find(|r| r.def_index.is_none())
                    .unwrap()
                    .placed
                    .iter_mut()
                    .filter(|p| p.defref as usize == h)
                {
                    p.hidden = true;
                }
            };
            let (bytes, doc, mut src) = gd_open(&gd_doc_groups(), target, edit);
            let before = gd_counts(&bytes);
            let want = (3, 0);
            let held = before.def_lines + before.def_points;
            if (held, before.root_lines + before.root_points) != want {
                wrong.push(format!("{label}: the source holds {before:?}"));
            }
            if doc.guide_ids().len() != 1 {
                wrong.push(format!(
                    "{label}: {} guides show, want 1",
                    doc.guide_ids().len()
                ));
            }
            for generation in 1..=2 {
                let saved = gd_check(
                    &format!("{label} save {generation}"),
                    &doc,
                    &src,
                    target,
                    &mut wrong,
                );
                let got = gd_counts(&saved.export.bytes);
                if got != before {
                    wrong.push(format!(
                        "{label} save {generation}: the file holds {got:?}, was {before:?}"
                    ));
                }
                src = saved.source;
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_models_own_guide_keeps_its_id_through_an_edit_that_moves_a_group() {
    // A file's model-level guide is kept as it is, with its id and dash,
    // once, while a definition's guide beside it is lifted by the move.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            for moved in [false, true] {
                let label = format!("{label} moved {moved}");
                let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                    let g = gd_def(m, "G");
                    gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
                    gd_add(m, None, kind, [5.0, 5.0, 0.0], 900_150, false);
                });
                assert_eq!(doc.guide_ids().len(), 2, "{label}");
                if moved {
                    let g = gd_group_named(&doc, "G");
                    doc.transform_group(g, &gd_shift(3.0)).unwrap();
                }
                let saved = gd_check(&label, &doc, &src, target, &mut wrong);
                let m = Model::parse(&saved.export.bytes).unwrap();
                let root_pids: Vec<u32> = match kind {
                    GdKind::Line => m
                        .guides
                        .iter()
                        .filter(|g| g.def_index.is_none())
                        .map(|g| g.pid)
                        .collect(),
                    GdKind::Point => m
                        .geometry
                        .iter()
                        .filter(|r| r.def_index.is_none())
                        .flat_map(|r| r.guide_points.iter().map(|p| p.pid))
                        .collect(),
                };
                if root_pids.iter().filter(|&&p| p == 900_150).count() != 1 {
                    wrong.push(format!(
                        "{label}: the model's guide lost its id: {root_pids:?}"
                    ));
                }
                // (A release 2017 stream holds no dash.)
                if kind == GdKind::Line
                    && target == Target::ByContent
                    && !m
                        .guides
                        .iter()
                        .any(|g| g.pid == 900_150 && g.stipple == 0x3333)
                {
                    wrong.push(format!("{label}: the model's guide lost its dash"));
                }
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn guides_stay_the_documents_through_two_saves_in_a_row() {
    // Moved group, saved twice from the document (the second over the
    // source the first handed on), then the reopened file saved again
    // unchanged: every file reopens to the document's guides and holds
    // as many guides as the first save did.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                let g = gd_def(m, "G");
                gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
            });
            let g = gd_group_named(&doc, "G");
            doc.transform_group(g, &gd_shift(3.0)).unwrap();
            let first = gd_check(&format!("{label} first"), &doc, &src, target, &mut wrong);
            let held = gd_counts(&first.export.bytes);
            let second = gd_check(
                &format!("{label} second"),
                &doc,
                &first.source,
                target,
                &mut wrong,
            );
            let held2 = gd_counts(&second.export.bytes);
            if held2 != held {
                wrong.push(format!("{label}: first {held:?}, second {held2:?}"));
            }
            let (back, back_src) = open(&second.export.bytes).unwrap();
            let third = gd_check(
                &format!("{label} third"),
                &back,
                &back_src,
                target,
                &mut wrong,
            );
            let held3 = gd_counts(&third.export.bytes);
            if held3 != held {
                wrong.push(format!("{label}: first {held:?}, third {held3:?}"));
            }
        }
    }
    gd_none_wrong(wrong);
}

// ── Guides inside definitions, second part ───────────
//
// What a lifted guide carries (tag, dash, span, attributes), the guides
// that are never removed, the dictionaries that name a guide by its place
// in a list, and the order in which document guides are claimed.

/// A layer named `name` added to the file's model; its archive slot.
fn gd_layer(m: &mut Model, name: &str) -> u16 {
    m.layers.push(skpwright::Layer {
        name: name.to_string(),
        visible: true,
        rgba: [0, 0, 0, 255],
    });
    let slot = m.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
    m.layer_links.push((slot, m.layers.len() - 1));
    slot
}

/// Puts the guide just added to `def`'s list on layer `slot`.
fn gd_last_on_layer(m: &mut Model, def: Option<usize>, kind: GdKind, slot: u16) {
    match kind {
        GdKind::Line => m.guides.last_mut().unwrap().layer = slot,
        GdKind::Point => {
            m.geometry
                .iter_mut()
                .find(|r| r.def_index == def)
                .unwrap()
                .guide_points
                .last_mut()
                .unwrap()
                .layer = slot
        }
    }
}

/// Puts every placement of `def` in the root list on layer `slot`.
fn gd_placements_on_layer(m: &mut Model, def: usize, slot: u16) {
    for p in m
        .geometry
        .iter_mut()
        .find(|r| r.def_index.is_none())
        .unwrap()
        .placed
        .iter_mut()
        .filter(|p| p.defref as usize == def)
    {
        p.layer = slot;
    }
}

/// The name of the layer each of a file's model-level guides is on.
fn gd_root_layer_names(bytes: &[u8], kind: GdKind) -> Vec<String> {
    let m = Model::parse(bytes).unwrap();
    let name = |slot: u16| m.layer_of(slot).map(|l| l.name.clone()).unwrap_or_default();
    match kind {
        GdKind::Line => m
            .guides
            .iter()
            .filter(|g| g.def_index.is_none())
            .map(|g| name(g.layer))
            .collect(),
        GdKind::Point => m
            .geometry
            .iter()
            .filter(|r| r.def_index.is_none())
            .flat_map(|r| r.guide_points.iter().map(|p| name(p.layer)))
            .collect(),
    }
}

fn gd_world(doc: &Document, id: kernel::GuideId) -> [f64; 3] {
    match *doc.guide(id).unwrap() {
        kernel::Guide::Line { origin, .. } => [origin.x, origin.y, origin.z],
        kernel::Guide::Point { position } => [position.x, position.y, position.z],
    }
}

/// The document's guides, left to right by x.
fn gd_by_x(doc: &Document) -> Vec<(kernel::GuideId, [f64; 3])> {
    let mut v: Vec<_> = doc
        .guide_ids()
        .into_iter()
        .map(|g| (g, gd_world(doc, g)))
        .collect();
    v.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    v
}

fn gd_total(c: GdCounts) -> usize {
    c.def_lines + c.root_lines + c.def_points + c.root_points
}

fn gd_move_first_instance(doc: &mut Document) {
    let inst = gd_instances(doc);
    doc.transform_instance(inst[0], &gd_shift(3.0)).unwrap();
}

#[test]
fn a_lifted_guide_is_written_on_its_first_tags_layer() {
    // The guide's own tag comes first; the tag of the placement above it
    // comes second and is not the one written.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                let fence = gd_layer(m, "Fence");
                let chain = gd_layer(m, "Chain");
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                gd_last_on_layer(m, Some(c), kind, fence);
                gd_placements_on_layer(m, c, chain);
            });
            let ids = doc.guide_ids();
            assert_eq!(ids.len(), 1, "{label}");
            let first = doc.guide_tags(ids[0]).first().cloned();
            assert_eq!(first, Some(vec!["Fence".to_string()]), "{label}: first tag");
            gd_move_first_instance(&mut doc);
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let names = gd_root_layer_names(&saved.export.bytes, kind);
            if names != ["Fence"] {
                wrong.push(format!("{label}: the lifted guide is on layers {names:?}"));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_lifted_guide_with_no_tag_of_its_own_takes_the_placements_tag() {
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                let chain = gd_layer(m, "Chain");
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                gd_placements_on_layer(m, c, chain);
            });
            let ids = doc.guide_ids();
            assert_eq!(ids.len(), 1, "{label}");
            let first = doc.guide_tags(ids[0]).first().cloned();
            assert_eq!(first, Some(vec!["Chain".to_string()]), "{label}: first tag");
            gd_move_first_instance(&mut doc);
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let names = gd_root_layer_names(&saved.export.bytes, kind);
            if names != ["Chain"] {
                wrong.push(format!("{label}: the lifted guide is on layers {names:?}"));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_lifted_guide_line_keeps_its_dash() {
    // (A release 2017 stream stores no dash: only the 2026 file is read
    // for it; both are compared through the reopened document.)
    let mut wrong = Vec::new();
    for target in BOTH {
        let label = format!("{target:?}");
        let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
            let c = gd_component_def(m);
            gd_add(m, Some(c), GdKind::Line, GD_LOCAL, 900_101, false);
        });
        gd_move_first_instance(&mut doc);
        let saved = gd_check(&label, &doc, &src, target, &mut wrong);
        let m = Model::parse(&saved.export.bytes).unwrap();
        let root: Vec<_> = m.guides.iter().filter(|g| g.def_index.is_none()).collect();
        if root.len() != 1 {
            wrong.push(format!(
                "{label}: {} model-level guides, want 1",
                root.len()
            ));
        } else if target == Target::ByContent && root[0].stipple != 0x3333 {
            wrong.push(format!("{label}: dash {:#x}, want 0x3333", root[0].stipple));
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_lifted_guide_line_keeps_its_span() {
    // A whole line, a segment and a ray each way, as the file's bounds in
    // inches along the line; an open end is stored as +-1e30.
    let cases: [(&str, [f64; 2], &str); 4] = [
        ("line", [-1e30, 1e30], "line"),
        ("segment", [-10.0, 30.0], "segment"),
        ("ray from", [5.0, 1e30], "ray"),
        ("ray to", [-1e30, 5.0], "ray"),
    ];
    let mut wrong = Vec::new();
    for target in BOTH {
        for (name, bounds, want_kind) in cases {
            let label = format!("{target:?} {name}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), GdKind::Line, GD_LOCAL, 900_101, false);
                m.guides.last_mut().unwrap().bounds = bounds;
            });
            let ids = doc.guide_ids();
            assert_eq!(ids.len(), 1, "{label}");
            assert_eq!(gd_sig(&doc, ids[0]).kind, want_kind, "{label}: as opened");
            gd_move_first_instance(&mut doc);
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let m = Model::parse(&saved.export.bytes).unwrap();
            let root: Vec<_> = m.guides.iter().filter(|g| g.def_index.is_none()).collect();
            if root.len() != 1 {
                wrong.push(format!(
                    "{label}: {} model-level guides, want 1",
                    root.len()
                ));
                continue;
            }
            let got = root[0].bounds;
            let same = |a: f64, b: f64| {
                if b.abs() > 1e29 {
                    a.abs() > 1e29 && a.signum() == b.signum()
                } else {
                    (a - b).abs() < 1e-3
                }
            };
            if !(same(got[0], bounds[0]) && same(got[1], bounds[1])) {
                wrong.push(format!("{label}: bounds {got:?}, want {bounds:?}"));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_lifted_guide_line_keeps_the_attributes_the_document_gave_it() {
    let mut wrong = Vec::new();
    for target in BOTH {
        let label = format!("{target:?}");
        let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
            let c = gd_component_def(m);
            gd_add(m, Some(c), GdKind::Line, GD_LOCAL, 900_101, false);
        });
        let ids = doc.guide_ids();
        assert_eq!(ids.len(), 1, "{label}");
        doc.attr_set(
            kernel::AttrTarget::Entity(kernel::EntityRef::Guide(ids[0])),
            "gdtest",
            "k",
            kernel::AttrValue::Int(7),
        )
        .unwrap();
        gd_move_first_instance(&mut doc);
        let saved = gd_check(&label, &doc, &src, target, &mut wrong);
        let m = Model::parse(&saved.export.bytes).unwrap();
        let held = m
            .guides
            .iter()
            .position(|g| g.def_index.is_none())
            .and_then(|i| m.dictionaries.iter().find(|a| a.owner == Owner::Guide(i)))
            .is_some_and(|a| {
                a.dictionaries
                    .iter()
                    .any(|d| d.name == "gdtest" && d.entries.iter().any(|(k, _)| k == "k"))
            });
        if !held {
            wrong.push(format!("{label}: the lifted guide has no gdtest/k"));
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_changed_tag_does_not_break_a_definition_guides_match() {
    // The guide stays in its definition, once, with nothing
    // written beside it. A renamed tag is also the reopened document's.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            for rename in [true, false] {
                let label = format!("{target:?} {kind:?} rename {rename}");
                let (bytes, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                    let g = gd_def(m, "G");
                    let fence = gd_layer(m, "Fence");
                    gd_add(m, Some(g), kind, GD_LOCAL, 900_101, false);
                    gd_last_on_layer(m, Some(g), kind, fence);
                });
                let before = gd_counts(&bytes);
                if gd_total(before) != 1 || before.root_lines + before.root_points != 0 {
                    wrong.push(format!("{label}: the source holds {before:?}"));
                }
                let tag = vec!["Fence".to_string()];
                if rename {
                    doc.rename_tag(&tag, vec!["Rail".to_string()]).unwrap();
                } else {
                    doc.delete_tag(&tag).unwrap();
                }
                let want = gd_sigs(&doc);
                let saved = save(&doc, target, env(), Some(&src)).unwrap();
                let got = gd_counts(&saved.export.bytes);
                if got != before {
                    wrong.push(format!("{label}: the file holds {got:?}, was {before:?}"));
                }
                let (back, _) = open(&saved.export.bytes).unwrap();
                let blank = |v: Vec<GdSig>| -> Vec<GdSig> {
                    v.into_iter()
                        .map(|mut s| {
                            s.tag.clear();
                            s.dash = 0;
                            s
                        })
                        .collect()
                };
                let (want, have) = if rename {
                    (want, gd_sigs(&back))
                } else {
                    // The file keeps its own tag for a deleted one.
                    (blank(want), blank(gd_sigs(&back)))
                };
                if let Some(why) = gd_difference(&want, &have) {
                    wrong.push(format!("{label}: {why}"));
                }
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_definition_with_no_shown_placement_claims_no_document_guide() {
    // A guide under a hidden placement is kept and accounts
    // for nothing, so a guide drawn in Hew on the same place is written.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let probe_edit = |m: &mut Model| {
                let h = gd_def(m, "H");
                gd_add(m, Some(h), kind, GD_LOCAL, 900_103, false);
            };
            let (_, probe, _) = gd_open(&gd_doc_groups(), target, probe_edit);
            assert_eq!(probe.guide_ids().len(), 1, "{label}: the probe");
            let w = gd_world(&probe, probe.guide_ids()[0]);
            let (before, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                probe_edit(m);
                let h = gd_def(m, "H");
                gd_placements_hidden(m, h);
            });
            assert!(doc.guide_ids().is_empty(), "{label}: nothing shows");
            let at = kernel::Point3::new(w[0], w[1], w[2]);
            match kind {
                GdKind::Line => {
                    doc.add_guide_line(at, kernel::Vec3::new(0.0, 0.0, 1.0))
                        .unwrap();
                }
                GdKind::Point => {
                    doc.add_guide_point(at).unwrap();
                }
            }
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let was = gd_counts(&before);
            let got = gd_counts(&saved.export.bytes);
            let held = |c: GdCounts| (c.def_lines + c.def_points, c.root_lines + c.root_points);
            if (held(got), held(was)) != ((1, 1), (1, 0)) {
                wrong.push(format!("{label}: the file held {was:?}, now {got:?}"));
            }
        }
    }
    gd_none_wrong(wrong);
}

fn gd_placements_hidden(m: &mut Model, def: usize) {
    for p in m
        .geometry
        .iter_mut()
        .find(|r| r.def_index.is_none())
        .unwrap()
        .placed
        .iter_mut()
        .filter(|p| p.defref as usize == def)
    {
        p.hidden = true;
    }
}

/// Every guide's dictionary named `gdtest`, as (the guide's id, its
/// `which` text), by the guide the owner names; an owner that names no
/// guide gives id `u32::MAX`.
fn gd_dict_labels(bytes: &[u8]) -> Vec<(u32, String)> {
    let m = Model::parse(bytes).unwrap();
    let mut out = Vec::new();
    for a in &m.dictionaries {
        let pid = match a.owner {
            Owner::Guide(i) => m.guides.get(i).map(|g| g.pid),
            Owner::GuidePoint(r, i) => m
                .geometry
                .get(r)
                .and_then(|r| r.guide_points.get(i))
                .map(|p| p.pid),
            _ => continue,
        };
        for d in a.dictionaries.iter().filter(|d| d.name == "gdtest") {
            for (k, v) in &d.entries {
                if let (true, skpwright::Value::Text(t)) = (k == "which", v) {
                    out.push((pid.unwrap_or(u32::MAX), t.clone()));
                }
            }
        }
    }
    out.sort();
    out
}

#[test]
fn removing_a_definition_guide_re_indexes_the_dictionaries_that_name_guides_by_position() {
    // Owner::Guide for a line, Owner::GuidePoint for a
    // point): three guides in one definition, a dictionary on each; the
    // middle one is erased in Hew, so it leaves the definition, and the
    // other two keep their own dictionaries, and only theirs.
    let labels = [(900_101, "first"), (900_102, "second"), (900_103, "third")];
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (bytes, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                for (k, (pid, which)) in labels.iter().enumerate() {
                    let local = [0.25 * (k as f64 + 1.0), 0.5, 0.0];
                    gd_add(m, Some(c), kind, local, *pid, false);
                    let owner = match kind {
                        GdKind::Line => Owner::Guide(m.guides.len() - 1),
                        GdKind::Point => {
                            let ri = m
                                .geometry
                                .iter()
                                .position(|r| r.def_index == Some(c))
                                .unwrap();
                            Owner::GuidePoint(ri, m.geometry[ri].guide_points.len() - 1)
                        }
                    };
                    m.dictionaries.push(skpwright::Attributes {
                        owner,
                        dictionaries: vec![skpwright::Dictionary {
                            name: "gdtest".to_string(),
                            entries: vec![(
                                "which".to_string(),
                                skpwright::Value::Text((*which).to_string()),
                            )],
                            flag: 0,
                            children: Vec::new(),
                        }],
                    });
                }
            });
            let want_before: Vec<(u32, String)> =
                labels.iter().map(|(p, w)| (*p, w.to_string())).collect();
            let held = gd_dict_labels(&bytes);
            if held != want_before {
                wrong.push(format!("{label}: the source's dictionaries are {held:?}"));
                continue;
            }
            let by_x = gd_by_x(&doc);
            assert_eq!(by_x.len(), 3, "{label}");
            doc.delete_guide(by_x[1].0).unwrap();
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let c = gd_counts(&saved.export.bytes);
            if (c.def_lines + c.def_points, c.root_lines + c.root_points) != (2, 0) {
                wrong.push(format!(
                    "{label}: the file holds {c:?}, want two in the definition"
                ));
            }
            let want = vec![
                (900_101, "first".to_string()),
                (900_103, "third".to_string()),
            ];
            let got = gd_dict_labels(&saved.export.bytes);
            if got != want {
                wrong.push(format!(
                    "{label}: the dictionaries are {got:?}, want {want:?}"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}

/// The first of two groups' coincident guides plus a model-level guide of
/// the file's on the same place, `world` in metres.
fn gd_coincident_with_model(m: &mut Model, kind: GdKind, world: [f64; 3]) {
    gd_coincident(m, kind);
    gd_add(m, None, kind, world, 900_150, false);
}

#[test]
fn definition_guides_claim_before_the_models_own_guide() {
    // Three file guides on one place, the document shows two
    // of them. The two definition guides claim first, so both stay in
    // their definitions and the model-level one is the one that goes.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, probe, _) = gd_open(&gd_doc_groups(), target, |m| gd_coincident(m, kind));
            let w = gd_world(&probe, probe.guide_ids()[0]);
            let (_, mut doc, src) = gd_open(&gd_doc_groups(), target, |m| {
                gd_coincident_with_model(m, kind, w)
            });
            let ids = doc.guide_ids();
            assert_eq!(ids.len(), 3, "{label}: three coincident guides show");
            doc.delete_guide(ids[0]).unwrap();
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let c = gd_counts(&saved.export.bytes);
            let held = (c.def_lines + c.def_points, c.root_lines + c.root_points);
            if held != (2, 0) {
                wrong.push(format!(
                    "{label}: the file holds {c:?}, want both in definitions"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn of_two_coincident_definition_guides_the_earlier_definitions_stays() {
    // Definition guides claim in definition order, so with
    // one document guide for two, the earlier definition's (G, before H)
    // keeps it and the later one's is removed.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (bytes, mut doc, src) =
                gd_open(&gd_doc_groups(), target, |m| gd_coincident(m, kind));
            let model = Model::parse(&bytes).unwrap();
            let (g, h) = (gd_def(&model, "G"), gd_def(&model, "H"));
            assert!(g < h, "{label}: G is defined before H");
            let ids = doc.guide_ids();
            assert_eq!(ids.len(), 2, "{label}");
            doc.delete_guide(ids[1]).unwrap();
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let m = Model::parse(&saved.export.bytes).unwrap();
            let left: Vec<u32> = match kind {
                GdKind::Line => m.guides.iter().map(|x| x.pid).collect(),
                GdKind::Point => m
                    .geometry
                    .iter()
                    .flat_map(|r| r.guide_points.iter().map(|p| p.pid))
                    .collect(),
            };
            if left != [900_101] {
                wrong.push(format!(
                    "{label}: the file's guides are {left:?}, want [900101]"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_definition_guide_that_fails_at_one_placement_releases_what_it_claimed() {
    // A component with two placements and a guide, and a
    // model-level guide on the first placement's guide. The document
    // erases the second placement's copy. The definition guide fails
    // there, so it leaves its definition and gives back the document
    // guide it claimed at the first: the document's two guides on that
    // line are written, one the model's own and one new.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let copies = |m: &mut Model| {
                let c = gd_component_def(m);
                gd_copy_placement(m, c, 200.0, false);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            };
            let (_, probe, _) = gd_open(&gd_doc_component(), target, copies);
            let first = gd_by_x(&probe)[0].1;
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                copies(m);
                gd_add(m, None, kind, first, 900_150, false);
            });
            let by_x = gd_by_x(&doc);
            assert_eq!(by_x.len(), 3, "{label}: two copies and the model's guide");
            doc.delete_guide(by_x[2].0).unwrap();
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            let c = gd_counts(&saved.export.bytes);
            let held = (c.def_lines + c.def_points, c.root_lines + c.root_points);
            if held != (0, 2) {
                wrong.push(format!(
                    "{label}: the file holds {c:?}, want two at the model"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}

/// `small` opened as the app does, with the source of a different file,
/// `big`, one the importer refuses: the only way to save over a file whose
/// placements are past what a document holds (`composed_scene` is `None`
/// for it).
fn gd_open_over(small: &[u8], big: Vec<u8>) -> (Document, SkpSource) {
    let out = skp_import::import(small).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(big, &doc, &provenance, &report);
    (doc, src)
}

#[test]
fn a_save_over_a_file_too_large_to_compose_writes_the_documents_guides_once() {
    // The third case (a composed scene that is `None`). It is
    // not reachable as the case is worded: `save_limited` treats a
    // source past the limit like one with no source at all (a whole
    // export), before the guide code runs, so no definition guide of the
    // file is kept or removed there. What holds in every case, and is
    // pinned here, is the result the save rules state: the reopened file
    // shows the document's guides, each once. The source is a file whose
    // group P is placed 1000 times, each holding 1001 placements of the
    // component C (past the limit of a million, so the importer refuses
    // it), paired with a document opened from a small file; no other
    // pairing can reach the case.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let add = |m: &mut Model| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            };
            let small = hew_file_edited(&gd_doc_nested_component(), target, add);
            let big = hew_file_edited(&gd_doc_nested_component(), target, |m| {
                add(m);
                let (p_def, c) = (gd_def(m, "P"), gd_component_def(m));
                let p_at = {
                    let root = m.geometry.iter().find(|r| r.def_index.is_none()).unwrap();
                    root.placed
                        .iter()
                        .find(|p| p.defref as usize == p_def)
                        .unwrap()
                        .clone()
                };
                let root = m
                    .geometry
                    .iter_mut()
                    .find(|r| r.def_index.is_none())
                    .unwrap();
                for k in 0..1000 {
                    let mut p = p_at.clone();
                    p.pid = 800_000 + k;
                    p.guid = String::new();
                    root.placed.push(p);
                }
                let run = m
                    .geometry
                    .iter_mut()
                    .find(|r| r.def_index == Some(p_def))
                    .unwrap();
                let c_at = run
                    .placed
                    .iter()
                    .find(|p| p.defref as usize == c)
                    .unwrap()
                    .clone();
                for k in 0..1000 {
                    let mut p = c_at.clone();
                    p.pid = 700_000 + k;
                    p.guid = String::new();
                    run.placed.push(p);
                }
            });
            let parsed = Model::parse(&big).unwrap();
            assert!(
                skp_import::composed_scene(&parsed).is_none(),
                "{label}: the file must be past the limit"
            );
            let (doc, src) = gd_open_over(&small, big);
            gd_check(&label, &doc, &src, target, &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

// ── Guides inside definitions, more cases ─────────────────
//
// A guide leaves its definition only when the document held it and no
// longer holds it at every shown placement. A definition the source never
// showed keeps its guides, and one with no shown placement in the file
// being written keeps them too. A guide point's dictionaries go where the
// point goes.

/// The (definition, model-level) guide counts of `kind` in a file.
fn gd_held(bytes: &[u8], kind: GdKind) -> (usize, usize) {
    let c = gd_counts(bytes);
    match kind {
        GdKind::Line => (c.def_lines, c.root_lines),
        GdKind::Point => (c.def_points, c.root_points),
    }
}

fn gd_check_held(
    label: &str,
    bytes: &[u8],
    kind: GdKind,
    want: (usize, usize),
    w: &mut Vec<String>,
) {
    let got = gd_held(bytes, kind);
    if got != want {
        w.push(format!(
            "{label}: (in definitions, at the model) is {got:?}, want {want:?}"
        ));
    }
}

fn gd_hidden_instance(doc: &Document) -> kernel::InstanceId {
    gd_instances(doc)
        .into_iter()
        .find(|&i| doc.node_user_hidden(NodeId::Instance(i)))
        .expect("a hidden placement")
}

#[test]
fn unhiding_a_placement_the_file_hid_keeps_the_guide_in_its_component() {
    // The importer never showed the guide of a component
    // whose placements are all hidden, so the document never held it. Once
    // the person unhides the placement, the guide stays in the definition.
    // The reopened file shows it, which is accepted. Fails at fd329494: the
    // guide is removed from the definition and written nowhere.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                gd_placements_hidden(m, c);
            });
            assert_eq!(doc.guide_ids().len(), 0, "{label}: Hew shows no guide");
            let inst = gd_hidden_instance(&doc);
            doc.set_node_user_hidden(NodeId::Instance(inst), false);
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            gd_check_held(&label, &saved.export.bytes, kind, (1, 0), &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn unhiding_one_of_two_placements_lifts_the_guide_to_the_model_level() {
    // The component was shown in the source, so the document holds the guide
    // at the shown placement. The unhidden placement has no document copy,
    // so the guide leaves the definition and the shown copy is written at
    // the model level; the reopened guides equal the document's.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_copy_placement(m, c, 200.0, true);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            assert_eq!(doc.guide_ids().len(), 1, "{label}: one placement shows");
            let inst = gd_hidden_instance(&doc);
            doc.set_node_user_hidden(NodeId::Instance(inst), false);
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            gd_check_held(&label, &saved.export.bytes, kind, (0, 1), &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn hiding_the_group_over_a_component_keeps_its_guide_in_the_component() {
    // C is placed only inside the visible
    // group P. Hiding P leaves C with no shown placement in the file being
    // written, so C keeps its guide, the guide claims nothing and the
    // document's copy is written at the model level. Fails at fd329494:
    // the departure takes the guide out of C.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_nested_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            let p = gd_group_named(&doc, "P");
            doc.set_node_user_hidden(NodeId::Group(p), true);
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            gd_check_held(&label, &saved.export.bytes, kind, (1, 1), &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn hiding_then_unhiding_the_group_shows_the_guide_once() {
    // Continuing the setup above: reopen the
    // saved file, unhide P, save again. C's kept guide claims the
    // document's copy at that pose, the model-level guide of the file is
    // then claimed by nothing and goes, and the guide shows once. Fails at
    // fd329494 (C has already lost its guide at the first save).
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_nested_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            let p = gd_group_named(&doc, "P");
            doc.set_node_user_hidden(NodeId::Group(p), true);
            let first = save(&doc, target, env(), Some(&src)).unwrap();
            let (mut again, src2) = open(&first.export.bytes).unwrap();
            assert_eq!(again.guide_ids().len(), 1, "{label}: the model-level guide");
            let p = gd_group_named(&again, "P");
            assert!(again.node_user_hidden(NodeId::Group(p)), "{label}");
            again.set_node_user_hidden(NodeId::Group(p), false);
            let saved = gd_check(&label, &again, &src2, target, &mut wrong);
            gd_check_held(&label, &saved.export.bytes, kind, (1, 0), &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

/// A component D inside a component C (placed once at the root), and a
/// group H so a delete leaves a model.
fn gd_doc_component_in_component() -> Document {
    let mut d = Document::new();
    let a = gd_cube(&mut d, 0.0, "A");
    let b = gd_cube(&mut d, 4.0, "B");
    let (_, inst_d, _) = d.make_component(&[a]).unwrap();
    d.make_component(&[NodeId::Instance(inst_d)]).unwrap();
    gd_group(&mut d, &[b], "H");
    d
}

/// The component definition that holds no placement of another (D).
fn gd_leaf_component_def(m: &Model) -> usize {
    m.definitions
        .iter()
        .filter(|d| d.kind == skpwright::DefinitionKind::Component)
        .filter_map(|d| d.map_index)
        .find(|&mi| {
            m.geometry
                .iter()
                .find(|r| r.def_index == Some(mi))
                .is_some_and(|r| r.placed.is_empty())
        })
        .expect("a component with no placements inside it")
}

#[test]
fn a_component_left_inside_an_unplaced_component_keeps_its_guides() {
    // Root, then C, then D. Deleting
    // C's last placement leaves D placed only inside C, so D has no shown
    // placement. D keeps its guide, and the document's copy is written at
    // the model level. Fails at fd329494: D had a shown placement and has
    // none now, so the guide is removed.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component_in_component(), target, |m| {
                let d = gd_leaf_component_def(m);
                gd_add(m, Some(d), kind, GD_LOCAL, 900_101, false);
            });
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            let inst = gd_instances(&doc);
            assert_eq!(inst.len(), 1, "{label}: C is placed once");
            doc.delete_node(NodeId::Instance(inst[0])).unwrap();
            assert_eq!(doc.guide_ids().len(), 1, "{label}: the guide stays in Hew");
            let saved = gd_check(&label, &doc, &src, target, &mut wrong);
            gd_check_held(&label, &saved.export.bytes, kind, (1, 1), &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn placing_a_component_the_file_never_showed_keeps_its_guide_in_it() {
    // The importer does not bring in a definition that
    // has no placement at all, so the reachable case is a component whose
    // every placement is hidden in the file: it was never shown. Hew
    // places the component anew and saves; the definition keeps the guide
    // (the reopened file shows it at the new placement, which Hew did not
    // show before: accepted). Fails at fd329494: the guide is removed.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in GD_KINDS {
            let label = format!("{target:?} {kind:?}");
            let (_, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
                gd_placements_hidden(m, c);
            });
            assert_eq!(doc.guide_ids().len(), 0, "{label}");
            let hidden = gd_hidden_instance(&doc);
            let comp = doc.instance_def(hidden).expect("its component");
            doc.place_instance(comp, gd_shift(5.0)).unwrap();
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            gd_check_held(&label, &saved.export.bytes, kind, (1, 0), &mut wrong);
        }
    }
    gd_none_wrong(wrong);
}

/// A guide point of `def` (`None`: the model's) at `local`, with a
/// dictionary `gdtest` whose `which` is `which`.
fn gd_point_with_dict(m: &mut Model, def: Option<usize>, local: [f64; 3], pid: u32, which: &str) {
    gd_add(m, def, GdKind::Point, local, pid, false);
    let ri = m
        .geometry
        .iter()
        .position(|r| r.def_index == def)
        .expect("the owner's run");
    let at = m.geometry[ri].guide_points.len() - 1;
    m.dictionaries.push(skpwright::Attributes {
        owner: Owner::GuidePoint(ri, at),
        dictionaries: vec![skpwright::Dictionary {
            name: "gdtest".to_string(),
            entries: vec![(
                "which".to_string(),
                skpwright::Value::Text(which.to_string()),
            )],
            flag: 0,
            children: Vec::new(),
        }],
    });
}

fn gd_three_points(m: &mut Model, def: Option<usize>) {
    for (k, (pid, which)) in [(900_101, "first"), (900_102, "second"), (900_103, "third")]
        .into_iter()
        .enumerate()
    {
        let local = [0.25 * (k as f64 + 1.0), 0.5, 0.0];
        gd_point_with_dict(m, def, local, pid, which);
    }
}

fn gd_labels_of(pairs: &[(u32, &str)]) -> Vec<(u32, String)> {
    pairs.iter().map(|(p, w)| (*p, w.to_string())).collect()
}

#[test]
fn an_edited_components_guide_points_keep_their_dictionaries() {
    // The merge code (`drop_run_dictionaries`) may drop these; traced only,
    // the test says whether it reproduces. The component is renamed, so it is
    // rewritten in place and not reframed; its guide points stay. Their
    // dictionaries must stay on the same points, also when a point before
    // them is erased. Compared on the parsed file: Hew does not read them.
    let mut wrong = Vec::new();
    for target in BOTH {
        for erase in [None, Some(1usize)] {
            let label = format!("{target:?} erased {erase:?}");
            let (bytes, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_three_points(m, Some(c));
            });
            let before =
                gd_labels_of(&[(900_101, "first"), (900_102, "second"), (900_103, "third")]);
            assert_eq!(gd_dict_labels(&bytes), before, "{label}: the source");
            let comp = doc.component_ids()[0];
            doc.set_component_name(comp, Some("Renamed".into()))
                .unwrap();
            let mut want = before.clone();
            if let Some(k) = erase {
                let by_x = gd_by_x(&doc);
                doc.delete_guide(by_x[k].0).unwrap();
                want.remove(k);
            }
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            let got = gd_dict_labels(&saved.export.bytes);
            if got != want {
                wrong.push(format!(
                    "{label}: the dictionaries are {got:?}, want {want:?}"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}

#[test]
fn a_model_level_guide_points_dictionary_survives_a_save_back() {
    // The merge code drops every model-level guide point's
    // dictionary on each save back; traced only. Unchanged
    // save, an edited one (a placement moved), and one that erases the
    // middle of three points: each dictionary stays on its own point.
    let mut wrong = Vec::new();
    for target in BOTH {
        for case in ["unchanged", "edited", "erased middle"] {
            let label = format!("{target:?} {case}");
            let (bytes, mut doc, src) = gd_open(&gd_doc_component(), target, |m| {
                gd_three_points(m, None);
            });
            let mut want =
                gd_labels_of(&[(900_101, "first"), (900_102, "second"), (900_103, "third")]);
            assert_eq!(gd_dict_labels(&bytes), want, "{label}: the source");
            match case {
                "edited" => {
                    let inst = gd_instances(&doc);
                    doc.transform_instance(inst[0], &gd_shift(3.0)).unwrap();
                }
                "erased middle" => {
                    let by_x = gd_by_x(&doc);
                    assert_eq!(by_x.len(), 3, "{label}");
                    doc.delete_guide(by_x[1].0).unwrap();
                    want.remove(1);
                }
                _ => {}
            }
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            let got = gd_dict_labels(&saved.export.bytes);
            if got != want {
                wrong.push(format!(
                    "{label}: the dictionaries are {got:?}, want {want:?}"
                ));
            }
        }
    }
    gd_none_wrong(wrong);
}
