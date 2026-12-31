// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Specs for two save-fidelity changes to a `.skp` Hew writes and reads.
//!
//! (a) **Shared edges.** An edge two sketches share is written once. The
//! writer names every owner of such an edge in a second key of the edge's
//! `hew` dictionary, `sketches`, beside `sketch` (which holds the first
//! owner, so an older Hew reads the file as it reads today's). The reader
//! gives the edge to every owner it names, reads a sketch's tags from its
//! unshared edges and its faces, and checks that every face of a Hew-written
//! drawing formed a region; a face that did not form marks the file read in
//! part, at root, group and component level alike.
//!
//! (b) **The carry.** Hidden flags, layers, shadow flags and attribute
//! dictionaries on the root drawing's edges and faces, which Hew cannot
//! model, ride through a save by position (ends of an edge, outer ring of a
//! face, to a micron). A piece that moved takes defaults; a carried layer
//! yields to a tag changed in Hew; Hew's own `hew` dictionary is never
//! carried; the source's baselines are rebuilt by every save.
//!
//! These specs are the oracle for the work that implements both and are not
//! edited by it. Several fail before the fix for the reason in their own message;
//! the ones that guard behavior main already has say so.
//!
//! The helpers are copies of the ones in `resave.rs`.

use std::collections::BTreeMap;

use kernel::{Document, NodeId};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Model, Owner, Value};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures")
        .join(name),
    )
    .unwrap()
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

const BOTH: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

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
        _ => skpwright::Document::from_model_with(&model, env())
            .unwrap()
            .write()
            .unwrap(),
    }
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

/// A layer named `name` added to the file's model; its archive slot.
fn add_layer(m: &mut Model, name: &str) -> u16 {
    m.layers.push(skpwright::Layer {
        name: name.to_string(),
        visible: true,
        rgba: [0, 0, 0, 255],
    });
    let slot = m.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
    m.layer_links.push((slot, m.layers.len() - 1));
    slot
}

// ── Building documents ────────────────────────────────────────────────────

type P = [f64; 3];

fn pt(p: P) -> kernel::Point3 {
    kernel::Point3::new(p[0], p[1], p[2])
}

fn ground() -> kernel::Plane {
    kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
        .unwrap()
}

/// A new sketch on `plane` holding the segments, drawn as a person draws
/// them (regions form, each with a face).
fn drawn(doc: &mut Document, plane: kernel::Plane, segs: &[(P, P)]) -> kernel::SketchId {
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    let sk = doc.sketch_mut(s).unwrap();
    for &(a, b) in segs {
        sk.add_segment(pt(a), pt(b)).unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    s
}

/// The sides of a closed ring.
fn sides(ring: &[P]) -> Vec<(P, P)> {
    (0..ring.len())
        .map(|k| (ring[k], ring[(k + 1) % ring.len()]))
        .collect()
}

/// A square 2 m by 1 m on the ground, its low corner at `(x0, 0, 0)`.
fn sq(x0: f64) -> [P; 4] {
    [
        [x0, 0.0, 0.0],
        [x0 + 2.0, 0.0, 0.0],
        [x0 + 2.0, 1.0, 0.0],
        [x0, 1.0, 0.0],
    ]
}

/// An imported sketch (a ring drawn with its face) for a scene recipe.
fn recipe_sketch(
    plane: kernel::Plane,
    group: Option<u64>,
    ring: &[P],
    tags: Vec<Vec<String>>,
) -> kernel::ImportSketch {
    let ring: Vec<kernel::Point3> = ring.iter().copied().map(pt).collect();
    kernel::ImportSketch {
        plane,
        def: None,
        group,
        segments: (0..ring.len())
            .map(|k| [ring[k], ring[(k + 1) % ring.len()]])
            .collect(),
        curves: Vec::new(),
        filled: vec![ring],
        tags,
        imported: false,
    }
}

fn recipe(
    sketches: Vec<kernel::ImportSketch>,
    tags: Vec<kernel::ImportTag>,
    group: bool,
) -> Document {
    let roots = if group {
        vec![kernel::ImportNode::Group {
            name: "Shared".into(),
            children: Vec::new(),
            tags: Vec::new(),
            hidden: false,
            locked: false,
            key: Some(1),
        }]
    } else {
        Vec::new()
    };
    let scene = kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots,
        guides: Vec::new(),
        tags,
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra {
            sketches,
            ..Default::default()
        },
    };
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).unwrap();
    doc
}

