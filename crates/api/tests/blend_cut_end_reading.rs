//! Where a round may be cut off by the plane of a face it ends against, and
//! how the cut reads.
//!
//! The cut curve leaves the surface tangent at one end and creases it ever
//! harder toward the other. Where the two faces part by more than any facet
//! step of a rail, every piece of that curve reads as the crease it is, the
//! slivers the cut leaves among them. A face that carries one of the round's
//! side faces on smoothly is no face to cut against: the pick is refused.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{EdgeSmoothness, Point3};
use serde_json::{Value, json};

mod common;
use common::*;

/// Past this angle between the two faces an edge along the cut is no
/// tangency the facets approximate: the strips here turn at most 15 degrees
/// from one facet to the next.
const CREASE_DEGREES: f64 = 20.0;

fn mm(p: [f64; 3]) -> Value {
    json!([p[0] * 1e-3, p[1] * 1e-3, p[2] * 1e-3])
}

fn public(s: &Session, id: kernel::ObjectId) -> String {
    let entity = kernel::EntityRef::Object(id);
    let sid = s
        .doc
        .sid_of(&entity)
        .expect("a live object has a stable id");
    api::ids::public_id(&entity, sid)
}

/// Builds the corpus model and rounds each `(locator, radius in mm)` in turn,
/// the edge alone.
fn rounded(model: &str, calls: &[(Value, f64)]) -> (Session, kernel::ObjectId) {
    let path = corpus_dir().join(format!("{model}.json"));
    let text = std::fs::read_to_string(&path).unwrap();
    let parsed: Model = serde_json::from_str(&text).unwrap();
    let mut s = Session::build(&parsed, model);
    let id = s.doc.live_object_ids()[0];
    let public = public(&s, id);
    for (locator, radius) in calls {
        let mut locator = locator.clone();
        locator["object"] = json!(public);
        let params = json!({"edges": [locator], "propagate": "none", "radius": radius * 1e-3});
        match s.call("hew.solid.fillet", params) {
            Called::Ok(_) => {}
            Called::Refused(code, detail) => panic!("{model}: refused {code} {detail}"),
            Called::Broken(why) => panic!("{model}: {why}"),
        }
    }
    (s, id)
}

/// The creases along the cut in the plane `coordinate[axis] == at` (mm) that
/// do not read `Hard`, and how many creases there are.
fn smooth_creases(s: &Session, id: kernel::ObjectId, axis: usize, at: f64) -> (Vec<String>, usize) {
    let obj = s.doc.object(id).expect("the rounded object");
    let coordinate = |p: Point3| [p.x, p.y, p.z][axis] * 1e3;
    let in_plane = |p: Point3| (coordinate(p) - at).abs() < 1e-6;
    let mut wrong = Vec::new();
    let mut creases = 0;
    for edge in obj.edges().keys() {
        let (p, q) = obj.edge_endpoints(edge).expect("a live edge");
        if !(in_plane(p) && in_plane(q)) {
            continue;
        }
        let Some((a, b)) = obj.edge_faces_for_test(edge) else {
            continue;
        };
        let (fa, fb) = (&obj.faces()[a], &obj.faces()[b]);
        // A facet of the round against the face that cut it, which lies in
        // the plane and belongs to no blend.
        let (strip, wall) = match (fa.blend, fb.blend) {
            (Some(_), None) => (fa, fb),
            (None, Some(_)) => (fb, fa),
            _ => continue,
        };
        let wn = wall.plane.normal();
        if [wn.x, wn.y, wn.z][axis].abs() < 1.0 - 1e-9 {
            continue;
        }
        let cos_angle = strip.plane.normal().dot(wn).clamp(-1.0, 1.0);
        let degrees = kernel::trig::acos(cos_angle).to_degrees();
        if degrees <= CREASE_DEGREES {
            continue;
        }
        creases += 1;
        let reads = obj.edge_smoothness(edge);
        if reads != EdgeSmoothness::Hard {
            let at = |p: Point3| format!("({:.3},{:.3},{:.3})", p.x * 1e3, p.y * 1e3, p.z * 1e3);
            wrong.push(format!(
                "{} - {}: {degrees:.1} degrees reads {reads:?}",
                at(p),
                at(q)
            ));
        }
    }
    (wrong, creases)
}

