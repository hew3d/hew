//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

// Test geometry only; no trigonometric result reaches a saved document.
#![allow(clippy::disallowed_methods)]

use std::sync::mpsc;
use std::time::{Duration, Instant};

use kernel::{Document, ImportNode, MeshRecipe};
use stl_import::parse::parse;
use stl_import::{StlScene, import};

type P = [f64; 3];
type Tri = [P; 3];

/// Millimetres, the usual STL unit.
const MM: f64 = 0.001;

/// Outward triangles of a closed box whose corners are `min` and `max`.
fn cuboid(min: P, max: P) -> Vec<Tri> {
    let v: Vec<P> = (0..8)
        .map(|i| {
            let x = if [1, 2, 5, 6].contains(&i) {
                max[0]
            } else {
                min[0]
            };
            let y = if [2, 3, 6, 7].contains(&i) {
                max[1]
            } else {
                min[1]
            };
            let z = if i >= 4 { max[2] } else { min[2] };
            [x, y, z]
        })
        .collect();
    [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ]
    .iter()
    .flat_map(|q| [[v[q[0]], v[q[1]], v[q[2]]], [v[q[0]], v[q[2]], v[q[3]]]])
    .collect()
}

fn cube(min: f64, max: f64) -> Vec<Tri> {
    cuboid([min; 3], [max; 3])
}

fn binary(tris: &[Tri]) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend([0u8; 12]);
        for c in t.iter().flatten() {
            out.extend((*c as f32).to_le_bytes());
        }
        out.extend([0u8; 2]);
    }
    out
}

fn ascii(tris: &[Tri], name: &str) -> String {
    let mut s = format!("solid {name}\n");
    for t in tris {
        s.push_str("facet normal 0 0 0\nouter loop\n");
        for v in t {
            s.push_str(&format!("vertex {} {} {}\n", v[0], v[1], v[2]));
        }
        s.push_str("endloop\nendfacet\n");
    }
    s.push_str(&format!("endsolid {name}\n"));
    s
}

fn load(bytes: &[u8], unit: f64) -> StlScene {
    import(bytes, unit, None).unwrap_or_else(|e| panic!("import failed: {e}"))
}

fn recipes(scene: &StlScene) -> Vec<&MeshRecipe> {
    scene
        .scene
        .roots
        .iter()
        .map(|n| match n {
            ImportNode::Mesh(r) => r,
            _ => panic!("STL only emits meshes"),
        })
        .collect()
}

/// Signed volume in cubic millimetres.
fn volume_mm3(r: &MeshRecipe) -> f64 {
    let mut six = 0.0;
    for (fi, face) in r.faces.iter().enumerate() {
        let holes = r.face_holes.get(fi).map(Vec::as_slice).unwrap_or(&[]);
        for ring in std::iter::once(face).chain(holes) {
            for i in 1..ring.len() - 1 {
                let [a, b, c] = [ring[0], ring[i], ring[i + 1]].map(|k| r.positions[k].to_vec());
                six += a.dot(b.cross(c));
            }
        }
    }
    six / 6.0 / (MM * MM * MM)
}

/// (objects created, watertight objects) after ingest.
fn ingest(scene: StlScene) -> (usize, usize) {
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene.scene, scene.missing).expect("ingests");
    (report.objects_created, report.watertight)
}

/// Run `work` on its own thread and fail if it outlives `limit`.
fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(limit)
        .unwrap_or_else(|_| panic!("did not finish within {limit:?}"))
}

#[test]
fn a_finned_box_with_one_reversed_triangle_arrives_outward() {
    let mut tris = cube(0.0, 10.0);
    tris[0].swap(1, 2);
    // A fin on the bottom edge along x.
    tris.push([[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, -5.0, -3.0]]);
    let scene = load(&binary(&tris), MM);
    let volumes: Vec<f64> = recipes(&scene).into_iter().map(volume_mm3).collect();
    let box_volume = recipes(&scene)
        .into_iter()
        .find(|r| r.faces.len() > 1)
        .map(volume_mm3)
        .expect("the box piece");
    assert!(box_volume > 0.0, "the box arrived inside-out: {volumes:?}");
}

#[test]
fn an_ascii_stl_with_uppercase_keywords_imports() {
    let text = ascii(&cube(0.0, 10.0), "CUBE").to_uppercase();
    let scene = import(text.as_bytes(), MM, None)
        .unwrap_or_else(|e| panic!("an uppercase ASCII cube was refused: {e}"));
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    assert_eq!(ingest(scene), (1, 1));
}

