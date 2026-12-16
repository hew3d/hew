//! Two holes of one face that trace one outline within the import
//! tolerance are one hole drawn twice: one copy is dropped and the face is
//! kept. That holds when the copies differ by side count or sit a hair
//! apart radially, even though they then enclose different areas: losing
//! the face is worse than dropping a copy less than a millimeter out.
//!
//! The area test belongs to the outer-against-hole question only (a real
//! narrow frame between an outer ring and its hole covers something).
use kernel::{Point3, trig};
use mesh_heal::holes::{HoleOverlaps, resolve_overlapping_holes};

/// A regular `sides`-gon of radius `r` metres about (0.2, 0.2), turned by
/// `turn_deg`, wound clockwise (a hole of an upward face).
fn circle(sides: usize, r: f64, turn_deg: f64) -> Vec<Point3> {
    (0..sides)
        .rev()
        .map(|k| {
            let a = (turn_deg + 360.0 * k as f64 / sides as f64).to_radians();
            Point3::new(0.2 + r * trig::cos(a), 0.2 + r * trig::sin(a), 0.0)
        })
        .collect()
}

/// A 0.4 m square plate holding the two given holes.
fn plate(a: Vec<Point3>, b: Vec<Point3>) -> HoleOverlaps {
    let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
    let mut positions = vec![p(0.0, 0.0), p(0.4, 0.0), p(0.4, 0.4), p(0.0, 0.4)];
    let faces = vec![vec![0, 1, 2, 3]];
    let mut ring = |pts: Vec<Point3>| {
        let start = positions.len();
        positions.extend(pts);
        (start..positions.len()).collect::<Vec<_>>()
    };
    let (ha, hb) = (ring(a), ring(b));
    let mut holes = vec![vec![ha, hb]];
    let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
    if out.duplicates_dropped == 1 {
        assert_eq!(holes[0].len(), 1, "one copy stays");
    }
    out
}

fn one_copy_dropped() -> HoleOverlaps {
    HoleOverlaps {
        duplicates_dropped: 1,
        faces_left_out: Vec::new(),
    }
}

#[test]
fn a_hole_drawn_twice_with_24_and_48_sides_keeps_the_face() {
    for (a, b) in [(24, 48), (48, 24)] {
        let out = plate(circle(a, 0.05, 0.0), circle(b, 0.05, 0.0));
        assert_eq!(out, one_copy_dropped(), "{a} against {b} sides");
    }
}

#[test]
fn a_hole_drawn_twice_a_hair_apart_radially_keeps_the_face() {
    // 0.02 mm, 0.5 mm and 0.9 mm larger: every vertex still within the
    // 1 mm import tolerance of the other copy.
    for dr in [0.00002, 0.0005, 0.0009] {
        let out = plate(circle(24, 0.05, 0.0), circle(24, 0.05 + dr, 0.0));
        assert_eq!(out, one_copy_dropped(), "{dr} m apart");
    }
}

#[test]
fn a_hole_drawn_twice_turned_half_a_step_keeps_the_face() {
    let out = plate(circle(24, 0.05, 0.0), circle(24, 0.05, 7.5));
    assert_eq!(out, one_copy_dropped());
}

#[test]
fn two_overlapping_holes_of_different_outlines_still_leave_the_face_out() {
    // 50 mm and 40 mm: 10 mm apart, not one outline.
    let a = circle(24, 0.05, 0.0);
    let b: Vec<Point3> = circle(24, 0.04, 0.0)
        .into_iter()
        .map(|p| Point3::new(p.x + 0.02, p.y, 0.0))
        .collect();
    let out = plate(a, b);
    assert_eq!(
        out,
        HoleOverlaps {
            duplicates_dropped: 0,
            faces_left_out: vec![0],
        }
    );
}
