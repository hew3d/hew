//! Executable specs for a round that ends on the step a push raised beside
//! its edge: it runs out into the step's wall, which grows to meet it.
//!
//! The fixture is a regular octagonal prism, circumradius 20 mm, 30 mm
//! tall, with the side under its first top edge pushed out, which leaves a
//! step at each end of that side.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{BlendProfile, BlendSpec, CornerStyle, Object, Point3, Vec3};

const R: f64 = 0.001;
const SEGMENTS: u32 = 6;

fn corner(i: usize, z: f64) -> Point3 {
    let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
    p3(
        0.020 * kernel::trig::cos(a),
        0.020 * kernel::trig::sin(a),
        z,
    )
}

/// The outward normal of the side under top edge `i`.
fn side_normal(i: usize) -> Vec3 {
    let a = std::f64::consts::FRAC_PI_8 * (2 * i + 1) as f64;
    Vec3::new(kernel::trig::cos(a), kernel::trig::sin(a), 0.0)
}

fn pushed_octagon(d: f64) -> Object {
    let mut doc = kernel::Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..8 {
            sk.add_segment(corner(i, 0.0), corner(i + 1, 0.0)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 0.030).unwrap().0;
    let mut obj = doc.object(o).unwrap().clone();
    let side = obj
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().approx_eq(side_normal(0), 1e-9))
        .map(|(id, _)| id)
        .expect("the side face");
    obj.push_pull(side, d).unwrap();
    obj
}

/// The area a round of [`R`] takes from a right-angled edge's section, and
/// how far its centroid lies from either face.
fn section() -> (f64, f64) {
    let mut ring = vec![(0.0, 0.0)];
    for k in 0..=SEGMENTS {
        let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(SEGMENTS);
        ring.push((R - R * kernel::trig::sin(a), R - R * kernel::trig::cos(a)));
    }
    let (mut area, mut moment) = (0.0, 0.0);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let c = a.0 * b.1 - b.0 * a.1;
        area += 0.5 * c;
        moment += (a.0 + b.0) * c / 6.0;
    }
    (area.abs(), (moment / area).abs())
}

/// The top edge beside the pushed side runs from the step to the next side:
/// its round ends on the step wall's plane at one end and on that side's at
/// the other, and takes exactly the section swept between the two.
#[test]
fn a_round_ending_on_a_step_takes_its_section_up_to_the_steps_wall() {
    for d in [0.010, 0.002] {
        let obj = pushed_octagon(d);
        let (v1, v2) = (corner(1, 0.030), corner(2, 0.030));
        let spec = BlendSpec {
            pick: None,
            edges: vec![edge_between(&obj, v1, v2)],
            profile: BlendProfile::Round {
                radius: R,
                segments: SEGMENTS,
            },
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        let (after, report) = obj
            .blend_edges(&spec)
            .unwrap_or_else(|e| panic!("at {d}: {e:?}"));
        assert_valid_solid(&after);

        let (area, inset) = section();
        let t = (v2 - v1).normalized().unwrap();
        // The line along the edge through the section's centroid, between
        // the step wall (it runs out along the pushed side's normal) and
        // the side past the edge's far end.
        let q = v1 - side_normal(1) * inset - Vec3::new(0.0, 0.0, inset);
        let n0 = side_normal(0);
        let wall = Vec3::new(-n0.y, n0.x, 0.0);
        let at = |v: Point3, n: Vec3| (v - q).dot(n) / t.dot(n);
        let want = area * (at(v2, side_normal(2)) - at(v1, wall));
        let took = signed_volume(&obj) - signed_volume(&after);
        assert!((took - want).abs() < 1e-14, "at {d}: {took}, wants {want}");

        let (back, _) = after.remove_blend_for_test(report.blends[0]).unwrap();
        assert_valid_solid(&back);
        assert!(kernel::same_geometry_for_test(&back, &obj, 1e-9), "at {d}");
    }
}