#[test]
fn an_ascii_stl_with_a_latin1_name_imports() {
    let text = ascii(&cube(0.0, 10.0), "Wurfel");
    let mut bytes = text.into_bytes();
    let u = bytes.iter().position(|&b| b == b'u').expect("name");
    bytes[u] = 0xFC;
    let scene = import(&bytes, MM, None)
        .unwrap_or_else(|e| panic!("an ASCII cube with a Latin-1 name was refused: {e}"));
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    assert_eq!(ingest(scene), (1, 1));
}

#[test]
fn one_unreadable_vertex_costs_one_triangle_and_is_reported() {
    let good = ascii(&cube(0.0, 10.0), "c");
    // The first vertex of the fifth facet gets a decimal comma.
    let at = good.match_indices("vertex ").nth(12).expect("vertex").0 + "vertex ".len();
    let end = at + good[at..].find('\n').expect("line end");
    let text = format!("{}1,0 0 0{}", &good[..at], &good[end..]);
    let (raw, warnings) = parse(text.as_bytes()).expect("parses");
    assert_eq!(raw.faces.len(), 11, "triangles kept; warnings {warnings:?}");
    assert!(!warnings.is_empty(), "the dropped facet was not reported");
}

#[test]
fn many_separate_shells_import_in_linear_time() {
    let tris: Vec<Tri> = (0..120_000)
        .map(|i| {
            let (x, y) = ((i % 400) as f64 * 2.0, (i / 400) as f64 * 2.0);
            [[x, y, 0.0], [x + 1.0, y, 0.0], [x, y + 1.0, 0.0]]
        })
        .collect();
    let bytes = binary(&tris);
    within(Duration::from_secs(8), move || load(&bytes, MM));
}

#[test]
fn a_stray_infinite_coordinate_does_not_empty_the_model() {
    let mut tris = cube(0.0, 10.0);
    tris.push([
        [20.0, 0.0, 0.0],
        [f64::INFINITY, 0.0, 0.0],
        [20.0, 1.0, 0.0],
    ]);
    let scene = import(&binary(&tris), MM, None)
        .unwrap_or_else(|e| panic!("a cube beside one bad triangle was refused: {e}"));
    assert_eq!(ingest(scene).1, 1);
}

#[test]
fn a_small_part_far_from_the_origin_keeps_its_shape() {
    let tris = cuboid([1e6, 0.0, 0.0], [1e6 + 0.5, 0.5, 0.5]);
    let scene = import(&binary(&tris), MM, None)
        .unwrap_or_else(|e| panic!("a 0.5 mm cube 1 km out was refused: {e}"));
    let faces: Vec<usize> = recipes(&scene).iter().map(|r| r.faces.len()).collect();
    assert_eq!(faces, vec![6], "faces per object");
}

#[test]
fn corners_one_float_step_apart_far_from_the_origin_still_join() {
    // A 1 mm cube 100 m out, where neighbouring f32 values are 0.0078 mm
    // apart: one triangle's copy of a corner is a single step off.
    let mut tris = cuboid([1e5, 0.0, 0.0], [1e5 + 1.0, 1.0, 1.0]);
    let x = &mut tris[0][0][0];
    *x = f64::from((*x as f32).next_up());
    let scene = load(&binary(&tris), MM);
    assert_eq!(ingest(scene), (1, 1), "a crack opened at the corner");
}

#[test]
fn a_face_lost_to_a_bad_coordinate_is_reported() {
    let mut tris = cube(0.0, 10.0);
    tris[0][1][0] = f64::NAN;
    let scene = load(&binary(&tris), MM);
    assert!(
        !scene.warnings.is_empty(),
        "a triangle was left out and nothing says so"
    );
}