/// Two sketches on the ground, side by side, that share the edge at x = 1:
/// 4 + 4 - 1 = 7 edges and 2 faces once written. In a group when `grouped`.
fn two_squares(grouped: bool) -> Document {
    let a = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let b = [
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    if grouped {
        let g = Some(1);
        recipe(
            vec![
                recipe_sketch(ground(), g, &a, Vec::new()),
                recipe_sketch(ground(), g, &b, Vec::new()),
            ],
            Vec::new(),
            true,
        )
    } else {
        let mut doc = Document::new();
        drawn(&mut doc, ground(), &sides(&a));
        drawn(&mut doc, ground(), &sides(&b));
        doc
    }
}

/// Faces and edges of every run of the file.
fn counts(bytes: &[u8]) -> (usize, usize) {
    let m = Model::parse(bytes).unwrap();
    (
        m.geometry.iter().map(|r| r.mesh.edges.len()).sum(),
        m.geometry.iter().map(|r| r.mesh.faces.len()).sum(),
    )
}

/// For each sketch, how many of its regions kept a face, sorted.
fn regions_per_sketch(doc: &Document) -> Vec<usize> {
    let mut v: Vec<usize> = doc
        .sketch_ids()
        .into_iter()
        .map(|s| {
            doc.sketch(s)
                .unwrap()
                .regions()
                .values()
                .filter(|r| !r.faceless)
                .count()
        })
        .collect();
    v.sort();
    v
}

/// Every edge of the file that has a `hew` dictionary: its `sketch` and
/// `sketches` values.
fn edge_owner_keys(m: &Model) -> Vec<(Option<Value>, Option<Value>)> {
    let mut out = Vec::new();
    for a in &m.dictionaries {
        if !matches!(a.owner, Owner::Edge(..)) {
            continue;
        }
        for d in a.dictionaries.iter().filter(|d| d.name == "hew") {
            let get = |k: &str| {
                d.entries
                    .iter()
                    .find(|(n, _)| n == k)
                    .map(|(_, v)| v.clone())
            };
            out.push((get("sketch"), get("sketches")));
        }
    }
    out
}

// ── (a) Shared edges ──────────────────────────────────────────────────────

#[test]
fn the_writer_records_every_owner_of_a_shared_edge() {
    // The edge two sketches share is written once, with `sketch` holding
    // the first owner and `sketches` every owner, the first among them.
    // No other edge has a `sketches` key.
    for grouped in [false, true] {
        for target in BOTH {
            let label = format!("grouped {grouped} {target:?}");
            let doc = two_squares(grouped);
            let bytes = save(&doc, target, env(), None).unwrap().export.bytes;
            assert_eq!(
                counts(&bytes),
                (7, 2),
                "{label}: the shared edge is one edge"
            );
            let m = Model::parse(&bytes).unwrap();
            let keys = edge_owner_keys(&m);
            let multi: Vec<_> = keys.iter().filter(|(_, many)| many.is_some()).collect();
            assert_eq!(
                multi.len(),
                1,
                "{label}: exactly the shared edge names its owners, found {keys:?}"
            );
            let (first, many) = multi[0];
            let Some(Value::Array(owners)) = many else {
                panic!("{label}: `sketches` is not an array: {many:?}");
            };
            let owners: Vec<i32> = owners
                .iter()
                .map(|v| match v {
                    Value::Int(i) => *i,
                    other => panic!("{label}: owner {other:?} is not an integer"),
                })
                .collect();
            assert_eq!(owners.len(), 2, "{label}: two owners, got {owners:?}");
            assert_ne!(owners[0], owners[1], "{label}");
            assert!(
                owners.iter().all(|&i| (0..2).contains(&i)),
                "{label}: owners {owners:?} are not the two sketches' indices"
            );
            assert_eq!(
                first.as_ref(),
                Some(&Value::Int(owners[0])),
                "{label}: `sketch` is the first entry of `sketches`, so an older Hew reads as today"
            );
        }
    }
}

#[test]
fn two_sketches_sharing_an_edge_each_have_one_region_after_a_write_and_open() {
    // Today the edge belongs to the first sketch alone, so the second
    // reopens as three loose sides with no region.
    for grouped in [false, true] {
        for target in BOTH {
            let label = format!("grouped {grouped} {target:?}");
            let doc = two_squares(grouped);
            assert_eq!(regions_per_sketch(&doc), [1, 1], "{label}: the input");
            let bytes = save(&doc, target, env(), None).unwrap().export.bytes;
            assert_the_documents_own(&label, &bytes);
            let (back, _) = open(&bytes).unwrap();
            assert_eq!(back.sketch_ids().len(), 2, "{label}");
            assert_eq!(
                regions_per_sketch(&back),
                [1, 1],
                "{label}: each sketch forms its region from the shared edge"
            );
        }
    }
}

#[test]
fn a_save_with_the_source_keeps_the_shared_edge_and_both_faces() {
    // 7 edges and 2 faces after a save over the source, again after a
    // second save over the source the first handed on, and again after the
    // reopened file is saved.
    for grouped in [false, true] {
        for target in BOTH {
            let label = format!("grouped {grouped} {target:?}");
            let doc = two_squares(grouped);
            let first = save(&doc, target, env(), None).unwrap();
            let (back, src) = open(&first.export.bytes).unwrap();
            let over = save(&back, target, env(), Some(&src)).unwrap();
            assert_eq!(
                counts(&over.export.bytes),
                (7, 2),
                "{label}: save over source"
            );
            let again = save(&back, target, env(), Some(&over.source)).unwrap();
            assert_eq!(counts(&again.export.bytes), (7, 2), "{label}: second save");
            let (reopened, src2) = open(&again.export.bytes).unwrap();
            assert_eq!(regions_per_sketch(&reopened), [1, 1], "{label}: reopened");
            let third = save(&reopened, target, env(), Some(&src2)).unwrap();
            assert_eq!(counts(&third.export.bytes), (7, 2), "{label}: third save");
            let m = Model::parse(&third.export.bytes).unwrap();
            assert_eq!(
                edge_owner_keys(&m)
                    .iter()
                    .filter(|(_, many)| many.is_some())
                    .count(),
                1,
                "{label}: the shared edge still names its owners after three saves"
            );
        }
    }
}

#[test]
fn a_file_written_without_the_sketches_key_opens_not_the_documents_own() {
    // An old file (or one a script edited) in which the second owner of a
    // shared edge was never recorded: its face cannot form in that sketch.
    // The open reads it in part, with the existing note, so a save asks
    // where and builds nothing on it. At root and in a group.
    for grouped in [false, true] {
        for target in BOTH {
            let label = format!("grouped {grouped} {target:?}");
            let doc = two_squares(grouped);
            let bytes = hew_file_edited(&doc, target, |m| {
                for a in m.dictionaries.iter_mut() {
                    if !matches!(a.owner, Owner::Edge(..)) {
                        continue;
                    }
                    for d in a.dictionaries.iter_mut().filter(|d| d.name == "hew") {
                        d.entries.retain(|(k, _)| k != "sketches");
                    }
                }
            });
            let out = skp_import::import(&bytes).unwrap();
            assert!(
                out.warnings
                    .iter()
                    .any(|w| w == skp_import::INCOMPLETE_NOTE),
                "{label}: no note that the file was read in part: {:?}",
                out.warnings
            );
            assert_not_the_documents_own(&label, &bytes, target);
        }
    }
}

#[test]
fn a_tagged_ground_and_an_untagged_wall_that_share_an_edge_keep_their_tags() {
    // The shared edge is written with one layer, so it says nothing about
    // the other owner. Each sketch's tag is read from its unshared edges
    // and its faces. Either sketch may come first.
    let site = vec!["Site".to_string()];
    let ring_ground: [P; 4] = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let ring_wall: [P; 4] = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    let wall_plane =
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 1.0, 0.0))
            .unwrap();
    for ground_first in [true, false] {
        for target in BOTH {
            let label = format!("ground first {ground_first} {target:?}");
            let g = recipe_sketch(ground(), None, &ring_ground, vec![site.clone()]);
            let w = recipe_sketch(wall_plane, None, &ring_wall, Vec::new());
            let sketches = if ground_first { vec![g, w] } else { vec![w, g] };
            let doc = recipe(
                sketches,
                vec![kernel::ImportTag {
                    path: site.clone(),
                    hidden: false,
                }],
                false,
            );
            let bytes = save(&doc, target, env(), None).unwrap().export.bytes;
            assert_eq!(counts(&bytes), (7, 2), "{label}");
            let (back, _) = open(&bytes).unwrap();
            assert_eq!(
                regions_per_sketch(&back),
                [1, 1],
                "{label}: both regions form"
            );
            let mut tags_by_plane: Vec<(&str, Vec<Vec<String>>)> = back
                .sketch_ids()
                .into_iter()
                .map(|s| {
                    let up = back.sketch(s).unwrap().plane().normal().z.abs() > 0.5;
                    (
                        if up { "ground" } else { "wall" },
                        back.sketch_tags(s).to_vec(),
                    )
                })
                .collect();
            tags_by_plane.sort_by_key(|(n, _)| *n);
            assert_eq!(
                tags_by_plane,
                vec![("ground", vec![site.clone()]), ("wall", Vec::new())],
                "{label}: the ground keeps its tag and the wall stays untagged"
            );
        }
    }
}

