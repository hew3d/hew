//! Faces drawn twice, back to back: one sheet seen from both sides is one
//! face, and two solids touching face to face are two solids.

use kernel::{NO_MATERIAL, Point3, Transform, trig};
use mesh_heal::split::{MeshPiece, orient_pieces_outward, split_non_manifold_mapped};
use mesh_heal::{
    HealOptions, Healed, dedup_two_sided, heal_mesh_keeping_faces_mapped, heal_mesh_noted,
};

type Faces = Vec<Vec<usize>>;

/// A mesh under construction: points are shared by position.
#[derive(Default)]
struct Mesh {
    pos: Vec<Point3>,
    faces: Faces,
}

impl Mesh {
    fn at(&mut self, p: [f64; 3]) -> usize {
        let p = Point3::new(p[0], p[1], p[2]);
        self.pos.iter().position(|q| *q == p).unwrap_or_else(|| {
            self.pos.push(p);
            self.pos.len() - 1
        })
    }

    fn face(&mut self, corners: &[[f64; 3]]) {
        let face = corners.iter().map(|&c| self.at(c)).collect();
        self.faces.push(face);
    }

    /// An outward-wound box: bottom, top, then the four sides.
    fn cuboid(&mut self, [x0, y0, z0]: [f64; 3], [x1, y1, z1]: [f64; 3]) {
        let ring = |z| [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
        let (b, t) = (ring(z0), ring(z1));
        self.face(&[b[0], b[3], b[2], b[1]]);
        self.face(&t);
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.face(&[b[i], b[j], t[j], t[i]]);
        }
    }

    /// Every face again, wound the other way.
    fn doubled(mut self) -> Self {
        let backs: Faces = self
            .faces
            .iter()
            .map(|f| f.iter().rev().copied().collect())
            .collect();
        self.faces.extend(backs);
        self
    }

    /// Healed the way a native `.skp` run is (`mesh_recipes_built`), each
    /// face labeled with its own index, then split and turned as it is there.
    fn as_skp_run(&self) -> Vec<MeshPiece> {
        let n = self.faces.len();
        let labels: Vec<u32> = (0..n as u32).collect();
        let ((pos, faces, labels, uvs, holes), _, _) = heal_mesh_keeping_faces_mapped(
            &self.pos,
            &self.faces,
            &labels,
            &vec![Vec::new(); n],
            &vec![Vec::new(); n],
            &Transform::IDENTITY,
        );
        match split_non_manifold_mapped(&pos, &faces, &labels, &uvs, &holes) {
            Some(pieces) => orient_pieces_outward(pieces.into_iter().map(|(p, _)| p).collect()),
            None => vec![MeshPiece {
                positions: pos,
                faces,
                face_materials: labels,
                face_corner_uvs: uvs,
                face_holes: holes,
            }],
        }
    }

    /// An outward-wound box of triangles. `other` cuts the sides whose bits
    /// are set (bottom, top, then the four walls) on the other diagonal.
    fn cut_cuboid(&mut self, lo: [f64; 3], hi: [f64; 3], other: u8) {
        let mut whole = Mesh::default();
        whole.cuboid(lo, hi);
        for (i, f) in whole.faces.iter().enumerate() {
            let c = [f[0], f[1], f[2], f[3]].map(|v| whole.pos[v]);
            self.cut_quad(c.map(|p| [p.x, p.y, p.z]), other >> i & 1 == 1);
        }
    }

    fn cut_quad(&mut self, [a, b, c, d]: [[f64; 3]; 4], other: bool) {
        if other {
            self.face(&[a, b, d]);
            self.face(&[b, c, d]);
        } else {
            self.face(&[a, b, c]);
            self.face(&[a, c, d]);
        }
    }

