//! Push/Pull near blends: the intact blends are lifted, the solid without
//! them is pushed, and every blend that can be put back is made fresh on
//! its edges where they now are, a partly cut one on what remains. A blend
//! that cannot be put back is removed, tags and record. The push refuses
//! only where the solid without the blends refuses it, and then nothing
//! changes. A blend already not intact before the push is not lifted: it
//! is ordinary geometry.
//!
//! So every result is the same push on the solid without the blends, with
//! each surviving blend made fresh on that.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{BlendId, Document, EntityRef, FaceId, KernelOp, Object, ObjectId, Point3, Vec3};
use serde_json::{Value, json};

mod common;
use common::*;

const MM: f64 = 1e-3;

#[derive(Debug, Clone, Copy)]
enum Kind {
    Round,
    Chamfer,
}

use Kind::{Chamfer, Round};

fn blend(s: &mut Session, kind: Kind, edges: Value, size: f64, extra: &Value) -> Called {
    let (method, key) = match kind {
        Round => ("hew.solid.fillet", "radius"),
        Chamfer => ("hew.solid.chamfer", "distance"),
    };
    let mut params = json!({"edges": edges, "propagate": "none"});
    params[key] = json!(size * MM);
    if let Some(extra) = extra.as_object() {
        for (k, v) in extra {
            params[k] = v.clone();
        }
    }
    s.call(method, params)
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

/// A point given in millimeters.
type At = [f64; 3];

fn meters(at: At) -> [f64; 3] {
    [at[0] * MM, at[1] * MM, at[2] * MM]
}

fn edges(object: &str, at: &[At]) -> Value {
    Value::Array(
        at.iter()
            .map(|&p| json!({"object": object, "at": meters(p)}))
            .collect(),
    )
}

fn push(s: &mut Session, object: &str, at: At, distance: f64) -> Called {
    s.call(
        "hew.solid.push_pull",
        json!({"face": {"object": object, "at": meters(at)}, "distance": distance * MM}),
    )
}

/// The live solid with an edge through `at`.
fn holder(s: &Session, at: At) -> (ObjectId, String) {
    find_holder(s, at).unwrap_or_else(|| panic!("no solid with an edge at {at:?}"))
}

/// [`holder`], or `None` where no solid has such an edge.
fn find_holder(s: &Session, at: At) -> Option<(ObjectId, String)> {
    let [x, y, z] = meters(at);
    let p = Point3::new(x, y, z);
    let id = s.doc.live_object_ids().into_iter().find(|&id| {
        let obj = s.doc.object(id).unwrap();
        obj.edges().keys().any(|e| {
            let (a, b) = obj.edge_endpoints(e).unwrap();
            let d = b - a;
            let t = (p - a).dot(d) / d.dot(d);
            (0.0..=1.0).contains(&t) && (p - (a + d * t)).length() < kernel::tol::POINT_MERGE
        })
    })?;
    Some((id, public(s, id)))
}

fn state(s: &Session) -> (impl PartialEq + std::fmt::Debug + use<>, usize) {
    (s.doc.state_hash(), s.doc.undo_depth())
}

fn blend_summary(s: &Session) -> Vec<(BlendId, bool)> {
    s.doc
        .live_object_ids()
        .into_iter()
        .flat_map(|id| s.doc.blend_features(id).unwrap())
        .map(|f| (f.id, f.intact))
        .collect()
}

fn volumes(s: &Session) -> Vec<f64> {
    s.doc
        .live_object_ids()
        .into_iter()
        .filter_map(|id| s.doc.object(id).unwrap().volume())
        .map(|v| v * 1e9)
        .collect()
}

/// Every tagged face belongs to an intact blend and every blend record has
/// faces.
fn assert_no_leftovers(doc: &Document) {
    for id in doc.live_object_ids() {
        let obj = doc.object(id).unwrap();
        let features = doc.blend_features(id).unwrap();
        for f in obj.faces().values() {
            if let Some(tag) = f.blend {
                assert!(
                    features.iter().any(|b| b.id == tag.id && b.intact),
                    "a face is tagged for a blend that is not intact: {features:?}"
                );
            }
        }
        for n in 0..64 {
            let blend = BlendId(n);
            assert!(
                !obj.has_blend_record(blend)
                    || obj
                        .faces()
                        .values()
                        .any(|f| f.blend.is_some_and(|t| t.id == blend)),
                "a record without faces: {blend:?} on {id:?}"
            );
        }
    }
}

/// The midpoints of the soft edges of `obj` that border a face `of` takes.
fn soft_edges(obj: &Object, of: impl Fn(FaceId) -> bool) -> Vec<Point3> {
    obj.edges()
        .iter()
        .filter(|(id, e)| {
            e.soft
                && obj
                    .edge_faces_for_test(*id)
                    .is_some_and(|(a, b)| of(a) || of(b))
        })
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

/// The same faces, and the same marks with the soft ones compared on every
/// face, a blend's included.
fn same_shape(x: &Object, y: &Object) -> bool {
    kernel::same_geometry_for_test(x, y, kernel::tol::BLEND_VERIFY)
        && same_points(&soft_edges(x, |_| true), &soft_edges(y, |_| true))
}

/// Every solid of `s` is a valid watertight match of one of the oracle's,
/// with as many blends, all intact, under ids from `blends`.
fn assert_matches(s: &Session, oracle: &Session, blends: &[BlendId]) {
    assert_no_leftovers(&s.doc);
    let mut unmatched = oracle.doc.live_object_ids();
    let live = s.doc.live_object_ids();
    assert_eq!(
        live.len(),
        unmatched.len(),
        "as many solids as the oracle: volumes {:?} vs {:?} mm3",
        volumes(s),
        volumes(oracle)
    );
    for id in live {
        let obj = s.doc.object(id).unwrap();
        obj.validate().expect("a valid object");
        assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
        let features = s.doc.blend_features(id).unwrap();
        let found = unmatched
            .iter()
            .position(|&other| same_shape(obj, oracle.doc.object(other).unwrap()));
        let Some(found) = found else {
            panic!(
                "no solid of the oracle matches: volume {:?} mm3 (oracle {:?}), blends {:?}",
                obj.volume().map(|v| v * 1e9),
                volumes(oracle),
                features
                    .iter()
                    .map(|f| (f.id, f.intact))
                    .collect::<Vec<_>>()
            );
        };
        let other = unmatched.swap_remove(found);
        assert_eq!(
            features.len(),
            oracle.doc.blend_features(other).unwrap().len(),
            "as many blends as the oracle: {features:?}"
        );
        for f in features {
            assert!(blends.contains(&f.id), "under an old id: {f:?}");
            assert!(f.intact, "intact: {f:?}");
        }
    }
}

fn assert_undo_redo<H: PartialEq + std::fmt::Debug>(
    s: &mut Session,
    before: (H, usize),
    hash: impl Fn(&Session) -> (H, usize),
) {
    let after = hash(s);
    assert_eq!(after.1, before.1 + 1, "one undo step");
    ok(s.call("hew.history.undo", json!({})), "undo");
    assert_eq!(hash(s).0, before.0, "undo takes it back");
    ok(s.call("hew.history.redo", json!({})), "redo");
    assert_eq!(hash(s).0, after.0, "redo brings it again");
}

// ------------------------------------- a through push of part of a face

/// A U-shaped slab, 60 x 20 x 10 mm, with a 20 mm wide notch 10 mm deep in
/// its far side. Its front face pushed 12 mm passes the bottom of the
/// notch: the slab falls in two and the face's two ends survive at y = 12.
fn notched_slab() -> Session {
    let mut s = Session::new();
    let outline = [
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 20.0),
        (40.0, 20.0),
        (40.0, 10.0),
        (20.0, 10.0),
        (20.0, 20.0),
        (0.0, 20.0),
        (0.0, 0.0),
    ];
    let points: Vec<Value> = outline
        .iter()
        .map(|&(x, y)| json!([x * MM, y * MM, 0.0]))
        .collect();
    let line = ok(
        s.call(
            "hew.sketch.draw_line",
            json!({"plane": {"ground": true}, "points": points}),
        ),
        "the outline",
    );
    ok(
        s.call(
            "hew.solid.extrude",
            json!({"region": line["region_id"], "distance": 10.0 * MM}),
        ),
        "extrude",
    );
    s
}

/// The slab with the edges at `old` blended, its front face pushed through,
/// is the sharp slab pushed through with the edges at `moved` (one list per
/// piece that keeps any) blended fresh.
fn assert_moved_edges_keep_their_blend(kind: Kind, old: &[At], moved: &[&[At]], extra: Value) {
    let size = 2.0;
    let front = [30.0, 0.0, 5.0];

    let mut oracle = notched_slab();
    let (_, name) = only(&oracle);
    ok(push(&mut oracle, &name, front, -12.0), "the sharp push");
    assert_eq!(oracle.doc.live_object_ids().len(), 2, "two pieces");
    for &piece in moved {
        let (id, name) = holder(&oracle, piece[0]);
        ok(
            blend(&mut oracle, kind, edges(&name, piece), size, &extra),
            "the fresh blend on the moved edges",
        );
        let fresh = oracle.doc.blend_features(id).unwrap();
        assert!(fresh.len() == 1 && fresh[0].intact, "one fresh blend");
    }

    let mut s = notched_slab();
    let (object, name) = only(&s);
    ok(
        blend(&mut s, kind, edges(&name, old), size, &extra),
        "the blend",
    );
    let features = s.doc.blend_features(object).unwrap();
    assert_eq!(features.len(), 1, "one blend");
    let id = features[0].id;
    let before = state(&s);
    ok(
        push(&mut s, &name, front, -12.0),
        "the push beside the blend",
    );
    assert_matches(&s, &oracle, &[id]);
    assert_undo_redo(&mut s, before, state);
}

const FRONT_TOP: &[At] = &[[30.0, 0.0, 10.0]];
const FRONT_TOP_MOVED: &[&[At]] = &[&[[10.0, 12.0, 10.0]], &[[50.0, 12.0, 10.0]]];
const FRONT_LEFT: &[At] = &[[0.0, 0.0, 5.0]];
const FRONT_LEFT_MOVED: &[&[At]] = &[&[[0.0, 12.0, 5.0]]];
const TOP_RIM: &[At] = &[
    [30.0, 0.0, 10.0],
    [60.0, 10.0, 10.0],
    [50.0, 20.0, 10.0],
    [40.0, 15.0, 10.0],
    [30.0, 10.0, 10.0],
    [20.0, 15.0, 10.0],
    [10.0, 20.0, 10.0],
    [0.0, 10.0, 10.0],
];
const TOP_RIM_LEFT: &[At] = &[
    [10.0, 12.0, 10.0],
    [20.0, 16.0, 10.0],
    [10.0, 20.0, 10.0],
    [0.0, 16.0, 10.0],
];
const TOP_RIM_RIGHT: &[At] = &[
    [50.0, 12.0, 10.0],
    [60.0, 16.0, 10.0],
    [50.0, 20.0, 10.0],
    [40.0, 16.0, 10.0],
];

fn stops() -> Value {
    json!({"stops": {"start": 3.0 * MM, "end": 3.0 * MM}})
}

#[test]
fn a_round_on_the_pushed_faces_top_edge_stays_on_both_pieces() {
    assert_moved_edges_keep_their_blend(Round, FRONT_TOP, FRONT_TOP_MOVED, Value::Null);
}

#[test]
fn a_chamfer_on_the_pushed_faces_top_edge_stays_on_both_pieces() {
    assert_moved_edges_keep_their_blend(Chamfer, FRONT_TOP, FRONT_TOP_MOVED, Value::Null);
}

#[test]
fn a_round_on_an_upright_edge_of_the_pushed_face_moves_with_it() {
    assert_moved_edges_keep_their_blend(Round, FRONT_LEFT, FRONT_LEFT_MOVED, Value::Null);
}

#[test]
fn a_chamfer_on_an_upright_edge_of_the_pushed_face_moves_with_it() {
    assert_moved_edges_keep_their_blend(Chamfer, FRONT_LEFT, FRONT_LEFT_MOVED, Value::Null);
}

#[test]
fn a_stopped_round_on_an_upright_edge_of_the_pushed_face_moves_with_it() {
    assert_moved_edges_keep_their_blend(Round, FRONT_LEFT, FRONT_LEFT_MOVED, stops());
}

#[test]
fn a_stopped_chamfer_on_an_upright_edge_of_the_pushed_face_moves_with_it() {
    assert_moved_edges_keep_their_blend(Chamfer, FRONT_LEFT, FRONT_LEFT_MOVED, stops());
}

#[test]
fn a_top_rim_round_keeps_the_moved_front_edge_on_both_pieces() {
    assert_moved_edges_keep_their_blend(
        Round,
        TOP_RIM,
        &[TOP_RIM_LEFT, TOP_RIM_RIGHT],
        Value::Null,
    );
}

#[test]
fn a_top_rim_chamfer_keeps_the_moved_front_edge_on_both_pieces() {
    assert_moved_edges_keep_their_blend(
        Chamfer,
        TOP_RIM,
        &[TOP_RIM_LEFT, TOP_RIM_RIGHT],
        Value::Null,
    );
}

// --------------------------------- an upright blend over a blended base

/// A 20 mm square boss standing to z = 14 on an 80 mm square plate 4 mm
/// thick.
fn boss() -> Session {
    let mut s = Session::new();
    let mut solid = |half: f64, z: f64, height: f64| {
        let rect = ok(
            s.call(
                "hew.sketch.draw_rect",
                json!({
                    "plane": {"origin": [0.0, 0.0, z * MM], "normal": [0, 0, 1]},
                    "corner_a": [-half * MM, -half * MM, z * MM],
                    "corner_b": [half * MM, half * MM, z * MM],
                }),
            ),
            "a square",
        );
        ok(
            s.call(
                "hew.solid.extrude",
                json!({"region": rect["region_id"], "distance": height * MM}),
            ),
            "extrude",
        )["object_id"]
            .clone()
    };
    let plate = solid(40.0, 0.0, 4.0);
    let post = solid(10.0, 2.0, 12.0);
    ok(
        s.call("hew.solid.union", json!({"a": plate, "b": post})),
        "union",
    );
    s
}

#[derive(Clone, Copy)]
enum Wall {
    /// The wall at y = -10, which carries the base blend.
    Front,
    /// The wall at x = -10, the other side of the upright edge.
    Side,
}

/// The base edge of the front wall blended, then the upright edge at
/// (-10, -10); `wall` pushed by `distance`. The pushed sharp boss takes the
/// two blends in that order, so both are carried and the push gives exactly
/// that.
fn assert_both_blends_follow(base: (Kind, f64), upright: (Kind, f64), wall: Wall, distance: f64) {
    // Where the pushed wall's plane and the base edge's middle go.
    let moved = -10.0 - distance;
    let (face, base_at, upright_at) = match wall {
        Wall::Front => ([0.0, -10.0, 9.0], [0.0, moved, 4.0], [-10.0, moved, 9.0]),
        Wall::Side => (
            [-10.0, 0.0, 9.0],
            [(moved + 10.0) / 2.0, -10.0, 4.0],
            [moved, -10.0, 9.0],
        ),
    };

    let mut oracle = boss();
    let (_, name) = only(&oracle);
    ok(push(&mut oracle, &name, face, distance), "the sharp push");
    let (_, name) = only(&oracle);
    let fresh = [(base, base_at), (upright, upright_at)]
        .into_iter()
        .try_for_each(|((kind, size), at)| {
            match blend(&mut oracle, kind, edges(&name, &[at]), size, &Value::Null) {
                Called::Ok(_) => Ok(()),
                Called::Refused(code, detail) => Err(format!("{code} {detail}")),
                Called::Broken(why) => panic!("{why}"),
            }
        });

    let mut s = boss();
    let (object, name) = only(&s);
    for ((kind, size), at) in [(base, [0.0, -10.0, 4.0]), (upright, [-10.0, -10.0, 9.0])] {
        ok(
            blend(&mut s, kind, edges(&name, &[at]), size, &Value::Null),
            "a blend",
        );
    }
    let features = s.doc.blend_features(object).unwrap();
    assert_eq!(features.len(), 2, "two blends");
    assert!(features.iter().all(|f| f.intact), "{features:?}");
    let ids: Vec<BlendId> = features.iter().map(|f| f.id).collect();
    let before = state(&s);
    let result = push(&mut s, &name, face, distance);
    match fresh {
        Ok(()) => {
            let v = ok(result, "the push (the fresh blends build)");
            assert_matches(&s, &oracle, &ids);
            assert_eq!(v["object_id"], json!(name), "the same solid: {v}");
            assert_undo_redo(&mut s, before, state);
        }
        Err(why) => panic!("the fresh blends are expected to build: {why}"),
    }
}

macro_rules! upright_over_base {
    ($($name:ident: $base:expr, $upright:expr, $wall:ident;)*) => {$(
        mod $name {
            use super::*;

            #[test]
            fn pushed_in_half_a_millimeter() {
                assert_both_blends_follow($base, $upright, Wall::$wall, -0.5);
            }

            #[test]
            fn pushed_in_three_millimeters() {
                assert_both_blends_follow($base, $upright, Wall::$wall, -3.0);
            }

            #[test]
            fn pushed_in_six_millimeters() {
                assert_both_blends_follow($base, $upright, Wall::$wall, -6.0);
            }

            #[test]
            fn pulled_out_three_millimeters() {
                assert_both_blends_follow($base, $upright, Wall::$wall, 3.0);
            }
        }
    )*};
}

upright_over_base! {
    small_round_under_a_small_round: (Round, 0.5), (Round, 0.5), Front;
    small_round_under_a_large_round: (Round, 0.5), (Round, 2.0), Front;
    small_round_under_a_small_chamfer: (Round, 0.5), (Chamfer, 0.5), Front;
    small_round_under_a_large_chamfer: (Round, 0.5), (Chamfer, 2.0), Front;
    large_round_under_a_small_round: (Round, 2.0), (Round, 0.5), Front;
    large_round_under_a_large_round: (Round, 2.0), (Round, 2.0), Front;
    large_round_under_a_small_chamfer: (Round, 2.0), (Chamfer, 0.5), Front;
    large_round_under_a_large_chamfer: (Round, 2.0), (Chamfer, 2.0), Front;
    other_wall_small_round_under_a_small_round: (Round, 0.5), (Round, 0.5), Side;
    other_wall_large_round_under_a_large_chamfer: (Round, 2.0), (Chamfer, 2.0), Side;
    control_small_chamfer_under_a_small_round: (Chamfer, 0.5), (Round, 0.5), Front;
    control_large_chamfer_under_a_large_chamfer: (Chamfer, 2.0), (Chamfer, 2.0), Front;
}

// ------------------------------------ pushes a blend cannot follow

const FRONT_EDGE: At = [50.0, 0.0, 100.0];
const BACK_EDGE: At = [50.0, 100.0, 100.0];
const BOTTOM: At = [50.0, 50.0, 0.0];
const BACK: At = [50.0, 100.0, 50.0];

/// A 100 mm cube with a 10 mm blend on each of the top edges named, in
/// order.
fn cube(kind: Kind, order: &[At]) -> Session {
    let mut s = Session::new();
    let rect = ok(
        s.call(
            "hew.sketch.draw_rect",
            json!({
                "plane": {"ground": true},
                "corner_a": [0.0, 0.0, 0.0],
                "corner_b": [100.0 * MM, 100.0 * MM, 0.0],
            }),
        ),
        "a square",
    );
    ok(
        s.call(
            "hew.solid.extrude",
            json!({"region": rect["region_id"], "distance": 100.0 * MM}),
        ),
        "extrude",
    );
    let (_, name) = only(&s);
    for &at in order {
        ok(
            blend(&mut s, kind, edges(&name, &[at]), 10.0, &Value::Null),
            "a blend",
        );
    }
    s
}

/// The face of the only solid at `at`.
fn face_at(doc: &Document, at: At) -> (ObjectId, kernel::FaceId) {
    let [x, y, z] = meters(at);
    let id = doc.live_object_ids()[0];
    let obj = doc.object(id).unwrap();
    let face = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(x, y, z)))
        .unwrap_or_else(|| panic!("no face at {at:?}"));
    (id, face)
}

