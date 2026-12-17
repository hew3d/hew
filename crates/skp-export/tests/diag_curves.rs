// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (the circle's corners come from the standard trigonometry).
#![allow(clippy::disallowed_methods)]

//! A sketch curve whose edges form two separate chains (a drawn circle with
//! two edges erased, or the 22 edges left in a sketch when two chords of the
//! circle belong to a solid's faces) is one curve in Hew and returns from a
//! whole export as one curve per chain. The writer welds each connected
//! chain on its own (`curves::chains_in`: a `.skp` curve whose members do
//! not run in one chain is dropped on open), so the curve cannot come back
//! as one. Found in the corpus file `cuvette_v2.skp` (a 24-chord circle of
//! 1.027 mm radius, one curve in the file; 22 chords as one curve of two
//! chains of 16 and 6 in the open document), and it is not a 2017 limit:
//! every container splits it.

use std::collections::BTreeMap;

use kernel::{CurveGeom, Document, Plane, Point3, SketchCurveId, SketchCurveKind, Vec3};
use skp_export::{Target, WriteEnv, export};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// A 24-chord circle of radius 1 mm, drawn as one curve, with the chords
/// `gaps` erased.
fn circle_with_gaps(gaps: &[usize]) -> Document {
    let mut d = Document::new();
    let s =
        d.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    sk.begin_curve_with_kind(
        CurveGeom {
            center: Point3::ORIGIN,
            radius: 0.001,
        },
        SketchCurveKind::Circle,
    )
    .unwrap();
    let n = 24;
    let at = |i: usize| {
        let t = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        Point3::new(0.001 * t.cos(), 0.001 * t.sin(), 0.0)
    };
    for i in 0..n {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
    let mut doomed = Vec::new();
    for &g in gaps {
        let (a, b) = (at(g), at(g + 1));
        for (id, e) in sk.edges().iter() {
            let (p, q) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
            if (p - a).length() < 1e-9 && (q - b).length() < 1e-9
                || (p - b).length() < 1e-9 && (q - a).length() < 1e-9
            {
                doomed.push(id);
            }
        }
    }
    for e in doomed {
        sk.remove_edge(e).unwrap();
    }
    d.end_sketch_gesture(s).unwrap();
    d
}

/// For each sketch curve, its edge count.
fn curve_sizes(doc: &Document) -> Vec<usize> {
    let mut v = Vec::new();
    for s in doc.sketch_ids() {
        let sk = doc.sketch(s).unwrap();
        let mut by: BTreeMap<SketchCurveId, usize> = BTreeMap::new();
        for (_, e) in sk.edges().iter() {
            if let Some(c) = e.curve {
                *by.entry(c).or_default() += 1;
            }
        }
        v.extend(by.into_values());
    }
    v.sort();
    v
}

fn through(doc: &Document, target: Target) -> Document {
    let out = export(doc, target, env()).unwrap();
    let back = skp_import::import(&out.bytes).unwrap();
    let mut d2 = Document::new();
    d2.ingest(back.scene, back.textures_missing).unwrap();
    d2
}

/// Control: one chain stays one curve in every container.
#[test]
fn a_circle_with_one_gap_stays_one_curve() {
    let doc = circle_with_gaps(&[3]);
    assert_eq!(curve_sizes(&doc), [23]);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        assert_eq!(curve_sizes(&through(&doc, target)), [23], "{target:?}");
    }
}

/// The defect: two chains of one curve (16 and 6 edges, as in the corpus
/// file) come back as two curves.
#[test]
fn a_circle_with_two_gaps_stays_one_curve() {
    let doc = circle_with_gaps(&[5, 21]);
    assert_eq!(curve_sizes(&doc), [22], "the document holds one curve");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
    ] {
        assert_eq!(curve_sizes(&through(&doc, target)), [22], "{target:?}");
    }
}