// ── (b) The carry ─────────────────────────────────────────────────────────

/// What a written edge or face holds of what Hew cannot model.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    hidden: bool,
    layer: String,
    casts: bool,
    receives: bool,
    /// The `k` of an attribute dictionary named `acme`.
    acme: Option<i32>,
}

fn plain() -> Piece {
    Piece {
        hidden: false,
        layer: String::new(),
        casts: true,
        receives: true,
        acme: None,
    }
}

fn find_vertex(mesh: &skpwright::Mesh, p: P) -> Option<u32> {
    mesh.vertices
        .iter()
        .position(|v| (0..3).all(|k| (v[k] - p[k]).abs() < 1e-6))
        .map(|i| i as u32)
}

/// Every edge of the file with ends `a` and `b` (metres): run and index.
fn edges_between(m: &Model, a: P, b: P) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (ri, r) in m.geometry.iter().enumerate() {
        let (Some(va), Some(vb)) = (find_vertex(&r.mesh, a), find_vertex(&r.mesh, b)) else {
            continue;
        };
        for (ei, e) in r.mesh.edges.iter().enumerate() {
            if (e.v0, e.v1) == (va, vb) || (e.v0, e.v1) == (vb, va) {
                out.push((ri, ei));
            }
        }
    }
    out
}

