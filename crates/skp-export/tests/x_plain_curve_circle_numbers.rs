// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (the circle's corners come from the standard trigonometry).
#![allow(clippy::disallowed_methods)]

//! A circle's `one_curve` numbers are the same with or without a split
//! plain curve beside it: its bytes do not change, and it still reopens as
//! one curve.

use std::collections::BTreeMap;

use kernel::{CurveGeom, Document, Plane, Point3, SketchCurveId, SketchCurveKind, Vec3};
use skp_export::{Target, WriteEnv, export};
use skpwright::{Model, Owner, Value};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// FNV-1a, enough to pin a file's bytes.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A 24-chord circle of radius 1 mm with chords 5 and 21 erased.
fn draw_circle(d: &mut Document, s: kernel::SketchId, z: f64) {
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    let r = 0.001;
    let n = 24;
    sk.begin_curve_with_kind(
        CurveGeom {
            center: Point3::new(0.0, 0.0, z),
            radius: r,
        },
        SketchCurveKind::Circle,
    )
    .unwrap();
    let at = |i: usize| {
        let t = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        Point3::new(r * t.cos(), r * t.sin(), z)
    };
    for i in 0..n {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
    for g in [5, 21] {
        let (a, b) = (at(g), at(g + 1));
        let doomed: Vec<_> = sk
            .edges()
            .iter()
            .filter(|(_, e)| {
                let (p, q) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                (p - a).length() < 1e-9 && (q - b).length() < 1e-9
            })
            .map(|(id, _)| id)
            .collect();
        for e in doomed {
            sk.remove_edge(e).unwrap();
        }
    }
    d.end_sketch_gesture(s).unwrap();
}

/// A zig-zag curve of six segments at `x0`, the third one erased.
fn draw_split_plain(d: &mut Document, s: kernel::SketchId, x0: f64, z: f64) {
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    let at = |i: usize| {
        Point3::new(
            x0 + 0.001 * i as f64,
            if i.is_multiple_of(2) { 0.0 } else { 0.001 },
            z,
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
            (p.x.min(q.x) - (x0 + 0.002)).abs() < 1e-9
        })
        .map(|(id, _)| id)
        .collect();
    for e in doomed {
        sk.remove_edge(e).unwrap();
    }
    d.end_sketch_gesture(s).unwrap();
}

fn sketch_at(d: &mut Document, z: f64) -> kernel::SketchId {
    d.add_sketch(
        Plane::from_point_normal(Point3::new(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    )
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

fn bytes_of(doc: &Document) -> Vec<u8> {
    export(doc, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes
}

/// The `one_curve` numbers on every curve, plain curves and circles alike.
fn numbers(bytes: &[u8]) -> Vec<Value> {
    Model::parse(bytes)
        .unwrap()
        .dictionaries
        .iter()
        .filter(|a| matches!(a.owner, Owner::Curve(..)))
        .flat_map(|a| a.dictionaries.iter())
        .filter(|d| d.name == "hew")
        .flat_map(|d| d.entries.iter())
        .filter(|(k, _)| k == "one_curve")
        .map(|(_, v)| v.clone())
        .collect()
}

fn reopened_sizes(bytes: &[u8]) -> Vec<usize> {
    let out = skp_import::import(bytes).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    curve_sizes(&back)
}

/// The file of a split circle alone, as written before plain curves were
/// numbered.
#[test]
fn a_split_circle_alone_writes_the_bytes_it_always_did() {
    let mut doc = Document::new();
    let s = sketch_at(&mut doc, 0.0);
    draw_circle(&mut doc, s, 0.0);
    let bytes = bytes_of(&doc);
    assert_eq!(fnv(&bytes), PINNED_CIRCLE, "{}", fnv(&bytes));
}

const PINNED_CIRCLE: u64 = 17_501_371_072_845_992_623;

#[test]
fn a_split_circle_beside_a_split_plain_curve_keeps_its_number_and_its_curve() {
    let alone = {
        let mut doc = Document::new();
        let s = sketch_at(&mut doc, 0.0);
        draw_circle(&mut doc, s, 0.0);
        numbers(&bytes_of(&doc))
    };
    assert_eq!(alone, [Value::Int(1), Value::Int(1)]);
    // The plain curve in another sketch, before and after the circle's.
    for plain_first in [true, false] {
        let mut doc = Document::new();
        let (a, b) = (sketch_at(&mut doc, 0.0), sketch_at(&mut doc, 0.5));
        if plain_first {
            draw_split_plain(&mut doc, a, 0.0, 0.0);
            draw_circle(&mut doc, b, 0.5);
        } else {
            draw_circle(&mut doc, a, 0.0);
            draw_split_plain(&mut doc, b, 0.0, 0.5);
        }
        let before = curve_sizes(&doc);
        assert_eq!(before, [5, 22]);
        let bytes = bytes_of(&doc);
        let circle_numbers: Vec<Value> = numbers(&bytes)
            .into_iter()
            .filter(|v| *v == Value::Int(1))
            .collect();
        assert_eq!(circle_numbers.len(), 2, "plain_first {plain_first}");
        assert_eq!(reopened_sizes(&bytes), before, "plain_first {plain_first}");
    }
    // And in one sketch, the plain curve apart from the circle.
    let mut doc = Document::new();
    let s = sketch_at(&mut doc, 0.0);
    draw_split_plain(&mut doc, s, 0.05, 0.0);
    draw_circle(&mut doc, s, 0.0);
    let before = curve_sizes(&doc);
    assert_eq!(before, [5, 22]);
    let bytes = bytes_of(&doc);
    assert_eq!(
        numbers(&bytes)
            .into_iter()
            .filter(|v| *v == Value::Int(1))
            .count(),
        2
    );
    assert_eq!(reopened_sizes(&bytes), before);
}
