//! How the short pieces of an upright round's rail on a base round read,
//! beside the plate that cuts both: the facets there are cut off their
//! surface and claim none, so the reading check borrows the claim of the
//! facets beside them.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{EdgeSmoothness, Point3};
use serde_json::{Value, json};

mod common;
use common::edge_reading::{EdgeReads, expected_reading, reading_problem};
use common::*;

fn mm(p: [f64; 3]) -> Value {
    json!([p[0] * 1e-3, p[1] * 1e-3, p[2] * 1e-3])
}

/// The square boss with the base edge of the wall y = -10 rounded, then the
/// upright edge at the end of that round, each alone.
fn boss_corner(base: f64, upright: f64) -> kernel::topo::Object {
    let path = corpus_dir().join("square-boss.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let parsed: Model = serde_json::from_str(&text).unwrap();
    let mut s = Session::build(&parsed, "square-boss");
    let id = s.doc.live_object_ids()[0];
    let entity = kernel::EntityRef::Object(id);
    let sid = s.doc.sid_of(&entity).expect("a stable id");
    let public = api::ids::public_id(&entity, sid);
    for (at, radius) in [([0.0, -10.0, 4.0], base), ([10.0, -10.0, 6.5], upright)] {
        let params = json!({
            "edges": [{"object": public, "at": mm(at)}],
            "propagate": "none",
            "radius": radius * 1e-3,
        });
        match s.call("hew.solid.fillet", params) {
            Called::Ok(_) => {}
            Called::Refused(code, detail) => panic!("refused {code} {detail}"),
            Called::Broken(why) => panic!("{why}"),
        }
    }
    s.doc.object(id).expect("the rounded object").clone()
}

/// The pieces of the upright round's rail that the plate cuts into: (base
/// size, upright size, ends), in millimeters to the nearest micrometer.
type ShortPiece = (f64, f64, [f64; 3], [f64; 3]);

const SHORT_RAIL_PIECES: [ShortPiece; 4] = [
    (1.0, 0.5, [9.5, -11.0, 4.0], [9.5, -10.741, 4.034]),
    (1.0, 1.0, [9.0, -11.0, 4.0], [9.0, -10.741, 4.034]),
    (0.5, 1.0, [9.0, -10.5, 4.0], [9.0, -10.371, 4.017]),
    (0.5, 1.0, [9.0, -10.371, 4.017], [9.0, -10.25, 4.067]),
];

fn near(p: Point3, w: [f64; 3]) -> bool {
    [p.x, p.y, p.z]
        .iter()
        .zip(w)
        .all(|(p, w)| (p * 1e3 - w).abs() < 1e-3)
}

fn edge_near(obj: &kernel::topo::Object, a: [f64; 3], b: [f64; 3]) -> kernel::ids::EdgeId {
    obj.edges()
        .keys()
        .find(|&e| {
            let (p, q) = obj.edge_endpoints(e).expect("a live edge");
            (near(p, a) && near(q, b)) || (near(p, b) && near(q, a))
        })
        .unwrap_or_else(|| panic!("no edge from {a:?} to {b:?}"))
}

/// The facet of `edge` with no claim, then the claimed one.
fn sides(
    obj: &kernel::topo::Object,
    edge: kernel::ids::EdgeId,
) -> (kernel::ids::FaceId, kernel::ids::FaceId) {
    let (a, b) = obj.edge_faces_for_test(edge).expect("two faces");
    let (bare, claimed) = if obj.faces()[a].surface.is_none() {
        (a, b)
    } else {
        (b, a)
    };
    assert!(obj.faces()[bare].surface.is_none(), "a facet with no claim");
    assert!(obj.faces()[claimed].surface.is_some(), "a claimed facet");
    (bare, claimed)
}

/// The claimed facets of the blend of `face`.
fn claimed_of_blend(
    obj: &kernel::topo::Object,
    face: kernel::ids::FaceId,
) -> Vec<kernel::ids::FaceId> {
    let id = obj.faces()[face].blend.expect("a blend facet").id;
    obj.faces()
        .iter()
        .filter(|(_, f)| f.surface.is_some() && f.blend.is_some_and(|b| b.id == id))
        .map(|(g, _)| g)
        .collect()
}

#[test]
fn the_check_reads_each_short_rail_piece_as_tangent() {
    for (base, upright, a, b) in SHORT_RAIL_PIECES {
        let obj = boss_corner(base, upright);
        let e = edge_near(&obj, a, b);
        sides(&obj, e);
        assert_eq!(
            expected_reading(&obj, e, None),
            Ok(Some(EdgeReads::Tangent)),
            "base {base} mm, upright {upright} mm: {a:?} - {b:?}"
        );
    }
}

/// Everywhere but on those pieces the kernel already agrees with the check,
/// so they are all that stands between these solids and a clean reading.
#[test]
fn the_kernel_and_the_check_part_on_the_short_rail_pieces_alone() {
    for (base, upright) in [(1.0, 0.5), (1.0, 1.0), (0.5, 1.0)] {
        let obj = boss_corner(base, upright);
        let short: Vec<_> = SHORT_RAIL_PIECES
            .iter()
            .filter(|p| p.0 == base && p.1 == upright)
            .map(|p| edge_near(&obj, p.2, p.3))
            .collect();
        for e in obj.edges().keys().filter(|e| !short.contains(e)) {
            let got = match obj.edge_smoothness(e) {
                EdgeSmoothness::Hard => EdgeReads::Hard,
                EdgeSmoothness::Seam => EdgeReads::Seam,
                EdgeSmoothness::Tangent => EdgeReads::Tangent,
            };
            assert_eq!(
                reading_problem(got, expected_reading(&obj, e, None)),
                None,
                "base {base} mm, upright {upright} mm: {:?}",
                obj.edge_endpoints(e)
            );
        }
    }
}

/// With no claimed facet left in the upright round there is no surface to
/// borrow, and the check says so rather than passing the edge.
#[test]
fn a_facet_with_no_claimed_sibling_cannot_be_judged() {
    for (base, upright, a, b) in SHORT_RAIL_PIECES {
        let mut obj = boss_corner(base, upright);
        let e = edge_near(&obj, a, b);
        let (bare, _) = sides(&obj, e);
        for f in claimed_of_blend(&obj, bare) {
            obj.set_face_surface_for_test(f, None);
        }
        let read = expected_reading(&obj, e, None);
        assert!(
            read.as_ref()
                .is_err_and(|why| why.starts_with("cannot judge")),
            "base {base} mm, upright {upright} mm: {a:?} - {b:?}: {read:?}"
        );
    }
}

/// With the base round's facet claiming a sphere through the same arc, which
/// meets the upright round at 45 degrees, the check reads a crease.
#[test]
fn the_check_reads_a_real_crease_across_a_facet_with_no_claim() {
    for (base, upright, a, b) in SHORT_RAIL_PIECES {
        let mut obj = boss_corner(base, upright);
        let e = edge_near(&obj, a, b);
        let (_, claimed) = sides(&obj, e);
        let Some(kernel::SurfaceRef::Cylinder {
            axis_point, radius, ..
        }) = obj.faces()[claimed].surface
        else {
            panic!("the base round's facet claims no cylinder");
        };
        let (p, _) = obj.edge_endpoints(e).expect("a live edge");
        obj.set_face_surface_for_test(
            claimed,
            Some(kernel::SurfaceRef::Sphere {
                center: Point3::new(p.x + radius, axis_point.y, axis_point.z),
                radius: radius * std::f64::consts::SQRT_2,
            }),
        );
        assert_eq!(
            expected_reading(&obj, e, None),
            Ok(Some(EdgeReads::Hard)),
            "base {base} mm, upright {upright} mm: {a:?} - {b:?}"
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

/// A solid whose lowest facet beside the rail is tipped well past the
/// strip's own turn is wrong, and is not passed: the two surfaces the check
/// reads by are still tangent there, and the facet is a visible crease.
#[test]
fn a_solid_with_the_lowest_rail_facet_tipped_is_still_rejected() {
    let obj = boss_corner(0.5, 1.0);
    let (_, _, a, b) = SHORT_RAIL_PIECES[2];
    let e = edge_near(&obj, a, b);
    let (bare, _) = sides(&obj, e);
    // The triangle's corner on the plate away from the rail slides along the
    // edge it shares with the facet above, so every other face stays flat.
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[bare].outer_loop).collect();
    assert_eq!(ring.len(), 3, "the lowest piece is on a triangle");
    let corner = *ring
        .iter()
        .find(|p| (p.x * 1e3 - 9.0).abs() > 1e-3)
        .expect("a corner off the rail");
    let next = obj
        .vertices()
        .iter()
        .map(|(_, v)| v.position)
        .find(|&p| near(p, [9.2588, -10.3234, 4.0]) || near(p, [9.259, -10.323, 4.0]))
        .expect("the next corner of the cut");
    let in_mm = |p: Point3| [p.x * 1e3, p.y * 1e3, p.z * 1e3];
    let (c, n) = (in_mm(corner), in_mm(next));
    let slid = std::array::from_fn(|i| c[i] + (c[i] - n[i]) * 0.9);

    let wrong = rebuilt(&obj, c, slid);
    wrong.validate().expect("a valid solid");
    let e = edge_near(&wrong, a, b);
    assert_eq!(wrong.edge_smoothness(e), EdgeSmoothness::Hard);
    assert!(
        reading_problem(EdgeReads::Hard, expected_reading(&wrong, e, None)).is_some(),
        "the tipped facet's rail passes: {:?}",
        expected_reading(&wrong, e, None)
    );
    assert!(common::edge_reading::check_edge_classes(&wrong, None).is_some());
}
