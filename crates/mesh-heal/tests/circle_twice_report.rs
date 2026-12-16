//! What the repairing heal reports for a face whose outer ring and hole are
//! one circle drawn twice: the face is
//! named by its label, as joined when the walls on each side meet and as
//! left out when nothing stands on the far rim. A second heal reports
//! nothing, and an ordinary holed face is never reported.
use kernel::{Point3, Transform, trig};
use mesh_heal::heal_mesh_keeping_faces_reported;
use mesh_heal::holes::RingsDrawnTwice;

struct Shape {
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    holes: Vec<Vec<Vec<usize>>>,
    ring_face: usize,
}

/// A lower 8-gon prism, the ring face on its top whose hole is the rim of
/// an upper prism of the same radius turned half a step, and (with
/// `upper`) that prism and its cap.
fn shape(upper: bool) -> Shape {
    let (n, r) = (8usize, 0.010);
    let mut positions = Vec::new();
    for (z, t) in [(0.0, 0.0), (r, 0.0), (r, 22.5), (2.0 * r, 22.5)] {
        for k in 0..n {
            let a = (t + 360.0 * k as f64 / n as f64).to_radians();
            positions.push(Point3::new(r * trig::cos(a), r * trig::sin(a), z));
        }
    }
    let at = |base: usize, k: usize| base + k % n;
    let mut faces: Vec<Vec<usize>> = vec![(0..n).rev().collect()];
    let mut holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];
    for k in 0..n {
        faces.push(vec![at(0, k), at(0, k + 1), at(n, k + 1), at(n, k)]);
        holes.push(Vec::new());
    }
    let ring_face = faces.len();
    faces.push((n..2 * n).collect());
    holes.push(vec![(2 * n..3 * n).rev().collect()]);
    if upper {
        for k in 0..n {
            faces.push(vec![
                at(2 * n, k),
                at(2 * n, k + 1),
                at(3 * n, k + 1),
                at(3 * n, k),
            ]);
            holes.push(Vec::new());
        }
        faces.push((3 * n..4 * n).collect());
        holes.push(Vec::new());
    }
    Shape {
        positions,
        faces,
        holes,
        ring_face,
    }
}

type HealOut = (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    Vec<Vec<Vec<usize>>>,
    RingsDrawnTwice,
);

/// Each face is labelled 100 + its index, so the report's names are
/// checked against the caller's own labels.
fn heal(positions: &[Point3], faces: &[Vec<usize>], holes: &[Vec<Vec<usize>>]) -> HealOut {
    let labels: Vec<u32> = (0..faces.len() as u32).map(|i| 100 + i).collect();
    let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); faces.len()];
    let (p, f, l, _, h, report) = heal_mesh_keeping_faces_reported(
        positions,
        faces,
        &labels,
        &uvs,
        holes,
        &Transform::IDENTITY,
    );
    (p, f, l, h, report)
}

#[test]
fn a_joined_face_is_named_by_its_label() {
    let s = shape(true);
    let (_, f, labels, h, report) = heal(&s.positions, &s.faces, &s.holes);
    let label = 100 + s.ring_face as u32;
    assert_eq!(
        report,
        RingsDrawnTwice {
            joined: vec![label],
            left_out: Vec::new()
        }
    );
    assert_eq!(f.len(), s.faces.len() - 1);
    assert!(
        !labels.contains(&label),
        "the named face is the one removed"
    );
    assert!(h.iter().all(Vec::is_empty));
}

#[test]
fn a_face_with_nothing_on_its_far_rim_is_left_out_and_named() {
    let s = shape(false);
    let (p, f, labels, h, report) = heal(&s.positions, &s.faces, &s.holes);
    let label = 100 + s.ring_face as u32;
    assert_eq!(
        report,
        RingsDrawnTwice {
            joined: Vec::new(),
            left_out: vec![label]
        }
    );
    assert_eq!(f.len(), s.faces.len() - 1, "cap and walls remain");
    assert!(!labels.contains(&label));
    assert!(h.iter().all(Vec::is_empty));
    // The walls are as drawn: nothing was spliced into them.
    assert!(
        f.iter()
            .all(|x| x.len() <= 8 && (x.len() == 4 || x.len() == 8))
    );
    // The far rim's vertices went with the face; the rest did not move.
    assert_eq!(p.len(), 16);
    assert!(p.iter().all(|q| s.positions[..16].contains(q)));
}

#[test]
fn a_second_heal_reports_nothing() {
    for upper in [true, false] {
        let s = shape(upper);
        let (p, f, _, h, _) = heal(&s.positions, &s.faces, &s.holes);
        let (_, _, _, _, again) = heal(&p, &f, &h);
        assert!(again.is_empty(), "upper {upper}: {again:?}");
    }
}

#[test]
fn an_ordinary_holed_face_is_not_reported() {
    // A 20 mm square plate with an 8-gon hole of half the radius through
    // it is not this class: the rings are far apart.
    let s = shape(true);
    let mut holes = s.holes.clone();
    let inner: Vec<usize> = holes[s.ring_face][0].clone();
    let mut positions = s.positions.clone();
    for &i in &inner {
        let q = positions[i];
        positions[i] = Point3::new(q.x * 0.5, q.y * 0.5, q.z);
    }
    holes[s.ring_face] = vec![inner];
    let (_, _, _, _, report) = heal(&positions, &s.faces, &holes);
    assert!(report.is_empty(), "{report:?}");
}