/// A 20 x 20 x 5 mm block whose top is a 0.2 mm arch cut into fine strips.
fn shallow_arch() -> Vec<Tri> {
    let n = 100;
    let top = |i: usize| {
        let t = i as f64 / n as f64;
        (t * 20.0, 5.0 + 0.8 * t * (1.0 - t))
    };
    let mut tris = Vec::new();
    let mut quad = |a: P, b: P, c: P, d: P| {
        tris.push([a, b, c]);
        tris.push([a, c, d]);
    };
    for i in 0..n {
        let ((x0, z0), (x1, z1)) = (top(i), top(i + 1));
        quad([x0, 0.0, z0], [x1, 0.0, z1], [x1, 20.0, z1], [x0, 20.0, z0]);
        quad(
            [x0, 0.0, 0.0],
            [x0, 20.0, 0.0],
            [x1, 20.0, 0.0],
            [x1, 0.0, 0.0],
        );
        quad([x0, 0.0, 0.0], [x1, 0.0, 0.0], [x1, 0.0, z1], [x0, 0.0, z0]);
        quad(
            [x1, 20.0, 0.0],
            [x0, 20.0, 0.0],
            [x0, 20.0, z0],
            [x1, 20.0, z1],
        );
    }
    quad(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 5.0],
        [0.0, 20.0, 5.0],
        [0.0, 20.0, 0.0],
    );
    quad(
        [20.0, 0.0, 0.0],
        [20.0, 20.0, 0.0],
        [20.0, 20.0, 5.0],
        [20.0, 0.0, 5.0],
    );
    tris
}

#[test]
fn a_finely_cut_shallow_curve_is_not_flattened_into_one_face() {
    let scene = load(&binary(&shallow_arch()), MM);
    let mut worst = 0.0_f64;
    for r in recipes(&scene) {
        for face in &r.faces {
            let pts: Vec<_> = face.iter().map(|&i| r.positions[i]).collect();
            // Newell normal and centroid of the face.
            let mut n = [0.0; 3];
            let mut c = [0.0; 3];
            for (k, a) in pts.iter().enumerate() {
                let b = pts[(k + 1) % pts.len()];
                n[0] += (a.y - b.y) * (a.z + b.z);
                n[1] += (a.z - b.z) * (a.x + b.x);
                n[2] += (a.x - b.x) * (a.y + b.y);
                c[0] += a.x / pts.len() as f64;
                c[1] += a.y / pts.len() as f64;
                c[2] += a.z / pts.len() as f64;
            }
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            for a in &pts {
                let d = (a.x - c[0]) * n[0] + (a.y - c[1]) * n[1] + (a.z - c[2]) * n[2];
                worst = worst.max((d / len).abs() / MM);
            }
        }
    }
    assert!(worst <= 0.01, "a face bends {worst:.3} mm out of its plane");
}

#[test]
fn two_stacked_cubes_stay_two_solids() {
    let mut tris = cube(0.0, 10.0);
    // The upper cube's bottom shares the lower cube's top corners and diagonal.
    tris.extend(cuboid([0.0, 0.0, 10.0], [10.0, 10.0, 20.0]));
    tris[12] = [[0.0, 0.0, 10.0], [10.0, 10.0, 10.0], [10.0, 0.0, 10.0]];
    tris[13] = [[0.0, 0.0, 10.0], [0.0, 10.0, 10.0], [10.0, 10.0, 10.0]];
    assert_eq!(
        ingest(load(&binary(&tris), MM)),
        (2, 2),
        "(objects, watertight)"
    );
}

#[test]
fn stacked_cubes_cut_on_other_diagonals_stay_two_solids() {
    let mut tris = cube(0.0, 10.0);
    tris.extend(cuboid([0.0, 0.0, 10.0], [10.0, 10.0, 20.0]));
    // The upper cube's bottom, on each diagonal in turn: one of the two is
    // not the one the lower cube's top is cut on.
    let [a, b, c, d] =
        [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]].map(|[x, y]| [x, y, 10.0]);
    for bottom in [[[a, c, b], [a, d, c]], [[a, d, b], [b, d, c]]] {
        tris[12..14].copy_from_slice(&bottom);
        assert_eq!(
            ingest(load(&binary(&tris), MM)),
            (2, 2),
            "(objects, watertight)"
        );
    }
}

/// A sphere of about `2 * rows * cols` triangles around the origin.
fn sphere(radius: f64, rows: usize, cols: usize) -> Vec<Tri> {
    let at = |r: usize, c: usize| -> P {
        if r == 0 {
            return [0.0, 0.0, radius];
        }
        if r == rows {
            return [0.0, 0.0, -radius];
        }
        let a = std::f64::consts::PI * r as f64 / rows as f64;
        let b = std::f64::consts::TAU * (c % cols) as f64 / cols as f64;
        [
            radius * a.sin() * b.cos(),
            radius * a.sin() * b.sin(),
            radius * a.cos(),
        ]
    };
    let mut tris = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            if r != rows - 1 {
                tris.push([at(r, c), at(r + 1, c), at(r + 1, c + 1)]);
            }
            if r != 0 {
                tris.push([at(r, c), at(r + 1, c + 1), at(r, c + 1)]);
            }
        }
    }
    tris
}