/// One half-circle end of the slot's top rim, picked alone: at both its ends
/// the slot's straight wall carries the arc's wall on smoothly, so there is
/// no end face to cut the round against, and the pick is refused at one of
/// those corners with the model left as it was.
#[test]
fn a_slot_end_round_alone_refuses_where_the_straight_wall_carries_on() {
    // Each end arc, named by its first facet, and the x of its two corners.
    for (from, to, corner_x) in [
        ([30.0, 40.0, 30.0], [30.0684, 38.9558, 30.0], 38.0),
        ([90.0, 40.0, 30.0], [89.9316, 38.9558, 30.0], 82.0),
    ] {
        for radius in [0.2, 0.5, 1.0] {
            let what = format!("slot end at x = {corner_x} mm, {radius} mm");
            let (mut s, id) = rounded("slotted-box", &[]);
            let before = s.doc.state_hash();
            let locator = json!({"object": public(&s, id), "from": mm(from), "to": mm(to)});
            let params = json!({"edges": [locator], "propagate": "none", "radius": radius * 1e-3});
            match s.call("hew.solid.fillet", params) {
                Called::Refused(code, detail) => {
                    assert_eq!(code, "unsupported_vertex", "{what}: {detail}");
                    let at: Vec<f64> = (0..3)
                        .map(|i| detail["at"][i].as_f64().expect("the corner") * 1e3)
                        .collect();
                    assert!(
                        (at[0] - corner_x).abs() < 1e-6
                            && ((at[1] - 32.0).abs() < 1e-6 || (at[1] - 48.0).abs() < 1e-6)
                            && (at[2] - 30.0).abs() < 1e-6,
                        "{what}: refused at {at:?}"
                    );
                }
                Called::Ok(_) => panic!("{what}: built"),
                Called::Broken(why) => panic!("{what}: {why}"),
            }
            assert_eq!(s.doc.state_hash(), before, "{what}: the model changed");
        }
    }
}

/// A chamfer of the same half-circle end has no end face either, and is
/// refused the same way.
#[test]
fn a_slot_end_chamfer_alone_refuses_where_the_straight_wall_carries_on() {
    // Each end arc, named by its first facet, and the x of its two corners.
    for (from, to, corner_x) in [
        ([30.0, 40.0, 30.0], [30.0684, 38.9558, 30.0], 38.0),
        ([90.0, 40.0, 30.0], [89.9316, 38.9558, 30.0], 82.0),
    ] {
        for distance in [0.2, 0.5, 1.0] {
            let what = format!("slot end at x = {corner_x} mm, {distance} mm chamfer");
            let (mut s, id) = rounded("slotted-box", &[]);
            let before = s.doc.state_hash();
            let locator = json!({"object": public(&s, id), "from": mm(from), "to": mm(to)});
            let params =
                json!({"edges": [locator], "propagate": "none", "distance": distance * 1e-3});
            match s.call("hew.solid.chamfer", params) {
                Called::Refused(code, detail) => {
                    assert_eq!(code, "unsupported_vertex", "{what}: {detail}");
                    let at: Vec<f64> = (0..3)
                        .map(|i| detail["at"][i].as_f64().expect("the corner") * 1e3)
                        .collect();
                    assert!(
                        (at[0] - corner_x).abs() < 1e-6
                            && ((at[1] - 32.0).abs() < 1e-6 || (at[1] - 48.0).abs() < 1e-6)
                            && (at[2] - 30.0).abs() < 1e-6,
                        "{what}: refused at {at:?}"
                    );
                }
                Called::Ok(_) => panic!("{what}: built"),
                Called::Broken(why) => panic!("{what}: {why}"),
            }
            assert_eq!(s.doc.state_hash(), before, "{what}: the model changed");
        }
    }
}

/// An upright edge of the boss rounded after the base edge beside it: the
/// upright round runs on over the base round's end and the plate cuts it.
#[test]
fn an_upright_round_over_a_base_round_creases_the_plate_all_along_the_cut() {
    for (base, base_radius, upright, upright_radius) in [
        ([-10.0, 0.0, 4.0], 0.5, [-10.0, 10.0, 6.5], 1.0),
        ([-10.0, 0.0, 4.0], 1.0, [-10.0, -10.0, 6.5], 1.0),
    ] {
        let (s, id) = rounded(
            "square-boss",
            &[
                (json!({"at": mm(base)}), base_radius),
                (json!({"at": mm(upright)}), upright_radius),
            ],
        );
        let (wrong, creases) = smooth_creases(&s, id, 2, 4.0);
        assert!(creases > 0, "no crease along the cut on the plate");
        assert!(
            wrong.is_empty(),
            "base {base_radius} mm then upright {upright_radius} mm: {wrong:#?}"
        );
    }
}

/// The corner the reading specs below look at: the base edge of the wall
/// x = 10, then the upright edge at the end of that round.
fn boss_corner(base_radius: f64, upright_radius: f64) -> (Session, kernel::ObjectId) {
    rounded(
        "square-boss",
        &[
            (json!({"at": mm([10.0, 0.0, 4.0])}), base_radius),
            (json!({"at": mm([10.0, -10.0, 6.5])}), upright_radius),
        ],
    )
}

