//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

use std::sync::mpsc;
use std::time::Duration;

use kernel::{NO_MATERIAL, Point3, Transform};
use mesh_heal::holes::join_rings_drawn_twice;
use mesh_heal::uv::fit_uv_frame;
use mesh_heal::{heal_mesh, merge_coplanar, orient_outward};

type Faces = Vec<Vec<usize>>;
type Uvs = Vec<Vec<[f64; 2]>>;
type Holes = Vec<Vec<Vec<usize>>>;
type Healed = (Vec<Point3>, Faces, Vec<u32>, Uvs, Holes);

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn heal(positions: &[Point3], faces: &[Vec<usize>]) -> Healed {
    heal_with(positions, faces, &vec![NO_MATERIAL; faces.len()])
}

fn heal_with(positions: &[Point3], faces: &[Vec<usize>], mats: &[u32]) -> Healed {
    heal_mesh(
        positions,
        faces,
        mats,
        &vec![Vec::new(); faces.len()],
        &vec![Vec::new(); faces.len()],
        &Transform::IDENTITY,
    )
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

/// Append an outward-wound box; `inward` reverses it.
fn push_box(pos: &mut Vec<Point3>, faces: &mut Faces, min: f64, max: f64, inward: bool) {
    let b = pos.len();
    for z in [min, max] {
        pos.extend([
            p(min, min, z),
            p(max, min, z),
            p(max, max, z),
            p(min, max, z),
        ]);
    }
    for quad in [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ] {
        let mut f: Vec<usize> = quad.iter().map(|i| b + i).collect();
        if inward {
            f.reverse();
        }
        faces.push(f);
    }
}

/// Signed volume of the faces whose every corner passes `keep`.
fn volume(pos: &[Point3], faces: &[Vec<usize>], keep: impl Fn(Point3) -> bool) -> f64 {
    let mut six = 0.0;
    for f in faces.iter().filter(|f| f.iter().all(|&i| keep(pos[i]))) {
        for i in 1..f.len() - 1 {
            six += pos[f[0]]
                .to_vec()
                .dot(pos[f[i]].to_vec().cross(pos[f[i + 1]].to_vec()));
        }
    }
    six / 6.0
}

#[test]
#[ignore = "audit2-import F42 held: ambiguous with a solid inside a reversed room"]
fn a_reversed_hollow_solid_keeps_its_cavity_inward() {
    let (mut pos, mut faces) = (Vec::new(), Vec::new());
    push_box(&mut pos, &mut faces, 0.0, 3.0, true);
    push_box(&mut pos, &mut faces, 1.0, 2.0, false);
    let (pos, faces, ..) = heal(&pos, &faces);
    let cavity = volume(&pos, &faces, |q| q.x > 0.5 && q.x < 2.5);
    let total = volume(&pos, &faces, |_| true);
    assert!(
        (total - 26.0).abs() < 1e-9 && cavity < 0.0,
        "material volume {total} (want 26), cavity shell volume {cavity} (want -1)"
    );
}

/// Signed volume of each box, in the order given, after healing boxes of
/// (min, max, inward).
fn healed_box_volumes(boxes: &[(f64, f64, bool)]) -> Vec<f64> {
    let (mut pos, mut faces) = (Vec::new(), Vec::new());
    for &(min, max, inward) in boxes {
        push_box(&mut pos, &mut faces, min, max, inward);
    }
    let (faces, ..) = orient_outward(
        &faces,
        &vec![NO_MATERIAL; faces.len()],
        &vec![Vec::new(); faces.len()],
        &vec![Vec::new(); faces.len()],
        &pos,
    );
    faces
        .chunks(6)
        .map(|f| volume(&pos, f, |_| true).round())
        .collect()
}

#[test]
fn orientation_is_decided_once_for_a_nest_of_shells() {
    // A body inside a body, both outward, is not made a void.
    assert_eq!(
        healed_box_volumes(&[(0.0, 5.0, false), (1.0, 4.0, false)]),
        [125.0, 27.0]
    );
    // A hollow solid with an island in its void, right and reversed.
    let nest = [125.0, -27.0, 1.0];
    let right = [(0.0, 5.0, false), (1.0, 4.0, true), (2.0, 3.0, false)];
    assert_eq!(healed_box_volumes(&right), nest);
}

#[test]
#[ignore = "audit2-import F42 held: ambiguous with a solid inside a reversed room"]
fn a_reversed_nest_of_shells_is_turned_as_a_whole() {
    let reversed = [(0.0, 5.0, true), (1.0, 4.0, false), (2.0, 3.0, true)];
    assert_eq!(healed_box_volumes(&reversed), [125.0, -27.0, 1.0]);
}

#[test]
fn a_solid_inside_an_inside_out_shell_stays_outward() {
    // Furniture in a room whose walls face inward.
    assert_eq!(
        healed_box_volumes(&[(0.0, 5.0, true), (1.0, 2.0, false)]),
        [125.0, 1.0]
    );
}

#[test]
fn a_solid_overlapping_an_inside_out_one_stays_outward() {
    // The second box starts inside the first and leaves it.
    assert_eq!(
        healed_box_volumes(&[(0.0, 5.0, true), (3.0, 7.0, false)]),
        [125.0, 64.0]
    );
}

#[test]
#[ignore = "audit2-import F4"]
fn merging_tiled_coplanar_faces_keeps_their_texture_mapping() {
    let pos = [
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(2.0, 0.0, 0.0),
        p(2.0, 1.0, 0.0),
        p(1.0, 1.0, 0.0),
        p(0.0, 1.0, 0.0),
    ];
    let faces = [vec![0, 1, 4, 5], vec![1, 2, 3, 4]];
    let tile = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let (pos, faces, _, uvs, _) = heal_mesh(
        &pos,
        &faces,
        &[0, 0],
        &[tile.clone(), tile],
        &[Vec::new(), Vec::new()],
        &Transform::IDENTITY,
    );
    for (f, uv) in faces.iter().zip(&uvs) {
        let pts: Vec<Point3> = f.iter().map(|&i| pos[i]).collect();
        assert!(
            fit_uv_frame(&pts, uv).is_some(),
            "a {}-corner healed face has UVs {uv:?} that fit no texture frame",
            f.len()
        );
    }
}

#[test]
#[ignore = "audit2-import F9"]
fn healing_many_t_junctions_on_one_line_keeps_the_output_linear() {
    let n = 1000;
    let mut pos = vec![p(0.0, 0.0, 0.0), p(0.0, 1.0, 0.0)];
    let mut faces = Vec::new();
    for i in 1..=n {
        pos.push(p(i as f64 * 20e-6, 0.0, 0.0));
        faces.push(vec![0, i + 1, 1]);
    }
    let corners_in = 3 * n;
    let corners_out: usize = heal(&pos, &faces).1.iter().map(Vec::len).sum();
    assert!(
        corners_out <= 20 * corners_in,
        "{corners_in} face corners in, {corners_out} out"
    );
}

#[test]
fn one_triangle_written_many_times_heals_in_bounded_time() {
    within(Duration::from_secs(5), || {
        let pos = [p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0), p(0.0, 1.0, 0.0)];
        heal(&pos, &vec![vec![0, 1, 2]; 40_000]);
    });
}

