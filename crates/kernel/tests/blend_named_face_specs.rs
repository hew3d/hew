//! Executable specs for the face an uneven chamfer is named on where the
//! run of edges it takes goes past that face: the first setback runs along
//! the named face. On a faceted rim arc the cap borders every edge of the
//! run and one facet of the curved side borders only one of them; on a box
//! with a rounded upright a wall borders the picked edge but not the round's
//! end arc or the edge beyond it.
//!
//! The D post is a half disc of radius 20 mm on y >= 0, its arc in 12
//! facets, extruded 30 mm. The box is 100 x 60 x 40 mm with a corner at the
//! origin.

use crate::blend_history_intact_specs::{
    Cmd, chamfer, drawn_box, facing, mm, one, round, run, try_blend,
};
use crate::common::curves::*;
use kernel::{
    BlendError, BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, EdgeId, FaceId,
    Object, ObjectId, Plane, Point3, Vec3, trig,
};
use std::f64::consts::PI;

pub(crate) const R: f64 = 0.020;
pub(crate) const H: f64 = 0.030;
pub(crate) const N: usize = 12;
/// The first setback, along the named face, and the second.
pub(crate) const NEAR: f64 = 0.002;
pub(crate) const FAR: f64 = 0.004;

/// Vertex `i` of the arc, at height `z`, `radius` from the axis.
pub(crate) fn on_arc(i: usize, radius: f64, z: f64) -> Point3 {
    let a = PI * i as f64 / N as f64;
    p3(radius * trig::cos(a), radius * trig::sin(a), z)
}

