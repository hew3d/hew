//! The `one_curve` number of a plain curve: written on the welded curves
//! and on the lone edges between them, ignored by a reader when absent
//! (an earlier file), and unchanged for a curve that is one chain.

use std::collections::BTreeMap;

use kernel::{Document, Plane, Point3, SketchCurveId, Vec3};
use skp_export::{Target, WriteEnv, export};
use skpwright::{Model, Owner, Value};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// A zig-zag curve of `segments` segments along x at height `y0`, with the
/// segment starting at `0.001 * erase` removed afterwards.
fn draw_zigzag(
    d: &mut Document,
    s: kernel::SketchId,
    y0: f64,
    z: f64,
    segments: usize,
    erase: Option<usize>,
) {
    d.begin_sketch_gesture(s).unwrap();
    let sk = d.sketch_mut(s).unwrap();
    let at = |i: usize| {
        Point3::new(
            0.001 * i as f64,
            y0 + if i.is_multiple_of(2) { 0.0 } else { 0.001 },
            z,
        )
    };
    sk.begin_curve();
    for i in 0..segments {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
    if let Some(k) = erase {
        let doomed: Vec<_> = sk
            .edges()
            .iter()
            .filter(|(_, e)| {
                let (p, q) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                (p.y.min(q.y) - y0).abs() < 1e-9 && (p.x.min(q.x) - 0.001 * k as f64).abs() < 1e-9
            })
            .map(|(id, _)| id)
            .collect();
        for e in doomed {
            sk.remove_edge(e).unwrap();
        }
    }
    d.end_sketch_gesture(s).unwrap();
}

fn sketch_on(d: &mut Document, z: f64) -> kernel::SketchId {
    d.add_sketch(
        Plane::from_point_normal(Point3::new(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    )
}

fn zigzag(segments: usize, erase: Option<usize>) -> Document {
    let mut d = Document::new();
    let s = sketch_on(&mut d, 0.0);
    draw_zigzag(&mut d, s, 0.0, 0.0, segments, erase);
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

fn reopen(bytes: &[u8]) -> Document {
    let out = skp_import::import(bytes).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    back
}

/// Every `one_curve` entry of the file's curves (`false`) and edges
/// (`true`), in file order.
fn entries(bytes: &[u8]) -> Vec<(bool, Value)> {
    Model::parse(bytes)
        .unwrap()
        .dictionaries
        .iter()
        .filter(|a| matches!(a.owner, Owner::Curve(..) | Owner::Edge(..)))
        .flat_map(|a| {
            let edge = matches!(a.owner, Owner::Edge(..));
            a.dictionaries
                .iter()
                .filter(|d| d.name == "hew")
                .flat_map(|d| d.entries.iter())
                .filter(|(k, _)| k == "one_curve")
                .map(move |(_, v)| (edge, v.clone()))
        })
        .collect()
}

fn numbers(bytes: &[u8]) -> usize {
    entries(bytes).len()
}

fn pair(sketch: i32, n: i32) -> Value {
    Value::Array(vec![Value::Array(vec![Value::Int(sketch), Value::Int(n)])])
}

/// Each sketch's curve sizes, sketches in no particular order.
fn sketch_sizes(doc: &Document) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for s in doc.sketch_ids() {
        let sk = doc.sketch(s).unwrap();
        let mut by: BTreeMap<SketchCurveId, usize> = BTreeMap::new();
        for (_, e) in sk.edges().iter() {
            if let Some(c) = e.curve {
                *by.entry(c).or_default() += 1;
            }
        }
        let mut v: Vec<usize> = by.into_values().collect();
        v.sort();
        out.push(v);
    }
    out.sort();
    out
}

fn r2017(doc: &Document) -> Vec<u8> {
    export(doc, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes
}

/// Rewrite the file after `f` edited its parsed model.
fn edit(bytes: &[u8], f: impl Fn(&mut Model)) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    f(&mut m);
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

fn strip(bytes: &[u8]) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    for a in &mut m.dictionaries {
        for d in a.dictionaries.iter_mut().filter(|d| d.name == "hew") {
            d.entries.retain(|(k, _)| k != "one_curve");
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
fn a_plain_curve_of_one_chain_writes_no_number() {
    let doc = zigzag(5, None);
    let bytes = export(&doc, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    assert_eq!(numbers(&bytes), 0);
    assert_eq!(curve_sizes(&reopen(&bytes)), [5]);
}

#[test]
fn a_split_plain_curve_writes_a_number_and_a_file_without_it_reads_as_before() {
    let doc = zigzag(6, Some(2));
    assert_eq!(curve_sizes(&doc), [5]);
    let bytes = export(&doc, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    // One number on each of the two welded curves, the same, and no lone edge.
    let e = entries(&bytes);
    assert_eq!(e.len(), 2, "{e:?}");
    assert!(e.iter().all(|(edge, _)| !edge), "{e:?}");
    assert_eq!(e[0].1, e[1].1);
    assert_eq!(curve_sizes(&reopen(&bytes)), [5]);
    let old = strip(&bytes);
    assert_eq!(numbers(&old), 0);
    assert_eq!(curve_sizes(&reopen(&old)), [2, 3]);
}

#[test]
fn a_curve_cut_into_lone_edges_comes_back_as_one_curve() {
    // Segments 0, 2 and 4 remain: three lone edges, no chain at all.
    let mut doc = zigzag(5, Some(1));
    {
        let s = doc.sketch_ids()[0];
        doc.begin_sketch_gesture(s).unwrap();
        let sk = doc.sketch_mut(s).unwrap();
        let doomed: Vec<_> = sk
            .edges()
            .iter()
            .filter(|(_, e)| {
                let x = sk.vertices()[e.from]
                    .position
                    .x
                    .min(sk.vertices()[e.to].position.x);
                (x - 0.003).abs() < 1e-9
            })
            .map(|(id, _)| id)
            .collect();
        for e in doomed {
            sk.remove_edge(e).unwrap();
        }
        doc.end_sketch_gesture(s).unwrap();
    }
    let before = curve_sizes(&doc);
    assert_eq!(before, [3]);
    let bytes = export(&doc, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    assert_eq!(curve_sizes(&reopen(&bytes)), before);
}

/// A lone edge carries `[[sketch, number]]`, the number its curve's welded
/// piece carries.
#[test]
fn a_lone_edge_carries_its_sketch_and_the_number_of_its_curve() {
    // Segment 0 is cut off from the chain of segments 2 to 4.
    let doc = zigzag(5, Some(1));
    assert_eq!(curve_sizes(&doc), [4]);
    let bytes = r2017(&doc);
    let e = entries(&bytes);
    assert_eq!(e.len(), 2, "{e:?}");
    let curve = e.iter().find(|(edge, _)| !edge).unwrap();
    let Value::Int(n) = curve.1 else {
        panic!("a curve's number is an int: {e:?}")
    };
    let lone = e.iter().find(|(edge, _)| *edge).unwrap();
    assert_eq!(lone.1, pair(0, n));
    assert_eq!(curve_sizes(&reopen(&bytes)), [4]);
}

/// The same with two sketches, which write `sketch` on each edge.
#[test]
fn two_sketches_number_their_own_curves_and_lone_edges() {
    let mut doc = Document::new();
    for z in [0.0, 0.5] {
        let s = sketch_on(&mut doc, z);
        draw_zigzag(&mut doc, s, 0.0, z, 5, Some(1));
    }
    assert_eq!(curve_sizes(&doc), [4, 4]);
    let bytes = r2017(&doc);
    let e = entries(&bytes);
    assert_eq!(e.len(), 4, "{e:?}");
    let lone: Vec<&Value> = e.iter().filter(|(edge, _)| *edge).map(|(_, v)| v).collect();
    let curves: Vec<&Value> = e.iter().filter(|(edge, _)| !edge).map(|(_, v)| v).collect();
    assert_eq!(lone.len(), 2);
    assert_eq!(curves.len(), 2);
    assert_ne!(curves[0], curves[1], "each curve has its own number");
    for (sketch, n) in curves.iter().enumerate() {
        let Value::Int(n) = n else {
            panic!("{curves:?}")
        };
        assert!(
            lone.iter().any(|v| **v == pair(sketch as i32, *n)),
            "{lone:?} for sketch {sketch} number {n}"
        );
    }
    assert_eq!(sketch_sizes(&reopen(&bytes)), [[4], [4]]);
}

/// Two sketches on one plane share the edges they draw alike, and a chain
/// is read under every sketch that owns one of its edges: a number from
/// another sketch's curve must not join a curve of this one.
fn shared_plane_sketches() -> Document {
    let mut doc = Document::new();
    // A: one split curve of five edges (segments 0, 1 and 3 to 5).
    let a = sketch_on(&mut doc, 0.0);
    draw_zigzag(&mut doc, a, 0.0, 0.0, 6, Some(2));
    // B: a curve over A's first two segments, and its own split curve.
    let b = sketch_on(&mut doc, 0.0);
    draw_zigzag(&mut doc, b, 0.0, 0.0, 2, None);
    draw_zigzag(&mut doc, b, 0.01, 0.0, 6, Some(2));
    doc
}

#[test]
fn curves_of_sketches_on_one_plane_stay_apart() {
    let doc = shared_plane_sketches();
    let before = sketch_sizes(&doc);
    assert_eq!(before, [vec![2, 5], vec![5]]);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let bytes = export(&doc, target, env()).unwrap().bytes;
        assert_eq!(sketch_sizes(&reopen(&bytes)), before, "{target:?}");
    }
}

#[test]
fn two_exports_of_one_document_are_byte_equal() {
    for doc in [shared_plane_sketches(), zigzag(5, Some(1))] {
        assert_eq!(r2017(&doc), r2017(&doc));
        let a = export(&doc, Target::ByContent, env()).unwrap().bytes;
        let b = export(&doc, Target::ByContent, env()).unwrap().bytes;
        assert_eq!(a, b);
    }
}

/// Pieces whose polygon claims differ (one holds a claim, the other none)
/// do not agree: the number is ignored and they read as separate curves.
#[test]
fn pieces_that_disagree_on_the_polygon_stay_separate() {
    let doc = zigzag(6, Some(2));
    let bytes = r2017(&doc);
    assert_eq!(curve_sizes(&reopen(&bytes)), [5]);
    let edited = edit(&bytes, |m| {
        let a = m
            .dictionaries
            .iter_mut()
            .find(|a| {
                matches!(a.owner, Owner::Curve(..))
                    && a.dictionaries
                        .iter()
                        .any(|d| d.name == "hew" && d.entries.iter().any(|(k, _)| k == "one_curve"))
            })
            .unwrap();
        let d = a.dictionaries.iter_mut().find(|d| d.name == "hew").unwrap();
        d.entries.push((
            "polygon".into(),
            Value::Array(
                [0.0005, 0.0, 0.0, 0.001]
                    .into_iter()
                    .map(Value::Double)
                    .collect(),
            ),
        ));
    });
    assert_eq!(curve_sizes(&reopen(&edited)), [2, 3]);
}

/// A number counts only in a file Hew wrote.
#[test]
fn a_file_not_written_by_hew_ignores_the_numbers() {
    for doc in [zigzag(6, Some(2)), zigzag(5, Some(1))] {
        let before = curve_sizes(&doc);
        let bytes = r2017(&doc);
        assert_eq!(curve_sizes(&reopen(&bytes)), before);
        assert!(numbers(&bytes) > 0);
        let foreign = edit(&bytes, |m| {
            m.dictionaries.retain(|a| a.owner != Owner::Model);
        });
        assert!(numbers(&foreign) > 0, "the numbers are still in the file");
        let after = curve_sizes(&reopen(&foreign));
        assert_ne!(after, before, "{after:?}");
    }
}
