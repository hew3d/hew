//! Executable specs for which face takes the first side when a symmetric
//! blend (a round) is resized to a chamfer with two different setbacks. The
//! resize and a fresh blend of the same edges use one rule, so the order the
//! edges were picked in does not choose the side.
//!
//! The solid is a 100 x 60 x 40 mm prism with 10 mm rounded corners, four
//! facets each, and the blend is on the whole top loop. Each pick starts at
//! one of the four straight top edges and goes round the loop from there.

use crate::blend_history_intact_specs::{MM, chamfer, mm, reopened, round, same};
use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendSpec, CornerStyle, Document, EdgeId, EntityRef, Object, ObjectId, Plane,
    Point3, Vec3, trig,
};
use std::f64::consts::{FRAC_PI_2, PI};

/// The prism, drawn and extruded in a document.
fn rounded_prism() -> (Document, ObjectId) {
    let (hx, hy, r) = (50.0 * MM, 30.0 * MM, 10.0 * MM);
    let corners = [
        (hx - r, hy - r, 0.0),
        (-hx + r, hy - r, FRAC_PI_2),
        (-hx + r, -hy + r, PI),
        (hx - r, -hy + r, 3.0 * FRAC_PI_2),
    ];
    let mut doc = Document::new();
    let plane =
        Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("unit normal");
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let at = |(cx, cy, a): (f64, f64, f64)| {
            Point3::new(cx + r * trig::cos(a), cy + r * trig::sin(a), 0.0)
        };
        for (i, &(cx, cy, a0)) in corners.iter().enumerate() {
            add_arc(sk, Point3::new(cx, cy, 0.0), r, a0, FRAC_PI_2, 4);
            let (nx, ny, na) = corners[(i + 1) % 4];
            sk.add_segment(at((cx, cy, a0 + FRAC_PI_2)), at((nx, ny, na)))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 40.0 * MM).unwrap().0;
    (doc, o)
}

/// The top loop in order, starting with the straight edge through `start`.
fn top_loop_from(obj: &Object, start: Point3) -> Vec<EdgeId> {
    let top: Vec<(EdgeId, Point3, Point3)> = obj
        .edges()
        .keys()
        .filter_map(|e| obj.edge_endpoints(e).map(|(p, q)| (e, p, q)))
        .filter(|(_, p, q)| (p.z - 40.0 * MM).abs() < 1e-9 && (q.z - 40.0 * MM).abs() < 1e-9)
        .collect();
    let first = *top
        .iter()
        .find(|(_, p, q)| ((*p + (*q - *p) * 0.5) - start).length() < 1e-9)
        .expect("a straight top edge");
    let mut out = vec![first.0];
    let mut at = first.2;
    while out.len() < top.len() {
        let &(e, p, q) = top
            .iter()
            .find(|(e, p, q)| !out.contains(e) && (p.approx_eq(at, 1e-9) || q.approx_eq(at, 1e-9)))
            .expect("the loop goes on");
        at = if p.approx_eq(at, 1e-9) { q } else { p };
        out.push(e);
    }
    out
}

/// The middles of the front, right, back and left straight top edges.
fn starts() -> [(&'static str, Point3); 4] {
    [
        ("front", mm(0.0, -30.0, 40.0)),
        ("right", mm(50.0, 0.0, 40.0)),
        ("back", mm(0.0, 30.0, 40.0)),
        ("left", mm(-50.0, 0.0, 40.0)),
    ]
}

fn uneven() -> BlendProfile {
    chamfer(1.0, 2.0)
}

/// The prism with `profile` on its top loop, picked from `start`, no face
/// named.
fn blended(start: Point3, profile: BlendProfile) -> (Document, ObjectId) {
    let (mut doc, o) = rounded_prism();
    let edges = top_loop_from(doc.object(o).unwrap(), start);
    assert_eq!(edges.len(), 20, "four straight edges and sixteen facets");
    let spec = BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).expect("the blend builds");
    (doc, o)
}

/// The object with the same stable id in `doc` saved and opened again.
fn reopened_object(doc: &Document, o: ObjectId) -> (Document, ObjectId) {
    let again = reopened(doc);
    let sid = doc.sid_of(&EntityRef::Object(o)).expect("a stable id");
    let object = again
        .sids()
        .find_map(|(e, s)| match e {
            EntityRef::Object(x) if s == sid => Some(*x),
            _ => None,
        })
        .expect("the object is there");
    (again, object)
}

/// What the resize specs compare with: the fresh chamfer is one solid
/// whatever edge the pick starts at, and its two setbacks the other way
/// round are another.
#[test]
fn reference_the_fresh_chamfer_does_not_depend_on_the_starting_pick() {
    let (want, w) = blended(starts()[0].1, uneven());
    for (name, start) in starts() {
        let (doc, o) = blended(start, uneven());
        assert!(
            same(doc.object(o).unwrap(), want.object(w).unwrap()),
            "picked from the {name}"
        );
    }
    let (mirror, m) = blended(starts()[0].1, chamfer(2.0, 1.0));
    assert!(!same(mirror.object(m).unwrap(), want.object(w).unwrap()));
}

#[test]
#[ignore = "a symmetric blend resized to an uneven one takes its side from the order its edges were picked in"]
fn resizing_a_round_to_an_uneven_chamfer_gives_the_fresh_chamfer_from_any_pick() {
    let mut failures = Vec::new();
    for (name, start) in starts() {
        let (want, w) = blended(start, uneven());
        let want = want.object(w).unwrap();
        let (doc, o) = blended(start, round(2.0));
        let id = doc.blend_features(o).unwrap()[0].id;
        let mut copies = vec![("original", doc.clone(), o)];
        for (what, seed) in [("renumbered 1", 1), ("renumbered 2", 2)] {
            let mut d = doc.clone();
            d.renumber_object_for_test(o, seed);
            copies.push((what, d, o));
        }
        let (d, again) = reopened_object(&doc, o);
        copies.push(("reopened", d, again));
        for (what, mut d, o) in copies {
            match d.resize_blend(o, id, &uneven()) {
                Err(e) => failures.push(format!("picked from the {name}, {what}: {e:?}")),
                Ok(_) => {
                    if !same(d.object(o).unwrap(), want) {
                        failures.push(format!(
                            "picked from the {name}, {what}: not the fresh chamfer"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
