//! Executable spec for where a swept chamfer of an outside edge ends: on an
//! end face that meets the chain obliquely, the setback on the shared face
//! is laid along that face's own edge from the chain's end vertex.
//!
//! The model is the scoreboard's grooved knob. Each of its twelve outer rim
//! arcs ends on a groove facet at both ends, 3.75 degrees off square, so at
//! a chamfer of `d` the top rail ends `d` along the groove facet's top edge
//! and `0.9978589 d` from the line of the arc's end chord.

use crate::common;

use common::curves::*;
use kernel::{BlendProfile, BlendSpec, CornerStyle, EdgeId, Object, Point3};

const D: f64 = 0.1e-3;
/// The top of the knob.
const TOP: f64 = 0.025;
/// The sine of the angle between a groove facet's top edge and the rim chord
/// that ends on it.
const SINE: f64 = 0.997_858_9;

/// Per chain end: the end vertex, the far end of the chain's edge there, and
/// the far end of the end face's top edge there.
fn chain_end_corners(obj: &Object, chain: &[EdgeId]) -> Vec<(Point3, Point3, Point3)> {
    let ends = |e: EdgeId| obj.edge_endpoints(e).unwrap();
    let other = |e: EdgeId, v: Point3| {
        let (a, b) = ends(e);
        if a.approx_eq(v, LOOKUP_EPS) {
            Some(b)
        } else if b.approx_eq(v, LOOKUP_EPS) {
            Some(a)
        } else {
            None
        }
    };
    let mut found = Vec::new();
    for &e in chain {
        for v in [ends(e).0, ends(e).1] {
            if chain.iter().filter(|&&c| other(c, v).is_some()).count() != 1 {
                continue;
            }
            let along: Vec<Point3> = obj
                .edges()
                .keys()
                .filter(|c| !chain.contains(c))
                .filter_map(|c| other(c, v))
                .filter(|p| (p.z - TOP).abs() <= LOOKUP_EPS)
                .collect();
            assert_eq!(along.len(), 1, "one end face edge along the top at {v:?}");
            found.push((v, other(e, v).unwrap(), along[0]));
        }
    }
    found
}

#[test]
fn a_convex_swept_chamfer_ends_its_setback_along_the_end_face_edge() {
    let (obj, chains) = grooved_knob(0.0);
    let edges: Vec<EdgeId> = chains.iter().flatten().copied().collect();
    let (after, _) = obj
        .blend_edges(&BlendSpec {
            pick: None,
            edges,
            profile: BlendProfile::Chamfer {
                setback_a: D,
                setback_b: D,
            },
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        })
        .expect("the outer rim chamfers");
    let mut checked = 0;
    let mut wrong = Vec::new();
    for chain in &chains {
        for (v, along_chain, along_face) in chain_end_corners(&obj, chain) {
            let edge = along_face - v;
            let u = edge.normalized().unwrap();
            let chord = (along_chain - v).normalized().unwrap();
            let sine = u.cross(chord).length();
            assert!((sine - SINE).abs() < 1e-7, "the end is oblique: {sine}");
            let rail: Vec<Point3> = after
                .vertices()
                .values()
                .map(|x| x.position)
                .filter(|&p| {
                    let t = (p - v).dot(u);
                    t > LOOKUP_EPS
                        && t < edge.length() - LOOKUP_EPS
                        && (p - (v + u * t)).length() <= LOOKUP_EPS
                })
                .collect();
            assert_eq!(rail.len(), 1, "one rail end on the end face edge at {v:?}");
            let from_vertex = (rail[0] - v).length();
            let from_chord = (rail[0] - v).cross(chord).length();
            if (from_vertex - D).abs() > 1e-10 || (from_chord - sine * D).abs() > 1e-10 {
                wrong.push(format!(
                    "at {v:?}: {:.9} d along the edge, {:.9} d from the chord",
                    from_vertex / D,
                    from_chord / D
                ));
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 24, "both ends of the twelve rim arcs");
    assert!(
        wrong.is_empty(),
        "{} rail ends moved:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
