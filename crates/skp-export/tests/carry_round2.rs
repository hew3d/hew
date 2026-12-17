// Test-only: transcendentals are not used here; the workspace clippy.toml
// ban is suppressed as in the sibling specs this file copies helpers from.
#![allow(clippy::disallowed_methods)]
#![allow(dead_code)]

//! Specs for the carry (`merge.rs` `SketchCarry`).
//!
//! (1) A line a person draws in Hew over a hidden source edge that bounds
//! no face is the document's: it is written visible, once, and it reopens.
//! Today the carry matches it to the hidden source edge by position and
//! writes it hidden, so it is gone on the reopen.
//!
//! (2) A carried layer is written only while a tag in the document still
//! stands for it; when the person has deleted that tag, the piece takes
//! its sketch's layer (layer 0 when the sketch has no tag). Hidden flag,
//! shadow flags and dictionaries are still carried. A renamed tag still
//! stands for its layer.
//!
//! The specs are an oracle the fix does not edit. Guards say so in their
//! own doc comments and pass before the fix. The helpers are copies of the ones
//! in `shared_edges_carry.rs`.

use kernel::Document;
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Model, Owner, Value};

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

/// Faces and edges of every run of the file.
fn counts(bytes: &[u8]) -> (usize, usize) {
    let m = Model::parse(bytes).unwrap();
    (
        m.geometry.iter().map(|r| r.mesh.edges.len()).sum(),
        m.geometry.iter().map(|r| r.mesh.faces.len()).sum(),
    )
}

// ── Carry helpers ─────────────────────────────────────────────────────────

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

// ── The hidden edge, reproduced in a save audit ──

const P0: P = [0.0, 0.0, 0.0];
const P1: P = [1.0, 0.0, 0.0];
const P2: P = [1.0, 1.0, 0.0];

/// A sketch of two sides, P0-P1 and P1-P2 (no region, so no face), saved
/// and then edited as SketchUp would: P0-P1 hidden. A hidden edge that
/// bounds no face is left out of the document by the open.
fn hidden_edge_file(target: Target) -> Vec<u8> {
    let mut doc = Document::new();
    drawn(&mut doc, ground(), &[(P0, P1), (P1, P2)]);
    hew_file_edited(&doc, target, |m| {
        edit_edge(m, P0, P1, |e| e.hidden = true);
    })
}

fn sketch_edge_total(doc: &Document) -> usize {
    doc.sketch_ids()
        .into_iter()
        .map(|s| doc.sketch(s).unwrap().edges().len())
        .sum()
}

#[test]
fn the_hidden_edge_probe_opens_with_one_sketch_edge() {
    // Guard on the probe's own input, which passes before the fix: the hidden edge
    // is not in the document, and a save with the source keeps it hidden
    // and the other side visible.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = hidden_edge_file(target);
        let (doc, src) = open(&bytes).unwrap();
        assert_eq!(
            sketch_edge_total(&doc),
            1,
            "{label}: the open leaves the hidden edge out"
        );
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        want_edge(
            &mut wrong,
            &format!("{label} hidden edge"),
            &m,
            (P0, P1),
            Piece {
                hidden: true,
                ..plain()
            },
        );
        want_edge(
            &mut wrong,
            &format!("{label} other side"),
            &m,
            (P1, P2),
            plain(),
        );
        none_wrong(wrong);
    }
}

#[test]
fn a_hidden_source_edge_nobody_touched_stays_hidden_through_two_saves_and_a_reopen() {
    // Guard: the carry change must not unhide what the person never drew
    // over. Written once (never twice), hidden, after each save.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = hidden_edge_file(target);
        let (doc, src) = open(&bytes).unwrap();
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        let (back, back_src) = open(&second.export.bytes).unwrap();
        assert_eq!(sketch_edge_total(&back), 1, "{label}: reopened");
        let third = save(&back, target, env(), Some(&back_src)).unwrap();
        let mut wrong = Vec::new();
        for (name, out) in [("first", &first), ("second", &second), ("third", &third)] {
            let m = Model::parse(&out.export.bytes).unwrap();
            want_edge(
                &mut wrong,
                &format!("{label} {name} save, hidden edge"),
                &m,
                (P0, P1),
                Piece {
                    hidden: true,
                    ..plain()
                },
            );
        }
        none_wrong(wrong);
    }
}

