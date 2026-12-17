// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Saving back over a `.skp` costs time in proportion to what the file
//! holds, not to its square. A source with many
//! loose sketches, or many groups, must not make an unchanged save scan
//! every sketch or every name once per item.
//!
//! Each source is built by exporting a document with N loose edges (or N
//! groups, each holding one loose edge) and reopening the bytes as the app
//! does (`skp_import::import`, `ingest`, `forget_history`,
//! `SkpSource::after_open`). The timed step is the unchanged
//! `save(.., Some(&source))` alone. The rule: the save at N = 8,000 takes
//! less than three times the save at N = 4,000. A linear save is about
//! 2x, a quadratic one about 4x, so 3x separates them with margin on both
//! sides.
//!
//! Profile: these specs run in the workspace's `test` profile, which is
//! already optimized (`opt-level = 2`, see the root `Cargo.toml`), so the
//! debug build is stable enough and no release run is needed. Timing is
//! the best of several runs per size, taken alternately so a burst of
//! machine load hits both sizes alike; the minimum discards the load.

use std::time::{Duration, Instant};

use kernel::{Document, NodeId, Plane, Point3, Transform, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, export, save};
use skpwright::{Model, Owner};

const SMALL: usize = 4_000;
const LARGE: usize = 8_000;
/// Runs per size; the best is kept.
const RUNS: usize = 3;

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// A one-segment sketch at x = `i` * 2 and height `i` * 0.05, so that
/// every one lies in a plane of its own and a reopened file keeps them
/// as separate sketches.
fn loose_edge(doc: &mut Document, i: usize) -> kernel::SketchId {
    let (x, z) = (i as f64 * 2.0, i as f64 * 0.05);
    let s = doc.add_sketch(
        Plane::from_point_normal(Point3::new(x, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    );
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(x, 0.0, z), Point3::new(x + 1.0, 0.0, z))
        .unwrap();
    s
}

/// A document of `n` loose sketches at the root.
fn loose_sketches(n: usize) -> Document {
    let mut doc = Document::new();
    for i in 0..n {
        loose_edge(&mut doc, i);
    }
    doc
}

/// A document of `n` groups, each holding a placement of one shared box
/// and one loose edge. (A box extruded per group would make building the
/// document itself quadratic in the kernel, outside what this spec times.)
fn groups(n: usize) -> Document {
    let mut doc = Document::new();
    let foot =
        Plane::from_point_normal(Point3::new(0.0, -5.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(foot);
    let sk = doc.sketch_mut(s).unwrap();
    let c = [(0.0, -5.0), (1.0, -5.0), (1.0, -4.0), (0.0, -4.0)];
    for k in 0..4 {
        let (a, b) = (c[k], c[(k + 1) % 4]);
        sk.add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    let region = sk.regions().keys().next().unwrap();
    let (o, _) = doc.extrude_region(s, region, 1.0).unwrap();
    let (def, first, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    for i in 0..n {
        let inst = if i == 0 {
            first
        } else {
            let pose = Transform::translation(Vec3::new(i as f64 * 2.0, 0.0, 0.0));
            doc.place_instance(def, pose).unwrap().0
        };
        let (g, _) = doc.group_nodes(&[NodeId::Instance(inst)]).unwrap();
        doc.set_node_name(NodeId::Group(g), Some(format!("group {i}")))
            .unwrap();
        let e = loose_edge(&mut doc, i);
        doc.set_sketch_group(e, Some(g)).unwrap();
    }
    doc
}

/// Export `doc`, then open the bytes as the app opens a `.skp`. With
/// `foreign`, Hew's model dictionary is dropped from the file first, as
/// a SketchUp save of it would: the loose edges are then read as the
/// file's own loose drawing (`Provenance::loose_sketches`), the case
/// that the per-sketch scans cover. A file Hew wrote and marks
/// as holding sketches takes another path on open and is not that case.
fn reopen(doc: &Document, foreign: bool) -> (Document, SkpSource) {
    let t = Instant::now();
    let mut bytes = export(doc, Target::ByContent, env()).unwrap().bytes;
    if foreign {
        let mut model = Model::parse(&bytes).unwrap();
        model.dictionaries.retain(|a| a.owner != Owner::Model);
        bytes = skpwright::Document::from_model_with(&model, env())
            .unwrap()
            .write()
            .unwrap();
    }
    eprintln!("  export took {:?}", t.elapsed());
    let out = skp_import::import(&bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut opened = Document::new();
    let (report, _) = opened.ingest(out.scene, out.textures_missing).unwrap();
    opened.forget_history().unwrap();
    let src = SkpSource::after_open(bytes, &opened, &provenance, &report);
    (opened, src)
}

/// The best of `RUNS` unchanged saves of each source, runs alternating
/// between the two.
fn best_saves(
    small: &(Document, SkpSource),
    large: &(Document, SkpSource),
) -> (Duration, Duration) {
    let time = |(doc, src): &(Document, SkpSource)| {
        let t = Instant::now();
        let saved = save(doc, Target::ByContent, env(), Some(src)).unwrap();
        let took = t.elapsed();
        assert!(!saved.export.bytes.is_empty());
        took
    };
    let (mut a, mut b) = (Duration::MAX, Duration::MAX);
    for _ in 0..RUNS {
        a = a.min(time(small));
        b = b.min(time(large));
    }
    (a, b)
}

fn assert_scales(what: &str, build: fn(usize) -> Document, foreign: bool) {
    let t = Instant::now();
    let small = reopen(&build(SMALL), foreign);
    let large = reopen(&build(LARGE), foreign);
    eprintln!("{what}: built and reopened in {:?}", t.elapsed());
    // The sources hold what they should, so the timing is of the cases
    // named.
    let count = |(doc, _): &(Document, SkpSource)| doc.sketch_ids().len();
    eprintln!(
        "{what}: reopened sketches {} and {}",
        count(&small),
        count(&large)
    );
    assert!(count(&small) >= SMALL, "{what}: reopened sketches");
    assert!(count(&large) >= LARGE, "{what}: reopened sketches");
    let (t_small, t_large) = best_saves(&small, &large);
    eprintln!(
        "{what}: save at {SMALL} = {t_small:?}, at {LARGE} = {t_large:?}, ratio {:.2}",
        t_large.as_secs_f64() / t_small.as_secs_f64()
    );
    assert!(
        t_large < t_small * 3,
        "{what}: an unchanged save at {LARGE} took {t_large:?}, three times or more the \
         {t_small:?} at {SMALL}: saving is not linear"
    );
}

#[test]
fn unchanged_save_is_linear_in_loose_sketches() {
    assert_scales("loose sketches", loose_sketches, true);
}

#[test]
fn unchanged_save_is_linear_in_groups() {
    assert_scales("groups", groups, false);
}