/// [`cube`] with rounds, the front one then broken: the front face is pushed
/// 10 mm out as ordinary geometry, which leaves the round a modified blend
/// that can no longer be taken off.
fn cube_with_a_broken_front_round(order: &[At]) -> Session {
    let mut s = cube(Round, order);
    let (object, front) = face_at(&s.doc, [50.0, 0.0, 50.0]);
    s.doc
        .apply_object_op(
            object,
            KernelOp::PushPull {
                face: front,
                distance: 10.0 * MM,
            },
        )
        .expect("the plain push of the front face");
    let broken = blend_summary(&s).iter().filter(|b| !b.1).count();
    assert_eq!(broken, 1, "one broken round: {:?}", blend_summary(&s));
    assert_eq!(blend_summary(&s).len(), order.len());
    s
}

/// Whether some face of the document stands where the face at `at`, with
/// outward normal `normal`, should be after a push by `distance`.
fn face_stands(doc: &Document, at: At, normal: Vec3, distance: f64) -> bool {
    let [x, y, z] = meters(at);
    let moved = Point3::new(x, y, z) + normal * (distance * MM);
    doc.live_object_ids().into_iter().any(|id| {
        doc.object(id).unwrap().faces().values().any(|f| {
            f.plane.normal().approx_eq(normal, 1e-9)
                && f.plane.signed_distance(moved).abs() < kernel::tol::POINT_MERGE
        })
    })
}