/// A hollow ball holding `bodies` small closed boxes.
fn filled_ball(bodies: usize) -> Vec<u8> {
    let mut tris = sphere(100.0, 100, 200);
    for i in 0..bodies {
        let x = (i % 16) as f64 * 4.0 - 32.0;
        let y = (i / 16 % 16) as f64 * 4.0 - 32.0;
        let z = (i / 256) as f64 * 4.0 - 16.0;
        tris.extend(cuboid([x, y, z], [x + 2.0, y + 2.0, z + 2.0]));
    }
    binary(&tris)
}

#[test]
fn many_bodies_inside_a_dense_shell_import_in_bounded_time() {
    let (one, many) = (filled_ball(1), filled_ball(2000));
    let start = Instant::now();
    load(&one, MM);
    let limit = start.elapsed() * 3 + Duration::from_secs(3);
    within(limit, move || load(&many, MM));
}

#[test]
fn a_bar_bridging_a_u_shaped_part_is_not_cut_out_of_it() {
    // A U in the xz plane, extruded along y from 0 to 10.
    let outline = [
        [0.0, 0.0],
        [10.0, 0.0],
        [20.0, 0.0],
        [30.0, 0.0],
        [30.0, 10.0],
        [30.0, 30.0],
        [20.0, 30.0],
        [20.0, 10.0],
        [10.0, 10.0],
        [10.0, 30.0],
        [0.0, 30.0],
        [0.0, 10.0],
    ];
    let at = |i: usize, y: f64| -> P { [outline[i][0], y, outline[i][1]] };
    let mut tris = Vec::new();
    for i in 0..outline.len() {
        let j = (i + 1) % outline.len();
        tris.push([at(i, 0.0), at(j, 0.0), at(j, 10.0)]);
        tris.push([at(i, 0.0), at(j, 10.0), at(i, 10.0)]);
    }
    for q in [
        [0, 1, 8, 11],
        [1, 2, 7, 8],
        [2, 3, 4, 7],
        [11, 8, 9, 10],
        [7, 4, 5, 6],
    ] {
        tris.push([at(q[0], 0.0), at(q[2], 0.0), at(q[1], 0.0)]);
        tris.push([at(q[0], 0.0), at(q[3], 0.0), at(q[2], 0.0)]);
        tris.push([at(q[0], 10.0), at(q[1], 10.0), at(q[2], 10.0)]);
        tris.push([at(q[0], 10.0), at(q[2], 10.0), at(q[3], 10.0)]);
    }
    assert_eq!(recipes(&load(&binary(&tris), MM)).len(), 1, "the U alone");
    tris.extend(cuboid([5.0, 2.5, 15.0], [25.0, 7.5, 25.0]));
    let scene = load(&binary(&tris), MM);
    assert_eq!(recipes(&scene).len(), 2, "the U and the bar");
}

#[test]
fn a_hollow_part_with_a_fin_keeps_its_void() {
    let mut tris = cube(0.0, 30.0);
    tris.extend(cube(10.0, 20.0));
    tris.push([[0.0, 0.0, 0.0], [30.0, 0.0, 0.0], [15.0, -15.0, -9.0]]);
    let scene = load(&binary(&tris), MM);
    let volumes: Vec<f64> = recipes(&scene).into_iter().map(volume_mm3).collect();
    assert!(
        volumes.iter().any(|v| (v - 26_000.0).abs() < 1.0),
        "no hollow 26000 mm3 solid among {volumes:?}"
    );
}

#[test]
fn a_binary_stl_with_an_unpatched_zero_count_still_imports() {
    let mut bytes = binary(&cube(0.0, 10.0));
    bytes[80..84].fill(0);
    let scene = import(&bytes, MM, None)
        .unwrap_or_else(|e| panic!("12 triangles behind a zero count were refused: {e}"));
    assert_eq!(ingest(scene), (1, 1));
}