/// Every face of the file whose outer ring is exactly `ring`'s corners.
fn faces_on(m: &Model, ring: &[P]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (ri, r) in m.geometry.iter().enumerate() {
        let vs: Option<Vec<u32>> = ring.iter().map(|&p| find_vertex(&r.mesh, p)).collect();
        let Some(vs) = vs else {
            continue;
        };
        for (fi, f) in r.mesh.faces.iter().enumerate() {
            if f.outer.len() == vs.len() && vs.iter().all(|v| f.outer.contains(v)) {
                out.push((ri, fi));
            }
        }
    }
    out
}

/// The layer's name; the default layer is the empty name.
fn layer_name(m: &Model, slot: u16) -> String {
    match m.layer_of(slot) {
        Some(l) if slot != 0 && l.name != "Layer0" => l.name.clone(),
        _ => String::new(),
    }
}

fn acme_of(m: &Model, owner: Owner) -> Option<i32> {
    m.dictionaries
        .iter()
        .filter(|a| a.owner == owner)
        .flat_map(|a| a.dictionaries.iter())
        .find(|d| d.name == "acme")
        .and_then(|d| {
            d.entries.iter().find_map(|(k, v)| match (k.as_str(), v) {
                ("k", Value::Int(i)) => Some(*i),
                _ => None,
            })
        })
}

fn edge_pieces(m: &Model, a: P, b: P) -> Vec<Piece> {
    edges_between(m, a, b)
        .into_iter()
        .map(|(ri, ei)| {
            let e = &m.geometry[ri].mesh.edges[ei];
            Piece {
                hidden: e.hidden,
                layer: layer_name(m, e.layer),
                casts: e.casts_shadows,
                receives: e.receives_shadows,
                acme: acme_of(m, Owner::Edge(ri, ei)),
            }
        })
        .collect()
}

fn face_pieces(m: &Model, ring: &[P]) -> Vec<Piece> {
    faces_on(m, ring)
        .into_iter()
        .map(|(ri, fi)| {
            let f = &m.geometry[ri].mesh.faces[fi];
            Piece {
                hidden: f.hidden,
                layer: layer_name(m, f.layer),
                casts: f.casts_shadows,
                receives: f.receives_shadows,
                acme: acme_of(m, Owner::Face(ri, fi)),
            }
        })
        .collect()
}

fn want_edge(wrong: &mut Vec<String>, label: &str, m: &Model, (a, b): (P, P), want: Piece) {
    let got = edge_pieces(m, a, b);
    if got != [want.clone()] {
        wrong.push(format!(
            "{label}: edge {a:?}-{b:?}: wanted {want:?}, found {got:?}"
        ));
    }
}

fn want_face(wrong: &mut Vec<String>, label: &str, m: &Model, ring: &[P], want: Piece) {
    let got = face_pieces(m, ring);
    if got != [want.clone()] {
        wrong.push(format!(
            "{label}: face {ring:?}: wanted {want:?}, found {got:?}"
        ));
    }
}