fn assert_sound(doc: &Document) {
    for id in doc.live_object_ids() {
        let obj = doc.object(id).unwrap();
        obj.validate().expect("a valid object");
        assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
    }
}

/// A push of the cube, and what its oracle is made from.
struct Ruled {
    /// The blended cube.
    blended: fn(Kind, &[At]) -> Session,
    kind: Kind,
    order: &'static [At],
    /// The blends that were not intact before the push: the cube made with
    /// these alone is the one without the intact blends.
    broken: &'static [At],
    /// Where the edges of the intact blends are after the push. One that
    /// has no edge there, or cannot be made there, is removed.
    carried: &'static [At],
    face: At,
    normal: [f64; 3],
    distance: f64,
}

fn intact_cube(kind: Kind, order: &[At]) -> Session {
    cube(kind, order)
}

fn broken_cube(_: Kind, order: &[At]) -> Session {
    cube_with_a_broken_front_round(order)
}

/// The blends of `s` that are not intact.
fn broken_ids(s: &Session) -> Vec<BlendId> {
    blend_summary(s)
        .into_iter()
        .filter(|b| !b.1)
        .map(|b| b.0)
        .collect()
}

/// Takes the tags of the blends `ids` off every solid: what a blend that
/// was not intact before the push left is compared as ordinary geometry.
fn strip_tags(s: &mut Session, ids: &[BlendId]) {
    for object in s.doc.live_object_ids() {
        let theirs: Vec<FaceId> = s
            .doc
            .object(object)
            .unwrap()
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| ids.contains(&t.id)))
            .map(|(id, _)| id)
            .collect();
        for f in theirs {
            s.doc.set_face_blend_for_test(object, f, None);
        }
    }
}