#[test]
fn faces_linked_by_a_chain_of_near_equal_normals_are_one_group() {
    // Three faces on one edge, tilted by slopes 0, 1e-3 and 2e-3: each is coplanar
    // with the next but the first is not with the last. As one group they
    // have no simple outline, so all three stay as they are.
    let tilted = |side: f64, tilt: f64| p(0.5, side, side * tilt);
    let pos = [
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        tilted(-1.0, 0.0),
        tilted(1.0, 1e-3),
        tilted(1.0, 2e-3),
    ];
    let faces = vec![vec![1, 0, 2], vec![0, 1, 3], vec![0, 1, 4]];
    let none = vec![Vec::new(); 3];
    let (merged, ..) = merge_coplanar(&faces, &[0; 3], &none, &vec![Vec::new(); 3], &pos, 1.0);
    assert_eq!(merged, faces);
}

#[test]
fn outlines_drawn_twice_around_one_corner_join_in_bounded_time() {
    within(Duration::from_secs(20), || {
        // Triangles sharing corner 0, each an outline drawn twice between
        // the two sides of a sheet.
        let n = 1_500;
        let mut pos = vec![p(0.0, 0.0, 0.0)];
        let mut faces = Vec::new();
        let mut holes: Holes = Vec::new();
        for i in 0..n {
            let x = i as f64;
            let b = pos.len();
            pos.extend([p(x, 1.0, 0.0), p(x + 0.5, 1.0, 0.0)]);
            faces.extend([vec![0, b, b + 1], vec![0, b, b + 1], vec![0, b + 1, b]]);
            holes.extend([vec![vec![0, b + 1, b]], Vec::new(), Vec::new()]);
        }
        let m = faces.len();
        let (left, .., report) =
            join_rings_drawn_twice(&pos, faces, vec![0; m], vec![Vec::new(); m], holes);
        assert_eq!((left.len(), report.joined.len()), (2 * n, n));
    });
}