    /// Healed the way a triangle file is: flat neighbors merged, then split.
    fn as_triangle_file(&self) -> Vec<MeshPiece> {
        let n = self.faces.len();
        let Healed { mesh, .. } = heal_mesh_noted(
            &self.pos,
            &self.faces,
            &vec![NO_MATERIAL; n],
            &vec![Vec::new(); n],
            &vec![Vec::new(); n],
            &Transform::IDENTITY,
            &HealOptions {
                merge_plane_tol: Some(1e-6),
                ..Default::default()
            },
        );
        let (positions, faces, face_materials, face_corner_uvs, face_holes) = mesh;
        split_non_manifold_mapped(
            &positions,
            &faces,
            &face_materials,
            &face_corner_uvs,
            &face_holes,
        )
        .map(|pieces| pieces.into_iter().map(|(p, _)| p).collect())
        .unwrap_or_else(|| {
            vec![MeshPiece {
                positions,
                faces,
                face_materials,
                face_corner_uvs,
                face_holes,
            }]
        })
    }
}

/// The volume and number of faces of each piece a triangle file comes in as.
fn merged(mesh: &Mesh) -> Vec<(Option<f64>, usize)> {
    let pieces = mesh.as_triangle_file();
    let mut out: Vec<_> = pieces
        .iter()
        .map(|p| (solid_volume(p), p.faces.len()))
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    out
}

/// The volume of a piece whose every edge is met once each way; `None` for
/// any other.
fn solid_volume(piece: &MeshPiece) -> Option<f64> {
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut six = 0.0;
    for f in &piece.faces {
        edges.extend((0..f.len()).map(|k| (f[k], f[(k + 1) % f.len()])));
        let at = |i: usize| piece.positions[f[i]].to_vec();
        for i in 1..f.len() - 1 {
            six += at(0).dot(at(i).cross(at(i + 1)));
        }
    }
    edges.sort_unstable();
    let paired = edges.windows(2).all(|w| w[0] != w[1])
        && edges
            .iter()
            .all(|&(a, b)| edges.binary_search(&(b, a)).is_ok());
    paired.then_some((six / 6.0 * 1e6).round() / 1e6)
}

fn volumes(mesh: &Mesh) -> Vec<Option<f64>> {
    let mut out: Vec<Option<f64>> = mesh.as_skp_run().iter().map(solid_volume).collect();
    out.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    out
}

#[test]
fn stacked_boxes_in_one_skp_run_are_two_solids() {
    let mut m = Mesh::default();
    m.cuboid([0.0; 3], [1.0; 3]);
    m.cuboid([0.0, 0.0, 1.0], [1.0, 1.0, 3.0]);
    let pieces = m.as_skp_run();
    assert_eq!(volumes(&m), [Some(1.0), Some(2.0)]);
    // No face is lost, and each names the source face it came from.
    let mut labels: Vec<u32> = pieces
        .iter()
        .flat_map(|p| p.face_materials.clone())
        .collect();
    labels.sort_unstable();
    assert_eq!(labels, (0..12).collect::<Vec<u32>>());
}

#[test]
fn a_row_and_a_block_of_touching_boxes_come_apart_whole() {
    let mut row = Mesh::default();
    for i in 0..3 {
        row.cuboid([f64::from(i), 0.0, 0.0], [f64::from(i) + 1.0, 1.0, 1.0]);
    }
    assert_eq!(volumes(&row), [Some(1.0); 3]);
    // Four boxes round one edge: four contacts meet there.
    let mut block = Mesh::default();
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        block.cuboid([x, y, 0.0], [x + 1.0, y + 1.0, 1.0]);
    }
    assert_eq!(volumes(&block), [Some(1.0); 4]);
}

