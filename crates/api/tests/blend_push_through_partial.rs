//! Push/Pull beside a blend that cuts away part of the blend's edges, or
//! that the blend cannot follow.
//!
//! The result is the part without the blends pushed the same way, then each
//! blend that can be put back made fresh on it: a partly cut one on the
//! edges of its old run that are still there. A blend with stops or a
//! varying radius is not made again on part of its run. A blend that cannot
//! be put back is removed, tags and record. Only a push the part without
//! the blends refuses is refused.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{EntityRef, KernelOp, Object, ObjectId, Point3};
use serde_json::{Value, json};

mod common;
use common::*;

const MM: f64 = 1e-3;

#[derive(Debug, Clone, Copy)]
enum Kind {
    Round,
    Chamfer,
}

impl Kind {
    fn call(self, s: &mut Session, edges: Value, size: f64, extra: Value) -> Called {
        let (method, key) = match self {
            Kind::Round => ("hew.solid.fillet", "radius"),
            Kind::Chamfer => ("hew.solid.chamfer", "distance"),
        };
        let mut params = json!({"edges": edges});
        params[key] = json!(size);
        if let Some(extra) = extra.as_object() {
            for (k, v) in extra {
                params[k] = v.clone();
            }
        }
        s.call(method, params)
    }
}

fn ok(called: Called, what: &str) -> Value {
    match called {
        Called::Ok(v) => v,
        Called::Refused(code, detail) => panic!("{what}: refused {code} {detail}"),
        Called::Broken(why) => panic!("{what}: {why}"),
    }
}

fn public(s: &Session, id: ObjectId) -> String {
    let entity = EntityRef::Object(id);
    let sid = s
        .doc
        .sid_of(&entity)
        .expect("a live object has a stable id");
    api::ids::public_id(&entity, sid)
}

/// The only solid of a freshly built model.
fn only(s: &Session) -> (ObjectId, String) {
    let ids = s.doc.live_object_ids();
    assert_eq!(ids.len(), 1, "one solid");
    (ids[0], public(s, ids[0]))
}

fn corpus(name: &str) -> Session {
    let path = corpus_dir().join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    Session::build(&model, name)
}

fn on_ground(x: f64, y: f64) -> Value {
    json!([x * MM, y * MM, 0.0])
}

/// A closed outline drawn on the ground and extruded 10 mm, with `hole`
/// (two corners of a rectangle inside it) left open.
fn slab(outline: &[(f64, f64)], hole: Option<[(f64, f64); 2]>) -> Session {
    let mut s = Session::new();
    let points: Vec<Value> = outline
        .iter()
        .chain(outline.first())
        .map(|&(x, y)| on_ground(x, y))
        .collect();
    let line = ok(
        s.call(
            "hew.sketch.draw_line",
            json!({"plane": {"ground": true}, "points": points}),
        ),
        "the outline",
    );
    if let Some([a, b]) = hole {
        ok(
            s.call(
                "hew.sketch.draw_rect",
                json!({
                    "plane": {"sketch": line["sketch"]},
                    "corner_a": on_ground(a.0, a.1),
                    "corner_b": on_ground(b.0, b.1),
                }),
            ),
            "the hole",
        );
    }
    ok(
        s.call(
            "hew.solid.extrude",
            json!({"region": line["region_id"], "distance": 10.0 * MM}),
        ),
        "extrude",
    );
    s
}

/// A square ring, 60 mm outside and 20 mm inside, with a 6 mm lug standing
/// out 6 mm from its +x side.
fn lugged_ring() -> Session {
    slab(
        &[
            (-30.0, -30.0),
            (30.0, -30.0),
            (30.0, -3.0),
            (36.0, -3.0),
            (36.0, 3.0),
            (30.0, 3.0),
            (30.0, 30.0),
            (-30.0, 30.0),
        ],
        Some([(-10.0, -10.0), (10.0, 10.0)]),
    )
}

/// An L-shaped slab: a 40 mm arm along x and one along y, both 10 mm wide.
fn ell() -> Session {
    slab(
        &[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (10.0, 10.0),
            (10.0, 40.0),
            (0.0, 40.0),
        ],
        None,
    )
}

type Segment = (Point3, Point3);

/// The edges of the rim of the level top face at height `z`, its holes'
/// included.
fn top_rim(obj: &Object, z: f64) -> Vec<Segment> {
    rim_loops(obj, z, true)
}