#[test]
#[ignore = "audit2-import F32"]
fn a_painted_back_face_twin_keeps_its_paint() {
    let pos = [p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0), p(0.0, 1.0, 0.0)];
    let faces = [vec![0, 1, 2], vec![2, 1, 0]];
    let (_, out, mats, ..) = heal_with(&pos, &faces, &[NO_MATERIAL, 0]);
    assert_eq!(out.len(), 1);
    assert_eq!(mats, vec![0], "the painted side's material was discarded");
}

#[test]
fn many_faces_drawn_as_one_outline_twice_heal_in_bounded_time() {
    within(Duration::from_secs(5), || {
        let n = 20_000;
        let mut pos = Vec::new();
        let mut faces = Vec::new();
        let mut holes: Holes = Vec::new();
        for i in 0..n {
            let x = i as f64 * 2.0;
            pos.extend([p(x, 0.0, 0.0), p(x + 1.0, 0.0, 0.0), p(x, 1.0, 0.0)]);
            let b = 3 * i;
            faces.push(vec![b, b + 1, b + 2]);
            holes.push(vec![vec![b + 2, b + 1, b]]);
        }
        heal_mesh(
            &pos,
            &faces,
            &vec![NO_MATERIAL; n],
            &vec![Vec::new(); n],
            &holes,
            &Transform::IDENTITY,
        );
    });
}

#[test]
#[ignore = "audit2-import F51"]
fn orienting_many_inside_out_shells_beside_many_solids_takes_bounded_time() {
    let n = 8_000;
    let mut pos = Vec::new();
    let mut faces: Faces = Vec::new();
    for i in 0..2 * n {
        let x = i as f64 * 3.0;
        let b = pos.len();
        pos.extend([
            p(x, 0.0, 0.0),
            p(x + 1.0, 0.0, 0.0),
            p(x, 1.0, 0.0),
            p(x, 0.0, 1.0),
        ]);
        for mut f in [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
            if i >= n {
                f.reverse();
            }
            faces.push(f.iter().map(|k| b + k).collect());
        }
    }
    within(Duration::from_secs(5), move || {
        let m = faces.len();
        orient_outward(
            &faces,
            &vec![NO_MATERIAL; m],
            &vec![Vec::new(); m],
            &vec![Vec::new(); m],
            &pos,
        );
    });
}