#[test]
fn a_box_on_half_of_a_larger_one_is_a_solid_of_its_own() {
    let mut m = Mesh::default();
    // The lower box, its top drawn in two halves with a line between them.
    let (b, t) = (
        [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        [
            [0.0, 0.0, 1.0],
            [2.0, 0.0, 1.0],
            [2.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ],
    );
    let (near, far) = ([1.0, 0.0, 1.0], [1.0, 1.0, 1.0]);
    m.face(&[b[0], b[3], b[2], b[1]]);
    m.face(&[t[0], near, far, t[3]]);
    m.face(&[near, t[1], t[2], far]);
    m.face(&[b[0], b[1], t[1], near, t[0]]);
    m.face(&[b[1], b[2], t[2], t[1]]);
    m.face(&[b[2], b[3], t[3], far, t[2]]);
    m.face(&[b[3], b[0], t[0], t[3]]);
    m.cuboid([0.0, 0.0, 1.0], [1.0, 1.0, 1.5]);
    assert_eq!(volumes(&m), [Some(0.5), Some(2.0)]);
}

#[test]
fn a_solid_exported_double_sided_is_one_solid() {
    let mut m = Mesh::default();
    m.cuboid([0.0; 3], [1.0; 3]);
    let m = m.doubled();
    assert_eq!(volumes(&m), [Some(1.0)]);
}

/// A shell doubled but for one face's back is still a doubled shell.
#[test]
fn a_missing_back_does_not_keep_the_others() {
    let mut m = Mesh::default();
    m.cuboid([0.0; 3], [1.0; 3]);
    let mut m = m.doubled();
    m.faces.pop();
    assert_eq!(volumes(&m), [Some(1.0)]);
}

/// A sheet drawn from both sides stays one face where it stands on a solid.
#[test]
fn a_double_sided_fin_on_a_box_is_one_face() {
    let mut m = Mesh::default();
    m.cuboid([0.0; 3], [1.0; 3]);
    let fin = [
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
    ];
    m.face(&fin);
    m.face(&[fin[3], fin[2], fin[1], fin[0]]);
    let faces: usize = m.as_skp_run().iter().map(|p| p.faces.len()).sum();
    assert_eq!(faces, 7);
}

/// A sheet of two triangles, each drawn from both sides.
fn sheet() -> Mesh {
    let mut m = Mesh::default();
    m.face(&[[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
    m.face(&[[0.0; 3], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]]);
    m.doubled()
}

#[test]
fn the_painted_copy_gives_its_paint_and_texture_placement() {
    let m = sheet();
    let place = |f: &[usize]| -> Vec<[f64; 2]> {
        f.iter()
            .map(|&v| [3.0 * m.pos[v].x, 2.0 * m.pos[v].y])
            .collect()
    };
    let uvs = [Vec::new(), Vec::new(), place(&m.faces[2]), Vec::new()];
    let mats = [NO_MATERIAL, 4, 7, 8];
    let (faces, mats, uvs, _) = dedup_two_sided(&m.faces, &mats, &uvs, &vec![Vec::new(); 4]);
    assert_eq!(faces, m.faces[..2], "the faces turn as the first copies do");
    assert_eq!(mats, [7, 4], "the first painted copy's paint is kept");
    assert_eq!(uvs, [place(&faces[0]), Vec::new()]);
}

/// `.skp` hands the heal each face's number; the caller says which are painted.
#[test]
fn a_caller_can_say_which_labels_are_painted() {
    let m = sheet();
    let painted = |label: u32| label == 2;
    let Healed { mesh, .. } = heal_mesh_noted(
        &m.pos,
        &m.faces,
        &[0, 1, 2, 3],
        &vec![Vec::new(); 4],
        &vec![Vec::new(); 4],
        &Transform::IDENTITY,
        &HealOptions {
            painted: Some(&painted),
            ..Default::default()
        },
    );
    assert_eq!(mesh.2, [2, 1]);
}

#[test]
fn the_copy_with_holes_gives_its_holes() {
    let mut m = Mesh::default();
    m.face(&[[0.0; 3], [3.0, 0.0, 0.0], [3.0, 3.0, 0.0], [0.0, 3.0, 0.0]]);
    let mut m = m.doubled();
    let hole: Vec<usize> = [[1.0, 1.0, 0.0], [2.0, 1.0, 0.0], [2.0, 2.0, 0.0]]
        .iter()
        .map(|&c| m.at(c))
        .collect();
    let holes = [Vec::new(), vec![hole.clone()]];
    let none = vec![Vec::new(); 2];
    let (faces, mats, _, holes) = dedup_two_sided(&m.faces, &[5, NO_MATERIAL], &none, &holes);
    assert_eq!((faces.len(), mats[0]), (1, 5));
    let turned: Vec<usize> = hole.iter().rev().copied().collect();
    assert_eq!(holes, [[turned]]);
}

#[test]
fn stacked_boxes_come_apart_whichever_way_the_contact_is_cut() {
    for lower in [0b00, 0b10] {
        for upper in [0b00, 0b01] {
            let mut m = Mesh::default();
            m.cut_cuboid([0.0; 3], [1.0; 3], lower);
            m.cut_cuboid([0.0, 0.0, 1.0], [1.0, 1.0, 3.0], upper);
            assert_eq!(
                merged(&m),
                [(Some(1.0), 6), (Some(2.0), 6)],
                "lower {lower:b}, upper {upper:b}"
            );
        }
    }
}

/// The contact covers half of each box's side, and the walls beside it are
/// flush.
#[test]
fn boxes_that_overlap_in_part_come_apart_whole() {
    for other in [0b00, 0b01] {
        let mut m = Mesh::default();
        m.cut_cuboid([0.0; 3], [2.0, 1.0, 1.0], 0);
        m.cut_cuboid([1.0, 0.0, 1.0], [3.0, 1.0, 2.5], other);
        assert_eq!(merged(&m), [(Some(2.0), 6), (Some(3.0), 6)]);
    }
}

/// A small box standing inside the edges of a larger one's top, which is cut
/// around it: the top is one face again, and no edge joins the two.
#[test]
fn a_box_in_the_middle_of_a_larger_top_leaves_the_top_whole() {
    let mut m = Mesh::default();
    m.cut_cuboid([0.0; 3], [3.0, 3.0, 1.0], 0);
    m.faces.drain(2..4);
    let ring = |lo: f64, hi: f64| [[lo, lo, 1.0], [hi, lo, 1.0], [hi, hi, 1.0], [lo, hi, 1.0]];
    let (outer, inner) = (ring(0.0, 3.0), ring(1.0, 2.0));
    for i in 0..4 {
        let j = (i + 1) % 4;
        m.cut_quad([outer[i], outer[j], inner[j], inner[i]], false);
    }
    m.cut_quad(inner, false);
    m.cut_cuboid([1.0, 1.0, 1.0], [2.0, 2.0, 1.5], 0b01);
    assert_eq!(merged(&m), [(Some(9.5), 12)]);
}

/// Contacts that lie in one plane belong to different boxes, and stay apart.
#[test]
fn a_block_of_boxes_in_a_triangle_file_comes_apart_whole() {
    let mut m = Mesh::default();
    for (i, (x, y)) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        // Every second box is cut on the other diagonals.
        let other = if i % 2 == 0 { 0 } else { 0b11_1111 };
        m.cut_cuboid([x, y, 0.0], [x + 1.0, y + 1.0, 1.0], other);
    }
    assert_eq!(merged(&m), [(Some(1.0), 6); 4]);
}

/// A fin whose two sides are cut on different diagonals does not come out as
/// one face, but it leaves the solid it stands on whole.
#[test]
fn a_fin_cut_two_ways_leaves_its_box_whole() {
    let mut m = Mesh::default();
    // The top in two halves, with the fin standing on the line between them.
    let mut lower = Mesh::default();
    lower.cut_cuboid([0.0; 3], [2.0, 1.0, 1.0], 0);
    lower.faces.drain(2..4);
    for f in &lower.faces {
        let c: Vec<[f64; 3]> = f
            .iter()
            .map(|&v| [lower.pos[v].x, lower.pos[v].y, lower.pos[v].z])
            .collect();
        m.face(&c);
    }
    let [a, b] = [[1.0, 0.0, 1.0], [1.0, 1.0, 1.0]];
    m.cut_quad([[0.0, 0.0, 1.0], a, b, [0.0, 1.0, 1.0]], false);
    m.cut_quad([a, [2.0, 0.0, 1.0], [2.0, 1.0, 1.0], b], false);
    let [c, d] = [[1.0, 1.0, 2.0], [1.0, 0.0, 2.0]];
    m.cut_quad([a, b, c, d], false);
    m.cut_quad([d, c, b, a], false);
    // The box's six faces and the fin's two sides, with nothing cut open.
    assert_eq!(merged(&m), [(Some(2.0), 8)]);
}

/// A sheet standing on the rim of a contact is no part of it, and does not
/// join the two solids.
#[test]
fn a_sheet_on_the_rim_of_a_contact_leaves_the_solids_apart() {
    for (tip, rise) in [(2.0, 1.7), (2.0, 1.0), (2.0, 0.4)] {
        for (lower, upper) in [(0b00, 0b00), (0b00, 0b01)] {
            let mut m = Mesh::default();
            m.cut_cuboid([0.0; 3], [1.0; 3], lower);
            m.cut_cuboid([0.0, 0.0, 1.0], [1.0, 1.0, 3.0], upper);
            let q = [
                [1.0, 0.0, 1.0],
                [tip, 0.0, rise],
                [tip, 1.0, rise],
                [1.0, 1.0, 1.0],
            ];
            m.cut_quad(q, false);
            m.cut_quad([q[3], q[2], q[1], q[0]], false);
            assert_eq!(
                merged(&m),
                [(Some(0.0), 2), (Some(1.0), 6), (Some(2.0), 6)],
                "sheet rising to {rise}, upper {upper:b}"
            );
        }
    }
}

/// The same where the lower solid's flat top goes on past the sheet: the top
/// is still one face.
#[test]
fn a_sheet_between_a_contact_and_the_rest_of_the_top_leaves_the_top_whole() {
    let mut m = Mesh::default();
    m.cut_cuboid([0.0; 3], [2.0, 1.0, 1.0], 0);
    m.faces.drain(2..4);
    let [a, b] = [[1.0, 0.0, 1.0], [1.0, 1.0, 1.0]];
    m.cut_quad([[0.0, 0.0, 1.0], a, b, [0.0, 1.0, 1.0]], false);
    m.cut_quad([a, [2.0, 0.0, 1.0], [2.0, 1.0, 1.0], b], false);
    m.cut_cuboid([0.0, 0.0, 1.0], [1.0, 1.0, 4.0], 0b01);
    let [c, d] = [[1.5, 1.0, 1.5], [1.5, 0.0, 1.5]];
    m.cut_quad([a, b, c, d], false);
    m.cut_quad([d, c, b, a], false);
    assert_eq!(merged(&m), [(Some(0.0), 2), (Some(2.0), 6), (Some(3.0), 6)]);
}

/// Copies of one outline with very many corners: the work grows with the
/// corners, not with their square.
#[test]
fn copies_of_a_large_outline_do_not_stall_the_heal() {
    const CORNERS: usize = 60_000;
    let pos: Vec<Point3> = (0..CORNERS)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / CORNERS as f64;
            Point3::new(100.0 * trig::cos(a), 100.0 * trig::sin(a), 0.0)
        })
        .collect();
    let front: Vec<usize> = (0..CORNERS).collect();
    let back: Vec<usize> = (0..CORNERS).rev().collect();
    let none = |n: usize| vec![Vec::new(); n];

    let start = std::time::Instant::now();
    let copies = vec![front.clone(); 3];
    let (faces, ..) =
        mesh_heal::merge_coplanar(&copies, &[0; 3], &none(3), &vec![Vec::new(); 3], &pos, 1e-6);
    assert_eq!(faces.len(), 3);
    let place =
        |f: &[usize]| -> Vec<[f64; 2]> { f.iter().map(|&v| [pos[v].x, pos[v].y]).collect() };
    for uvs in [none(2), vec![Vec::new(), place(&back)]] {
        let (faces, mats, out, _) = dedup_two_sided(
            &[front.clone(), back.clone()],
            &[NO_MATERIAL, 7],
            &uvs,
            &vec![Vec::new(); 2],
        );
        assert_eq!((faces.len(), mats[0]), (1, 7));
        assert!(uvs[1].is_empty() || out[0] == place(&front));
    }
    let took = start.elapsed();
    assert!(took.as_secs() < 5, "took {took:?}");
}