/// The edges of `obj` on the cut along the plate: a facet of a round
/// against a face of no blend, both ends at z = 4 mm.
fn plate_cut(obj: &kernel::topo::Object) -> Vec<kernel::ids::EdgeId> {
    obj.edges()
        .keys()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).expect("a live edge");
            let (a, b) = obj.edge_faces_for_test(e).expect("two faces");
            let (a, b) = (&obj.faces()[a], &obj.faces()[b]);
            [p, q].iter().all(|p| (p.z * 1e3 - 4.0).abs() < 1e-6)
                && a.blend.is_some() != b.blend.is_some()
                && [a, b]
                    .iter()
                    .any(|f| f.blend.is_none() && f.plane.normal().z > 0.5)
                && [a, b]
                    .iter()
                    .any(|f| f.blend.is_some() && f.surface.is_none())
        })
        .collect()
}

/// The upright round cut off by the plate reads as the kernel reads it, at
/// equal radii and with either one the larger.
#[test]
fn an_upright_round_cut_off_by_the_plate_reads_right_on_every_edge() {
    for (base, upright) in [(1.0, 1.0), (1.0, 0.5), (0.5, 1.0)] {
        let (s, id) = boss_corner(base, upright);
        let obj = s.doc.object(id).expect("the rounded object");
        assert_eq!(
            edge_reading::check_edge_classes(obj, None),
            None,
            "base {base} mm, upright {upright} mm"
        );
    }
}

/// `obj` built again from its polygons, with the vertex at `from` put at
/// `to`; every face keeps its claim and blend tag and every edge its soft
/// mark. Positions in millimeters.
fn rebuilt(obj: &kernel::topo::Object, from: [f64; 3], to: [f64; 3]) -> kernel::topo::Object {
    let ids: Vec<_> = obj.vertices().keys().collect();
    let at = |v: kernel::ids::VertexId| ids.iter().position(|&x| x == v).expect("a vertex");
    let mut moved = 0;
    let positions: Vec<Point3> = ids
        .iter()
        .map(|&v| {
            let p = obj.vertices()[v].position;
            let near = (p - Point3::new(from[0] * 1e-3, from[1] * 1e-3, from[2] * 1e-3)).length();
            if near < 1e-8 {
                moved += 1;
                Point3::new(to[0] * 1e-3, to[1] * 1e-3, to[2] * 1e-3)
            } else {
                p
            }
        })
        .collect();
    assert_eq!(moved, 1, "one vertex at {from:?}");
    let ring = |l| -> Vec<usize> {
        obj.loop_half_edges(l)
            .map(|h| at(obj.half_edges()[h].origin))
            .collect()
    };
    let faces: Vec<_> = obj.faces().keys().collect();
    let outers: Vec<_> = faces
        .iter()
        .map(|&f| ring(obj.faces()[f].outer_loop))
        .collect();
    let holes: Vec<Vec<Vec<usize>>> = faces
        .iter()
        .map(|&f| {
            obj.faces()[f]
                .inner_loops
                .iter()
                .map(|&l| ring(l))
                .collect()
        })
        .collect();
    let mut out =
        kernel::topo::Object::from_polygons_with_holes_import_for_test(&positions, &outers, &holes)
            .expect("the same polygons");
    // The new object's face on the same vertices, by their indices.
    let sorted = |mut r: Vec<usize>| {
        r.sort_unstable();
        r
    };
    let index = |p: Point3| {
        positions
            .iter()
            .position(|&x| (x - p).length() < 1e-12)
            .expect("a position")
    };
    let new_faces: Vec<_> = out
        .faces()
        .iter()
        .map(|(id, f)| {
            (
                sorted(out.loop_positions(f.outer_loop).map(index).collect()),
                id,
            )
        })
        .collect();
    let new_edges: Vec<_> = out
        .edges()
        .keys()
        .map(|e| {
            let (p, q) = out.edge_endpoints(e).expect("a live edge");
            (sorted(vec![index(p), index(q)]), e)
        })
        .collect();
    for (i, &f) in faces.iter().enumerate() {
        let key = sorted(outers[i].clone());
        let to = new_faces.iter().find(|x| x.0 == key).expect("the face").1;
        out.set_face_surface_for_test(to, obj.faces()[f].surface);
        out.set_face_blend_for_test(to, obj.faces()[f].blend);
    }
    for e in obj.edges().keys() {
        let (p, q) = obj.edge_endpoints(e).expect("a live edge");
        let key = sorted(vec![index_of(&ids, obj, p), index_of(&ids, obj, q)]);
        let to = new_edges.iter().find(|x| x.0 == key).expect("the edge").1;
        out.set_edge_soft_for_test(to, obj.edges()[e].soft);
    }
    out
}

