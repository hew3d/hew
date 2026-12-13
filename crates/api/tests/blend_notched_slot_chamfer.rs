//! A chamfer around the rim of a slot whose wall has been pushed into the
//! material: the volume it takes off.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{BlendProfile, BlendSpec, CornerStyle, EdgeId, FaceId, Object, Point3};

mod common;
use common::*;

/// How far a chamfer on a rim with faceted round ends may stand from the
/// mitered offset: 1 mm on the unpushed slot's rim is within 0.06 mm³.
const TOLERANCE: f64 = 0.2e-9;

const D: f64 = 1e-3;

/// The slotted box, and with `push` its slot wall y = 32 mm pushed 10 mm
/// into the material, which opens a notch off the slot.
fn slot(push: bool) -> Object {
    let text = std::fs::read_to_string(corpus_dir().join("slotted-box.json")).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let s = Session::build(&model, "slotted-box");
    let mut o = s.doc.object(s.doc.live_object_ids()[0]).unwrap().clone();
    if !push {
        return o;
    }
    let walls: Vec<FaceId> = o
        .faces()
        .iter()
        .filter(|(_, f)| {
            f.plane.normal().y > 1.0 - 1e-9
                && o.loop_positions(f.outer_loop)
                    .all(|p| (p.y - 0.032).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(walls.len(), 1, "one slot wall at y = 32 mm");
    o.push_pull(walls[0], -0.010).expect("the wall pushes");
    o
}

/// The top face's loops, each as its edges and its corners in order, the
/// face to the left.
fn top_loops(o: &Object) -> Vec<(Vec<EdgeId>, Vec<Point3>)> {
    let tops: Vec<_> = o
        .faces()
        .values()
        .filter(|f| {
            f.plane.normal().z > 1.0 - 1e-9
                && o.loop_positions(f.outer_loop)
                    .all(|p| (p.z - 0.030).abs() < 1e-9)
        })
        .collect();
    assert_eq!(tops.len(), 1, "one top face");
    std::iter::once(tops[0].outer_loop)
        .chain(tops[0].inner_loops.iter().copied())
        .map(|l| {
            let edges = o
                .loop_half_edges(l)
                .map(|h| o.half_edges()[h].edge)
                .collect();
            (edges, o.loop_positions(l).collect())
        })
        .collect()
}

/// The volume a chamfer of setback `d` on both faces takes off along a whole
/// loop of a flat top with upright walls under it. At depth `d - t` below
/// the top it has cut away the band `t` wide to the left of the loop, between
/// the loop and its mitered offset: area `L t - t² Σ tan(turn / 2)`. That
/// holds while no edge of the offset has shrunk to nothing, which is
/// checked.
fn analytic_removal(ring: &[Point3], d: f64) -> f64 {
    let n = ring.len();
    let dir = |i: usize| (ring[(i + 1) % n] - ring[i]).normalized().unwrap();
    let half_turn_tan: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = (dir((i + n - 1) % n), dir(i));
            kernel::trig::tan(kernel::trig::atan2(a.x * b.y - a.y * b.x, a.dot(b)) / 2.0)
        })
        .collect();
    let mut length = 0.0;
    for i in 0..n {
        let len = (ring[(i + 1) % n] - ring[i]).length();
        let offset = len - d * (half_turn_tan[i] + half_turn_tan[(i + 1) % n]);
        assert!(offset > 0.0, "edge {i} of the loop is consumed: {offset}");
        length += len;
    }
    length * d * d / 2.0 - d * d * d / 3.0 * half_turn_tan.iter().sum::<f64>()
}

/// Chamfers every edge of the top face's loops `which` (0: the box's outer
/// loop, 1: the slot's rim) at 1 mm in one pick, and compares the volume
/// taken off with the mitered offsets'.
fn chamfer_removes_the_analytic_volume(o: &Object, which: &[usize]) {
    let loops = top_loops(o);
    assert_eq!(loops.len(), 2, "the outer loop and the slot's rim");
    assert_eq!(loops[0].0.len(), 4, "the outer loop comes first");
    let edges: Vec<EdgeId> = which.iter().flat_map(|&i| loops[i].0.clone()).collect();
    let want: f64 = which
        .iter()
        .map(|&i| analytic_removal(&loops[i].1, D))
        .sum();
    let spec = BlendSpec {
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
    };
    let (after, _) = o.blend_edges(&spec).expect("the chamfer builds");
    after.validate().expect("a valid solid");
    let got = o.volume().unwrap() - after.volume().unwrap();
    assert!(
        (got - want).abs() < TOLERANCE,
        "loops {which:?}: removed {:.4} mm³, analytic {:.4} mm³",
        got * 1e9,
        want * 1e9
    );
}

#[test]
fn reference_the_mitered_offset_volume_matches_chamfers_that_build_right() {
    chamfer_removes_the_analytic_volume(&slot(false), &[0]);
    chamfer_removes_the_analytic_volume(&slot(false), &[1]);
    chamfer_removes_the_analytic_volume(&slot(false), &[0, 1]);
    chamfer_removes_the_analytic_volume(&slot(true), &[0]);
}

#[test]
fn a_chamfer_on_a_notched_slots_rim_removes_the_analytic_volume() {
    chamfer_removes_the_analytic_volume(&slot(true), &[1]);
}

#[test]
fn a_chamfer_on_the_whole_top_of_a_notched_slotted_box_removes_the_analytic_volume() {
    chamfer_removes_the_analytic_volume(&slot(true), &[0, 1]);
}
