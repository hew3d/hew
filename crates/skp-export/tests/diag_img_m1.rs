// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! A whole export of a document with many groups of the
//! same name takes time quadratic in the group count.
//!
//! The profile of `export(.., Target::Skp2026, ..)` on corpus files with
//! tens of thousands of groups puts nearly all samples in
//! `skpwright::build26::folder_name`, whose `while !taken.insert(..)` loop
//! restarts its suffix at 1 for each repeat of a name, so the k-th group of
//! one name probes k folder names. The rule checked: the export at
//! N = 8,000 takes less than three times the export at N = 4,000 (linear
//! is about 2x, quadratic about 4x).

use std::time::{Duration, Instant};

use kernel::{Document, NodeId, Plane, Point3, Transform, Vec3};
use skp_export::{Target, WriteEnv, export};

const SMALL: usize = 4_000;
const LARGE: usize = 8_000;
const RUNS: usize = 3;

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// `n` groups all named "Part", each holding a placement of one shared box.
fn same_named_groups(n: usize) -> Document {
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
        doc.set_node_name(NodeId::Group(g), Some("Part".to_string()))
            .unwrap();
    }
    doc
}

fn best_export(small: &Document, large: &Document) -> (Duration, Duration) {
    let time = |d: &Document| {
        let t = Instant::now();
        let out = export(d, Target::Skp2026, env()).unwrap();
        assert!(!out.bytes.is_empty());
        t.elapsed()
    };
    let (mut a, mut b) = (Duration::MAX, Duration::MAX);
    for _ in 0..RUNS {
        a = a.min(time(small));
        b = b.min(time(large));
    }
    (a, b)
}

/// The skpwright version the workspace pins. Its exporter's `folder_name`
/// is quadratic in repeated names, which the ignored test below measures.
const SKPWRIGHT_QUADRATIC_BEFORE: &str = "0.6.1";

#[test]
fn skpwright_pin_is_still_the_version_that_needs_the_ignore() {
    // The workspace lock file names the skpwright release the export runs on.
    let lock = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"),
    )
    .expect("the workspace Cargo.lock");
    let version = lock
        .split("\n\n")
        .find(|block| block.contains("name = \"skpwright\""))
        .and_then(|block| {
            block
                .lines()
                .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        })
        .expect("skpwright is locked");
    assert_eq!(
        version, SKPWRIGHT_QUADRATIC_BEFORE,
        "skpwright moved: remove the ignore on whole_export_is_linear_in_same_named_groups"
    );
}

#[test]
#[ignore = "waits for a skpwright release after 0.6.1: build26::folder_name is quadratic in repeated names"]
fn whole_export_is_linear_in_same_named_groups() {
    let small = same_named_groups(SMALL);
    let large = same_named_groups(LARGE);
    let (t_small, t_large) = best_export(&small, &large);
    eprintln!(
        "export at {SMALL} = {t_small:?}, at {LARGE} = {t_large:?}, ratio {:.2}",
        t_large.as_secs_f64() / t_small.as_secs_f64()
    );
    assert!(
        t_large < t_small * 3,
        "a whole export at {LARGE} groups took {t_large:?}, three times or more the \
         {t_small:?} at {SMALL}: export is not linear"
    );
}

/// Free edges, each in a plane of its own: `n` loose segments at height
/// `i` * 0.05, written, then re-written without Hew's model dictionary so
/// a reader sees a foreign file's loose drawing.
fn foreign_loose_edges(n: usize) -> Vec<u8> {
    let mut doc = Document::new();
    for i in 0..n {
        let (x, z) = (i as f64 * 2.0, i as f64 * 0.05);
        let s = doc.add_sketch(
            Plane::from_point_normal(Point3::new(x, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        );
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(x, 0.0, z), Point3::new(x + 1.0, 0.0, z))
            .unwrap();
    }
    let bytes = export(&doc, Target::Skp2026, env()).unwrap().bytes;
    let mut model = skpwright::Model::parse(&bytes).unwrap();
    model
        .dictionaries
        .retain(|a| a.owner != skpwright::Owner::Model);
    skpwright::Document::from_model_with(&model, env())
        .unwrap()
        .write()
        .unwrap()
}

const OPEN_SMALL: usize = 16_000;
const OPEN_LARGE: usize = 32_000;

/// Opening a file whose loose edges lie in many different planes is linear:
/// `Converter::free_edge_sketches` looks each free edge up by a `position`
/// scan over every sketch made so far, so the open at N = 32,000 takes about
/// four times the open at N = 16,000.
#[test]
fn open_is_linear_in_free_edges_in_different_planes() {
    let small = foreign_loose_edges(OPEN_SMALL);
    let large = foreign_loose_edges(OPEN_LARGE);
    let time = |b: &[u8]| {
        let t = Instant::now();
        let out = skp_import::import(b).unwrap();
        drop(out);
        t.elapsed()
    };
    let (mut a, mut b) = (Duration::MAX, Duration::MAX);
    for _ in 0..RUNS {
        a = a.min(time(&small));
        b = b.min(time(&large));
    }
    eprintln!(
        "open at {OPEN_SMALL} = {a:?}, at {OPEN_LARGE} = {b:?}, ratio {:.2}",
        b.as_secs_f64() / a.as_secs_f64()
    );
    assert!(
        b < a * 3,
        "opening {OPEN_LARGE} free edges took {b:?}, three times or more the {a:?} at {OPEN_SMALL}: \
         the open is not linear"
    );
}