fn none_wrong(wrong: Vec<String>) {
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

fn edge_of(ring: &[P; 4], k: usize) -> (P, P) {
    (ring[k], ring[(k + 1) % 4])
}

/// Put the dictionary `acme` holding `k = n` on `owner`.
fn add_acme(m: &mut Model, owner: Owner, n: i32) {
    let dict = skpwright::Dictionary {
        name: "acme".into(),
        entries: vec![("k".into(), Value::Int(n))],
        flag: 0,
        children: Vec::new(),
    };
    match m.dictionaries.iter_mut().find(|a| a.owner == owner) {
        Some(a) => a.dictionaries.push(dict),
        None => m.dictionaries.push(skpwright::Attributes {
            owner,
            dictionaries: vec![dict],
        }),
    }
}

fn edit_edge(m: &mut Model, a: P, b: P, f: impl Fn(&mut skpwright::MeshEdge)) -> (usize, usize) {
    let found = edges_between(m, a, b);
    assert_eq!(found.len(), 1, "one edge at {a:?}-{b:?}");
    let (ri, ei) = found[0];
    f(&mut m.geometry[ri].mesh.edges[ei]);
    (ri, ei)
}

fn edit_face(m: &mut Model, ring: &[P], f: impl Fn(&mut skpwright::MeshFace)) -> (usize, usize) {
    let found = faces_on(m, ring);
    assert_eq!(found.len(), 1, "one face on {ring:?}");
    let (ri, fi) = found[0];
    f(&mut m.geometry[ri].mesh.faces[fi]);
    (ri, fi)
}

/// Three squares on the ground, each a sketch with a face:
/// S1 at x 0, S2 at x 10, S3 at x 20.
fn three_squares() -> Document {
    let mut doc = Document::new();
    for x0 in [0.0, 10.0, 20.0] {
        drawn(&mut doc, ground(), &sides(&sq(x0)));
    }
    doc
}

/// What a SketchUp user does to the file: on S1 an edge hidden, an edge
/// with shadows off, an edge and the face with a dictionary, the face
/// hidden; on S2 one edge and the face moved to layers (the sketch's edges
/// then sit on two layers, so it has no tag to take them); on S3 all the
/// edges and the face on one layer (a tag).
fn decorate(m: &mut Model) {
    let pipes = add_layer(m, "Pipes");
    let fills = add_layer(m, "Fills");
    let site = add_layer(m, "Site");
    let (s1, s2, s3) = (sq(0.0), sq(10.0), sq(20.0));
    let (a, b) = edge_of(&s1, 0);
    edit_edge(m, a, b, |e| e.hidden = true);
    let (a, b) = edge_of(&s1, 1);
    edit_edge(m, a, b, |e| {
        e.casts_shadows = false;
        e.receives_shadows = false;
    });
    let (a, b) = edge_of(&s1, 2);
    let (ri, ei) = edit_edge(m, a, b, |_| {});
    add_acme(m, Owner::Edge(ri, ei), 7);
    let (ri, fi) = edit_face(m, &s1, |f| f.hidden = true);
    add_acme(m, Owner::Face(ri, fi), 8);
    let (a, b) = edge_of(&s2, 0);
    edit_edge(m, a, b, |e| e.layer = pipes);
    edit_face(m, &s2, |f| f.layer = fills);
    for k in 0..4 {
        let (a, b) = edge_of(&s3, k);
        edit_edge(m, a, b, |e| e.layer = site);
    }
    edit_face(m, &s3, |f| f.layer = site);
}

/// The three squares, saved and edited by `decorate`.
fn decorated_file(target: Target) -> Vec<u8> {
    hew_file_edited(&three_squares(), target, decorate)
}

/// The carry's expectations of a file: S1 and S3 where they were; S2 at
/// `y` with its carried data when `s2_carried`, else with defaults.
fn expect_decorations(
    wrong: &mut Vec<String>,
    label: &str,
    m: &Model,
    s2_y: f64,
    s2_carried: bool,
) {
    let (s1, s3) = (sq(0.0), sq(20.0));
    let mut s2 = sq(10.0);
    for p in s2.iter_mut() {
        p[1] += s2_y;
    }
    let on = |hidden: bool, layer: &str, casts: bool, acme: Option<i32>| Piece {
        hidden,
        layer: layer.into(),
        casts,
        receives: casts,
        acme,
    };
    want_edge(
        wrong,
        &format!("{label} S1 hidden edge"),
        m,
        edge_of(&s1, 0),
        on(true, "", true, None),
    );
    want_edge(
        wrong,
        &format!("{label} S1 shadow edge"),
        m,
        edge_of(&s1, 1),
        on(false, "", false, None),
    );
    want_edge(
        wrong,
        &format!("{label} S1 dictionary edge"),
        m,
        edge_of(&s1, 2),
        on(false, "", true, Some(7)),
    );
    want_edge(
        wrong,
        &format!("{label} S1 plain edge"),
        m,
        edge_of(&s1, 3),
        plain(),
    );
    want_face(
        wrong,
        &format!("{label} S1 face"),
        m,
        &s1,
        on(true, "", true, Some(8)),
    );
    let (pipes, fills) = if s2_carried {
        ("Pipes", "Fills")
    } else {
        ("", "")
    };
    want_edge(
        wrong,
        &format!("{label} S2 layered edge"),
        m,
        edge_of(&s2, 0),
        on(false, pipes, true, None),
    );
    for k in 1..4 {
        want_edge(
            wrong,
            &format!("{label} S2 edge {k}"),
            m,
            edge_of(&s2, k),
            plain(),
        );
    }
    want_face(
        wrong,
        &format!("{label} S2 face"),
        m,
        &s2,
        on(false, fills, true, None),
    );
    for k in 0..4 {
        want_edge(
            wrong,
            &format!("{label} S3 edge {k}"),
            m,
            edge_of(&s3, k),
            on(false, "Site", true, None),
        );
    }
    want_face(
        wrong,
        &format!("{label} S3 face"),
        m,
        &s3,
        on(false, "Site", true, None),
    );
}

fn sketch_at(doc: &Document, x: f64) -> kernel::SketchId {
    doc.sketch_ids()
        .into_iter()
        .find(|&s| {
            doc.sketch(s)
                .unwrap()
                .vertices()
                .values()
                .any(|v| (v.position.x - x).abs() < 1e-6)
        })
        .unwrap_or_else(|| panic!("no sketch at x {x}"))
}

#[test]
fn the_edit_helper_writes_flags_layers_and_dictionaries_and_the_file_stays_the_documents_own() {
    // Guard on the oracle's own input, which passes before the fix: the edits the
    // carry specs make survive `hew_file_edited`'s write (the 1.5.2 scratch
    // fixture's layer edit did not), and a file so edited still opens bound.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = decorated_file(target);
        let m = Model::parse(&bytes).unwrap();
        let mut wrong = Vec::new();
        expect_decorations(&mut wrong, &label, &m, 0.0, true);
        none_wrong(wrong);
        assert_the_documents_own(&label, &bytes);
    }
}

#[test]
fn hidden_flags_layers_shadows_and_dictionaries_survive_a_save_with_the_source() {
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = decorated_file(target);
        let (doc, src) = open(&bytes).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        expect_decorations(&mut wrong, &label, &m, 0.0, true);
        none_wrong(wrong);
    }
}

