//! A plain (no circle claim) sketch curve whose edges do not form one
//! chain, as an open of a file whose curves overlap in one plane builds
//! them, must come back from a save as the same curve.

use std::collections::BTreeMap;

use kernel::{Document, Plane, Point3, SketchCurveId, Vec3};
use skp_export::{Target, WriteEnv, export};

fn plain_curve_with_gap() -> Document {
    let mut d = Document::new();
    let s =
        d.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    // One curve of a zig-zag of six segments, the third one erased.
    let at = |i: usize| {
        Point3::new(
            0.001 * i as f64,
            if i.is_multiple_of(2) { 0.0 } else { 0.001 },
            0.0,
        )
    };
    sk.begin_curve();
    for i in 0..6 {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
    let doomed: Vec<_> = sk
        .edges()
        .iter()
        .filter(|(_, e)| {
            let (p, q) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
            (p.x - 0.002).abs() < 1e-9 && (q.x - 0.003).abs() < 1e-9
                || (q.x - 0.002).abs() < 1e-9 && (p.x - 0.003).abs() < 1e-9
        })
        .map(|(id, _)| id)
        .collect();
    for e in doomed {
        sk.remove_edge(e).unwrap();
    }
    d.end_sketch_gesture(s).unwrap();
    d
}

/// A curve that doubles back over its own first edge, as a file's curves
/// do where two members overlap: the longer member is split where the
/// shorter one ends, and the doubled piece is one edge. The curve then has
/// a branch vertex with a one-edge spur (five members in all).
fn plain_curve_with_spur() -> Document {
    let mut d = Document::new();
    let s =
        d.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    let p = |x: f64, y: f64| Point3::new(0.001 * x, 0.001 * y, 0.0);
    sk.begin_curve();
    sk.add_segment(p(1.0, 5.0), p(0.0, 4.0)).unwrap();
    sk.add_segment(p(0.0, 4.0), p(0.0, 0.0)).unwrap();
    sk.add_segment(p(0.0, 0.0), p(0.0, 1.0)).unwrap();
    sk.add_segment(p(0.0, 1.0), p(1.0, 2.0)).unwrap();
    sk.add_segment(p(1.0, 2.0), p(2.0, 1.0)).unwrap();
    sk.end_curve();
    d.end_sketch_gesture(s).unwrap();
    d
}

fn reopened(doc: &Document, target: Target) -> Document {
    let bytes = export(
        doc,
        target,
        WriteEnv {
            unix_time: 1_800_000_000,
            seed: 5,
        },
    )
    .unwrap()
    .bytes;
    let out = skp_import::import(&bytes).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    back
}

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

#[test]
fn a_plain_curve_with_a_gap_reopens_as_one_curve() {
    let doc = plain_curve_with_gap();
    assert_eq!(curve_sizes(&doc), [5]);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let bytes = export(
            &doc,
            target,
            WriteEnv {
                unix_time: 1_800_000_000,
                seed: 5,
            },
        )
        .unwrap()
        .bytes;
        let out = skp_import::import(&bytes).unwrap();
        let mut back = Document::new();
        back.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(curve_sizes(&back), [5], "{target:?}");
    }
}

/// A branched curve is written as one `.skp` curve per unbranched chain;
/// it must not reopen as several curves.
#[test]
fn a_branched_plain_curve_reopens_as_one_curve() {
    let doc = plain_curve_with_spur();
    let before = curve_sizes(&doc);
    assert_eq!(before.len(), 1, "the source is one curve: {before:?}");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        assert_eq!(curve_sizes(&reopened(&doc, target)), before, "{target:?}");
    }
}

/// A one-edge chain of a plain curve (here the spur) is written as a loose
/// edge; the curve must reopen with all its members, the spur among them.
#[test]
fn a_spur_edge_stays_a_member_of_its_curve() {
    let doc = plain_curve_with_spur();
    let before = curve_sizes(&doc);
    assert_eq!(before, [5]);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        assert_eq!(curve_sizes(&reopened(&doc, target)), before, "{target:?}");
    }
}
