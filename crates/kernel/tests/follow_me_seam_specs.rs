//! Executable specs for the coplanar cleanup after an additive Follow Me
//! around a round face: a bead swept around a cylinder's top rim leaves
//! flat rings (its top, and its underside where it overhangs the wall),
//! and each ring is one face, not a chain of facets closed by a seam
//! line.

use crate::common::curves::{add_circle, p3};
use kernel::trig;
use kernel::{Document, FollowMePath, Object, ObjectId, Plane, Vec3, WatertightState};

const R: f64 = 0.1;
const H: f64 = 0.2;
const BEAD: f64 = 0.01;

/// A 24-sided cylinder of radius `R` and height `H` standing on the ground,
/// drawn and pushed up the way the Circle and Push/Pull tools do it.
fn cylinder(doc: &mut Document) -> ObjectId {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let s = doc.add_sketch(Plane::from_point_normal(p3(0.0, 0.0, 0.0), up).unwrap());
    add_circle(doc.sketch_mut(s).unwrap(), p3(0.0, 0.0, 0.0), up, R, 24);
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, H).unwrap().0
}

/// The interior edges between two coplanar, same-facing, identically
/// painted faces that are hard (drawn as lines).
fn hard_coplanar_seams(obj: &Object) -> usize {
    obj.coplanar_edge_segments()
        .iter()
        .filter(|(a, b)| {
            obj.edges().iter().any(|(e, ed)| {
                !ed.soft
                    && obj.edge_endpoints(e).is_some_and(|(p, q)| {
                        (p.approx_eq(*a, 1e-9) && q.approx_eq(*b, 1e-9))
                            || (p.approx_eq(*b, 1e-9) && q.approx_eq(*a, 1e-9))
                    })
            })
        })
        .count()
}

/// Sweeps a `BEAD` square standing on the top face just outside the rim,
/// its plane rotated `deg` degrees about the axis, around the top face
/// and merges it with the cylinder (an added bead). Returns the merged
/// solid.
fn bead_around_top(deg: f64) -> Object {
    let mut doc = Document::new();
    let cyl = cylinder(&mut doc);
    let top = doc
        .object(cyl)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .unwrap()
        .0;
    let a = deg.to_radians();
    let (c, s) = (trig::cos(a), trig::sin(a));
    let ps =
        doc.add_sketch(Plane::from_point_normal(p3(0.0, 0.0, 0.0), Vec3::new(-s, c, 0.0)).unwrap());
    let at = |r: f64, z: f64| p3(r * c, r * s, z);
    let ring = [
        at(R, H),
        at(R + BEAD, H),
        at(R + BEAD, H + BEAD),
        at(R, H + BEAD),
    ];
    let sk = doc.sketch_mut(ps).unwrap();
    for i in 0..4 {
        sk.add_segment(ring[i], ring[(i + 1) % 4]).unwrap();
    }
    let region = doc.extrudable_regions(ps).unwrap()[0];
    let (merged, _) = doc
        .follow_me_merged(
            ps,
            region,
            &FollowMePath::FaceLoop {
                object: cyl,
                face: top,
            },
            None,
        )
        .expect("the bead sweeps and merges");
    let obj = doc.object(merged).unwrap().clone();
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    obj
}

#[test]
fn additive_follow_me_around_a_round_face_leaves_no_hard_coplanar_seam() {
    // Mid-segment and near a rim vertex: the sweep's own seam merges, but
    // each flat ring of the bead (its top, and its underside outside the
    // wall) is left as two faces sharing two separate radial edges, so the
    // cleanup refuses the last merge and two hard lines cross each ring.
    for deg in [3.75, 7.5] {
        let obj = bead_around_top(deg);
        assert_eq!(
            hard_coplanar_seams(&obj),
            0,
            "profile at {deg} degrees: every flat ring of the bead is one face"
        );
        obj.validate().expect("merged bead validates");
    }
}
