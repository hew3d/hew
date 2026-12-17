// Test-only: the workspace clippy.toml ban on transcendentals is suppressed
// as in the sibling specs this file copies its helpers from.
#![allow(clippy::disallowed_methods)]
#![allow(dead_code)]

//! Specs for the face check of a Hew-written drawing.
//!
//! A Hew document holding one coplanar sketch inside another is two
//! overlapping fills. A file SketchUp saved again turns the inner loop into
//! a hole of the outer face and keeps the inner face; the open must not
//! call that file "read in part". An extra hole ring is accepted when it is
//! the outer ring of another sketch's formed region in the same plane and
//! the file also holds that region's face. A real hole (the inner face
//! deleted) and a ring that matches no region still open read in part.
//!
//! The specs are an oracle the fix does not edit; guards say so and pass
//! before the fix. The helpers are copies of the ones in `shared_edges_carry.rs`.

use kernel::Document;
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Model, Owner};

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

// ── The face check and a sketch inside another ────────────────────────────
//
// A Hew document with a coplanar sketch inside another holds two fills
// that overlap. SketchUp, saving the file again, turns the inner loop into
// a hole of the outer face and keeps the inner face. The file is whole: it
// covers what the document covers. Condition: an extra hole ring counts
// when it is the outer ring of another sketch's formed region in the same
// plane and the file also holds that region's face.

/// The outer sketch's ring: 10 m by 10 m on the ground.
fn big() -> [P; 4] {
    [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ]
}

/// An inner ring: 1 m square, low corner at `(x0, 1, 0)`.
fn inner(x0: f64) -> [P; 4] {
    [
        [x0, 1.0, 0.0],
        [x0 + 1.0, 1.0, 0.0],
        [x0 + 1.0, 2.0, 0.0],
        [x0, 2.0, 0.0],
    ]
}

/// The outer sketch, then one coplanar sketch per `x0` in `inners`, each
/// inside it. A `true` beside an `x0` puts a diagonal across that inner
/// square, so the sketch forms two triangles and no region has the square
/// as its outer ring.
fn nested(inners: &[(f64, bool)]) -> Document {
    let mut doc = Document::new();
    drawn(&mut doc, ground(), &sides(&big()));
    for &(x0, diagonal) in inners {
        let ring = inner(x0);
        let mut segs = sides(&ring);
        if diagonal {
            segs.push((ring[0], ring[2]));
        }
        drawn(&mut doc, ground(), &segs);
    }
    doc
}

/// `doc` written, then edited in memory as a SketchUp save of the file
/// would leave it: each ring in `holes` added to the outer face as a hole,
/// and each face on a ring in `drop_faces` removed.
fn sketchup_resaved(
    doc: &Document,
    target: Target,
    holes: &[[P; 4]],
    drop_faces: &[[P; 4]],
) -> Vec<u8> {
    hew_file_edited(doc, target, |m| {
        let (ri, fi) = faces_on(m, &big())
            .first()
            .copied()
            .expect("the outer face is in the file");
        for ring in holes {
            let vs: Vec<u32> = ring
                .iter()
                .rev()
                .map(|&p| find_vertex(&m.geometry[ri].mesh, p).expect("hole vertex in the file"))
                .collect();
            m.geometry[ri].mesh.faces[fi].holes.push(vs);
        }
        for ring in drop_faces {
            let (rj, fj) = faces_on(m, ring)
                .first()
                .copied()
                .expect("the inner face is in the file");
            remove_face(m, rj, fj);
        }
    })
}

/// A face removed from a run, with the attribute owners that point at the
/// faces after it moved down one.
fn remove_face(m: &mut Model, ri: usize, fi: usize) {
    m.geometry[ri].mesh.faces.remove(fi);
    m.dictionaries.retain(|a| a.owner != Owner::Face(ri, fi));
    for a in m.dictionaries.iter_mut() {
        if let Owner::Face(r, f) = a.owner
            && r == ri
            && f > fi
        {
            a.owner = Owner::Face(r, f - 1);
        }
    }
}

fn faces_of_outer(m: &Model) -> Vec<usize> {
    faces_on(m, &big())
        .into_iter()
        .map(|(ri, fi)| m.geometry[ri].mesh.faces[fi].holes.len())
        .collect()
}

#[test]
fn the_nested_probe_is_two_sketches_with_a_fill_each_and_the_hole_is_in_the_file() {
    // Guard on the oracle's own input, which passes before the fix: the document
    // is two overlapping fills, the edit puts the hole in the outer face,
    // and the model can be edited that way in memory and written again.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false)]);
        assert_eq!(regions_per_sketch(&doc), [1, 1], "{label}: the input");
        let plain = save(&doc, target, env(), None).unwrap().export.bytes;
        assert_eq!(counts(&plain), (8, 2), "{label}: written as two fills");
        assert_eq!(
            faces_of_outer(&Model::parse(&plain).unwrap()),
            [0],
            "{label}: Hew writes no hole"
        );
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0)], &[]);
        let m = Model::parse(&bytes).unwrap();
        assert_eq!(faces_of_outer(&m), [1], "{label}: the hole is in the file");
        assert_eq!(
            counts(&bytes),
            (8, 2),
            "{label}: both faces are still there"
        );
    }
}