#[test]
fn a_line_drawn_over_a_hidden_faceless_source_edge_is_visible_and_kept_after_reopen() {
    // The defect: the carry matches the person's new edge to the hidden
    // source edge by position and writes it hidden, so it is gone on the
    // reopen (1 sketch edge, not 2). The line is the document's now: it is
    // written once, visible, and it reopens. Drawn as a new sketch, and
    // as a segment added to the sketch that holds the other side.
    for target in BOTH {
        for same_sketch in [false, true] {
            let label = format!("{target:?} same sketch {same_sketch}");
            let bytes = hidden_edge_file(target);
            let (mut doc, src) = open(&bytes).unwrap();
            assert_eq!(sketch_edge_total(&doc), 1, "{label}: the input");
            if same_sketch {
                let s = doc.sketch_ids()[0];
                doc.begin_sketch_gesture(s).unwrap();
                doc.sketch_mut(s)
                    .unwrap()
                    .add_segment(pt(P0), pt(P1))
                    .unwrap();
                doc.end_sketch_gesture(s).unwrap();
            } else {
                drawn(&mut doc, ground(), &[(P0, P1)]);
            }
            assert_eq!(sketch_edge_total(&doc), 2, "{label}: the line is drawn");
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            let m = Model::parse(&saved.export.bytes).unwrap();
            let mut wrong = Vec::new();
            want_edge(
                &mut wrong,
                &format!("{label} the drawn line, as written"),
                &m,
                (P0, P1),
                plain(),
            );
            want_edge(
                &mut wrong,
                &format!("{label} other side"),
                &m,
                (P1, P2),
                plain(),
            );
            let (back, _) = open(&saved.export.bytes).unwrap();
            if sketch_edge_total(&back) != 2 {
                wrong.push(format!(
                    "{label}: the reopened document has {} sketch edges, 2 wanted (the drawn line is gone)",
                    sketch_edge_total(&back)
                ));
            }
            none_wrong(wrong);
        }
    }
}

#[test]
fn a_line_drawn_over_the_hidden_edge_stays_through_a_second_save_and_reopen() {
    // After the fix the drawn line is the document's: a later save over the
    // file the first one wrote keeps it, still visible, still once.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = hidden_edge_file(target);
        let (mut doc, src) = open(&bytes).unwrap();
        drawn(&mut doc, ground(), &[(P0, P1)]);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, back_src) = open(&first.export.bytes).unwrap();
        let second = save(&back, target, env(), Some(&back_src)).unwrap();
        let m = Model::parse(&second.export.bytes).unwrap();
        let mut wrong = Vec::new();
        want_edge(
            &mut wrong,
            &format!("{label} second save"),
            &m,
            (P0, P1),
            plain(),
        );
        let (again, _) = open(&second.export.bytes).unwrap();
        if sketch_edge_total(&again) != 2 {
            wrong.push(format!(
                "{label}: {} sketch edges after the second reopen, 2 wanted",
                sketch_edge_total(&again)
            ));
        }
        none_wrong(wrong);
    }
}

// ── A tag deleted in Hew drops the carried layer ───────────

fn trim() -> Vec<String> {
    vec!["Trim".to_string()]
}

/// A (at x 0) and B (at x 10), two squares with faces. B is on the tag
/// "Trim", so the document holds that tag. A has no tag of its own; in the
/// file one of its edges and its face are moved to the layer "Trim" (so the
/// layer is not A's tag set: A's edges sit on two layers) and the edge also
/// takes shadows off and a dictionary, the face is hidden. When `scene`,
/// a scene hides the tag "Trim".
fn trim_doc(scene: bool) -> Document {
    let a = recipe_sketch(ground(), None, &sq(0.0), Vec::new());
    let b = recipe_sketch(ground(), None, &sq(10.0), vec![trim()]);
    let mut doc = recipe(
        vec![a, b],
        vec![kernel::ImportTag {
            path: trim(),
            hidden: false,
        }],
        false,
    );
    if scene {
        doc.add_scene(
            Some("Pg".into()),
            kernel::SceneProps {
                hidden_tags: true,
                ..kernel::SceneProps::NONE
            },
            None,
            None,
            None,
        )
        .unwrap();
        doc.set_tag_hidden(trim(), true);
        let s = doc.scenes().iter().find(|s| s.name == "Pg").unwrap().sid;
        doc.update_scene(
            s,
            kernel::SceneProps {
                hidden_tags: true,
                ..kernel::SceneProps::NONE
            },
            None,
            None,
        )
        .unwrap();
        doc.set_tag_hidden(trim(), false);
    }
    doc
}