/// The edges of the outer loop alone of the level top face at height `z`:
/// the rim a face locator names.
fn face_rim(obj: &Object, z: f64) -> Vec<Segment> {
    rim_loops(obj, z, false)
}

fn rim_loops(obj: &Object, z: f64, holes: bool) -> Vec<Segment> {
    let top = obj
        .faces()
        .values()
        .find(|f| {
            f.plane.normal().z > 1.0 - 1e-9
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|p| (p.z - z).abs() < 1e-9)
        })
        .expect("a level top face");
    std::iter::once(top.outer_loop)
        .chain(top.inner_loops.iter().copied().filter(|_| holes))
        .flat_map(|l| {
            let ring: Vec<Point3> = obj.loop_positions(l).collect();
            (0..ring.len())
                .map(|i| (ring[i], ring[(i + 1) % ring.len()]))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The midpoints of the creases of `obj` that lie along one of `segments`.
fn surviving(obj: &Object, segments: &[Segment]) -> Vec<Point3> {
    obj.edges()
        .keys()
        .filter_map(|e| {
            let (p, q) = obj.edge_endpoints(e)?;
            let (x, y) = obj.edge_faces_for_test(e)?;
            let (n, m) = (obj.faces()[x].plane.normal(), obj.faces()[y].plane.normal());
            if n.dot(m) > 1.0 - 1e-9 {
                return None;
            }
            let along = segments.iter().any(|&(a, b)| {
                let len = (b - a).length();
                let d = (b - a).normalized().unwrap();
                let off = |r: Point3| ((r - a) - d * (r - a).dot(d)).length();
                let (s, t) = ((p - a).dot(d), (q - a).dot(d));
                off(p) < 1e-9 && off(q) < 1e-9 && s.max(t).min(len) - s.min(t).max(0.0) > 1e-9
            });
            along.then(|| Point3::ORIGIN + (p.to_vec() + q.to_vec()) * 0.5)
        })
        .collect()
}

/// A push that cuts away part of a blended top rim.
struct Cut {
    build: fn() -> Session,
    /// A point on the level top face whose rim is blended.
    top: [f64; 3],
    /// A point on the face pushed, and how far.
    face: [f64; 3],
    distance: f64,
    /// How many edges of the rim the push leaves, whole or shortened.
    left: usize,
}

/// A side wall of a 16-sided prism pushed through and past the wall across
/// from it: two of the sixteen rim edges go and the prism falls in two.
const PRISM: Cut = Cut {
    build: || corpus("prism-16-sides"),
    top: [0.0, 0.0, 30.0 * MM],
    face: [19.238_795_325 * MM, 3.826_834_324 * MM, 15.0 * MM],
    distance: -50.0 * MM,
    left: 14,
};

/// The end of the lug pushed back through the +x side of the ring into the
/// hole: the lug's three rim edges go, one edge of the hole's rim is cut in
/// two, and what is left of the rim is two separate runs on one solid.
const RING: Cut = Cut {
    build: lugged_ring,
    top: [20.0 * MM, 20.0 * MM, 10.0 * MM],
    face: [36.0 * MM, 0.0, 5.0 * MM],
    distance: -30.0 * MM,
    left: 10,
};

/// The same cut with the blend on the top face's outer rim alone: the lug's
/// three edges go and the five others are left.
const RING_OUTER: Cut = Cut { left: 5, ..RING };

/// The blended push is the unblended solid pushed the same way with the
/// blend made fresh on the edges of the rim that are left: one blend a
/// piece, under its old id.
fn assert_goes_back_on_what_is_left(cut: &Cut, kind: Kind, size: f64) {
    let push = |s: &mut Session, id: &str| {
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": id, "at": cut.face}, "distance": cut.distance}),
        )
    };

    // The oracle.
    let mut sharp = (cut.build)();
    let (sharp_object, sharp_id) = only(&sharp);
    let rim = face_rim(sharp.doc.object(sharp_object).unwrap(), cut.top[2]);
    ok(push(&mut sharp, &sharp_id), "the sharp push");
    let mut found = 0;
    for id in sharp.doc.live_object_ids() {
        let mids = surviving(sharp.doc.object(id).unwrap(), &rim);
        if mids.is_empty() {
            continue;
        }
        found += mids.len();
        let name = public(&sharp, id);
        let edges: Vec<Value> = mids
            .iter()
            .map(|p| json!({"object": name, "at": [p.x, p.y, p.z]}))
            .collect();
        ok(
            kind.call(&mut sharp, json!(edges), size, json!({"propagate": "none"})),
            "the fresh blend on what is left",
        );
        let fresh = sharp.doc.blend_features(id).unwrap();
        assert!(fresh.len() == 1 && fresh[0].intact, "one fresh blend");
    }
    assert_eq!(found, cut.left, "edges of the rim left by the push");

    let mut s = (cut.build)();
    let (object, name) = only(&s);
    let face = json!([{"face": {"object": name, "at": cut.top}}]);
    ok(kind.call(&mut s, face, size, json!({})), "the rim blend");
    let features = s.doc.blend_features(object).unwrap();
    assert_eq!(features.len(), 1, "one blend");
    let blend = features[0].id;
    let before = s.doc.state_hash();
    ok(push(&mut s, &name), "the push beside the blend");

    let mut unmatched = sharp.doc.live_object_ids();
    let live = s.doc.live_object_ids();
    assert_eq!(live.len(), unmatched.len(), "as many pieces as the oracle");
    for id in live {
        let obj = s.doc.object(id).unwrap();
        obj.validate().expect("a valid object");
        assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
        let found = unmatched.iter().position(|&other| {
            kernel::same_geometry_for_test(
                obj,
                sharp.doc.object(other).unwrap(),
                kernel::tol::BLEND_VERIFY,
            )
        });
        let Some(found) = found else {
            panic!(
                "no piece of the oracle matches: volume {:?} mm3, {} faces",
                obj.volume().map(|v| v * 1e9),
                obj.faces().len()
            );
        };
        let other = unmatched.swap_remove(found);
        let expected = sharp.doc.blend_features(other).unwrap().len();
        let features = s.doc.blend_features(id).unwrap();
        assert_eq!(features.len(), expected, "one blend where edges are left");
        for f in features {
            assert_eq!(f.id, blend, "under its old id");
            assert!(f.intact, "intact");
        }
    }
    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(s.doc.state_hash(), before, "one undo step takes it back");
}

#[test]
fn a_sixteen_edge_rim_round_goes_back_on_the_fourteen_edges_a_through_cut_leaves() {
    assert_goes_back_on_what_is_left(&PRISM, Kind::Round, MM);
}

#[test]
fn a_sixteen_edge_rim_chamfer_goes_back_on_the_fourteen_edges_a_through_cut_leaves() {
    assert_goes_back_on_what_is_left(&PRISM, Kind::Chamfer, MM);
}

#[test]
fn a_five_millimeter_rim_round_goes_back_on_the_edges_a_through_cut_leaves() {
    assert_goes_back_on_what_is_left(&PRISM, Kind::Round, 5.0 * MM);
}

#[test]
fn a_five_millimeter_rim_chamfer_goes_back_on_the_edges_a_through_cut_leaves() {
    assert_goes_back_on_what_is_left(&PRISM, Kind::Chamfer, 5.0 * MM);
}

#[test]
fn a_closed_rim_round_the_cut_opens_goes_back_as_one_blend() {
    assert_goes_back_on_what_is_left(&RING_OUTER, Kind::Round, MM);
}

#[test]
fn a_closed_rim_chamfer_the_cut_opens_goes_back_as_one_blend() {
    assert_goes_back_on_what_is_left(&RING_OUTER, Kind::Chamfer, MM);
}

// ----------------------------------------------- a blend the face never met

/// The midpoints of the soft edges of `obj`, on every face.
fn soft_edges(obj: &Object) -> Vec<Point3> {
    obj.edges()
        .iter()
        .filter(|(_, e)| e.soft)
        .filter_map(|(id, _)| obj.edge_endpoints(id))
        .map(|(a, b)| a + (b - a) * 0.5)
        .collect()
}

/// Whether two lists of points match one for one.
fn same_points(a: &[Point3], b: &[Point3]) -> bool {
    let mut left = b.to_vec();
    a.len() == b.len()
        && a.iter().all(|p| {
            let found = left
                .iter()
                .position(|q| p.approx_eq(*q, kernel::tol::BLEND_VERIFY));
            found.map(|i| left.swap_remove(i)).is_some()
        })
}

fn volumes(s: &Session) -> Vec<f64> {
    s.doc
        .live_object_ids()
        .into_iter()
        .map(|id| s.doc.object(id).unwrap().volume().unwrap() * 1e9)
        .collect()
}

/// Volumes are given to a hundredth of a cubic millimeter.
fn assert_one_solid_of(s: &Session, volume: f64, what: &str) {
    let got = volumes(s);
    assert!(
        got.len() == 1 && (got[0] - volume).abs() < 0.01,
        "{what}: volumes {got:?} mm3, not one solid of {volume}"
    );
}

/// The plain kernel push of the face at `at`: cut or grown through where it
/// overshoots, a drawn sub-face extruded, else pushed.
fn plain_push(doc: &mut kernel::Document, at: [f64; 3], distance: f64) {
    let p = Point3::new(at[0], at[1], at[2]);
    let id = doc.live_object_ids()[0];
    let obj = doc.object(id).unwrap();
    let face = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, p))
        .expect("the face pushed");
    if obj.push_pull_overshoots(face, distance) {
        doc.push_pull_through(id, face, distance)
            .expect("the plain push through");
        return;
    }
    let op = if obj.is_flat_sub_face(face) {
        KernelOp::ExtrudeSubFace {
            sub_face: face,
            distance,
        }
    } else {
        KernelOp::PushPull { face, distance }
    };
    doc.apply_object_op(id, op).expect("the plain push");
}