/// The plain kernel push of the face at `at`: cut or grown through where it
/// overshoots, a drawn sub-face extruded, else pushed.
fn plain_push(doc: &mut Document, at: At, distance: f64) {
    let (object, face) = face_at(doc, at);
    let obj = doc.object(object).unwrap();
    let distance = distance * MM;
    if obj.push_pull_overshoots(face, distance) {
        doc.push_pull_through(object, face, distance)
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
    doc.apply_object_op(object, op).expect("the plain push");
}

/// Whether the solids of the two documents match one for one.
fn same_solids(s: &Session, expected: &Session) -> bool {
    let mut left = expected.doc.live_object_ids();
    let live = s.doc.live_object_ids();
    live.len() == left.len()
        && live.into_iter().all(|id| {
            let obj = s.doc.object(id).unwrap();
            let found = left
                .iter()
                .position(|&o| same_shape(obj, expected.doc.object(o).unwrap()));
            found.map(|i| left.swap_remove(i)).is_some()
        })
}

/// Volumes are given to a hundredth of a cubic millimeter.
fn assert_volumes(s: &Session, want: &[f64], what: &str) {
    let mut got = volumes(s);
    got.sort_by(f64::total_cmp);
    assert_eq!(got.len(), want.len(), "{what}: pieces, volumes {got:?} mm3");
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g - w).abs() < 0.01,
            "{what}: volume {got:?} mm3, not {want:?}"
        );
    }
}