fn trim_file(target: Target, scene: bool) -> Vec<u8> {
    hew_file_edited(&trim_doc(scene), target, |m| {
        let layer = m
            .layer_links
            .iter()
            .find(|(_, i)| m.layers[*i].name == "Trim")
            .map(|(s, _)| *s)
            .expect("Hew wrote the layer Trim for B's tag");
        let a = sq(0.0);
        let (p, q) = edge_of(&a, 0);
        let (ri, ei) = edit_edge(m, p, q, |e| {
            e.layer = layer;
            e.casts_shadows = false;
            e.receives_shadows = false;
        });
        add_acme(m, Owner::Edge(ri, ei), 7);
        edit_face(m, &a, |f| {
            f.layer = layer;
            f.hidden = true;
        });
    })
}

fn has_layer(m: &Model, name: &str) -> bool {
    m.layers.iter().any(|l| l.name == name)
}

fn has_tag(doc: &Document, path: &[String]) -> bool {
    doc.tag_meta().any(|(p, _)| p == path)
}

/// What A's carried edge and face are expected to be: on `layer`, with the
/// hidden flag, shadow flags and dictionary still carried.
fn expect_a(wrong: &mut Vec<String>, label: &str, m: &Model, layer: &str) {
    let a = sq(0.0);
    want_edge(
        wrong,
        &format!("{label} A carried edge"),
        m,
        edge_of(&a, 0),
        Piece {
            hidden: false,
            layer: layer.into(),
            casts: false,
            receives: false,
            acme: Some(7),
        },
    );
    for k in 1..4 {
        want_edge(
            wrong,
            &format!("{label} A edge {k}"),
            m,
            edge_of(&a, k),
            plain(),
        );
    }
    want_face(
        wrong,
        &format!("{label} A face"),
        m,
        &a,
        Piece {
            hidden: true,
            layer: layer.into(),
            casts: true,
            receives: true,
            acme: None,
        },
    );
}

#[test]
fn the_trim_probe_is_a_file_with_a_tag_and_an_untagged_sketch_with_a_carried_layer() {
    // Guard on the oracle's own input, which passes before the fix.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, false);
        let m = Model::parse(&bytes).unwrap();
        let mut wrong = Vec::new();
        expect_a(&mut wrong, &label, &m, "Trim");
        none_wrong(wrong);
        let (doc, _) = open(&bytes).unwrap();
        assert!(
            has_tag(&doc, &trim()),
            "{label}: the document holds the tag Trim"
        );
        let a = sketch_at(&doc, 0.0);
        assert!(doc.sketch_tags(a).is_empty(), "{label}: A has no tag");
        assert_the_documents_own(&label, &bytes);
    }
}

#[test]
fn a_tag_deleted_in_hew_does_not_come_back_through_a_carried_layer() {
    // Open, delete the tag Trim, save with the source,
    // reopen: the document has no tag Trim, the file has no layer Trim, the
    // carried edge and face are on A's layer (layer 0: A has no tag), and
    // their hidden flag, shadow flags and dictionary are still written.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, false);
        let (mut doc, src) = open(&bytes).unwrap();
        doc.delete_tag(&trim()).unwrap();
        assert!(!has_tag(&doc, &trim()), "{label}: the tag is deleted");
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        expect_a(&mut wrong, &label, &m, "");
        if has_layer(&m, "Trim") {
            wrong.push(format!("{label}: the file still has a layer named Trim"));
        }
        let (back, _) = open(&saved.export.bytes).unwrap();
        if has_tag(&back, &trim()) {
            wrong.push(format!("{label}: the deleted tag Trim is back on reopen"));
        }
        none_wrong(wrong);
    }
}

#[test]
fn a_blob_without_the_tag_record_gets_the_same_test() {
    // The test needs no record from the open. A source restored
    // from a blob that lacks the tag record drops the layer all the same.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, false);
        let (mut doc, src) = open(&bytes).unwrap();
        doc.delete_tag(&trim()).unwrap();
        let (magic, mut map, file) = split_blob(&src.to_blob());
        map.remove("sketch_tags");
        let restored = SkpSource::from_blob(&join_blob(&magic, map, &file)).expect("loads");
        let saved = save(&doc, target, env(), Some(&restored)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        expect_a(&mut wrong, &label, &m, "");
        if has_layer(&m, "Trim") {
            wrong.push(format!("{label}: the file still has a layer named Trim"));
        }
        none_wrong(wrong);
    }
}

#[test]
fn the_carried_layer_stays_while_its_tag_is_not_deleted() {
    // Guard (passes before the fix): nothing deleted, so the edge and the face
    // are still on Trim after a save with the source and after a reopen.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, false);
        let (doc, src) = open(&bytes).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let mut wrong = Vec::new();
        expect_a(
            &mut wrong,
            &label,
            &Model::parse(&saved.export.bytes).unwrap(),
            "Trim",
        );
        let (back, back_src) = open(&saved.export.bytes).unwrap();
        assert!(has_tag(&back, &trim()), "{label}: the tag is still there");
        let again = save(&back, target, env(), Some(&back_src)).unwrap();
        expect_a(
            &mut wrong,
            &format!("{label} again"),
            &Model::parse(&again.export.bytes).unwrap(),
            "Trim",
        );
        none_wrong(wrong);
    }
}

