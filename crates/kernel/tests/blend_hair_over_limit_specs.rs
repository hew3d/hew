//! Executable specs for a profile asked at a size a hair over the limit
//! found for it, beside an earlier blend.

use crate::blend_history_intact_specs::{MM, chamfer, edge_through, mm};
use crate::common;

use common::curves::*;
use kernel::{BlendProfile, BlendSpec, CornerStyle, EdgeId, FaceId, Object, Point3, Vec3};

/// A prism over `pts`, counterclockwise from above, between heights `z0`
/// and `z1`, in millimeters.
fn prism(pts: &[(f64, f64)], z0: f64, z1: f64) -> Object {
    let n = pts.len();
    let at = |z: f64| pts.iter().map(move |&(x, y)| mm(x, y, z));
    let points: Vec<Point3> = at(z0).chain(at(z1)).collect();
    let mut faces: Vec<Vec<usize>> = vec![(0..n).rev().collect(), (n..2 * n).collect()];
    faces.extend((0..n).map(|i| {
        let j = (i + 1) % n;
        vec![i, j, j + n, i + n]
    }));
    Object::from_polygons(&points, &faces).expect("a prism")
}

fn block(from: (f64, f64, f64), to: (f64, f64, f64)) -> Object {
    let (a, b) = (from, to);
    prism(&[(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1)], a.2, b.2)
}

fn spec_of(edges: Vec<EdgeId>, profile: BlendProfile, primary: Option<FaceId>) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile,
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// The blend of the edges through `at`.
fn spec_at(
    obj: &Object,
    at: &[Point3],
    profile: BlendProfile,
    primary: Option<FaceId>,
) -> BlendSpec {
    let edges = at.iter().map(|&p| edge_through(obj, p)).collect();
    spec_of(edges, profile, primary)
}

fn blended(obj: &Object, spec: &BlendSpec, what: &str) -> Object {
    let (after, _) = obj
        .blend_edges(spec)
        .unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_valid_solid(&after);
    after
}

/// The face with outward normal `n` whose corners include `corner`.
fn face_at(obj: &Object, n: Vec3, corner: Point3) -> FaceId {
    obj.faces()
        .keys()
        .find(|&f| {
            obj.faces()[f].plane.normal().dot(n) > 1.0 - 1e-9
                && obj
                    .loop_positions(obj.faces()[f].outer_loop)
                    .any(|p| p.approx_eq(corner, 1e-9))
        })
        .expect("the face")
}

/// A block 2 x 3 x 1 m.
fn plain_block() -> Object {
    block((0.0, 0.0, 0.0), (2000.0, 3000.0, 1000.0))
}

fn cove_and_bead(width: f64) -> BlendProfile {
    let shape = kernel::bundled_profiles()
        .iter()
        .find(|b| b.0 == "builtin:cove-and-bead")
        .expect("a bundled profile")
        .2;
    BlendProfile::Custom {
        shape: shape(),
        width: width * MM,
        arc_segments: 3,
    }
}

/// A block with one top edge rounded 100 mm, and the edges the round leaves
/// at one end: the arc's three chords and the upright it runs into.
fn round_end() -> (Object, Vec<EdgeId>) {
    let round = BlendProfile::Round {
        radius: 100.0 * MM,
        segments: 3,
    };
    let sharp = plain_block();
    let first = spec_at(&sharp, &[mm(1000.0, 3000.0, 1000.0)], round, None);
    let obj = blended(&sharp, &first, "the round");
    let mut edges: Vec<EdgeId> = obj
        .edges()
        .keys()
        .filter(|&e| {
            obj.edge_endpoints(e).is_some_and(|(p, q)| {
                let on = |v: Point3| {
                    v.x.abs() < 1e-9 && v.y > 2899.0 * MM && (899.0 * MM..).contains(&v.z)
                };
                on(p) && on(q)
            })
        })
        .collect();
    assert_eq!(edges.len(), 3, "three chords");
    edges.push(edge_through(&obj, mm(0.0, 3000.0, 500.0)));
    (obj, edges)
}

fn thumbnail(width: f64) -> BlendProfile {
    let shape = kernel::bundled_profiles()
        .iter()
        .find(|b| b.0 == "builtin:thumbnail")
        .expect("a bundled profile")
        .2;
    BlendProfile::Custom {
        shape: shape(),
        width: width * MM,
        arc_segments: 3,
    }
}

/// A block L-shaped from above, 2 x 2 x 1 m, its arms 1 m wide.
fn ell_block() -> Object {
    prism(
        &[
            (0.0, 0.0),
            (2000.0, 0.0),
            (2000.0, 1000.0),
            (1000.0, 1000.0),
            (1000.0, 2000.0),
            (0.0, 2000.0),
        ],
        0.0,
        1000.0,
    )
}

/// The L-block with the bottom edge at the end of one arm chamfered, 200 mm
/// up the end wall and 100 mm along the bottom.
fn ell_with_an_end_chamfered() -> Object {
    let sharp = ell_block();
    let end = face_at(&sharp, Vec3::new(0.0, 1.0, 0.0), mm(0.0, 2000.0, 1000.0));
    let at = [mm(500.0, 2000.0, 0.0)];
    let first = spec_at(&sharp, &at, chamfer(200.0, 100.0), Some(end));
    blended(&sharp, &first, "the first chamfer")
}

/// A cove and bead 200 mm wide, the bottom named, on the one edge that ends
/// at a chamfer reaching 200 mm up. The limit found is 1.5e-6 mm under the
/// size asked.
#[test]
#[ignore = "check_modified_face's pinch test stops the limit search within 0.01 mm of the size asked; needs a design that merges the vanishing edge"]
fn a_cove_and_bead_a_hair_over_its_limit_builds() {
    let obj = ell_with_an_end_chamfered();
    let bottom = face_at(&obj, Vec3::new(0.0, 0.0, -1.0), mm(2000.0, 0.0, 0.0));
    let at = [mm(1000.0, 1450.0, 0.0)];
    let spec = spec_at(&obj, &at, cove_and_bead(200.0), Some(bottom));
    blended(&obj, &spec, "the profile");
}

/// A thumbnail as wide as the round it ends at, the end wall named. The limit
/// found is 3.7e-6 mm under the size asked.
#[test]
#[ignore = "check_modified_face's pinch test stops the limit search within 0.01 mm of the size asked; needs a design that merges the vanishing edge"]
fn a_thumbnail_a_hair_over_its_limit_builds() {
    let (obj, edges) = round_end();
    let end = face_at(&obj, Vec3::new(-1.0, 0.0, 0.0), mm(0.0, 0.0, 0.0));
    let spec = spec_of(edges, thumbnail(100.0), Some(end));
    blended(&obj, &spec, "the thumbnail");
}
