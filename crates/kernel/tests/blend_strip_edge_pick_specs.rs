//! Executable specs for a chamfer picked on several edges, one of them the
//! long edge of an earlier chamfer's strip.
//!
//! Such an edge exists only while the earlier chamfer does. A command that
//! builds blends every edge picked; it never leaves one as it was.

use crate::blend_history_intact_specs::{chamfer, edge_through, mm};
use crate::common;

use common::curves::*;
use kernel::{BlendError, BlendProfile, BlendSpec, CornerStyle, FaceId, Object, Point3, Vec3};

/// The block 1 x 1 x 2 m, its top edge at x = 1 m chamfered 100 mm along the
/// top and 200 mm down the right wall.
fn chamfered_block() -> Object {
    let at = |z: f64| {
        [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)].map(|(x, y)| (x, y, z))
    };
    let points: Vec<Point3> = at(0.0)
        .into_iter()
        .chain(at(2000.0))
        .map(|(x, y, z)| mm(x, y, z))
        .collect();
    let mut faces = vec![vec![3, 2, 1, 0], vec![4, 5, 6, 7]];
    faces.extend((0..4).map(|i| {
        let j = (i + 1) % 4;
        vec![i, j, j + 4, i + 4]
    }));
    let sharp = Object::from_polygons(&points, &faces).expect("a block");
    let top = facing(&sharp, Vec3::new(0.0, 0.0, 1.0));
    let spec = spec_at(
        &sharp,
        &[mm(1000.0, 500.0, 2000.0)],
        chamfer(100.0, 200.0),
        Some(top),
    );
    sharp.blend_edges(&spec).expect("the first chamfer").0
}

fn facing(obj: &Object, n: Vec3) -> FaceId {
    obj.faces()
        .keys()
        .find(|&f| obj.faces()[f].plane.normal().dot(n) > 1.0 - 1e-9)
        .expect("the face")
}

fn spec_at(
    obj: &Object,
    at: &[Point3],
    profile: BlendProfile,
    primary: Option<FaceId>,
) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges: at.iter().map(|&p| edge_through(obj, p)).collect(),
        profile,
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// The middle of the strip's lower edge, beside the right wall.
fn strip_edge() -> Point3 {
    mm(1000.0, 500.0, 1800.0)
}

/// Whether the strip's lower edge is still an edge between the strip and the
/// right wall.
fn strip_edge_left(obj: &Object) -> bool {
    let at = strip_edge();
    obj.edges().keys().any(|e| {
        obj.edge_endpoints(e).is_some_and(|(p, q)| {
            let d = q - p;
            let t = ((at - p).dot(d) / d.dot(d)).clamp(0.0, 1.0);
            (p + d * t).approx_eq(at, 1e-7)
        })
    })
}

/// Picked alone, the strip's edge is chamfered.
#[test]
fn a_strip_edge_picked_alone_is_chamfered() {
    let obj = chamfered_block();
    let wall = facing(&obj, Vec3::new(1.0, 0.0, 0.0));
    let spec = spec_at(&obj, &[strip_edge()], chamfer(100.0, 200.0), Some(wall));
    let (after, _) = obj.blend_edges(&spec).expect("the chamfer");
    assert_valid_solid(&after);
    assert!(!strip_edge_left(&after));
}

/// Three edges of the top and the strip's edge, which is refused at a corner
/// of the top. A refusal leaves the solid as it was; a command that built
/// would have to chamfer the strip's edge with the rest.
fn assert_top_edges_refused(profile: BlendProfile, wall_named: bool) {
    let obj = chamfered_block();
    let wall = facing(&obj, Vec3::new(1.0, 0.0, 0.0));
    let at = [
        mm(950.0, 1000.0, 1900.0),
        mm(450.0, 1000.0, 2000.0),
        mm(0.0, 500.0, 2000.0),
        strip_edge(),
    ];
    let spec = spec_at(&obj, &at, profile, wall_named.then_some(wall));
    match obj.blend_edges(&spec) {
        Err(BlendError::UnsupportedVertex { at }) => {
            assert!(
                at.approx_eq(mm(900.0, 1000.0, 2000.0), 1e-9),
                "another corner: {at:?}"
            );
        }
        other => panic!("another answer: {:?}", other.map(|_| ())),
    }
}

/// Picked with three edges of the top, at the strip's sizes, the wall named.
#[test]
fn a_strip_edge_picked_with_others_is_refused_at_the_corner() {
    assert_top_edges_refused(chamfer(100.0, 200.0), true);
}

/// The same with no face named.
#[test]
fn a_strip_edge_picked_with_others_is_refused_at_the_corner_with_no_face_named() {
    assert_top_edges_refused(chamfer(100.0, 200.0), false);
}

/// The same at another size, where the two chamfers do not merge.
#[test]
fn a_strip_edge_picked_with_others_at_another_size_is_refused_at_the_corner() {
    assert_top_edges_refused(chamfer(100.0, 50.0), true);
}

/// The strip's upper edge picked alone, at the strip's sizes, the top named.
#[test]
#[ignore = "CornerResolve::run_in drops a pick on a strip the corner re-solve removed; the command builds without it and says nothing. Needs the next fillet design"]
fn a_strip_edge_picked_alone_at_the_strips_sizes_is_not_left_as_it_was() {
    let obj = chamfered_block();
    let top = facing(&obj, Vec3::new(0.0, 0.0, 1.0));
    let at = mm(900.0, 500.0, 2000.0);
    let spec = spec_at(&obj, &[at], chamfer(100.0, 200.0), Some(top));
    let (after, _) = obj.blend_edges(&spec).expect("the chamfer");
    assert_valid_solid(&after);
    assert!(
        after.vertices().len() != obj.vertices().len(),
        "the command built the solid it was given"
    );
    assert!(
        !strip_edge_left(&after),
        "the strip's edge is still an edge between the strip and the right wall"
    );
}
