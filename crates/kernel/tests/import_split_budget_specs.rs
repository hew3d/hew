//! Work-bound specs for splitting warped imported faces. The greedy
//! ear-clip fallback is cubic in the ring size and has no ring cap, so a
//! hostile or generated warped n-gon (or a mesh with thousands of warped
//! faces) must not hang `Document::ingest`.
//!
//! Every import runs in a child thread under a wall-clock guard, so a
//! hang shows up as a failed assertion rather than a stuck test run.
//!
//! Time bounds: a linear or n log n split of a 20,000-point ring takes
//! milliseconds at the tests' opt-level 2; even a quadratic one is about a
//! second. 5 s leaves 10x headroom over a quadratic strategy and is
//! hopelessly short for the cubic one (measured: 4,096 points ~45 s).
//! The 2,000 x 64-point mesh needs a total work budget: a linear pass
//! takes well under 0.5 s; 5 s is 10x that.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use kernel::{Document, ImportNode, ImportReport, ImportScene, MeshRecipe, Point3};

fn scene(meshes: Vec<MeshRecipe>) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: vec![],
        roots: meshes.into_iter().map(ImportNode::Mesh).collect(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

fn recipe(
    name: &str,
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    holes: Vec<Vec<Vec<usize>>>,
) -> MeshRecipe {
    let n = faces.len();
    MeshRecipe {
        name: name.to_string(),
        positions,
        faces,
        face_materials: vec![kernel::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: holes,
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// What the child thread sends back (the report and document are not
/// `Send`-friendly to assume, so reduce them to plain data).
struct Outcome {
    skipped: Vec<String>,
    objects: usize,
    faces_split: usize,
    /// Positions of the built object's vertices (first object only).
    vertices: Vec<Point3>,
    /// Max number of faces sharing any one undirected edge.
    max_faces_per_edge: usize,
    /// Positions of the soft (split diagonal) edges' ends.
    soft: Vec<(Point3, Point3)>,
}

fn summarize(r: &ImportReport, doc: &Document) -> Outcome {
    let skipped = r
        .skipped
        .iter()
        .map(|s| format!("{}: {}", s.name, s.reason))
        .collect();
    let mut o = Outcome {
        skipped,
        objects: r.objects_created,
        faces_split: r.faces_split,
        vertices: Vec::new(),
        max_faces_per_edge: 0,
        soft: Vec::new(),
    };
    for id in doc.visible_object_ids() {
        let obj = doc.object(id).unwrap();
        if o.vertices.is_empty() {
            o.vertices = obj.vertices().iter().map(|(_, v)| v.position).collect();
        }
        for (eid, e) in obj.edges().iter() {
            let n = 1 + usize::from(e.twin_half_edge.is_some());
            o.max_faces_per_edge = o.max_faces_per_edge.max(n);
            if e.soft
                && let Some(ends) = obj.edge_endpoints(eid)
            {
                o.soft.push(ends);
            }
        }
    }
    o
}

/// Ingests `make()` in a child thread; `Err(elapsed)` if it has not
/// finished within `limit`. (A runaway child keeps running until the test
/// process exits.)
fn ingest_guarded(
    make: impl FnOnce() -> Vec<MeshRecipe> + Send + 'static,
    limit: Duration,
) -> Result<(Outcome, Duration), Duration> {
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    std::thread::spawn(move || {
        let meshes = make();
        let t = Instant::now();
        let mut doc = Document::new();
        let (r, _) = doc.ingest(scene(meshes), vec![]).unwrap();
        let _ = tx.send((summarize(&r, &doc), t.elapsed()));
    });
    // HEW_BUDGET_SCALE=<n> stretches every guard (to measure how long a
    // red test really takes); the specs are written for the default 1.
    let scale: u32 = std::env::var("HEW_BUDGET_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    match rx.recv_timeout(limit * scale) {
        Ok(v) => Ok(v),
        Err(_) => Err(start.elapsed()),
    }
}

/// `n` points on a circle of `radius` at `(cx, cy)`, CCW seen from +z,
/// with a saddle warp `amp * cos(2 theta)` in z (not a tilt, so no plane
/// fits it within the 1 mm gate when `amp` is a few mm).
fn warped_ring(n: usize, radius: f64, cx: f64, cy: f64, amp: f64) -> Vec<Point3> {
    (0..n)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            Point3::new(
                cx + radius * kernel::trig::cos(t),
                cy + radius * kernel::trig::sin(t),
                amp * kernel::trig::cos(2.0 * t),
            )
        })
        .collect()
}

fn single_ring(n: usize) -> MeshRecipe {
    recipe(
        "ring",
        warped_ring(n, 10.0, 0.0, 0.0, 0.01),
        vec![(0..n).collect()],
        vec![Vec::new()],
    )
}

/// Never hangs, and what it returns is sound: either split (no point
/// moved or added) or skipped with a named reason.
fn assert_sound_single(o: &Outcome, input: &[Point3]) {
    if o.skipped.is_empty() {
        assert_eq!(o.objects, 1);
        assert!(o.faces_split >= 1, "built unsplit?");
        assert_eq!(o.vertices.len(), input.len(), "no point added");
        for v in &o.vertices {
            assert!(input.contains(v), "point moved or invented: {v:?}");
        }
    } else {
        assert_eq!(o.skipped.len(), 1);
        assert!(
            !o.skipped[0].split(": ").nth(1).unwrap_or("").is_empty(),
            "skip must carry a reason"
        );
        assert_eq!(o.objects, 0);
    }
}

#[test]
fn control_300_point_warped_ring_splits() {
    let input = single_ring(300).positions;
    let (o, t) = ingest_guarded(|| vec![single_ring(300)], Duration::from_secs(60))
        .unwrap_or_else(|e| panic!("300-point ring did not finish in {e:?}"));
    eprintln!("control 300 pts: {t:?}");
    assert!(o.skipped.is_empty(), "skipped: {:?}", o.skipped);
    assert_eq!(o.objects, 1);
    assert_eq!(o.faces_split, 1);
    assert_sound_single(&o, &input);
}

#[test]
fn m1_5000_point_warped_ring_finishes_in_2s() {
    let input = single_ring(5000).positions;
    match ingest_guarded(|| vec![single_ring(5000)], Duration::from_secs(2)) {
        Err(e) => panic!("5,000-point warped ring: no result after {e:?} (bound 2 s): hang"),
        Ok((o, t)) => {
            eprintln!("5000 pts: {t:?}");
            assert_sound_single(&o, &input);
        }
    }
}

#[test]
fn m1_20000_point_warped_ring_finishes_in_5s() {
    let input = single_ring(20_000).positions;
    match ingest_guarded(|| vec![single_ring(20_000)], Duration::from_secs(5)) {
        Err(e) => panic!("20,000-point warped ring: no result after {e:?} (bound 5 s): hang"),
        Ok((o, t)) => {
            eprintln!("20000 pts: {t:?}");
            assert_sound_single(&o, &input);
        }
    }
}

#[test]
fn m6_two_thousand_64_point_warped_faces_finish_in_5s() {
    const FACES: usize = 2000;
    const N: usize = 64;
    let make = || {
        let mut pos = Vec::new();
        let mut faces = Vec::new();
        for f in 0..FACES {
            let (cx, cy) = ((f % 50) as f64 * 3.0, (f / 50) as f64 * 3.0);
            let base = pos.len();
            pos.extend(warped_ring(N, 1.0, cx, cy, 0.005));
            faces.push((base..base + N).collect::<Vec<_>>());
        }
        let holes = vec![Vec::new(); FACES];
        vec![recipe("many", pos, faces, holes)]
    };
    let input = make()[0].positions.clone();
    match ingest_guarded(make, Duration::from_secs(5)) {
        Err(e) => panic!("{FACES} warped 64-gons: no result after {e:?} (bound 5 s)"),
        Ok((o, t)) => {
            eprintln!(
                "2000 x 64 pts: {t:?} split={} skipped={:?}",
                o.faces_split, o.skipped
            );
            // Bounded work may split all faces or skip the mesh with a
            // reason; it may not build a mesh with moved or added points.
            if o.skipped.is_empty() {
                assert_eq!(o.objects, 1);
                assert_eq!(o.vertices.len(), input.len());
            } else {
                assert!(!o.skipped[0].is_empty());
            }
        }
    }
}

// ---- M2: a warped face with a hole whose split would reuse an edge ----

/// Square annulus: outer square at +-1, hole square at +-0.5 (wound the
/// opposite way), outer corner 0 lifted 6 mm so the face is past the
/// gate. Points 0..4 outer, 4..8 hole.
fn annulus_points() -> Vec<Point3> {
    let mut p = vec![
        Point3::new(-1.0, -1.0, 0.006),
        Point3::new(1.0, -1.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(-1.0, 1.0, 0.0),
    ];
    // CW hole.
    p.extend([
        Point3::new(-0.5, -0.5, 0.0),
        Point3::new(-0.5, 0.5, 0.0),
        Point3::new(0.5, 0.5, 0.0),
        Point3::new(0.5, -0.5, 0.0),
    ]);
    p
}

/// The annulus plus, for each chord `(a, b)` in `held`, two extra
/// triangles that already use that edge in both directions (so a third
/// use is non-manifold).
fn annulus_with_held(held: &[(usize, usize)]) -> MeshRecipe {
    let mut pos = annulus_points();
    let mut faces: Vec<Vec<usize>> = vec![vec![0, 1, 2, 3]];
    let mut holes: Vec<Vec<Vec<usize>>> = vec![vec![vec![4, 5, 6, 7]]];
    for &(a, b) in held {
        let x = pos.len();
        pos.push(Point3::new(0.0, 0.0, 3.0 + x as f64 * 0.1));
        let y = pos.len();
        pos.push(Point3::new(0.0, 0.0, -3.0 - y as f64 * 0.1));
        faces.push(vec![a, b, x]);
        faces.push(vec![b, a, y]);
        holes.push(Vec::new());
        holes.push(Vec::new());
    }
    recipe("annulus", pos, faces, holes)
}

fn run(m: MeshRecipe) -> Outcome {
    ingest_guarded(move || vec![m], Duration::from_secs(10))
        .unwrap_or_else(|e| panic!("annulus import did not finish in {e:?}"))
        .0
}

/// A skip must name the manifold problem; a build must be 2-manifold.
fn assert_not_a_bad_shell(o: &Outcome) {
    if o.skipped.is_empty() {
        assert!(
            o.max_faces_per_edge <= 2,
            "non-manifold object in the document"
        );
    } else {
        assert!(
            o.skipped[0].contains("traversed by more than one face"),
            "skip reason does not name the non-manifold edge: {}",
            o.skipped[0]
        );
        assert_eq!(o.objects, 0);
    }
}

#[test]
fn m2_control_annulus_splits_with_no_held_chords() {
    let o = run(annulus_with_held(&[]));
    assert!(o.skipped.is_empty(), "skipped: {:?}", o.skipped);
    assert_eq!(o.objects, 1);
    assert_eq!(o.faces_split, 1);
    assert!(o.max_faces_per_edge <= 2);
}

#[test]
fn m2_every_chord_held_is_skipped_or_manifold_never_a_bad_shell() {
    // All sixteen outer-to-hole chords held by other faces: any split
    // must reuse one.
    let mut held = Vec::new();
    for a in 0..4 {
        for b in 4..8 {
            held.push((a, b));
        }
    }
    assert_not_a_bad_shell(&run(annulus_with_held(&held)));
}

/// Oracle correction: the first version held the first soft chord, 0-4,
/// which every triangulation of this annulus uses (as it does 1-7, 2-6 and
/// 3-5), so no split could avoid it. Hold the first chord the split picks
/// that is avoidable instead.
#[test]
fn m2_one_held_chord_has_a_split_that_avoids_it() {
    const FORCED: [(usize, usize); 4] = [(0, 4), (1, 7), (2, 6), (3, 5)];
    let first = run(annulus_with_held(&[]));
    assert!(!first.soft.is_empty(), "control produced no soft diagonal");
    let pts = annulus_points();
    let idx = |p: Point3| pts.iter().position(|q| *q == p).expect("chord end");
    let (a, b) = first
        .soft
        .iter()
        .map(|&(a, b)| (idx(a), idx(b)))
        .map(|(a, b)| (a.min(b), a.max(b)))
        .find(|c| !FORCED.contains(c))
        .expect("the split uses an avoidable chord");
    assert!(
        a < 4 && b >= 4,
        "expected an outer-to-hole chord, got {a}-{b}"
    );
    let o = run(annulus_with_held(&[(a, b)]));
    assert!(
        o.skipped.is_empty(),
        "a split avoiding held chord {a}-{b} exists but the mesh was skipped: {:?}",
        o.skipped
    );
    assert_eq!(o.objects, 1);
    assert!(o.max_faces_per_edge <= 2);
}