/// The same solid, soft marks included.
fn assert_same_solid(s: &Session, oracle: &Session) {
    let (got, want) = (s.doc.live_object_ids(), oracle.doc.live_object_ids());
    assert_eq!((got.len(), want.len()), (1, 1), "one solid each");
    let got = s.doc.object(got[0]).unwrap();
    let want = oracle.doc.object(want[0]).unwrap();
    got.validate().expect("a valid object");
    assert_eq!(got.watertight(), kernel::WatertightState::Watertight);
    assert!(
        kernel::same_geometry_for_test(got, want, kernel::tol::BLEND_VERIFY)
            && same_points(&soft_edges(got), &soft_edges(want)),
        "not the oracle's solid: {:?} mm3, {} faces, {} soft edges; the oracle's {} faces, \
         {} soft edges",
        got.volume().map(|v| v * 1e9),
        got.faces().len(),
        soft_edges(got).len(),
        want.faces().len(),
        soft_edges(want).len()
    );
}

/// A hexagon prism, 25 mm tall, with its bottom rim blended at 20 mm and,
/// where `topped`, then its top rim at 1 mm; the top pushed down 10 mm. The
/// push does not meet the bottom blend's faces but cuts into the height it
/// needs, and 20 mm cannot be made on the 15 mm prism that is left. The
/// result is the shortened prism, the 20 mm blend removed and the 1 mm one
/// made again: never a cup inside a standing rim, never two pieces.
fn assert_the_far_blend_is_removed(kind: Kind, topped: bool, volume: f64) {
    let top = [0.0, 0.0, 25.0 * MM];
    let distance = -10.0 * MM;

    // The oracle: the plain kernel push of the unblended prism, then the
    // 1 mm blend made fresh on its top.
    let mut oracle = corpus("caps-opposite-hexagon");
    plain_push(&mut oracle.doc, top, distance);
    assert_one_solid_of(&oracle, 35_074.029, "the shortened prism");
    if topped {
        let (_, name) = only(&oracle);
        let face = json!([{"face": {"object": name, "at": [0.0, 0.0, 15.0 * MM]}}]);
        ok(
            kind.call(&mut oracle, face, MM, json!({})),
            "the fresh blend",
        );
    }
    assert_one_solid_of(&oracle, volume, "the oracle");

    let mut s = corpus("caps-opposite-hexagon");
    let (object, name) = only(&s);
    let bottom_rim = json!([{"face": {"object": name, "at": [0.0, 0.0, 0.0]}}]);
    ok(
        kind.call(&mut s, bottom_rim, 20.0 * MM, json!({})),
        "the bottom blend",
    );
    let features = s.doc.blend_features(object).unwrap();
    assert_eq!(features.len(), 1, "one blend");
    let bottom = features[0].id;
    let mut survivors = Vec::new();
    if topped {
        let top_rim = json!([{"face": {"object": name, "at": top}}]);
        ok(kind.call(&mut s, top_rim, MM, json!({})), "the top blend");
        let features = s.doc.blend_features(object).unwrap();
        assert_eq!(features.len(), 2, "two blends");
        let upper = features.iter().find(|f| f.id != bottom).unwrap().id;
        survivors.push(upper);
    }

    let (hash, depth) = (s.doc.state_hash(), s.doc.undo_depth());
    ok(
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": name, "at": top}, "distance": distance}),
        ),
        "the push",
    );
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo step");
    assert_one_solid_of(&s, volume, "the push");
    assert_same_solid(&s, &oracle);
    let id = s.doc.live_object_ids()[0];
    let obj = s.doc.object(id).unwrap();
    assert!(
        obj.faces()
            .values()
            .all(|f| f.blend.is_none_or(|t| survivors.contains(&t.id))),
        "a face keeps the removed blend's tag"
    );
    assert!(!obj.has_blend_record(bottom), "the removed blend's record");
    assert!(survivors.iter().all(|&b| obj.has_blend_record(b)));
    let left: Vec<_> = s
        .doc
        .blend_features(id)
        .unwrap()
        .into_iter()
        .map(|f| (f.id, f.intact))
        .collect();
    let want: Vec<_> = survivors.iter().map(|&b| (b, true)).collect();
    assert_eq!(left, want, "the surviving blends alone, intact");
    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(s.doc.state_hash(), hash, "one undo step takes it back");
}

