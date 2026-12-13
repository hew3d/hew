//! Open defects in which end of a blend its stop is at. A stopped blend
//! leaves its edge sharp for a distance from one end; a resize, live or on
//! a reopened document, has to leave it sharp at the end it was made at.
//! The record does not say which way its stops run, so over several edges,
//! or several separate edges blended by one command, the stop can move.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Where a stop
//! is, is read off the solid: the box corner at the stopped end of an edge
//! is still a vertex, and the corner at the cut end is gone.

use crate::blend_history_intact_specs::{self as intact, chamfer, mm, round};
use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendSpec, BlendStops, CornerStyle, Document, EdgeId, Object, ObjectId,
    Plane, Vec3,
};

/// A 20 mm stop at one end of each run, none at the other.
const STOP: f64 = 20.0 * intact::MM;

/// The box with its front top side drawn as two collinear edges, meeting
/// at x = 50.
fn split_front_box() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [
            (0.0, 0.0),
            (50.0, 0.0),
            (100.0, 0.0),
            (100.0, 60.0),
            (0.0, 60.0),
        ];
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 40.0 * intact::MM).unwrap().0;
    (doc, o)
}

/// The two halves of the split front top side, the one at x = 50..100
/// listed first.
fn split_front_edges(obj: &Object) -> Vec<EdgeId> {
    vec![
        edge_between(obj, mm(50.0, 0.0, 40.0), mm(100.0, 0.0, 40.0)),
        edge_between(obj, mm(0.0, 0.0, 40.0), mm(50.0, 0.0, 40.0)),
    ]
}

fn stopped(
    doc: &mut Document,
    o: ObjectId,
    edges: Vec<EdgeId>,
    profile: BlendProfile,
    stops: (f64, f64),
) -> BlendId {
    let spec = BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: Some(BlendStops {
            start: stops.0,
            end: stops.1,
        }),
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .expect("the stopped blend builds")
        .0
        .blends[0]
}

/// Which of the corners at x = 0 and x = 100 of the edge along x at `(y, z)`
/// are still vertices.
fn sharp_corners(doc: &Document, o: ObjectId, y: f64, z: f64) -> [bool; 2] {
    let obj = doc.object(o).unwrap();
    [0.0, 100.0].map(|x| {
        obj.vertices()
            .values()
            .any(|v| v.position.approx_eq(mm(x, y, z), 1e-9))
    })
}

const AT_X0: [bool; 2] = [true, false];
const AT_X100: [bool; 2] = [false, true];

fn resized(doc: &mut Document, id: BlendId, to: &BlendProfile) -> ObjectId {
    let o = doc.visible_object_ids()[0];
    doc.resize_blend(o, id, to).expect("the blend resizes");
    assert_valid_solid(doc.object(o).unwrap());
    o
}

#[test]
fn a_stopped_round_over_two_edges_keeps_its_stop_end_after_reopen() {
    let (mut doc, o) = split_front_box();
    let edges = split_front_edges(doc.object(o).unwrap());
    let id = stopped(&mut doc, o, edges, round(4.0), (0.0, STOP));
    assert_eq!(sharp_corners(&doc, o, 0.0, 40.0), AT_X100, "as made");

    let mut doc = intact::reopened(&doc);
    let o = resized(&mut doc, id, &round(4.0));
    assert_eq!(sharp_corners(&doc, o, 0.0, 40.0), AT_X100);
}

/// Resizing this one to an uneven chamfer kept the stop end until a resize
/// that turns the chain began to turn its stops with it. That turn trusts
/// the direction the record was read in, which is the wrong one here.
#[test]
fn a_reopened_stopped_chamfer_over_two_edges_keeps_its_stop_end_when_made_uneven() {
    let (mut doc, o) = split_front_box();
    let edges = split_front_edges(doc.object(o).unwrap());
    let id = stopped(&mut doc, o, edges, chamfer(4.0, 4.0), (0.0, STOP));
    assert_eq!(sharp_corners(&doc, o, 0.0, 40.0), AT_X100, "as made");

    let mut doc = intact::reopened(&doc);
    let o = resized(&mut doc, id, &chamfer(3.0, 9.0));
    assert_eq!(sharp_corners(&doc, o, 0.0, 40.0), AT_X100);
}

/// One command over the front top and front bottom edges, which do not
/// touch. Both are made stopped at x = 0.
#[test]
fn separate_edges_stopped_by_one_command_keep_their_stop_ends_on_a_resize() {
    let (mut doc, o) = intact::drawn_box();
    let obj = doc.object(o).unwrap();
    let edges = vec![
        intact::edge_through(obj, mm(50.0, 0.0, 40.0)),
        intact::edge_through(obj, mm(50.0, 0.0, 0.0)),
    ];
    let id = stopped(&mut doc, o, edges, round(4.0), (STOP, 0.0));
    let ends = |doc: &Document, o| [40.0, 0.0].map(|z| sharp_corners(doc, o, 0.0, z));
    assert_eq!(ends(&doc, o), [AT_X0, AT_X0], "as made");

    let o = resized(&mut doc, id, &round(4.0));
    assert_eq!(ends(&doc, o), [AT_X0, AT_X0]);
}