#[test]
fn a_sketch_of_edges_with_no_face_keeps_them_too() {
    // Three sides of a square: no region, so no face. One edge on a layer
    // (the other two on the default layer, so the sketch has no tag), one
    // with shadows off and a dictionary, one hidden (such an edge bounds
    // no face; it is written once).
    let sq0 = sq(0.0);
    let segs = vec![(sq0[0], sq0[1]), (sq0[1], sq0[2]), (sq0[2], sq0[3])];
    for target in BOTH {
        let label = format!("{target:?}");
        let mut doc = Document::new();
        drawn(&mut doc, ground(), &segs);
        let bytes = hew_file_edited(&doc, target, |m| {
            let pipes = add_layer(m, "Pipes");
            edit_edge(m, segs[0].0, segs[0].1, |e| e.layer = pipes);
            let (ri, ei) = edit_edge(m, segs[1].0, segs[1].1, |e| {
                e.casts_shadows = false;
                e.receives_shadows = false;
            });
            add_acme(m, Owner::Edge(ri, ei), 5);
            edit_edge(m, segs[2].0, segs[2].1, |e| e.hidden = true);
        });
        let (back, src) = open(&bytes).unwrap();
        let saved = save(&back, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        want_edge(
            &mut wrong,
            &format!("{label} layered"),
            &m,
            segs[0],
            Piece {
                layer: "Pipes".into(),
                ..plain()
            },
        );
        want_edge(
            &mut wrong,
            &format!("{label} shadow and dictionary"),
            &m,
            segs[1],
            Piece {
                casts: false,
                receives: false,
                acme: Some(5),
                ..plain()
            },
        );
        want_edge(
            &mut wrong,
            &format!("{label} hidden, once"),
            &m,
            segs[2],
            Piece {
                hidden: true,
                ..plain()
            },
        );
        none_wrong(wrong);
    }
}

#[test]
fn two_saves_in_a_row_keep_the_carry() {
    // The second save works from the source the first handed on, and a
    // third from the reopened second file: each rebuilds its baselines
    // from the file just written.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = decorated_file(target);
        let (doc, src) = open(&bytes).unwrap();
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        let mut wrong = Vec::new();
        expect_decorations(
            &mut wrong,
            &format!("{label} second"),
            &Model::parse(&second.export.bytes).unwrap(),
            0.0,
            true,
        );
        let (back, back_src) = open(&second.export.bytes).unwrap();
        let third = save(&back, target, env(), Some(&back_src)).unwrap();
        expect_decorations(
            &mut wrong,
            &format!("{label} third"),
            &Model::parse(&third.export.bytes).unwrap(),
            0.0,
            true,
        );
        none_wrong(wrong);
    }
}

#[test]
fn a_piece_moved_in_hew_takes_defaults_and_the_others_keep_theirs() {
    // S2 moves 5 m. The save succeeds (no piece is refused for having
    // nothing to match), S2 at its new place has defaults, nothing of S2 is
    // left where it was, and S1 and S3 are as they were.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = decorated_file(target);
        let (mut doc, src) = open(&bytes).unwrap();
        let s2 = sketch_at(&doc, 10.0);
        doc.transform_sketch(
            s2,
            &kernel::Transform::translation(kernel::Vec3::new(0.0, 5.0, 0.0)),
        )
        .unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        expect_decorations(&mut wrong, &label, &m, 5.0, false);
        let old = sq(10.0);
        if !edges_between(&m, old[0], old[1]).is_empty() {
            wrong.push(format!("{label}: an edge of S2 is left at its old place"));
        }
        none_wrong(wrong);
    }
}

#[test]
fn a_tag_changed_in_hew_is_written_over_the_carried_layer() {
    // S3's edges are on layer `Site`, which is its tag. Renamed or deleted
    // in Hew, the tag the document holds is what the edges are written on,
    // not the layer the file had. Every other carried piece stays.
    for target in BOTH {
        for rename in [true, false] {
            let label = format!("{target:?} rename {rename}");
            let bytes = decorated_file(target);
            let (mut doc, src) = open(&bytes).unwrap();
            let site = vec!["Site".to_string()];
            let s3 = sketch_at(&doc, 20.0);
            assert_eq!(
                doc.sketch_tags(s3),
                std::slice::from_ref(&site),
                "{label}: the input is tagged"
            );
            if rename {
                doc.rename_tag(&site, vec!["Plot".to_string()]).unwrap();
            } else {
                doc.delete_tag(&site).unwrap();
            }
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            let m = Model::parse(&saved.export.bytes).unwrap();
            let mut wrong = Vec::new();
            let s3r = sq(20.0);
            let want = if rename { "Plot" } else { "" };
            for k in 0..4 {
                let got = edge_pieces(&m, edge_of(&s3r, k).0, edge_of(&s3r, k).1);
                if got.len() != 1 || got[0].layer != want {
                    wrong.push(format!(
                        "{label}: S3 edge {k} wanted layer {want:?}, found {got:?}"
                    ));
                }
            }
            let face = face_pieces(&m, &s3r);
            if face.len() != 1 || face[0].layer == "Site" {
                wrong.push(format!(
                    "{label}: S3 face keeps the layer the tag left: {face:?}"
                ));
            }
            // S1 and S2 sit on no tag that changed.
            let mut rest = Vec::new();
            expect_decorations(&mut rest, &label, &m, 0.0, true);
            wrong.extend(rest.into_iter().filter(|w| !w.contains(" S3 ")));
            none_wrong(wrong);
        }
    }
}