#[test]
fn a_top_push_into_a_bottom_round_it_never_met_shortens_the_prism_and_keeps_the_top_round() {
    assert_the_far_blend_is_removed(Kind::Round, true, 35_034.146);
}

#[test]
fn a_top_push_into_a_bottom_chamfer_it_never_met_makes_one_piece_and_keeps_the_top_chamfer() {
    assert_the_far_blend_is_removed(Kind::Chamfer, true, 34_985.184);
}

#[test]
fn a_top_push_a_bottom_round_cannot_stay_under_makes_the_plain_prism() {
    assert_the_far_blend_is_removed(Kind::Round, false, 35_074.029);
}

#[test]
fn a_top_push_a_bottom_chamfer_cannot_stay_under_makes_the_plain_prism() {
    assert_the_far_blend_is_removed(Kind::Chamfer, false, 35_074.029);
}

// ------------------------------------- stops and varying radius, cut in part

/// Two edges of the L's top blended as one run with `extra` (stops, or
/// radius handles), then the end of the arm along x pushed by `distance`:
/// an edge goes or is shortened, and such a blend is not made again on part
/// of its run. The push succeeds: the L that never had the blend, pushed,
/// one solid of `volume` mm3.
fn assert_cut_in_part_removes(kind: Kind, extra: Value, beside: bool, distance: f64, volume: f64) {
    let end_at = [40.0 * MM, 5.0 * MM, 5.0 * MM];
    let mut oracle = ell();
    plain_push(&mut oracle.doc, end_at, distance);
    assert_one_solid_of(&oracle, volume, "the oracle");

    let mut s = ell();
    let (object, name) = only(&s);
    let edges = json!([
        {"object": name, "at": [20.0 * MM, 0.0, 10.0 * MM]},
        {"object": name, "at": [0.0, 20.0 * MM, 10.0 * MM]},
    ]);
    ok(kind.call(&mut s, edges, MM, extra), "the blend");
    assert_eq!(s.doc.blend_features(object).unwrap().len(), 1);
    let obj = s.doc.object(object).unwrap();
    let end = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(end_at[0], end_at[1], end_at[2])))
        .expect("the end of the arm along x");
    assert_eq!(
        obj.face_borders_blend(end),
        beside,
        "the end beside the blend"
    );
    let (hash, depth) = (s.doc.state_hash(), s.doc.undo_depth());
    ok(
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": name, "at": end_at}, "distance": distance}),
        ),
        "the push",
    );
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo step");
    assert_one_solid_of(&s, volume, "the push");
    assert_same_solid(&s, &oracle);
    let obj = s.doc.object(s.doc.live_object_ids()[0]).unwrap();
    assert!(obj.faces().values().all(|f| f.blend.is_none()), "no tags");
    assert!(
        (0..64).all(|n| !obj.has_blend_record(kernel::BlendId(n))),
        "no record"
    );
    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(s.doc.state_hash(), hash, "one undo step takes it back");
}

