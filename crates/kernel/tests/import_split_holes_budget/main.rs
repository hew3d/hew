//! Oracle specs (EC-r3 R1, R3) for splitting warped imported faces that
//! have holes.
//!
//! R1: `clip_with_holes` runs `triangulate_face` on the bridged ring
//! before any budget charge, and that is quadratic, so one holed face
//! with a huge outer ring is slow (review: 20k corners 0.72 s, 80k 11.4 s)
//! and the work is not bounded by the per-mesh budget. A budget-charged or
//! near-linear path finishes an 80k-corner ring well inside 2 s.
//!
//! R3: faces with two and three holes need bridging; whatever split is
//! chosen must be a manifold shell that avoids chords other faces hold,
//! or the mesh is skipped naming the non-manifold edge; and the result
//! must be deterministic.
//!
//! Every import runs in a child thread under a wall-clock guard.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};

fn scene(m: MeshRecipe) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(m)],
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
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    holes: Vec<Vec<Vec<usize>>>,
) -> MeshRecipe {
    let n = faces.len();
    MeshRecipe {
        name: "holed".to_string(),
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

#[derive(Debug, PartialEq)]
struct Outcome {
    skipped: Vec<String>,
    objects: usize,
    faces_split: usize,
    vertices: Vec<Point3>,
    max_faces_per_edge: usize,
    /// Soft (split diagonal) edges as sorted position pairs, sorted.
    soft: Vec<(Point3, Point3)>,
}

fn pkey(p: &Point3) -> (u64, u64, u64) {
    (p.x.to_bits(), p.y.to_bits(), p.z.to_bits())
}

fn ingest_guarded(m: MeshRecipe, limit: Duration) -> Result<(Outcome, Duration), Duration> {
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    std::thread::spawn(move || {
        let t = Instant::now();
        let mut doc = Document::new();
        let (r, _) = doc.ingest(scene(m), vec![]).unwrap();
        let mut o = Outcome {
            skipped: r
                .skipped
                .iter()
                .map(|s| format!("{}: {}", s.name, s.reason))
                .collect(),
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
                    && let Some((a, b)) = obj.edge_endpoints(eid)
                {
                    o.soft
                        .push(if pkey(&a) <= pkey(&b) { (a, b) } else { (b, a) });
                }
            }
        }
        o.soft.sort_by_key(|(a, b)| (pkey(a), pkey(b)));
        let _ = tx.send((o, t.elapsed()));
    });
    let scale: u32 = std::env::var("HEW_BUDGET_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    rx.recv_timeout(limit * scale).map_err(|_| start.elapsed())
}

// ---------------------------------------------------------------- R1

/// Outer ring: `n` points on a radius-10 circle, CCW from +z, saddle warp
/// `0.01 cos(2 theta)` (past the planarity gate). Hole: a clockwise
/// square of half-size 1 at the center (z = 0).
fn big_holed_face(n: usize) -> MeshRecipe {
    let mut pos: Vec<Point3> = (0..n)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            Point3::new(
                10.0 * kernel::trig::cos(t),
                10.0 * kernel::trig::sin(t),
                0.01 * kernel::trig::cos(2.0 * t),
            )
        })
        .collect();
    pos.extend([
        Point3::new(-1.0, -1.0, 0.0),
        Point3::new(-1.0, 1.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(1.0, -1.0, 0.0),
    ]);
    recipe(
        pos,
        vec![(0..n).collect()],
        vec![vec![(n..n + 4).collect()]],
    )
}

fn assert_sound_holed(o: &Outcome, input: &[Point3]) {
    if o.skipped.is_empty() {
        assert_eq!(o.objects, 1);
        assert!(o.faces_split >= 1, "built unsplit?");
        assert!(o.max_faces_per_edge <= 2, "non-manifold shell");
        assert_eq!(o.vertices.len(), input.len(), "point added or lost");
        for v in &o.vertices {
            assert!(input.contains(v), "point moved or invented: {v:?}");
        }
    } else {
        assert_eq!(o.skipped.len(), 1);
        let reason = o.skipped[0].split(": ").nth(1).unwrap_or("");
        assert!(!reason.is_empty(), "skip must carry a reason");
        assert_eq!(o.objects, 0);
    }
}

fn r1(n: usize, bound: Duration) {
    let m = big_holed_face(n);
    let input = m.positions.clone();
    match ingest_guarded(m, bound) {
        Err(e) => panic!("{n}-corner holed warped face: no result after {e:?} (bound {bound:?})"),
        Ok((o, t)) => {
            eprintln!("R1 {n} corners: {t:?} skipped={:?}", o.skipped);
            assert!(
                t <= bound,
                "{n}-corner holed warped face took {t:?}, bound {bound:?}"
            );
            assert_sound_holed(&o, &input);
        }
    }
}

#[test]
fn r1_control_300_corner_holed_face() {
    r1(300, Duration::from_secs(10));
}

#[test]
fn r1_40000_corner_holed_face_finishes_in_1s() {
    // Review: ~3 s today.
    r1(40_000, Duration::from_secs(1));
}

#[test]
fn r1_80000_corner_holed_face_finishes_in_2s() {
    // Review: 11.4 s today.
    r1(80_000, Duration::from_secs(2));
}

// ---------------------------------------------------------------- R3

/// Outer square +-3 (points 0..4, CCW, corner 0 lifted 6 mm) and `holes`
/// clockwise squares of half-size 0.4 (4 points each, from index 4).
/// Hole centers: (-1.5,-1), (1.5,-1), (0,1.5). Optional held chords get
/// two private triangles each, one per direction.
fn multi(holes: usize, held: &[(usize, usize)]) -> MeshRecipe {
    let mut pos = vec![
        Point3::new(-3.0, -3.0, 0.006),
        Point3::new(3.0, -3.0, 0.0),
        Point3::new(3.0, 3.0, 0.0),
        Point3::new(-3.0, 3.0, 0.0),
    ];
    let centers = [(-1.5, -1.0), (1.5, -1.0), (0.0, 1.5)];
    let mut hole_rings = Vec::new();
    for &(cx, cy) in centers.iter().take(holes) {
        let b = pos.len();
        for (dx, dy) in [(-0.4, -0.4), (-0.4, 0.4), (0.4, 0.4), (0.4, -0.4)] {
            pos.push(Point3::new(cx + dx, cy + dy, 0.0));
        }
        hole_rings.push((b..b + 4).collect::<Vec<usize>>());
    }
    let mut faces: Vec<Vec<usize>> = vec![vec![0, 1, 2, 3]];
    let mut fh: Vec<Vec<Vec<usize>>> = vec![hole_rings];
    for &(a, b) in held {
        let x = pos.len();
        pos.push(Point3::new(0.0, 0.0, 3.0 + x as f64 * 0.1));
        let y = pos.len();
        pos.push(Point3::new(0.0, 0.0, -3.0 - y as f64 * 0.1));
        faces.push(vec![a, b, x]);
        faces.push(vec![b, a, y]);
        fh.push(Vec::new());
        fh.push(Vec::new());
    }
    recipe(pos, faces, fh)
}

fn run(m: MeshRecipe) -> Outcome {
    ingest_guarded(m, Duration::from_secs(10))
        .unwrap_or_else(|e| panic!("multi-hole import did not finish in {e:?}"))
        .0
}

fn chords(m: &MeshRecipe, o: &Outcome) -> Vec<(usize, usize)> {
    let idx = |p: &Point3| m.positions.iter().position(|q| q == p).expect("chord end");
    let mut v: Vec<_> = o
        .soft
        .iter()
        .map(|(a, b)| {
            let (a, b) = (idx(a), idx(b));
            (a.min(b), a.max(b))
        })
        .collect();
    v.sort();
    v
}

fn assert_manifold_or_named_skip(o: &Outcome) {
    if o.skipped.is_empty() {
        assert!(o.max_faces_per_edge <= 2, "non-manifold object in document");
    } else {
        assert!(
            o.skipped[0].contains("traversed by more than one face"),
            "skip reason does not name the non-manifold edge: {}",
            o.skipped[0]
        );
        assert_eq!(o.objects, 0);
    }
}

fn control(holes: usize) {
    let o = run(multi(holes, &[]));
    assert!(
        o.skipped.is_empty(),
        "{holes} holes skipped: {:?}",
        o.skipped
    );
    assert_eq!(o.objects, 1);
    assert_eq!(o.faces_split, 1);
    assert!(o.max_faces_per_edge <= 2);
}

#[test]
fn r3_control_two_hole_face_splits() {
    control(2);
}

#[test]
fn r3_control_three_hole_face_splits() {
    control(3);
}

/// Hold, one at a time, each chord the unconstrained split uses. A forced
/// chord may legitimately skip; whenever the mesh builds it must be
/// manifold and must not use the held chord. At least one of the control
/// chords is avoidable in each layout, so not every hold may skip.
fn hold_each_control_chord(holes: usize) {
    let m0 = multi(holes, &[]);
    let c0 = chords(&m0, &run(multi(holes, &[])));
    assert!(!c0.is_empty(), "control produced no chord");
    let mut built = 0;
    for &h in &c0 {
        let m = multi(holes, &[h]);
        let o = run(multi(holes, &[h]));
        assert_manifold_or_named_skip(&o);
        if o.skipped.is_empty() {
            built += 1;
            assert!(!chords(&m, &o).contains(&h), "held {h:?} reused");
        }
        eprintln!(
            "R3 {holes} holes hold {h:?}: built={}",
            o.skipped.is_empty()
        );
    }
    assert!(built >= 1, "every single hold skipped: {c0:?}");
}

#[test]
fn r3_two_holes_each_single_held_chord() {
    hold_each_control_chord(2);
}

#[test]
fn r3_three_holes_each_single_held_chord() {
    hold_each_control_chord(3);
}

/// Hold the hole-to-hole bridging chords the control uses (the ones that
/// join two different holes or a hole to the outer ring through the
/// middle) plus every outer-corner-to-first-hole chord but one.
fn crowded(holes: usize) {
    let mut held = Vec::new();
    for a in 0..4 {
        for b in 4..8 {
            held.push((a, b));
        }
    }
    held.retain(|&c| c != (0, 4) && c != (1, 7));
    let m = multi(holes, &held);
    let o = run(multi(holes, &held));
    assert_manifold_or_named_skip(&o);
    if o.skipped.is_empty() {
        let c = chords(&m, &o);
        for h in &held {
            assert!(!c.contains(h), "held {h:?} reused");
        }
    }
}

#[test]
fn r3_two_holes_crowded_is_manifold_or_named_skip() {
    crowded(2);
}

#[test]
fn r3_three_holes_crowded_is_manifold_or_named_skip() {
    crowded(3);
}

#[test]
fn r3_results_are_deterministic() {
    for holes in [2, 3] {
        for held in [vec![], vec![(0, 8)], vec![(1, 8), (2, 12)]] {
            if holes == 2 && held.iter().any(|&(_, b)| b >= 12) {
                continue;
            }
            let a = run(multi(holes, &held));
            let b = run(multi(holes, &held));
            assert_eq!(a, b, "holes {holes} held {held:?}: runs differ");
        }
    }
}
