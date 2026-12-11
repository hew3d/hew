//! A crafted `.hew` file must be refused with a typed error, in bounded time
//! and memory: never a panic, a hang or an allocation the file's size does
//! not justify. Each case is a small file built here.
//!
//! A test binary of its own (see `crates/kernel/Cargo.toml`): the timing
//! cases run the decoder on a worker thread and give up on it after a
//! deadline, and a worker left spinning must not slow every kernel spec.

// The long-hole case lays its rings out with `f64::sin`/`cos`: a test
// input, read the same on every platform it runs on, never a document
// value compared across platforms.
#![allow(clippy::disallowed_methods)]

use std::io::{Cursor, Read, Write};
use std::sync::mpsc;
use std::time::Duration;

use kernel::{Document, Object, Plane, Point3};

// ----------------------------------------------------------------- helpers

/// Runs `f` on a worker thread and returns its result, failing the test
/// when it panics or does not finish within `secs` seconds. A worker that
/// misses the deadline is abandoned (it dies with the test process).
fn within<T: Send + 'static>(secs: u64, what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(v) => v,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("{what}: still running after {secs} s (unbounded decode cost)")
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            panic!("{what}: the decoder panicked instead of returning an error")
        }
    }
}

fn put_u32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn put_point(b: &mut Vec<u8>, p: [f64; 3]) {
    for c in p {
        b.extend_from_slice(&c.to_le_bytes());
    }
}

/// A geometry buffer header: magic, `version`, open surface, no base
/// material, and (v3+) the native, not imported, flag.
fn header(version: u32) -> Vec<u8> {
    let mut b = b"HEWG".to_vec();
    put_u32(&mut b, version);
    b.push(0); // open surface
    put_u32(&mut b, u32::MAX); // no base material
    if version >= 3 {
        b.push(0); // not imported
    }
    b
}

/// One face of a version-6 buffer: no material, no UV frame, no surface,
/// `outer`, no holes, the given soft flags (empty: none), no edge curves.
fn v6_face(b: &mut Vec<u8>, outer: &[u32], soft: &[bool]) {
    put_u32(b, u32::MAX); // no face material
    b.push(0); // no UV frame (v2)
    b.push(0); // no surface (v4)
    put_u32(b, outer.len() as u32);
    for &i in outer {
        put_u32(b, i);
    }
    put_u32(b, 0); // no holes
    if soft.is_empty() {
        b.push(0); // no soft edges (v6)
    } else {
        b.push(1);
        for &s in soft {
            b.push(u8::from(s));
        }
    }
    b.push(0); // no edge curves (v5)
}

/// One face of a version-1 buffer: no material, `outer`, then `holes`.
fn v1_face(b: &mut Vec<u8>, outer: &[u32], holes: &[Vec<u32>]) {
    put_u32(b, u32::MAX);
    put_u32(b, outer.len() as u32);
    for &i in outer {
        put_u32(b, i);
    }
    put_u32(b, holes.len() as u32);
    for h in holes {
        put_u32(b, h.len() as u32);
        for &i in h {
            put_u32(b, i);
        }
    }
}

const SQUARE: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [1.0, 1.0, 0.0],
];

