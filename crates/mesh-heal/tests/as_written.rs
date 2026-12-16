//! `heal_mesh_as_written` reads a mesh Hew wrote with every face turned
//! the way the file holds it: a closed inside-out shell (a hollow solid's
//! cavity written as its own run) stays inward. The repairing entry points
//! still turn a free-standing inside-out shell outward.
use kernel::{Point3, Transform};
use mesh_heal::{heal_mesh_as_written, heal_mesh_keeping_faces};

fn cube() -> (Vec<Point3>, Vec<Vec<usize>>) {
    let positions = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(1.0, 1.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ];
    // Every face wound inward: the outward rings reversed.
    let inward = vec![
        vec![1, 2, 3, 0],
        vec![7, 6, 5, 4],
        vec![4, 5, 1, 0],
        vec![5, 6, 2, 1],
        vec![6, 7, 3, 2],
        vec![7, 4, 0, 3],
    ];
    (positions, inward)
}

/// Six times the signed volume of a closed polygon mesh (fan triangulation).
fn volume6(positions: &[Point3], faces: &[Vec<usize>]) -> f64 {
    let mut v = 0.0;
    for f in faces {
        let a = positions[f[0]];
        for k in 1..f.len() - 1 {
            let (b, c) = (positions[f[k]], positions[f[k + 1]]);
            v += a.x * (b.y * c.z - b.z * c.y) - a.y * (b.x * c.z - b.z * c.x)
                + a.z * (b.x * c.y - b.y * c.x);
        }
    }
    v
}

#[test]
fn a_closed_inward_shell_hew_wrote_reads_back_inward() {
    let (positions, faces) = cube();
    assert!(volume6(&positions, &faces) < 0.0);
    let mats = vec![0u32; 6];
    let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 6];
    let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 6];
    let (p, f, _, _, _) = heal_mesh_as_written(
        &positions,
        &faces,
        &mats,
        &uvs,
        &holes,
        &Transform::IDENTITY,
    );
    assert_eq!(f.len(), 6);
    assert!(
        volume6(&p, &f) < 0.0,
        "a shell Hew wrote inward keeps its orientation"
    );
}

#[test]
fn a_closed_inward_shell_from_a_foreign_file_is_still_turned_outward() {
    let (positions, faces) = cube();
    let mats = vec![0u32; 6];
    let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 6];
    let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 6];
    let (p, f, _, _, _) = heal_mesh_keeping_faces(
        &positions,
        &faces,
        &mats,
        &uvs,
        &holes,
        &Transform::IDENTITY,
    );
    assert!(
        volume6(&p, &f) > 0.0,
        "a foreign inside-out shell turns outward"
    );
}