pub(crate) fn post() -> (Document, ObjectId) {
    let center = p3(0.0, 0.0, 0.0);
    let mut doc = Document::new();
    let s = doc.add_sketch(Plane::from_point_normal(center, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        add_arc(sk, center, R, 0.0, PI, N);
        sk.add_segment(on_arc(N, R, 0.0), on_arc(0, R, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, H).unwrap().0;
    (doc, o)
}

/// The top rim edge from arc vertex `i` to `i + 1`, with its facet and the
/// cap.
pub(crate) fn rim_edge(obj: &Object, i: usize) -> (EdgeId, FaceId, FaceId) {
    let (p, q) = (on_arc(i, R, H), on_arc(i + 1, R, H));
    let edge = obj
        .edges()
        .keys()
        .find(|&e| {
            let (a, b) = obj.edge_endpoints(e).unwrap();
            (a.approx_eq(p, 1e-9) && b.approx_eq(q, 1e-9))
                || (a.approx_eq(q, 1e-9) && b.approx_eq(p, 1e-9))
        })
        .expect("a rim edge");
    let (f, g) = obj.edge_faces_for_test(edge).unwrap();
    if obj.faces()[f].surface.is_some() {
        (edge, f, g)
    } else {
        (edge, g, f)
    }
}

#[derive(Clone, Copy)]
enum Named {
    Cap,
    /// The facet beside the rim edge from arc vertex `i`.
    Facet(usize),
}

/// What is wrong with a `NEAR` by `FAR` chamfer of the whole rim arc made
/// naming `named`, or nothing.
fn fault(named: Named) -> Option<String> {
    let (mut doc, o) = post();
    let obj = doc.object(o).unwrap();
    let primary = match named {
        Named::Cap => rim_edge(obj, 0).2,
        Named::Facet(i) => rim_edge(obj, i).1,
    };
    let spec = BlendSpec {
        pick: None,
        edges: (0..N).map(|i| rim_edge(obj, i).0).collect(),
        profile: BlendProfile::Chamfer {
            setback_a: NEAR,
            setback_b: FAR,
        },
        primary: Some(primary),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    let (what, on_cap, down) = match named {
        Named::Cap => ("the cap".to_string(), NEAR, FAR),
        Named::Facet(i) => (format!("facet {i}"), FAR, NEAR),
    };
    if let Err(e) = doc.blend_edges(o, &spec) {
        return Some(format!("{what} named: {e:?}"));
    }
    let obj = doc.object(o).unwrap();
    assert_valid_solid(obj);
    let has = |p: Point3| {
        obj.vertices()
            .values()
            .any(|v| v.position.approx_eq(p, 1e-9))
    };
    // A rim's sections lie in the planes through its axis: at every arc
    // vertex the rails stand one setback in on the cap, and the other down
    // the side.
    let missing = (0..=N).any(|i| !has(on_arc(i, R, H - down)) || !has(on_arc(i, R - on_cap, H)));
    missing.then(|| {
        format!(
            "{what} named: not {} mm in on the cap and {} mm down the side",
            on_cap * 1e3,
            down * 1e3
        )
    })
}

#[test]
fn a_rim_arc_chamfer_named_on_the_cap_sets_back_the_first_length_on_the_cap() {
    assert_eq!(fault(Named::Cap), None);
}

#[test]
fn a_rim_arc_chamfer_named_on_any_facet_sets_back_the_first_length_down_the_side() {
    let failures: Vec<String> = (0..N).filter_map(|i| fault(Named::Facet(i))).collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// The back top edge, one length on the back wall and two on the top.
pub(crate) fn back_chamfer() -> Cmd {
    facing(one(mm(50.0, 60.0, 40.0), chamfer(1.0, 2.0)), 0.0, 1.0, 0.0)
}

/// The round on the upright at the x = 0 end of the back top edge.
pub(crate) fn rounded_upright(radius: f64) -> Cmd {
    one(mm(0.0, 60.0, 20.0), round(radius))
}

/// Whether the straight run of the back top edge, past the middle of the
/// box's width, has a vertex at `y`, `z` (millimeters).
fn on_run(obj: &Object, y: f64, z: f64) -> bool {
    obj.vertices().values().any(|v| {
        let p = v.position;
        p.x > 0.001 && (p.y - y * 1e-3).abs() < 1e-9 && (p.z - z * 1e-3).abs() < 1e-9
    })
}

/// The chamfer runs on round the upright's end arc and sets back as named.
fn assert_first_length_on_the_back_wall(radius: f64) {
    let (doc, o) = run(&[rounded_upright(radius), back_chamfer()]);
    let obj = doc.object(o).unwrap();
    assert!(
        on_run(obj, 60.0, 39.0) && on_run(obj, 58.0, 40.0),
        "not 1 mm down the back wall and 2 mm in on the top (the other way round: {})",
        on_run(obj, 60.0, 38.0) && on_run(obj, 59.0, 40.0)
    );
}

#[test]
fn a_chamfer_that_runs_on_round_a_rounded_upright_keeps_its_first_length_on_the_named_wall() {
    assert_first_length_on_the_back_wall(2.5);
}

/// A round as small as the setback on the top leaves the rail there no
/// radius. While that cannot be built the chamfer is refused for its size;
/// turning it round to make it fit is never an answer.
#[test]
fn a_named_wall_chamfer_round_a_round_the_size_of_its_top_setback_is_refused_for_size() {
    let (mut doc, o) = drawn_box();
    try_blend(&mut doc, o, &rounded_upright(2.0)).unwrap();
    let result = try_blend(&mut doc, o, &back_chamfer());
    let obj = doc.object(o).unwrap();
    assert_valid_solid(obj);
    assert!(
        !(on_run(obj, 60.0, 38.0) && on_run(obj, 59.0, 40.0)),
        "built the other way round: 2 mm down the back wall and 1 mm in on the top"
    );
    assert!(
        matches!(
            result,
            Err(DocumentError::Blend(BlendError::RadiusTooLarge { .. }))
        ),
        "not refused for its size: {result:?}"
    );
}

#[test]
#[ignore = "open defect: a chamfer cannot run round a round no larger than its setback, which needs a rail of radius 0"]
fn a_named_wall_chamfer_builds_round_a_round_the_size_of_its_top_setback() {
    assert_first_length_on_the_back_wall(2.0);
}