#[test]
fn a_hew_file_with_a_sketch_inside_another_opens_whole() {
    // Guard (passes before the fix): no SketchUp edit, so no hole.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = save(&nested(&[(1.0, false)]), target, env(), None)
            .unwrap()
            .export
            .bytes;
        assert_the_documents_own(&label, &bytes);
        let (back, _) = open(&bytes).unwrap();
        assert_eq!(regions_per_sketch(&back), [1, 1], "{label}");
    }
}

#[test]
fn a_file_sketchup_saved_with_the_inner_loop_as_a_hole_opens_whole_and_bound() {
    // The inner sketch's loop became a hole of the outer face, the
    // inner face is still in the file: the file is whole. No "read in part"
    // note, the file is bound (a save builds on it), and both sketches
    // keep their fill.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false)]);
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0)], &[]);
        let out = skp_import::import(&bytes).unwrap();
        assert!(
            !out.warnings
                .iter()
                .any(|w| w == skp_import::INCOMPLETE_NOTE),
            "{label}: opens read in part: {:?}",
            out.warnings
        );
        assert_the_documents_own(&label, &bytes);
        let (back, _) = open(&bytes).unwrap();
        assert_eq!(back.sketch_ids().len(), 2, "{label}");
        assert_eq!(
            regions_per_sketch(&back),
            [1, 1],
            "{label}: both sketches have their fill"
        );
    }
}

#[test]
fn two_inner_sketches_each_a_hole_open_whole_too() {
    // Each extra hole ring is the outer ring of another sketch's region
    // and that region's face is in the file.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false), (4.0, false)]);
        assert_eq!(regions_per_sketch(&doc), [1, 1, 1], "{label}: the input");
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0), inner(4.0)], &[]);
        assert_the_documents_own(&label, &bytes);
        let (back, _) = open(&bytes).unwrap();
        assert_eq!(regions_per_sketch(&back), [1, 1, 1], "{label}");
    }
}

#[test]
fn a_save_over_the_accepted_file_writes_the_two_faces_as_hew_first_wrote_them() {
    // The document Hew builds is the one it built before: two sketches,
    // each with its fill, nothing inferred. A save over the source (and a
    // second one over the one the first handed on) writes 8 edges and 2
    // faces, the outer face with no hole, and the result reopens whole.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false)]);
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0)], &[]);
        let out = skp_import::import(&bytes).unwrap();
        let (back, src) = open(&bytes).unwrap();
        assert!(
            !src.drops_file_content(&out.provenance),
            "{label}: the file is not bound, so a save would ask where"
        );
        let first = save(&back, target, env(), Some(&src)).unwrap();
        let second = save(&back, target, env(), Some(&first.source)).unwrap();
        for (name, out) in [("first", &first), ("second", &second)] {
            assert_eq!(counts(&out.export.bytes), (8, 2), "{label} {name}");
            assert_eq!(
                faces_of_outer(&Model::parse(&out.export.bytes).unwrap()),
                [0],
                "{label} {name}: the outer face gets no hole"
            );
        }
        assert_the_documents_own(&label, &second.export.bytes);
        let (again, _) = open(&second.export.bytes).unwrap();
        assert_eq!(regions_per_sketch(&again), [1, 1], "{label}");
    }
}

#[test]
fn a_real_hole_whose_inner_face_was_deleted_still_opens_read_in_part() {
    // The inner face is gone, so the hole
    // is real; Hew's two overlapping fills would hide it, and the file
    // stays read in part: the note, no bound save.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false)]);
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0)], &[inner(1.0)]);
        assert_eq!(counts(&bytes).1, 1, "{label}: only the outer face is left");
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

#[test]
fn a_hole_ring_that_is_no_sketchs_region_opens_read_in_part() {
    // The inner sketch has a diagonal, so
    // it forms two triangles and no region has the square as its outer
    // ring. The square's four sides are in the file, but the hole matches
    // nothing the document formed.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, true)]);
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0)], &[]);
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

#[test]
fn one_accepted_hole_beside_one_that_matches_nothing_opens_read_in_part() {
    // The tolerance is per extra hole ring: one matching ring does not
    // excuse another that matches no region.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false), (4.0, true)]);
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0), inner(4.0)], &[]);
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

#[test]
fn one_accepted_hole_beside_one_whose_inner_face_was_deleted_opens_read_in_part() {
    // Same, with the second hole a real one (its inner face deleted).
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = nested(&[(1.0, false), (4.0, false)]);
        let bytes = sketchup_resaved(&doc, target, &[inner(1.0), inner(4.0)], &[inner(4.0)]);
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