/// Rewrites `manifest.json` of the container `bytes` with `edit`, keeping
/// every other entry.
fn with_manifest(bytes: &[u8], edit: impl Fn(&mut serde_json::Value)) -> Vec<u8> {
    let mut zin = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..zin.len() {
        let mut e = zin.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        let mut data = Vec::new();
        e.read_to_end(&mut data).unwrap();
        if name == "manifest.json" {
            let mut v: serde_json::Value = serde_json::from_slice(&data).unwrap();
            edit(&mut v);
            data = serde_json::to_vec(&v).unwrap();
        }
        out.start_file(name, opts).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

// ------------------------------------- 1: repeated directed edge, panic

/// Two faces both run the directed edge 0 -> 1. The rebuild keeps only
/// the second face's half-edge for it, so the first face's half-edge is
/// left without an edge, and the soft-flag pass then indexes it.
#[test]
fn a_directed_edge_used_by_two_faces_is_refused_not_a_panic() {
    let mut b = header(6);
    put_u32(&mut b, 4);
    for p in SQUARE {
        put_point(&mut b, p);
    }
    put_u32(&mut b, 2);
    v6_face(&mut b, &[0, 1, 2], &[true, false, false]);
    v6_face(&mut b, &[0, 1, 3], &[]);
    let result = within(10, "shared directed edge (v6)", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(result.is_err(), "a directed edge two faces run is corrupt");
}

/// The same fault with no per-edge record to restore (version 1): only
/// the validator sees the half-edge left without an edge.
#[test]
fn a_directed_edge_used_by_two_faces_is_refused_in_a_v1_buffer() {
    let mut b = header(1);
    put_u32(&mut b, 4);
    for p in SQUARE {
        put_point(&mut b, p);
    }
    put_u32(&mut b, 2);
    v1_face(&mut b, &[0, 1, 2], &[]);
    v1_face(&mut b, &[0, 1, 3], &[]);
    let result = within(10, "shared directed edge (v1)", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(result.is_err(), "a directed edge two faces run is corrupt");
}

/// One face runs the directed edge 0 -> 1 twice (0, 1, 2, 0, 1, 3): the
/// loop is not simple and its first half-edge for 0 -> 1 is orphaned.
#[test]
fn a_loop_that_repeats_a_directed_edge_is_refused_not_a_panic() {
    let mut b = header(6);
    put_u32(&mut b, 4);
    for p in SQUARE {
        put_point(&mut b, p);
    }
    put_u32(&mut b, 1);
    v6_face(
        &mut b,
        &[0, 1, 2, 0, 1, 3],
        &[true, false, false, false, false, false],
    );
    let result = within(10, "repeated directed edge in one loop", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(
        result.is_err(),
        "a loop that repeats a directed edge is corrupt"
    );
}

/// A loop with an edge from a vertex to itself (0, 0, 1, 2): the
/// self-directed edge pairs with itself as its own twin and is never
/// given an edge.
#[test]
fn a_self_directed_edge_is_refused_not_a_panic() {
    let mut b = header(6);
    put_u32(&mut b, 4);
    for p in SQUARE {
        put_point(&mut b, p);
    }
    put_u32(&mut b, 1);
    v6_face(&mut b, &[0, 0, 1, 2], &[true, false, false, false]);
    let result = within(10, "self-directed edge", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(
        result.is_err(),
        "an edge from a vertex to itself is corrupt"
    );
}

// ------------------------- 2: canonical rotation of a degenerate ring

/// An outer loop of many references to one vertex. It spans no plane and
/// must be refused, but finding its canonical start first compares every
/// rotation with every other, quadratic in the loop's length. 400 KB of
/// indices must not take more than a moment.
#[test]
fn a_long_ring_of_one_repeated_vertex_is_refused_promptly() {
    const N: usize = 100_000;
    let mut b = header(1);
    put_u32(&mut b, 3);
    for p in &SQUARE[..3] {
        put_point(&mut b, *p);
    }
    put_u32(&mut b, 1);
    v1_face(&mut b, &vec![0; N], &[]);
    let result = within(5, "repeated-vertex ring", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(result.is_err(), "a ring of one point spans no plane");
}

/// A periodic ring (A, B, A, B, ...) costs the same comparisons.
#[test]
fn a_long_periodic_ring_is_refused_promptly() {
    const N: usize = 100_000;
    let mut b = header(1);
    put_u32(&mut b, 3);
    for p in &SQUARE[..3] {
        put_point(&mut b, *p);
    }
    put_u32(&mut b, 1);
    let ring: Vec<u32> = (0..N as u32).map(|i| i % 2).collect();
    v1_face(&mut b, &ring, &[]);
    let result = within(5, "periodic ring", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(
        result.is_err(),
        "a ring back and forth on one segment spans no plane"
    );
}

// ------------------------------------- 5: a face with long hole loops

/// A face whose outer ring and one hole each have `N` vertices: a valid
/// face, but the validator tests every hole edge against every outer edge.
#[test]
fn a_face_with_a_long_hole_validates_promptly() {
    const N: usize = 100_000;
    let mut b = header(1);
    put_u32(&mut b, (2 * N) as u32);
    for r in [10.0_f64, 5.0] {
        for i in 0..N {
            let t = std::f64::consts::TAU * i as f64 / N as f64;
            put_point(&mut b, [r * t.cos(), r * t.sin(), 0.0]);
        }
    }
    put_u32(&mut b, 1);
    let outer: Vec<u32> = (0..N as u32).collect();
    let hole: Vec<u32> = (N as u32..2 * N as u32).rev().collect();
    v1_face(&mut b, &outer, &[hole]);
    let result = within(10, "long hole", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    });
    assert!(result.is_ok(), "the face is valid: {result:?}");
}

/// A face whose outer edge is too long for its squared length to be a
/// finite number, with a hole: the hole checks fall back to the direct
/// scan instead of sampling the edge without end.
#[test]
fn a_face_with_an_overflowing_edge_length_is_checked_promptly() {
    let mut b = header(1);
    put_u32(&mut b, 7);
    for p in [
        [0.0, 0.0, 0.0],
        [1.4e154, 0.0, 0.0],
        [1.4e154, 0.1, 0.0],
        [0.0, 0.1, 0.0],
        [1.0, 0.02, 0.0],
        [2.0, 0.05, 0.0],
        [1.0, 0.08, 0.0],
    ] {
        put_point(&mut b, p);
    }
    put_u32(&mut b, 1);
    v1_face(&mut b, &[0, 1, 2, 3], &[vec![4, 6, 5]]);
    within(10, "overflowing edge length", move || {
        Object::decode(&b, &|_| None).map(|_| ())
    })
    .ok();
}

// ------------------------- the definition-graph cycle check on load

fn unit_box(doc: &mut Document, x0: f64) -> kernel::ObjectId {
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(plane);
    let c = [
        Point3::new(x0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 1.0, 0.0),
        Point3::new(x0, 1.0, 0.0),
    ];
    {
        let sk = doc.sketch_mut(s).unwrap();
        for k in 0..4 {
            sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
        }
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap().0
}

/// Three definitions, each with one world placement (instance `i` places
/// definition `i`), rewritten so definition 1 holds `m` placements of
/// definition 0 and definition 0 holds `m` placements of definition 2.
/// `cycle`, when given, also places that definition inside definition 2,
/// last: definition 2 closes a cycle on itself, and definition 1 one
/// through every nested placement.
fn wide_nesting(m: usize, cycle: Option<usize>) -> Vec<u8> {
    let mut doc = Document::new();
    for k in 0..3 {
        let o = unit_box(&mut doc, 3.0 * k as f64);
        doc.make_component(&[kernel::NodeId::Object(o)]).unwrap();
    }
    with_manifest(&doc.save(), |v| {
        let instances = v["instances"].as_array().unwrap().clone();
        assert_eq!(instances.len(), 3);
        let add = |v: &mut serde_json::Value, template: usize, owner: usize| {
            let id = v["instances"].as_array().unwrap().len();
            let mut inst = instances[template].clone();
            inst["owner"] = serde_json::json!(owner);
            inst["sid"] = serde_json::json!(1_000_000 + id);
            v["instances"].as_array_mut().unwrap().push(inst);
            v["components"][owner]["members"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"kind": "instance", "id": id}));
        };
        for _ in 0..m {
            add(v, 0, 1);
        }
        for _ in 0..m {
            add(v, 2, 0);
        }
        if let Some(def) = cycle {
            add(v, def, 2);
        }
    })
}

/// Each definition-owned placement once walked the whole graph below its
/// definition to look for a cycle, so a definition holding many
/// placements of a definition that itself holds many cost their product
/// before any size limit was consulted. The file must be refused (it
/// expands far past the placement limit) in a moment.
#[test]
fn a_wide_nesting_of_definitions_is_refused_promptly() {
    let bytes = wide_nesting(20_000, None);
    let result = within(10, "wide nesting", move || {
        Document::load(&bytes).map(|_| ())
    });
    let err = result.expect_err("the nesting expands past the placement limit");
    assert!(
        err.to_string().contains("placements"),
        "refused by the placement limit, not as a cycle: {err}"
    );
}

/// The same nesting with a cycle only its last placement closes is
/// refused as a cycle, naming that placement, in a moment: every
/// placement before it is checked first.
#[test]
fn a_cycle_behind_a_wide_nesting_is_refused_promptly() {
    const M: usize = 20_000;
    let bytes = wide_nesting(M, Some(2));
    let result = within(10, "cycle behind wide nesting", move || {
        Document::load(&bytes).map(|_| ())
    });
    let err = result.expect_err("the definitions form a cycle");
    let msg = err.to_string();
    let last = 3 + 2 * M;
    assert!(
        msg.contains(&format!(
            "instance dense id {last} creates a component cycle"
        )),
        "refused as a cycle at the last placement: {msg}"
    );
}

/// Small graphs keep the exact refusal: the first placement, in file
/// order, whose definition reaches its owner is the one named.
#[test]
fn the_first_placement_closing_a_cycle_is_named() {
    let bytes = wide_nesting(2, Some(1));
    let err = Document::load(&bytes).expect_err("cyclic");
    // Instances 0..3 are world placements, 3..5 sit in definition 1,
    // 5..7 in definition 0 and 7 in definition 2. Every nested one lies
    // on the cycle 1 -> 0 -> 2 -> 1, so the first, 3, is named.
    assert!(
        err.to_string()
            .contains("instance dense id 3 creates a component cycle"),
        "{err}"
    );
    let own = Document::load(&wide_nesting(2, Some(2))).expect_err("cyclic");
    assert!(
        own.to_string()
            .contains("instance dense id 7 creates a component cycle"),
        "{own}"
    );
    let fine = wide_nesting(2, None);
    Document::load(&fine).expect("a nesting without a cycle loads");
}