/// Pushes the blended cube and holds the result to the oracle: the plain
/// kernel push of the cube without the intact blends, then each blend that
/// can be put back made fresh on it. `want` is the volume of each solid, in
/// mm3, and `survive` how many blends are put back.
fn assert_ruled(c: &Ruled, want: &[f64], survive: usize) {
    let normal = Vec3::new(c.normal[0], c.normal[1], c.normal[2]);

    let mut oracle = (c.blended)(c.kind, c.broken);
    let ordinary = broken_ids(&oracle);
    strip_tags(&mut oracle, &ordinary);
    plain_push(&mut oracle.doc, c.face, c.distance);
    let mut remade = 0;
    for &at in c.carried {
        let Some((_, name)) = find_holder(&oracle, at) else {
            continue;
        };
        match blend(&mut oracle, c.kind, edges(&name, &[at]), 10.0, &Value::Null) {
            Called::Ok(_) => remade += 1,
            Called::Refused(..) => {}
            Called::Broken(why) => panic!("{why}"),
        }
    }
    assert_eq!(remade, survive, "blends the oracle puts back");
    assert_volumes(&oracle, want, "the oracle");

    let mut s = (c.blended)(c.kind, c.order);
    let (_, name) = only(&s);
    let ids: Vec<BlendId> = blend_summary(&s).into_iter().map(|b| b.0).collect();
    let was_broken = broken_ids(&s);
    let before = state(&s);
    ok(push(&mut s, &name, c.face, c.distance), "the push");
    assert_sound(&s.doc);
    assert!(
        face_stands(&s.doc, c.face, normal, c.distance),
        "the face did not move as asked"
    );
    assert_volumes(&s, want, "the push");
    let left: Vec<(BlendId, bool)> = blend_summary(&s)
        .into_iter()
        .filter(|b| !was_broken.contains(&b.0))
        .collect();
    assert!(
        left.len() == survive && left.iter().all(|b| b.1 && ids.contains(&b.0)),
        "the surviving blends, intact under old ids: {left:?}"
    );
    for id in s.doc.live_object_ids() {
        let obj = s.doc.object(id).unwrap();
        for n in 0..64 {
            let blend = BlendId(n);
            if was_broken.contains(&blend) || left.iter().any(|b| b.0 == blend) {
                continue;
            }
            assert!(
                !obj.has_blend_record(blend)
                    && obj
                        .faces()
                        .values()
                        .all(|f| f.blend.is_none_or(|t| t.id != blend)),
                "a tag or record of a removed blend: {blend:?}"
            );
        }
    }
    assert_undo_redo(&mut s, before, state);
    strip_tags(&mut s, &was_broken);
    assert!(
        same_solids(&s, &oracle),
        "not the oracle's solid: {:?} vs {:?} mm3",
        volumes(&s),
        volumes(&oracle)
    );
}