/// Stopped 2 mm short of the first end only.
fn one_stop() -> Value {
    json!({"stops": {"start": 2.0 * MM, "end": 0.0}})
}

/// Stopped 2 mm short of both ends, so the blend never meets the end of the
/// arm along x.
fn both_stops() -> Value {
    json!({"stops": {"start": 2.0 * MM, "end": 2.0 * MM}})
}

/// The radius grows to 2 mm at 40 mm along each edge.
fn swelling() -> Value {
    json!({"handles": [{"at": 40.0 * MM, "radius": 2.0 * MM}]})
}

macro_rules! cut_in_part {
    ($($name:ident: $kind:expr, $extra:expr, $beside:expr, $distance:expr, $volume:expr;)*) => {$(
        #[test]
        fn $name() {
            assert_cut_in_part_removes($kind, $extra, $beside, $distance * MM, $volume);
        }
    )*};
}

cut_in_part! {
    a_through_cut_of_part_of_a_stopped_round_removes_it:
        Kind::Round, one_stop(), true, -50.0, 3000.0;
    a_through_cut_of_part_of_a_stopped_chamfer_removes_it:
        Kind::Chamfer, one_stop(), true, -50.0, 3000.0;
    a_through_cut_from_a_face_beside_no_blend_of_part_of_a_stopped_round_removes_it:
        Kind::Round, both_stops(), false, -50.0, 3000.0;
    a_through_cut_from_a_face_beside_no_blend_of_part_of_a_stopped_chamfer_removes_it:
        Kind::Chamfer, both_stops(), false, -50.0, 3000.0;
    a_through_cut_of_part_of_a_varying_round_removes_it:
        Kind::Round, swelling(), true, -50.0, 3000.0;
    a_cut_short_of_the_corner_of_a_varying_round_removes_it:
        Kind::Round, swelling(), true, -20.0, 5000.0;
}