// ── The source's blob ─────────────────────────────────────────────────────

/// The keys of the blob's JSON that a source holds today.
const OLD_BLOB_KEYS: [&str; 10] = [
    "materials",
    "nodes",
    "defs",
    "loose",
    "annotations",
    "unread",
    "layers",
    "scenes",
    "loose_sketches",
    "root_drawing",
];

/// The blob split into its magic line, its JSON and the file it ends in.
fn split_blob(blob: &[u8]) -> (Vec<u8>, serde_json::Map<String, serde_json::Value>, Vec<u8>) {
    let magic = blob.iter().position(|&b| b == b'\n').unwrap() + 1;
    let len = u64::from_le_bytes(blob[magic..magic + 8].try_into().unwrap()) as usize;
    let json = &blob[magic + 8..magic + 8 + len];
    let serde_json::Value::Object(map) = serde_json::from_slice(json).unwrap() else {
        panic!("the blob's JSON is not an object");
    };
    (
        blob[..magic].to_vec(),
        map,
        blob[magic + 8 + len..].to_vec(),
    )
}

fn join_blob(
    magic: &[u8],
    map: serde_json::Map<String, serde_json::Value>,
    file: &[u8],
) -> Vec<u8> {
    let json = serde_json::Value::Object(map).to_string();
    let mut out = magic.to_vec();
    out.extend_from_slice(&(json.len() as u64).to_le_bytes());
    out.extend_from_slice(json.as_bytes());
    out.extend_from_slice(file);
    out
}

#[test]
fn the_sources_blob_records_the_carrys_baselines_and_a_round_trip_keeps_the_carry() {
    // Crash recovery restores the source from its blob and then saves: what
    // the carry needs must be in the blob (at least the tag record).
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = decorated_file(target);
        let (doc, src) = open(&bytes).unwrap();
        let blob = src.to_blob();
        let (_, map, _) = split_blob(&blob);
        let new_keys: Vec<&String> = map
            .keys()
            .filter(|k| !OLD_BLOB_KEYS.contains(&k.as_str()))
            .collect();
        assert!(
            !new_keys.is_empty(),
            "{label}: the blob records nothing of the carry or the tags it was taken under"
        );
        let restored = SkpSource::from_blob(&blob).expect("the blob reads back");
        let saved = save(&doc, target, env(), Some(&restored)).unwrap();
        let mut wrong = Vec::new();
        expect_decorations(
            &mut wrong,
            &label,
            &Model::parse(&saved.export.bytes).unwrap(),
            0.0,
            true,
        );
        none_wrong(wrong);
    }
}

#[test]
fn a_blob_without_the_new_fields_loads_and_saves() {
    // The new fields are optional in the blob: one written before them, or
    // missing any one of them, loads, and a save over it succeeds and
    // writes the same edges and faces. (A blob with no tag record means
    // "tags unchanged": carried layers are written. What a blob with no
    // capture at all carries is for the implementation to decide; the
    // specs ask only that it loads and saves.)
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = decorated_file(target);
        let (doc, src) = open(&bytes).unwrap();
        let blob = src.to_blob();
        let want = counts(&save(&doc, target, env(), Some(&src)).unwrap().export.bytes);
        let (magic, map, file) = split_blob(&blob);
        let new_keys: Vec<String> = map
            .keys()
            .filter(|k| !OLD_BLOB_KEYS.contains(&k.as_str()))
            .cloned()
            .collect();
        assert!(
            !new_keys.is_empty(),
            "{label}: the blob holds no new field to leave out"
        );
        let mut variants: Vec<(String, Vec<String>)> = new_keys
            .iter()
            .map(|k| (format!("without {k}"), vec![k.clone()]))
            .collect();
        variants.push(("without all".into(), new_keys.clone()));
        for (what, drop) in variants {
            let mut m = map.clone();
            for k in &drop {
                m.remove(k);
            }
            let blob = join_blob(&magic, m, &file);
            let restored = SkpSource::from_blob(&blob)
                .unwrap_or_else(|| panic!("{label} {what}: the blob does not load"));
            let saved = save(&doc, target, env(), Some(&restored))
                .unwrap_or_else(|e| panic!("{label} {what}: the save failed: {e:?}"));
            assert_eq!(counts(&saved.export.bytes), want, "{label} {what}");
        }
    }
}

// ── What the carry writes into Hew's own dictionary ───────────────────────

