//! Coplanar faces merge when one texture placement fits them all, and a mesh
//! with too many points along its edges is joined in part and says so.

use kernel::{Point3, Transform};
use mesh_heal::uv::fit_uv_frame;
use mesh_heal::{HealOptions, heal_mesh_noted, merge_coplanar};

type Uvs = Vec<Vec<[f64; 2]>>;

/// A row of `n` unit squares, each cut into two triangles.
fn row(n: usize) -> (Vec<Point3>, Vec<Vec<usize>>) {
    let pos = (0..=n)
        .flat_map(|i| [0.0, 1.0].map(|y| Point3::new(i as f64, y, 0.0)))
        .collect();
    let faces = (0..n)
        .flat_map(|i| {
            let [a, d, b, c] = [2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3];
            [vec![a, b, c], vec![a, c, d]]
        })
        .collect();
    (pos, faces)
}

/// The row merged, with corner UVs from the face's number and the corner.
fn merged(n: usize, uv: impl Fn(usize, Point3) -> Option<[f64; 2]>) -> (Vec<Point3>, usize, Uvs) {
    let (pos, faces) = row(n);
    let uvs: Uvs = faces
        .iter()
        .enumerate()
        .map(|(f, face)| face.iter().filter_map(|&v| uv(f, pos[v])).collect())
        .collect();
    let m = faces.len();
    let (faces, _, uvs, _) =
        merge_coplanar(&faces, &vec![0; m], &uvs, &vec![Vec::new(); m], &pos, 1e-6);
    for (face, uv) in faces.iter().zip(&uvs).filter(|(_, uv)| !uv.is_empty()) {
        let corners: Vec<Point3> = face.iter().map(|&v| pos[v]).collect();
        assert!(fit_uv_frame(&corners, uv).is_some());
    }
    (pos, faces.len(), uvs)
}

#[test]
fn one_placement_across_a_row_merges_it_whole() {
    assert_eq!(merged(5, |_, _| None).1, 1);
    assert_eq!(
        merged(5, |_, p| Some([4.0 * p.x + 0.3, 2.0 * p.y - p.x])).1,
        1
    );
    // Written as f32, far along.
    let far = |v: f64| f64::from((v * 1e4 + 7e5) as f32);
    assert_eq!(merged(5, |_, p| Some([far(p.x), far(p.y)])).1, 1);
}

#[test]
fn a_square_mapped_its_own_way_stays_its_own_face() {
    let own = |f: usize, p: Point3| Some([p.x + if f / 2 == 2 { 0.25 } else { 0.0 }, p.y]);
    assert_eq!(merged(5, own).1, 3);
}

#[test]
fn a_face_without_a_placement_does_not_take_one_away() {
    let (_, faces, uvs) = merged(2, |f, p| (f < 2).then_some([p.x, p.y]));
    assert_eq!(faces, 2);
    assert_eq!(uvs.iter().map(Vec::len).collect::<Vec<_>>(), [4, 0]);
}

/// `n` triangles on one line from the origin, each ending a little farther.
fn fan_on_a_line(n: usize) -> (Vec<Point3>, Vec<Vec<usize>>) {
    let mut pos = vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)];
    pos.extend((1..=n).map(|i| Point3::new(i as f64 * 20e-6, 0.0, 0.0)));
    let faces = (0..n).map(|i| vec![0, i + 2, 1]).collect();
    (pos, faces)
}

#[test]
fn a_heal_joined_in_part_keeps_every_face_and_counts_the_rest() {
    let heal = |n: usize| {
        let (pos, faces) = fan_on_a_line(n);
        let healed = heal_mesh_noted(
            &pos,
            &faces,
            &vec![0; n],
            &vec![Vec::new(); n],
            &vec![Vec::new(); n],
            &Transform::IDENTITY,
            &HealOptions::default(),
        );
        (healed.mesh.1, healed.notes.faces_not_joined)
    };
    // Face i has i points inside its edge: n * (n - 1) / 2 in all, against
    // a limit of 24 * n.
    let (faces, left) = heal(40);
    assert_eq!((faces.len(), left), (40, 0));
    assert_eq!(faces[39].len(), 3 + 39);
    let (faces, left) = heal(1000);
    assert_eq!(faces.len(), 1000);
    let joined = 1000 - left;
    assert!(joined > 200, "only {joined} faces were joined");
    assert!(faces[joined..].iter().all(|f| f.len() == 3));
}
