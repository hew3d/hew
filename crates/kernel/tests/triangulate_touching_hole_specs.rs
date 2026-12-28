//! Holes that touch other holes at single corners and share no edge, as
//! squares drawn corner to corner leave in a face. Bridging splices them
//! into one weakly simple ring, whose boundary can run out along two edges
//! of a hole and back again: a bent corridor of no width, with a corner over
//! the hole. That corner is convex, and every vertex that could show it is
//! not an ear lies exactly on one of its own corners. `clip_ring` must not
//! clip it, whatever area the rest of the ring still encloses.
//!
//! Every face here is judged by `triangulate_validity` alone.

use crate::common::triangulate_shapes;
use crate::common::triangulate_validity;
use kernel::triangulate::triangulate_face;
use kernel::{Document, Plane, Point3, Vec3};

const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: 1.0,
};

/// Triangulates the face (normal +Z) and checks the triangles cover it once.
fn covers_once(outer: &[Point3], holes: &[Vec<Point3>]) -> Result<(), String> {
    let tris = triangulate_face(outer, holes, UP).map_err(|e| format!("refused: {e:?}"))?;
    let all: Vec<[f64; 2]> = outer
        .iter()
        .chain(holes.iter().flatten())
        .map(|p| [p.x, p.y])
        .collect();
    let corners: Vec<[[f64; 2]; 3]> = tris.iter().map(|t| t.map(|i| all[i])).collect();
    let flat = |r: &[Point3]| -> Vec<[f64; 3]> { r.iter().map(|p| [p.x, p.y, 0.0]).collect() };
    let holes: Vec<_> = holes.iter().map(|h| flat(h)).collect();
    triangulate_validity::check(&flat(outer), &holes, &corners)
}

/// The smallest case: five unit squares on whole-number coordinates, where
/// every predicate is exact, so rounding plays no part.
#[test]
fn five_touching_squares_on_whole_coordinates_are_covered_once() {
    let at = |r: &[[f64; 2]]| -> Vec<Point3> {
        r.iter().map(|&[x, y]| Point3::new(x, y, 0.0)).collect()
    };
    let outer = at(&[[0., 0.], [7., 0.], [7., 7.], [0., 7.]]);
    let holes = [
        at(&[[2., 4.], [2., 5.], [3., 5.], [3., 4.]]),
        at(&[[5., 3.], [5., 2.], [4., 2.], [4., 3.]]),
        at(&[[1., 3.], [1., 4.], [2., 4.], [2., 3.]]),
        at(&[[4., 4.], [4., 3.], [3., 3.], [3., 4.]]),
        at(&[[3., 2.], [2., 2.], [2., 3.], [3., 3.]]),
    ];
    assert_eq!(covers_once(&outer, &holes), Ok(()));
}

/// The same defect reached through rounding: a checkerboard of squares
/// turned about the origin. A ring edge lying along an ear's diagonal is
/// reported as crossing it, the ear waits, and the area it leaves unspent
/// lets a corner over a hole through.
#[test]
fn a_turned_checkerboard_of_touching_squares_is_covered_once() {
    let face = triangulate_shapes::touching_holes(188).rotated(3.342330095595307);
    let points = |r: &Vec<[f64; 3]>| -> Vec<Point3> {
        r.iter().map(|p| Point3::new(p[0], p[1], p[2])).collect()
    };
    let holes: Vec<_> = face.holes.iter().map(points).collect();
    assert_eq!(covers_once(&points(&face.outer), &holes), Ok(()));
}

/// Ten one-meter squares drawn one after another on top of a box, some
/// touching at corners.
#[test]
fn touching_squares_drawn_on_a_box_are_covered_once() {
    let square = |x: f64, y: f64, s: f64, z: f64| {
        [(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| Point3::new(x, y, z))
    };
    let mut doc = Document::new();
    let ground = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), UP).unwrap();
    let sketch = doc.add_sketch(ground);
    let base = square(0.0, 0.0, 8.0, 0.0);
    for i in 0..4 {
        doc.sketch_mut(sketch)
            .unwrap()
            .add_segment(base[i], base[(i + 1) % 4])
            .unwrap();
    }
    let region = doc.sketch(sketch).unwrap().regions().keys().next().unwrap();
    let (solid, _) = doc.extrude_region(sketch, region, 1.0).unwrap();

    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), UP).unwrap();
    let drawn = [
        (1.0, 1.0),
        (3.0, 1.0),
        (6.0, 4.0),
        (2.0, 2.0),
        (1.0, 5.0),
        (3.0, 3.0),
        (2.0, 6.0),
        (4.0, 4.0),
        (1.0, 3.0),
        (5.0, 3.0),
    ];
    for (x, y) in drawn {
        let s = square(x, y, 1.0, 1.0);
        doc.draft(top, None, &[solid], "Rectangle", |w| {
            for i in 0..4 {
                w.add_segment(s[i], s[(i + 1) % 4])?;
            }
            Ok(())
        })
        .unwrap();
    }

    let object = doc.object(solid).unwrap();
    object.validate().unwrap();
    let ring = |l| object.loop_positions(l).collect::<Vec<Point3>>();
    let (_, face) = object
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9 && !f.inner_loops.is_empty())
        .expect("the top face around the squares");
    let holes: Vec<_> = face.inner_loops.iter().map(|&l| ring(l)).collect();
    assert_eq!(holes.len(), drawn.len());
    assert_eq!(covers_once(&ring(face.outer_loop), &holes), Ok(()));
}