/// `n` separate small triangles, optionally with one more so large that its
/// edge lengths overflow.
fn scattered_triangles(n: usize, huge: bool) -> (Vec<Point3>, Faces) {
    let mut pos = Vec::new();
    let mut faces = Vec::new();
    for i in 0..n {
        let (x, y) = ((i % 200) as f64, (i / 200) as f64);
        let b = pos.len();
        pos.extend([p(x, y, 0.0), p(x + 0.5, y, 0.0), p(x, y + 0.5, 0.0)]);
        faces.push(vec![b, b + 1, b + 2]);
    }
    if huge {
        let b = pos.len();
        pos.extend([p(0.0, 0.0, 5.0), p(1e200, 0.0, 5.0), p(0.0, 1e200, 5.0)]);
        faces.push(vec![b, b + 1, b + 2]);
    }
    (pos, faces)
}

#[test]
#[ignore = "audit2-import F63"]
fn one_enormous_face_does_not_make_healing_quadratic() {
    // The same mesh without the bad triangle is well inside the limit.
    for huge in [false, true] {
        within(Duration::from_secs(5), move || {
            let (pos, faces) = scattered_triangles(30_000, huge);
            heal(&pos, &faces);
        });
    }
}

#[test]
#[ignore = "audit2-import F66"]
fn a_small_tile_far_from_the_origin_still_gets_a_texture_frame() {
    // A wall 1 km out with a 1 cm tile, UVs stored as f32.
    let pts = [
        p(1000.0013, 0.0, 0.0),
        p(1001.0029, 0.0, 0.0007),
        p(1001.5003, 0.0, 1.0017),
        p(1000.3701, 0.0, 1.3009),
    ];
    let uvs: Vec<[f64; 2]> = pts
        .iter()
        .map(|q| [(q.x / 0.01) as f32 as f64, (q.z / 0.01) as f32 as f64])
        .collect();
    assert!(
        fit_uv_frame(&pts, &uvs).is_some(),
        "f32 rounding of {uvs:?} was rejected as a non-affine mapping"
    );
}

#[test]
#[ignore = "audit2-import F81"]
fn a_dense_cluster_beside_long_edges_heals_in_bounded_time() {
    within(Duration::from_secs(5), || {
        let n = 20_000;
        let mut pos = Vec::new();
        let mut faces = Vec::new();
        for i in 0..n {
            let (x, y) = ((i % 200) as f64 * 1e-4, (i / 200) as f64 * 1e-4);
            let b = pos.len();
            pos.extend([p(x, y, 0.0), p(x + 5e-5, y, 0.0), p(x, y + 5e-5, 0.0)]);
            faces.push(vec![b, b + 1, b + 2]);
        }
        for i in 0..n {
            let z = 10.0 + i as f64 * 2.0;
            let b = pos.len();
            pos.extend([p(0.0, 0.0, z), p(1.0, 0.0, z), p(0.0, 1.0, z)]);
            faces.push(vec![b, b + 1, b + 2]);
        }
        heal(&pos, &faces);
    });
}

#[test]
#[ignore = "audit2-import F83"]
fn an_inside_out_box_overlapping_a_solid_is_turned_outward() {
    // Not a cavity: the inverted box only reaches into the other with one end.
    let (mut pos, mut faces) = (Vec::new(), Vec::new());
    push_box(&mut pos, &mut faces, 0.0, 3.0, false);
    push_box(&mut pos, &mut faces, 2.5, 6.0, true);
    // Start the second box's first face at its corner inside the first box.
    let corner = faces[6].iter().position(|&i| i == 8).expect("corner 0");
    faces[6].rotate_left(corner);
    let m = faces.len();
    let (faces, ..) = orient_outward(
        &faces,
        &vec![NO_MATERIAL; m],
        &vec![Vec::new(); m],
        &vec![Vec::new(); m],
        &pos,
    );
    let second = volume(&pos, &faces[6..], |_| true);
    assert!(second > 0.0, "the second box stayed inside-out: {second}");
}