/// The index in `ids` of the vertex of `obj` at `p`.
fn index_of(ids: &[kernel::ids::VertexId], obj: &kernel::topo::Object, p: Point3) -> usize {
    ids.iter()
        .position(|&v| (obj.vertices()[v].position - p).length() < 1e-12)
        .expect("a vertex")
}

/// A cut whose creases do not open steadily from the end where it leaves the
/// round to the end where it stands square is no plane cut of one round: one
/// vertex of the cut slid along the plate, which tips one facet back, and the
/// edges that could only be read as the cut's are refused again.
#[test]
fn a_cut_with_one_facet_tipped_back_is_still_refused() {
    let (s, id) = boss_corner(1.0, 1.0);
    let obj = s.doc.object(id).expect("the rounded object");
    // A corner of the cut shared by a triangle and a pentagon: it slides
    // along the pentagon's edge on the plate, so every face stays flat.
    let corner = [10.197_585_500, -9.707_106_781, 4.0];
    let neighbor = [10.422_649_731, -9.527_010_574, 4.0];
    let find = |want: [f64; 3]| {
        obj.vertices()
            .iter()
            .map(|(_, v)| [v.position.x * 1e3, v.position.y * 1e3, v.position.z * 1e3])
            .find(|p| (0..3).all(|i| (p[i] - want[i]).abs() < 1e-6))
            .expect("a corner of the cut")
    };
    let (corner, neighbor) = (find(corner), find(neighbor));
    let slid = |t: f64| std::array::from_fn(|i| corner[i] + (corner[i] - neighbor[i]) * t);

    // The same solid rebuilt reads clean, so what follows is the slide.
    let same = rebuilt(obj, corner, corner);
    assert_eq!(edge_reading::check_edge_classes(&same, None), None);

    let wrong = rebuilt(obj, corner, slid(0.45));
    wrong.validate().expect("a valid solid");
    let refused: Vec<_> = plate_cut(&wrong)
        .into_iter()
        .filter(|&e| edge_reading::expected_reading(&wrong, e, None).is_err())
        .collect();
    assert!(
        refused.len() >= 4,
        "only {} edges of the tipped cut are refused: {:?}",
        refused.len(),
        edge_reading::check_edge_classes(&wrong, None)
    );
}

/// A cut is read only where the round leaves it tangent: with the claim
/// taken off the facets it leaves, so that nothing there is tangent to the
/// plate, the edges of the cut are refused again.
#[test]
fn a_cut_that_leaves_no_face_tangent_is_still_refused() {
    let (s, id) = boss_corner(1.0, 1.0);
    let mut obj = s.doc.object(id).expect("the rounded object").clone();
    let claimed: Vec<_> = obj
        .faces()
        .iter()
        .filter(|(_, f)| {
            f.blend.is_some()
                && f.surface.is_some()
                && obj
                    .loop_positions(f.outer_loop)
                    .any(|p| (p.x * 1e3 - 11.0).abs() < 1e-6 && (p.y * 1e3 + 9.0).abs() < 1e-6)
        })
        .map(|(id, _)| id)
        .collect();
    assert!(
        !claimed.is_empty(),
        "the base round's facet at the cut's end"
    );
    for f in claimed {
        obj.set_face_surface_for_test(f, None);
    }
    assert!(
        plate_cut(&obj)
            .into_iter()
            .any(|e| edge_reading::expected_reading(&obj, e, None).is_err()),
        "the cut reads with nothing tangent at its end"
    );
}

/// A cut is one cut across one round: with a seam of the strip along it made
/// a hard edge, the pieces are not joined, and are refused again.
#[test]
fn a_cut_broken_by_a_hard_seam_is_still_refused() {
    let (s, id) = boss_corner(1.0, 1.0);
    let mut obj = s.doc.object(id).expect("the rounded object").clone();
    let on_cut: Vec<_> = plate_cut(&obj)
        .into_iter()
        .flat_map(|e| {
            let (p, q) = obj.edge_endpoints(e).expect("a live edge");
            [p, q]
        })
        .collect();
    let seams: Vec<_> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).expect("a live edge");
            obj.edges()[e].soft
                && [p, q]
                    .iter()
                    .any(|x| on_cut.iter().any(|y| (*x - *y).length() < 1e-12))
        })
        .collect();
    assert!(!seams.is_empty(), "seams of the strip at the cut");
    for e in seams {
        obj.set_edge_soft_for_test(e, false);
    }
    assert!(
        plate_cut(&obj)
            .into_iter()
            .any(|e| edge_reading::expected_reading(&obj, e, None).is_err()),
        "the cut reads with its seams made hard"
    );
}