#[test]
fn the_hew_dictionary_after_a_carry_holds_current_indices_and_nothing_stale() {
    // Hew's own `hew` dictionary on an edge is never carried (a carried one
    // would bring back an old `sketch`, and any key Hew did not write). The
    // file here has an extra key in every such dictionary; S1 is deleted in
    // Hew, so the two sketches left take the indices 0 and 1 where the file
    // had 1 and 2. Carried data still arrives (S2's layer).
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = hew_file_edited(&three_squares(), target, |m| {
            decorate(m);
            for a in m.dictionaries.iter_mut() {
                if !matches!(a.owner, Owner::Edge(..)) {
                    continue;
                }
                for d in a.dictionaries.iter_mut().filter(|d| d.name == "hew") {
                    d.entries.push(("stale".into(), Value::Text("old".into())));
                }
            }
        });
        let (mut doc, src) = open(&bytes).unwrap();
        let s1 = sketch_at(&doc, 0.0);
        doc.delete_sketch(s1).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        let mut by_sketch: BTreeMap<&str, Vec<i32>> = BTreeMap::new();
        for (name, x0) in [("S2", 10.0), ("S3", 20.0)] {
            let ring = sq(x0);
            for k in 0..4 {
                let (a, b) = edge_of(&ring, k);
                for (ri, ei) in edges_between(&m, a, b) {
                    let dicts: Vec<&skpwright::Dictionary> = m
                        .dictionaries
                        .iter()
                        .filter(|d| d.owner == Owner::Edge(ri, ei))
                        .flat_map(|d| d.dictionaries.iter())
                        .filter(|d| d.name == "hew")
                        .collect();
                    for d in dicts {
                        if d.entries.iter().any(|(k, _)| k == "stale") {
                            wrong.push(format!("{label}: {name} edge {k} carries a stale key"));
                        }
                        if let Some(Value::Int(i)) = d
                            .entries
                            .iter()
                            .find(|(k, _)| k == "sketch")
                            .map(|(_, v)| v)
                        {
                            by_sketch.entry(name).or_default().push(*i);
                        }
                    }
                }
            }
        }
        for (name, v) in &by_sketch {
            if v.len() != 4
                || v.iter().any(|&i| !(0..2).contains(&i))
                || v.iter().any(|&i| i != v[0])
            {
                wrong.push(format!(
                    "{label}: {name} edges name sketches {v:?}, one of 0 and 1 wanted"
                ));
            }
        }
        match (by_sketch.get("S2"), by_sketch.get("S3")) {
            (Some(a), Some(b)) if a.first() != b.first() => {}
            other => wrong.push(format!(
                "{label}: S2 and S3 do not name two sketches: {other:?}"
            )),
        }
        let s2 = sq(10.0);
        want_edge(
            &mut wrong,
            &format!("{label} S2 layered edge"),
            &m,
            edge_of(&s2, 0),
            Piece {
                layer: "Pipes".into(),
                ..plain()
            },
        );
        none_wrong(wrong);
    }
}

// ── A loose Object's layers beside a new root sketch ───────

/// Faces and edges by layer name, over the runs `pick` keeps.
fn layer_counts(
    bytes: &[u8],
    pick: impl Fn(&skpwright::GeometryRun) -> bool,
) -> (BTreeMap<String, usize>, BTreeMap<String, usize>) {
    let m = Model::parse(bytes).unwrap();
    let mut faces: BTreeMap<String, usize> = BTreeMap::new();
    let mut edges: BTreeMap<String, usize> = BTreeMap::new();
    for r in m.geometry.iter().filter(|r| pick(r)) {
        for f in &r.mesh.faces {
            *faces.entry(layer_name(&m, f.layer)).or_default() += 1;
        }
        for e in &r.mesh.edges {
            *edges.entry(layer_name(&m, e.layer)).or_default() += 1;
        }
    }
    (faces, edges)
}

#[test]
fn loose_objects_keep_their_layers_when_a_root_sketch_turns_them_into_groups() {
    // Guard (may already pass; if it fails before the fix the carry work fixes it).
    // layers.skp holds three loose boxes on three layers. A free sketch at
    // the root makes the save write each box as a group, in a definition.
    // The faces and edges in those definitions stay on their layers, and
    // the boxes reopen with their tags, moved or not.
    let bytes = fixture("layers.skp");
    let before = layer_counts(&bytes, |_| true);
    assert!(
        before.0.len() >= 3,
        "the fixture's faces sit on its three layers: {before:?}"
    );
    for lift in [false, true] {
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
        if lift {
            doc.transform_object(
                loose[0],
                &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 1.0)),
            )
            .unwrap();
        }
        let far = sq(100.0);
        drawn(&mut doc, ground(), &sides(&far));
        {
            let target = container(&bytes);
            let label = format!("lift {lift} {target:?}");
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            let after = layer_counts(&saved.export.bytes, |r| r.def_index.is_some());
            assert_eq!(
                after.0, before.0,
                "{label}: the boxes' faces moved off their layers"
            );
            assert_eq!(
                after.1, before.1,
                "{label}: the boxes' edges moved off their layers"
            );
            let (back, _) = open(&saved.export.bytes).unwrap();
            let mut back_tags: Vec<String> = back
                .top_level_nodes()
                .into_iter()
                .filter_map(|n| match n {
                    NodeId::Object(_) | NodeId::Group(_) => {
                        Some(back.node_tags(n).concat().join("/"))
                    }
                    _ => None,
                })
                .filter(|t| !t.is_empty())
                .collect();
            back_tags.sort();
            assert_eq!(back_tags, tags, "{label}: the boxes reopen with their tags");
        }
    }
}