// ------------------------------------------------- edges named one by one

/// A square ring, 60 mm outside and 20 mm inside.
fn ring() -> Session {
    slab(
        &[(-30.0, -30.0), (30.0, -30.0), (30.0, 30.0), (-30.0, 30.0)],
        Some([(-10.0, -10.0), (10.0, 10.0)]),
    )
}

/// As [`assert_goes_back_on_what_is_left`], with the blend made on the rim
/// edges `rim` picks (each named, nothing propagated) rather than on the
/// top face's outer loop.
fn assert_named_edges_go_back(
    cut: &Cut,
    rim: fn(&Object, f64) -> Vec<Segment>,
    kind: Kind,
    size: f64,
) {
    let push = |s: &mut Session, id: &str| {
        s.call(
            "hew.solid.push_pull",
            json!({"face": {"object": id, "at": cut.face}, "distance": cut.distance}),
        )
    };
    let none = json!({"propagate": "none"});

    // The oracle.
    let mut sharp = (cut.build)();
    let (sharp_object, sharp_id) = only(&sharp);
    let segs = rim(sharp.doc.object(sharp_object).unwrap(), cut.top[2]);
    ok(push(&mut sharp, &sharp_id), "the sharp push");
    let mut found = 0;
    for id in sharp.doc.live_object_ids() {
        let mids = surviving(sharp.doc.object(id).unwrap(), &segs);
        if mids.is_empty() {
            continue;
        }
        found += mids.len();
        let name = public(&sharp, id);
        let edges: Vec<Value> = mids
            .iter()
            .map(|p| json!({"object": name, "at": [p.x, p.y, p.z]}))
            .collect();
        ok(
            kind.call(&mut sharp, json!(edges), size, none.clone()),
            "the fresh blend on what is left",
        );
        let fresh = sharp.doc.blend_features(id).unwrap();
        assert!(fresh.len() == 1 && fresh[0].intact, "one fresh blend");
    }
    assert_eq!(found, cut.left, "edges of the rim left by the push");

    let mut s = (cut.build)();
    let (object, name) = only(&s);
    let edges: Vec<Value> = segs
        .iter()
        .map(|&(a, b)| {
            let p = Point3::ORIGIN + (a.to_vec() + b.to_vec()) * 0.5;
            json!({"object": name, "at": [p.x, p.y, p.z]})
        })
        .collect();
    ok(kind.call(&mut s, json!(edges), size, none), "the rim blend");
    let features = s.doc.blend_features(object).unwrap();
    assert_eq!(features.len(), 1, "one blend");
    let blend = features[0].id;
    let before = s.doc.state_hash();
    ok(push(&mut s, &name), "the push beside the blend");

    let mut unmatched = sharp.doc.live_object_ids();
    let live = s.doc.live_object_ids();
    assert_eq!(live.len(), unmatched.len(), "as many pieces as the oracle");
    for id in live {
        let obj = s.doc.object(id).unwrap();
        obj.validate().expect("a valid object");
        assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
        let found = unmatched.iter().position(|&other| {
            kernel::same_geometry_for_test(
                obj,
                sharp.doc.object(other).unwrap(),
                kernel::tol::BLEND_VERIFY,
            )
        });
        let Some(found) = found else {
            panic!(
                "no piece of the oracle matches: volume {:?} mm3, {} faces",
                obj.volume().map(|v| v * 1e9),
                obj.faces().len()
            );
        };
        let other = unmatched.swap_remove(found);
        let expected = sharp.doc.blend_features(other).unwrap().len();
        let features = s.doc.blend_features(id).unwrap();
        assert_eq!(features.len(), expected, "one blend where edges are left");
        for f in features {
            assert_eq!(f.id, blend, "under its old id");
            assert!(f.intact, "intact");
        }
    }
    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(s.doc.state_hash(), before, "one undo step takes it back");
}

