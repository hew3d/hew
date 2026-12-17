// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (the circle's corners come from the standard trigonometry).
#![allow(clippy::disallowed_methods)]

//! A sketch curve whose edges form several chains is written as one `.skp`
//! curve per chain, each carrying one shared number in its `hew` dictionary
//! (key `one_curve`); the reader joins the chains that carry one number
//! when they still lie on one circle. These specs cover the record itself
//! and its edges: no key for a one-chain curve, two curves of the document
//! stay two, a file without the key reads as separate curves with no
//! warning, a key whose chains share no circle is ignored, and an unchanged
//! save back keeps the record.

use std::collections::BTreeMap;

use kernel::{CurveGeom, Document, Plane, Point3, SketchCurveId, SketchCurveKind, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, export, save, target_of};
use skpwright::{Model, Owner, Value};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

const KEY: &str = "one_curve";

/// A sketch holding 24-chord circles of the given radii (mm), each drawn as
/// one curve with the chords `gaps` erased.
fn circles(radii_mm: &[f64], gaps: &[usize]) -> Document {
    let mut d = Document::new();
    let s =
        d.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    let n = 24;
    let mut doomed = Vec::new();
    for &r_mm in radii_mm {
        let r = r_mm * 0.001;
        sk.begin_curve_with_kind(
            CurveGeom {
                center: Point3::ORIGIN,
                radius: r,
            },
            SketchCurveKind::Circle,
        )
        .unwrap();
        let at = |i: usize| {
            let t = std::f64::consts::TAU * (i % n) as f64 / n as f64;
            Point3::new(r * t.cos(), r * t.sin(), 0.0)
        };
        for i in 0..n {
            sk.add_segment(at(i), at(i + 1)).unwrap();
        }
        sk.end_curve();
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
    }
    for e in doomed {
        sk.remove_edge(e).unwrap();
    }
    d.end_sketch_gesture(s).unwrap();
    d
}

/// Two arcs of one circle that the document holds as two curves.
fn two_arcs_of_one_circle() -> Document {
    let mut d = Document::new();
    let s =
        d.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    let r = 0.001;
    let n = 24;
    let at = |i: usize| {
        let t = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        Point3::new(r * t.cos(), r * t.sin(), 0.0)
    };
    for range in [0..6, 12..22] {
        sk.begin_curve_with_kind(
            CurveGeom {
                center: Point3::ORIGIN,
                radius: r,
            },
            SketchCurveKind::Circle,
        )
        .unwrap();
        for i in range {
            sk.add_segment(at(i), at(i + 1)).unwrap();
        }
        sk.end_curve();
    }
    d.end_sketch_gesture(s).unwrap();
    d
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

fn open(bytes: &[u8]) -> (Document, SkpSource, Vec<String>) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let warnings = out.warnings.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src, warnings)
}

const TARGETS: [Target; 3] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
    Target::Release(skpwright::Release::R2021),
];

/// The `one_curve` values of the file's curves, in curve order, and how
/// many curves hold an arc.
fn keys_of(bytes: &[u8]) -> (Vec<Option<i32>>, usize) {
    let m = Model::parse(bytes).unwrap();
    let mut keys = Vec::new();
    let mut arcs = 0;
    for (ri, run) in m.geometry.iter().enumerate() {
        for (ci, c) in run.curves.iter().enumerate() {
            if c.arc.is_some() {
                arcs += 1;
            }
            let v = m
                .dictionaries
                .iter()
                .filter(|a| a.owner == Owner::Curve(ri, ci))
                .flat_map(|a| a.dictionaries.iter())
                .filter(|d| d.name == "hew")
                .find_map(|d| d.entries.iter().find(|(k, _)| k == KEY))
                .and_then(|(_, v)| match v {
                    Value::Int(i) => Some(*i),
                    _ => None,
                });
            keys.push(v);
        }
    }
    (keys, arcs)
}