// A neighbor push a blend cannot follow: 5 mm of depth cannot hold it. The
// push is the 5 mm slab the sharp cube makes, and no shelf is left.

fn assert_a_blend_that_cannot_follow_is_removed(kind: Kind) {
    let c = Ruled {
        blended: intact_cube,
        kind,
        order: &[BACK_EDGE],
        broken: &[],
        carried: &[[50.0, 5.0, 100.0]],
        face: BACK,
        normal: [0.0, 1.0, 0.0],
        distance: -95.0,
    };
    assert_ruled(&c, &[50_000.0], 0);
}

#[test]
fn a_neighbor_push_a_round_cannot_follow_removes_it_and_makes_the_sharp_slab() {
    assert_a_blend_that_cannot_follow_is_removed(Round);
}

#[test]
fn a_neighbor_push_a_chamfer_cannot_follow_removes_it_and_makes_the_sharp_slab() {
    assert_a_blend_that_cannot_follow_is_removed(Chamfer);
}

// Two intact rounds, 5 mm of depth or height left: neither can be put back.

fn two_rounds(order: &'static [At], face: At) -> Ruled {
    let back = face == BACK;
    Ruled {
        blended: intact_cube,
        kind: Round,
        order,
        broken: &[],
        carried: if back {
            &[FRONT_EDGE, [50.0, 5.0, 100.0]]
        } else {
            &[FRONT_EDGE, BACK_EDGE]
        },
        face,
        normal: if back {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, 0.0, -1.0]
        },
        distance: -95.0,
    }
}