/// The rim of the level top face at height `z`, outer loop only.
fn outer_rim(obj: &Object, z: f64) -> Vec<Segment> {
    let all = top_rim(obj, z);
    all.into_iter()
        .filter(|&(a, b)| a.x.abs().max(a.y.abs()) > 0.011 && b.x.abs().max(b.y.abs()) > 0.011)
        .collect()
}

/// The lugged ring with both loops of its top rim blended: the cut takes
/// the lug's three edges and opens the hole's rim, and what is left is two
/// separate runs on one solid.
#[test]
fn both_loops_of_a_rim_round_the_cut_opens_go_back_as_one_blend_in_two_runs() {
    assert_named_edges_go_back(&RING, top_rim, Kind::Round, MM);
}

#[test]
fn both_loops_of_a_rim_chamfer_the_cut_opens_go_back_as_one_blend_in_two_runs() {
    assert_named_edges_go_back(&RING, top_rim, Kind::Chamfer, MM);
}

// ---------------------------------------- a face beside no blend pushed

/// The +x wall of the square ring's hole pushed 25 mm into the ring and
/// out through its +x side. The wall borders no blend, but the cut runs
/// through the round on the ring's outer rim and opens it.
const HOLE_WALL: Cut = Cut {
    build: ring,
    top: [20.0 * MM, 20.0 * MM, 10.0 * MM],
    face: [10.0 * MM, 0.0, 5.0 * MM],
    distance: -25.0 * MM,
    left: 5,
};

fn assert_the_wall_borders_no_blend(kind: Kind) {
    let mut s = ring();
    let (object, name) = only(&s);
    let segs = outer_rim(s.doc.object(object).unwrap(), 10.0 * MM);
    let edges: Vec<Value> = segs
        .iter()
        .map(|&(a, b)| {
            let p = Point3::ORIGIN + (a.to_vec() + b.to_vec()) * 0.5;
            json!({"object": name, "at": [p.x, p.y, p.z]})
        })
        .collect();
    ok(
        kind.call(&mut s, json!(edges), MM, json!({"propagate": "none"})),
        "the rim blend",
    );
    let obj = s.doc.object(object).unwrap();
    let wall = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(10.0 * MM, 0.0, 5.0 * MM)))
        .expect("the hole's +x wall");
    assert!(!obj.face_borders_blend(wall), "the wall borders no blend");
}

#[test]
fn a_through_cut_from_a_face_beside_no_blend_puts_a_rim_round_back_on_what_is_left() {
    assert_the_wall_borders_no_blend(Kind::Round);
    assert_named_edges_go_back(&HOLE_WALL, outer_rim, Kind::Round, MM);
}

#[test]
fn a_through_cut_from_a_face_beside_no_blend_puts_a_rim_chamfer_back_on_what_is_left() {
    assert_the_wall_borders_no_blend(Kind::Chamfer);
    assert_named_edges_go_back(&HOLE_WALL, outer_rim, Kind::Chamfer, MM);
}