/// Rewrite the file with every curve's `one_curve` entry passed through `f`
/// (None removes it).
fn edit_keys(bytes: &[u8], f: impl Fn(i32) -> Option<i32>) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    for a in &mut m.dictionaries {
        if !matches!(a.owner, Owner::Curve(..)) {
            continue;
        }
        for d in a.dictionaries.iter_mut().filter(|d| d.name == "hew") {
            let old = std::mem::take(&mut d.entries);
            for (k, v) in old {
                if k != KEY {
                    d.entries.push((k, v));
                } else if let Value::Int(i) = v
                    && let Some(n) = f(i)
                {
                    d.entries.push((k, Value::Int(n)));
                }
            }
        }
    }
    skpwright::Document::from_model_with(
        &m,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 3,
        },
    )
    .unwrap()
    .write()
    .unwrap()
}

#[test]
fn the_file_holds_one_skp_curve_per_chain_sharing_one_number() {
    let doc = circles(&[1.0], &[5, 21]);
    for target in TARGETS {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let (keys, arcs) = keys_of(&bytes);
        assert_eq!(arcs, 2, "{target:?}: one curve per chain");
        assert_eq!(keys.len(), 2, "{target:?}");
        assert!(keys[0].is_some(), "{target:?}: {keys:?}");
        assert_eq!(keys[0], keys[1], "{target:?}: the chains share a number");
    }
}

#[test]
fn a_curve_of_one_chain_writes_no_number() {
    let doc = circles(&[1.0], &[5]);
    for target in TARGETS {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let (keys, arcs) = keys_of(&bytes);
        assert_eq!(arcs, 1);
        assert_eq!(keys, [None], "{target:?}");
    }
}

#[test]
fn two_curves_of_the_document_on_one_circle_stay_two() {
    let doc = two_arcs_of_one_circle();
    assert_eq!(curve_sizes(&doc), [6, 10]);
    for target in TARGETS {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let (keys, _) = keys_of(&bytes);
        assert!(keys.iter().all(Option::is_none), "{target:?}: {keys:?}");
        let (back, _, _) = open(&bytes);
        assert_eq!(curve_sizes(&back), [6, 10], "{target:?}");
    }
}

#[test]
fn a_file_without_the_number_reads_as_separate_curves_with_no_warning() {
    let doc = circles(&[1.0], &[5, 21]);
    for target in TARGETS {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let stripped = edit_keys(&bytes, |_| None);
        let (keys, _) = keys_of(&stripped);
        assert!(keys.iter().all(Option::is_none), "{target:?}");
        let (back, src, warnings) = open(&stripped);
        assert!(warnings.is_empty(), "{target:?}: {warnings:?}");
        assert_eq!(curve_sizes(&back), [7, 15], "{target:?}");
        // The file still saves, and reopens the same.
        let saved = save(&back, target_of(&stripped), env(), Some(&src)).unwrap();
        let (again, _, w) = open(&saved.export.bytes);
        assert!(w.is_empty(), "{target:?}: {w:?}");
        assert_eq!(curve_sizes(&again), [7, 15], "{target:?}");
    }
}

#[test]
fn a_number_shared_by_chains_of_different_circles_is_ignored() {
    // Two circles, each with two gaps: four chains, numbered per circle.
    let doc = circles(&[1.0, 2.0], &[5, 21]);
    for target in TARGETS {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let (back, _, _) = open(&bytes);
        assert_eq!(curve_sizes(&back), [22, 22], "{target:?}: as written");
        // SketchUp saved the file again with every chain numbered alike.
        let merged = edit_keys(&bytes, |_| Some(1));
        let (back, _, warnings) = open(&merged);
        assert!(warnings.is_empty(), "{target:?}: {warnings:?}");
        assert_eq!(curve_sizes(&back), [7, 7, 15, 15], "{target:?}");
    }
}

#[test]
fn an_unchanged_save_back_keeps_the_record_and_the_curve() {
    let doc = circles(&[1.0], &[5, 21]);
    for target in TARGETS {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        let (opened, src, _) = open(&bytes);
        assert_eq!(curve_sizes(&opened), [22], "{target:?}");
        let saved = save(&opened, target_of(&bytes), env(), Some(&src)).unwrap();
        let (keys, arcs) = keys_of(&saved.export.bytes);
        assert_eq!(arcs, 2, "{target:?}");
        assert!(
            keys[0].is_some() && keys[0] == keys[1],
            "{target:?}: {keys:?}"
        );
        let (again, _, w) = open(&saved.export.bytes);
        assert!(w.is_empty(), "{target:?}: {w:?}");
        assert_eq!(curve_sizes(&again), [22], "{target:?}");
    }
}