#[test]
fn the_back_pushed_into_two_intact_rounds_front_made_first() {
    assert_ruled(&two_rounds(&[FRONT_EDGE, BACK_EDGE], BACK), &[50_000.0], 0);
}

#[test]
fn the_back_pushed_into_two_intact_rounds_back_made_first() {
    assert_ruled(&two_rounds(&[BACK_EDGE, FRONT_EDGE], BACK), &[50_000.0], 0);
}

#[test]
fn the_bottom_pushed_into_two_intact_rounds_front_made_first() {
    assert_ruled(
        &two_rounds(&[FRONT_EDGE, BACK_EDGE], BOTTOM),
        &[50_000.0],
        0,
    );
}

#[test]
fn the_bottom_pushed_into_two_intact_rounds_back_made_first() {
    assert_ruled(
        &two_rounds(&[BACK_EDGE, FRONT_EDGE], BOTTOM),
        &[50_000.0],
        0,
    );
}

// A round that is already broken, and an intact one that cannot be put
// back, or whose edge the push takes away.

fn one_broken(order: &'static [At], face: At, distance: f64) -> Ruled {
    let back = face == BACK;
    Ruled {
        blended: broken_cube,
        kind: Round,
        order,
        broken: &[FRONT_EDGE],
        carried: if back {
            &[[50.0, 5.0, 100.0]]
        } else {
            &[BACK_EDGE]
        },
        face,
        normal: if back {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, 0.0, -1.0]
        },
        distance,
    }
}

macro_rules! ruled_with_one_broken {
    ($($name:ident: $order:expr, $face:expr, $distance:expr, $volume:expr;)*) => {$(
        #[test]
        fn $name() {
            assert_ruled(&one_broken($order, $face, $distance), &[$volume], 0);
        }
    )*};
}

ruled_with_one_broken! {
    the_bottom_pushed_into_the_rounds_front_made_first_with_one_broken:
        &[FRONT_EDGE, BACK_EDGE], BOTTOM, -93.0, 67_826.211;
    the_bottom_pushed_into_the_rounds_back_made_first_with_one_broken:
        &[BACK_EDGE, FRONT_EDGE], BOTTOM, -93.0, 67_826.211;
    the_bottom_pushed_deeper_into_the_rounds_front_made_first_with_one_broken:
        &[FRONT_EDGE, BACK_EDGE], BOTTOM, -95.0, 48_011.317;
    the_bottom_pushed_deeper_into_the_rounds_back_made_first_with_one_broken:
        &[BACK_EDGE, FRONT_EDGE], BOTTOM, -95.0, 48_011.317;
    the_back_pushed_into_a_broken_round_front_made_first:
        &[FRONT_EDGE, BACK_EDGE], BACK, -95.0, 138_011.317;
    the_back_pushed_into_a_broken_round_back_made_first:
        &[BACK_EDGE, FRONT_EDGE], BACK, -95.0, 138_011.317;
}

// ------------------------------------------- a blend the face is not beside