#[test]
fn a_tag_renamed_in_hew_keeps_its_carried_pieces_under_the_new_name() {
    // A renamed tag still stands for its layer, so A's edge and
    // face are on the renamed layer, B is on it too, and the old name is
    // gone from the file.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, false);
        let (mut doc, src) = open(&bytes).unwrap();
        doc.rename_tag(&trim(), vec!["Plot".to_string()]).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        expect_a(&mut wrong, &label, &m, "Plot");
        for k in 0..4 {
            let b = sq(10.0);
            want_edge(
                &mut wrong,
                &format!("{label} B edge {k}"),
                &m,
                edge_of(&b, k),
                Piece {
                    layer: "Plot".into(),
                    ..plain()
                },
            );
        }
        if has_layer(&m, "Trim") {
            wrong.push(format!(
                "{label}: the old layer name Trim is still in the file"
            ));
        }
        none_wrong(wrong);
    }
}

#[test]
fn a_scene_that_hid_the_deleted_tag_names_no_missing_layer_and_the_file_opens_clean() {
    // The saver leaves the layer record to the prune, and a scene's
    // hidden-layer list loses the entry as for any deleted tag. No scene
    // names a layer that is gone, and the reopen reports nothing.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, true);
        let before = Model::parse(&bytes).unwrap();
        let pg = before
            .scenes
            .iter()
            .find(|s| s.name == "Pg")
            .expect("scene");
        assert!(
            pg.hidden_layers
                .iter()
                .any(|&l| before.layers[l].name == "Trim"),
            "{label}: the input scene hides the layer Trim"
        );
        let (mut doc, src) = open(&bytes).unwrap();
        doc.delete_tag(&trim()).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let m = Model::parse(&saved.export.bytes).unwrap();
        let mut wrong = Vec::new();
        for s in &m.scenes {
            for &l in &s.hidden_layers {
                if l >= m.layers.len() {
                    wrong.push(format!(
                        "{label}: scene {} names layer {l}, which is gone",
                        s.name
                    ));
                } else if m.layers[l].name == "Trim" {
                    wrong.push(format!(
                        "{label}: scene {} still hides the deleted tag",
                        s.name
                    ));
                }
            }
        }
        if has_layer(&m, "Trim") {
            wrong.push(format!("{label}: the file still has a layer named Trim"));
        }
        let out = skp_import::import(&saved.export.bytes).unwrap();
        if !out.warnings.is_empty() {
            wrong.push(format!("{label}: the reopen warns: {:?}", out.warnings));
        }
        none_wrong(wrong);
    }
}

/// A summary of everything the deleted-tag rule touches in a file.
fn trim_summary(bytes: &[u8]) -> Vec<String> {
    let m = Model::parse(bytes).unwrap();
    let mut out: Vec<String> = m
        .layers
        .iter()
        .map(|l| format!("layer {}", l.name))
        .collect();
    out.sort();
    let mut wrong = Vec::new();
    expect_a(&mut wrong, "summary", &m, "");
    out.push(format!("A as wanted: {}", wrong.is_empty()));
    out.push(format!("counts {:?}", counts(bytes)));
    out
}

#[test]
fn two_saves_in_a_row_after_a_deleted_tag_give_the_same_file_as_one() {
    // The second save works from the source the first handed on, and
    // a third from the reopened second file; each is what the first was,
    // with the layer dropped (not only on the first save).
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = trim_file(target, false);
        let (mut doc, src) = open(&bytes).unwrap();
        doc.delete_tag(&trim()).unwrap();
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        let (back, back_src) = open(&second.export.bytes).unwrap();
        let third = save(&back, target, env(), Some(&back_src)).unwrap();
        let one = trim_summary(&first.export.bytes);
        assert!(
            one.contains(&"A as wanted: true".to_string())
                && !one.contains(&"layer Trim".to_string()),
            "{label}: the first save is not as wanted: {one:?}"
        );
        assert_eq!(
            trim_summary(&second.export.bytes),
            one,
            "{label}: second save"
        );
        assert_eq!(
            trim_summary(&third.export.bytes),
            one,
            "{label}: third save"
        );
    }
}

// ── The blob helpers (copied from shared_edges_carry.rs) ──────────────────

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