/// A 32-sided cylinder with its bottom rim chamfered 12 mm and then its top
/// rim blended 1 mm; the top pushed by `distance`. The sharp cylinder takes
/// both blends after the push, so both are carried.
fn assert_the_far_rim_is_carried_too(kind: Kind, distance: f64) {
    let cylinder = || {
        let path = corpus_dir().join("caps-opposite-cylinder.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let model: Model = serde_json::from_str(&text).unwrap();
        Session::build(&model, "caps-opposite-cylinder")
    };
    let top = [0.0, 0.0, 30.0];
    let rims = |s: &mut Session, id: &str, z: f64| {
        for (kind, size, at) in [(Chamfer, 12.0, [0.0, 0.0, 0.0]), (kind, 1.0, [0.0, 0.0, z])] {
            ok(
                blend(
                    s,
                    kind,
                    json!([{"face": {"object": id, "at": meters(at)}}]),
                    size,
                    &json!({"propagate": "tangent"}),
                ),
                "a rim blend",
            );
        }
    };

    let mut oracle = cylinder();
    let (_, name) = only(&oracle);
    ok(push(&mut oracle, &name, top, distance), "the sharp push");
    let (_, name) = only(&oracle);
    rims(&mut oracle, &name, 30.0 + distance);

    let mut s = cylinder();
    let (object, name) = only(&s);
    rims(&mut s, &name, 30.0);
    let ids: Vec<BlendId> = s
        .doc
        .blend_features(object)
        .unwrap()
        .into_iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(ids.len(), 2, "two blends");
    let before = state(&s);
    let v = ok(push(&mut s, &name, top, distance), "the push");
    assert_matches(&s, &oracle, &ids);
    assert_eq!(v["object_id"], json!(name), "the same solid: {v}");
    assert_undo_redo(&mut s, before, state);
}

macro_rules! far_rim {
    ($($name:ident: $kind:expr, $distance:expr;)*) => {$(
        #[test]
        fn $name() {
            assert_the_far_rim_is_carried_too($kind, $distance);
        }
    )*};
}

far_rim! {
    the_top_pushed_down_ten_keeps_a_bottom_chamfer_under_a_top_round: Round, -10.0;
    the_top_pushed_down_two_keeps_a_bottom_chamfer_under_a_top_round: Round, -2.0;
    the_top_pulled_up_two_keeps_a_bottom_chamfer_under_a_top_round: Round, 2.0;
    the_top_pulled_up_ten_keeps_a_bottom_chamfer_under_a_top_round: Round, 10.0;
    the_top_pushed_down_ten_keeps_a_bottom_chamfer_under_a_top_chamfer: Chamfer, -10.0;
    the_top_pushed_down_two_keeps_a_bottom_chamfer_under_a_top_chamfer: Chamfer, -2.0;
    the_top_pulled_up_two_keeps_a_bottom_chamfer_under_a_top_chamfer: Chamfer, 2.0;
    the_top_pulled_up_ten_keeps_a_bottom_chamfer_under_a_top_chamfer: Chamfer, 10.0;
}

// ------------------------------------ blends broken before the push stay

/// Per broken blend: the faces tagged for it over all solids, and whether a
/// solid holds its record.
fn tags_and_records(s: &Session, ids: &[BlendId]) -> Vec<(BlendId, usize, bool)> {
    ids.iter()
        .map(|&b| {
            let objects = s.doc.live_object_ids();
            let objects = objects.iter().map(|&o| s.doc.object(o).unwrap());
            let tagged = objects
                .clone()
                .flat_map(|o| o.faces().values())
                .filter(|f| f.blend.is_some_and(|t| t.id == b))
                .count();
            let record = objects.clone().any(|o| o.has_blend_record(b));
            (b, tagged, record)
        })
        .collect()
}

fn assert_the_broken_round_keeps_its_tags(mut s: Session, face: At, distance: f64) {
    let broken = broken_ids(&s);
    assert_eq!(broken.len(), 1, "one broken round");
    let held = tags_and_records(&s, &broken);
    assert!(held[0].1 > 0 && held[0].2, "tagged and recorded: {held:?}");
    let (_, name) = only(&s);
    let before = state(&s);
    ok(push(&mut s, &name, face, distance), "the push");
    assert_sound(&s.doc);
    assert_eq!(
        tags_and_records(&s, &broken),
        held,
        "the broken round after the push, blends {:?}",
        blend_summary(&s)
    );
    assert!(
        blend_summary(&s).iter().any(|b| b.1),
        "the intact round was carried: {:?}",
        blend_summary(&s)
    );
    assert_undo_redo(&mut s, before, state);
}

#[test]
fn a_back_face_pulled_beside_an_intact_round_keeps_a_broken_rounds_tags() {
    let s = cube_with_a_broken_front_round(&[FRONT_EDGE, BACK_EDGE]);
    assert_the_broken_round_keeps_its_tags(s, BACK, 10.0);
}

#[test]
fn a_back_face_pushed_beside_an_intact_round_keeps_a_broken_rounds_tags() {
    let s = cube_with_a_broken_front_round(&[FRONT_EDGE, BACK_EDGE]);
    assert_the_broken_round_keeps_its_tags(s, BACK, -10.0);
}

#[test]
fn a_through_push_beside_an_intact_round_keeps_a_broken_rounds_tags() {
    let mut s = notched_slab();
    let (_, name) = only(&s);
    // A round on the left arm's far top edge, broken by a plain push of the
    // face under it.
    ok(
        blend(
            &mut s,
            Round,
            edges(&name, &[[10.0, 20.0, 10.0]]),
            2.0,
            &Value::Null,
        ),
        "the far round",
    );
    plain_push(&mut s.doc, [10.0, 20.0, 4.0], 2.0);
    ok(
        blend(&mut s, Round, edges(&name, FRONT_TOP), 2.0, &Value::Null),
        "the front round",
    );
    assert_the_broken_round_keeps_its_tags(s, [30.0, 0.0, 5.0], -12.0);
}
