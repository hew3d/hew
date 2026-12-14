//! Oracle specs for the dry run of a through-depth Push/Pull that would make
//! two holes touch along a line (`Document::push_pull_check`,
//! `PushPullError::TouchingHolesThrough`).
//!
//! The situation: a 2 x 2 x 1 box top carries two shapes, the first one
//! tunneled through (push -1.0). Pushing the second shape the whole way
//! through is refused after the click (`NonManifoldResult`) when the two
//! tunnel walls would meet along one vertical edge shared by four faces,
//! which the half-edge model cannot hold. The depth decides, not the face:
//! every blind pocket and every pull of the same face commits.
//!
//! The class table runs on the top face and on the bottom face of the box,
//! with the same expected outcomes. (The c6 builder used to read world x/y
//! as the face's (u, v) frame, which only holds on the top; it is built in
//! the face's own frame now.)
//!
//! The measured classes are pinned by
//! `the_real_push_has_the_probed_outcomes`.

use kernel::topo::WatertightState;
use kernel::{
    CurveGeom, Document, DocumentError, FaceId, KernelOp, KernelOpError, ObjectId, Point3,
    PushPullError, Vec3,
};

use crate::face_arrangement_support;
use face_arrangement_support::*;

// ---------------------------------------------------------------- scenes

/// Which face of the 2 x 2 x 1 m box the scene is drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Top,
    Bottom,
}

/// The top (+z) or bottom (-z) of a 2 x 2 x 1 m box, framed at its corner.
/// The bottom's frame is `u = +x, v = -y`: every builder below works in the
/// face's own frame so the same class table runs on both faces.
fn box_face(side: Side) -> Wall {
    let nz = if side == Side::Top { 1.0 } else { -1.0 };
    wall_of_box(ground(), 2.0, 2.0, 1.0, move |_| Vec3::new(0.0, 0.0, nz))
}

type Shape = (Vec<Point3>, Option<CurveGeom>);

/// One scene class of the probe.
#[derive(Clone, Copy, Debug)]
struct Class {
    name: &'static str,
    /// A through push of shape B is refused `NonManifoldResult` today.
    through_fails: bool,
    /// Whether shape A (the first tunnel) exists.
    has_a: bool,
    /// Whether the scene can draw B before A is tunneled (overlap cannot:
    /// drawing both makes three regions).
    both_first: bool,
}

const fn c(name: &'static str, through_fails: bool) -> Class {
    Class {
        name,
        through_fails,
        has_a: true,
        both_first: true,
    }
}

/// Probe classes. `through_fails` is the measured outcome at depths at or
/// past the thickness; every class commits at every blind depth and pull.
const CLASSES: &[Class] = &[
    c("c1_disc_touches_disc_hole", true),
    c("c2b_disc_touches_rect_hole_corner", true),
    c("c3_two_rects_share_a_corner", true),
    c("c2a_disc_vertex_on_rect_hole_edge_middle", false),
    c("c4_rects_share_part_of_an_edge", false),
    c("c4b_rects_share_a_whole_edge", false),
    Class {
        has_a: true,
        ..c("c5_disc_touches_outer_edge_other_hole_elsewhere", false)
    },
    Class {
        has_a: false,
        ..c("c5b_disc_touches_outer_edge_no_other_hole", false)
    },
    c("c6_disc_vertex_on_hole_polygon_edge_middle", false),
    Class {
        both_first: false,
        ..c("c7_disc_overlaps_the_hole", false)
    },
    c("c0_control_disc_far_from_the_hole", false),
];

const THROUGH: [f64; 4] = [-1.0, -1.00001, -1.01, -5.0];
const BLIND: [f64; 7] = [-0.05, -0.25, -0.5, -0.75, -0.9, -0.99, -0.99999];
const PULL: [f64; 2] = [0.25, 0.5];

/// A disc as the API builds it: 24 points, vertex 0 on +u, with the curve.
fn disc(w: &Wall, cx: f64, cy: f64, r: f64) -> (Vec<Point3>, CurveGeom) {
    (w.ring(cx, cy, r, 24, 0.0), w.circle_geom(cx, cy, r))
}

/// Shape A, shape B, and a point inside B (outside A) in the top's frame.
fn shapes(class: &str, w: &Wall) -> (Shape, Shape, (f64, f64)) {
    let r = 0.3;
    match class {
        "c1_disc_touches_disc_hole" => {
            let (a, ga) = disc(w, 0.6, 1.0, r);
            let (mut b, gb) = disc(w, 1.2, 1.0, r);
            b[12] = a[0];
            ((a, Some(ga)), (b, Some(gb)), (1.2, 1.0))
        }
        "c2b_disc_touches_rect_hole_corner" => {
            // Rect hole with its top-right corner (0.9, 1.0); the disc's
            // leftmost vertex is that corner.
            let a = w.rect(0.3, 0.4, 0.6, 0.6);
            let (mut b, gb) = disc(w, 1.2, 1.0, r);
            b[12] = w.at(0.9, 1.0);
            ((a, None), (b, Some(gb)), (1.2, 1.0))
        }
        "c2a_disc_vertex_on_rect_hole_edge_middle" => {
            let a = w.rect(0.3, 0.5, 0.6, 1.0);
            let (mut b, gb) = disc(w, 1.2, 1.0, r);
            b[12] = w.at(0.9, 1.0);
            ((a, None), (b, Some(gb)), (1.2, 1.0))
        }
        "c3_two_rects_share_a_corner" => (
            (w.rect(0.3, 0.3, 0.6, 0.6), None),
            (w.rect(0.9, 0.9, 0.6, 0.6), None),
            (1.2, 1.2),
        ),
        "c4_rects_share_part_of_an_edge" => (
            (w.rect(0.3, 0.3, 0.6, 0.6), None),
            (w.rect(0.9, 0.6, 0.6, 0.6), None),
            (1.2, 0.9),
        ),
        "c4b_rects_share_a_whole_edge" => (
            (w.rect(0.3, 0.3, 0.6, 0.6), None),
            (w.rect(0.9, 0.3, 0.6, 0.6), None),
            (1.2, 0.6),
        ),
        "c5_disc_touches_outer_edge_other_hole_elsewhere"
        | "c5b_disc_touches_outer_edge_no_other_hole" => {
            let (a, ga) = disc(w, 1.5, 1.5, r);
            // Rim vertex 0 on the bottom edge (y = 0): phase -pi/2.
            let mut b = w.ring(1.0, 0.3, r, 24, -std::f64::consts::FRAC_PI_2);
            b[0] = w.at(1.0, 0.0);
            (
                (a, Some(ga)),
                (b, Some(w.circle_geom(1.0, 0.3, r))),
                (1.0, 0.3),
            )
        }
        "c6_disc_vertex_on_hole_polygon_edge_middle" => {
            let (a, ga) = disc(w, 0.6, 1.0, r);
            // Midpoint of A's polygon edge a[0]-a[1]; B's vertex 0 sits
            // there, B's center straight out from A's center. Everything is
            // computed in the face's own (u, v) frame, which is the world x/y
            // only on the top face.
            let fr = |p: Point3| ((p - w.origin).dot(w.u), (p - w.origin).dot(w.v));
            let (a0, a1) = (fr(a[0]), fr(a[1]));
            let m2 = ((a0.0 + a1.0) / 2.0, (a0.1 + a1.1) / 2.0);
            let m = Point3::new(
                (a[0].x + a[1].x) / 2.0,
                (a[0].y + a[1].y) / 2.0,
                (a[0].z + a[1].z) / 2.0,
            );
            let d = (m2.0 - 0.6, m2.1 - 1.0);
            let len = (d.0 * d.0 + d.1 * d.1).sqrt();
            let (cx, cy) = (m2.0 + r * d.0 / len, m2.1 + r * d.1 / len);
            let phase = kernel::trig::atan2(m2.1 - cy, m2.0 - cx);
            let mut b = w.ring(cx, cy, r, 24, phase);
            b[0] = m;
            ((a, Some(ga)), (b, Some(w.circle_geom(cx, cy, r))), (cx, cy))
        }
        "c7_disc_overlaps_the_hole" => {
            let (a, ga) = disc(w, 0.6, 1.0, r);
            let (b, gb) = disc(w, 1.0, 1.0, r);
            ((a, Some(ga)), (b, Some(gb)), (1.25, 1.0))
        }
        "c0_control_disc_far_from_the_hole" => {
            let (a, ga) = disc(w, 0.6, 1.0, r);
            let (b, gb) = disc(w, 1.5, 1.0, r);
            ((a, Some(ga)), (b, Some(gb)), (1.5, 1.0))
        }
        other => panic!("unknown class {other}"),
    }
}

/// How the app pushes `face` by `d` (`Scene::push_pull`): through the
/// boolean past the far wall, else the face's own sweep.
fn app_push(
    doc: &mut Document,
    id: ObjectId,
    face: FaceId,
    d: f64,
) -> Result<Vec<ObjectId>, DocumentError> {
    let obj = doc.object(id).expect("object");
    if obj.push_pull_overshoots(face, d) {
        return doc.push_pull_through(id, face, d).map(|(r, _)| r);
    }
    let op = if obj.is_flat_sub_face(face) {
        KernelOp::ExtrudeSubFace {
            sub_face: face,
            distance: d,
        }
    } else {
        KernelOp::PushPull { face, distance: d }
    };
    doc.apply_object_op(id, op).map(|_| vec![id])
}

fn is_non_manifold(e: &DocumentError) -> bool {
    matches!(
        e,
        DocumentError::Op(KernelOpError::PushPull(PushPullError::NonManifoldResult))
    )
}

/// Draw order of the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    /// Draw A and B, then tunnel A.
    BothFirst,
    /// Draw A, tunnel A, then draw B on the holed top.
    TunnelFirst,
}

/// The wall with A tunneled and B drawn, and B's face.
fn scene_on(side: Side, class: &Class, order: Order) -> (Wall, FaceId) {
    let mut w = box_face(side);
    let (a, b, (bx, by)) = shapes(class.name, &w);
    let seed = w.face;
    let mut a_face = None;
    if class.has_a {
        a_face = Some(draw_region(&mut w, seed, a.0.clone(), a.1));
    }
    let tunnel = |w: &mut Wall, face: FaceId| {
        let r = app_push(&mut w.doc, w.id, face, -1.0)
            .unwrap_or_else(|e| panic!("{}: the first tunnel is refused: {e:?}", class.name));
        w.id = r[0];
    };
    let (probe_x, probe_y) = (1.9, 1.9);
    match order {
        Order::BothFirst => {
            let seed = face_at(&w, probe_x, probe_y);
            draw_region(&mut w, seed, b.0.clone(), b.1);
            if a_face.is_some() {
                let af = face_at(&w, a_probe(class.name), a_probe_y(class.name));
                tunnel(&mut w, af);
            }
        }
        Order::TunnelFirst => {
            if let Some(af) = a_face {
                tunnel(&mut w, af);
            }
            let seed = face_at(&w, probe_x, probe_y);
            draw_region(&mut w, seed, b.0.clone(), b.1);
        }
    }
    let face = face_at(&w, bx, by);
    (w, face)
}

/// A point inside shape A (and outside B) per class.
fn a_probe(class: &str) -> f64 {
    match class {
        "c2b_disc_touches_rect_hole_corner" | "c2a_disc_vertex_on_rect_hole_edge_middle" => 0.6,
        "c3_two_rects_share_a_corner" | "c4_rects_share_part_of_an_edge" => 0.6,
        "c4b_rects_share_a_whole_edge" => 0.6,
        "c5_disc_touches_outer_edge_other_hole_elsewhere" => 1.5,
        _ => 0.6,
    }
}
fn a_probe_y(class: &str) -> f64 {
    match class {
        "c2b_disc_touches_rect_hole_corner" => 0.7,
        "c2a_disc_vertex_on_rect_hole_edge_middle" => 1.0,
        "c3_two_rects_share_a_corner" => 0.6,
        "c4_rects_share_part_of_an_edge" | "c4b_rects_share_a_whole_edge" => 0.6,
        "c5_disc_touches_outer_edge_other_hole_elsewhere" => 1.5,
        _ => 1.0,
    }
}

fn orders(class: &Class) -> Vec<Order> {
    if class.both_first {
        vec![Order::BothFirst, Order::TunnelFirst]
    } else {
        vec![Order::TunnelFirst]
    }
}

/// The real outcome of the app's push on a COPY of the document: the typed
/// error, or `None` for a commit that validates and is watertight.
fn real(w: &Wall, face: FaceId, d: f64) -> Option<DocumentError> {
    let mut doc = w.doc.clone();
    match app_push(&mut doc, w.id, face, d) {
        Ok(results) => {
            for r in results {
                let obj = doc.object(r).expect("result");
                obj.validate().expect("a committed push validates");
                assert_eq!(obj.watertight(), WatertightState::Watertight);
            }
            None
        }
        Err(e) => Some(e),
    }
}

/// The class table, run once per face: the same expected outcomes on the
/// top and on the bottom.
macro_rules! class_table {
    ($side:expr) => {
        fn scene(class: &Class, order: Order) -> (Wall, FaceId) {
            scene_on($side, class, order)
        }

// ----------------------------------------------- 0. today's real outcomes

/// The probe, pinned (green today): the failing classes refuse
/// `NonManifoldResult` at through depths and commit at every blind depth
/// and pull; the others commit everywhere. Neither draw order matters.
#[test]
fn the_real_push_has_the_probed_outcomes() {
    for class in CLASSES {
        for order in orders(class) {
            let (w, face) = scene(class, order);
            for d in THROUGH {
                let got = real(&w, face, d);
                if class.through_fails {
                    let e =
                        got.unwrap_or_else(|| panic!("{} {order:?} d={d}: committed", class.name));
                    assert!(is_non_manifold(&e), "{} {order:?} d={d}: {e:?}", class.name);
                } else {
                    assert!(got.is_none(), "{} {order:?} d={d}: {got:?}", class.name);
                }
            }
            for d in BLIND.iter().chain(PULL.iter()) {
                let got = real(&w, face, *d);
                assert!(got.is_none(), "{} {order:?} d={d}: {got:?}", class.name);
            }
        }
    }
}

// ----------------------------------------------- the dry run (the oracle)

mod verdict {
    use super::*;
    use kernel::NodeId;

    fn check(w: &Wall, face: FaceId, d: f64) -> Result<(), PushPullError> {
        w.doc.push_pull_check(w.id, face, d)
    }

    /// The failing classes are blocked at the through depths named by the
    /// design (-1.0, -1.00001, -1.01), in either draw order.
    #[test]
    fn through_depths_are_blocked_where_two_holes_would_touch() {
        for class in CLASSES.iter().filter(|c| c.through_fails) {
            for order in orders(class) {
                let (w, face) = scene(class, order);
                for d in [-1.0, -1.00001, -1.01, -5.0] {
                    assert_eq!(
                        check(&w, face, d),
                        Err(PushPullError::TouchingHolesThrough),
                        "{} {order:?} d={d}",
                        class.name
                    );
                }
            }
        }
    }

    /// Not blocked anywhere: pockets, pulls, and the classes whose through
    /// push commits (edge-middle contact, shared edges, outer edge, overlap,
    /// control).
    #[test]
    fn everything_else_is_not_blocked() {
        for class in CLASSES {
            for order in orders(class) {
                let (w, face) = scene(class, order);
                let depths: Vec<f64> = BLIND
                    .iter()
                    .chain(PULL.iter())
                    .copied()
                    .chain(if class.through_fails {
                        vec![]
                    } else {
                        THROUGH.to_vec()
                    })
                    .collect();
                for d in depths {
                    assert_eq!(check(&w, face, d), Ok(()), "{} {order:?} d={d}", class.name);
                }
            }
        }
    }

    /// The check agrees with the real push everywhere: blocked exactly when
    /// the real push dies `NonManifoldResult`; passes when it commits; never
    /// claims `TouchingHolesThrough` for any other refusal.
    #[test]
    fn the_check_is_consistent_with_the_real_push() {
        for class in CLASSES {
            for order in orders(class) {
                let (w, face) = scene(class, order);
                for d in THROUGH.iter().chain(BLIND.iter()).chain(PULL.iter()) {
                    let v = check(&w, face, *d);
                    match real(&w, face, *d) {
                        None => assert_eq!(v, Ok(()), "{} {order:?} d={d}", class.name),
                        Some(e) if is_non_manifold(&e) => assert_eq!(
                            v,
                            Err(PushPullError::TouchingHolesThrough),
                            "{} {order:?} d={d}",
                            class.name
                        ),
                        Some(_) => assert_ne!(
                            v,
                            Err(PushPullError::TouchingHolesThrough),
                            "{} {order:?} d={d}",
                            class.name
                        ),
                    }
                }
            }
        }
    }

    /// Pure: the document, its history and the redo stack are exactly as
    /// before, for a blocked verdict and a passing one.
    #[test]
    fn the_check_changes_nothing() {
        let class = &CLASSES[0];
        let (mut w, face) = scene(class, Order::BothFirst);
        let obj_before = w.obj().clone();
        for d in [-1.0, -0.5, 0.25, -1.01] {
            let bytes = w.doc.save();
            let (undo, redo, generation) = (
                w.doc.undo_depth(),
                w.doc.redo_depth(),
                w.doc.history_generation(),
            );
            let _ = check(&w, face, d);
            assert_eq!(w.doc.save(), bytes, "d={d}: saved bytes changed");
            assert_eq!(w.doc.undo_depth(), undo);
            assert_eq!(w.doc.redo_depth(), redo);
            assert_eq!(w.doc.history_generation(), generation);
        }
        assert_eq!(w.obj().faces().len(), obj_before.faces().len());
        // Undo/redo still behave as if no check had run: undo the
        // tunnel, redo it, and the blocked verdict is the same.
        let bytes = w.doc.save();
        w.doc.undo().expect("undo the tunnel");
        w.doc.redo().expect("redo the tunnel");
        assert_eq!(w.doc.save(), bytes);
    }

    /// An object inside a component: the same verdict through the member's
    /// own id. (`push_pull_check` takes no component argument: members are
    /// ordinary objects of the document. If the implementer finds a member
    /// cannot be named this way, the app's in-component push is not
    /// covered and the note must say so.)
    #[test]
    fn a_member_of_a_component_is_checked_the_same_way() {
        let class = &CLASSES[0];
        let (mut w, _) = scene(class, Order::BothFirst);
        let id = w.id;
        let (component, _, _) = w
            .doc
            .make_component(&[NodeId::Object(id)])
            .expect("make component");
        let member = w.doc.def_members(component).expect("members")[0];
        let (bx, by) = (1.2, 1.0);
        let p = w.at(bx, by);
        let obj = w.doc.object(member).expect("member");
        let face = group_faces(obj, &w.plane)
            .into_iter()
            .find(|&f| obj.face_contains_point(f, p))
            .expect("B's face on the member");
        assert!(
            w.doc
                .push_pull_through_in_component(component, member, face, -1.0)
                .is_err_and(|e| is_non_manifold(&e)),
            "the real in-component push dies NonManifoldResult"
        );
        assert_eq!(
            w.doc.push_pull_check(member, face, -1.0),
            Err(PushPullError::TouchingHolesThrough)
        );
        assert_eq!(w.doc.push_pull_check(member, face, -0.5), Ok(()));
    }

    /// An unknown face is still the typed refusal it always was, never the
    /// new verdict.
    #[test]
    fn a_stale_face_is_not_the_new_verdict() {
        let class = &CLASSES[0];
        let (w, _) = scene(class, Order::BothFirst);
        let stale = FaceId::default();
        assert_ne!(
            w.doc.push_pull_check(w.id, stale, -1.0),
            Err(PushPullError::TouchingHolesThrough)
        );
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(40))]

            /// Over random through depths (at and past the thickness) the
            /// disc-touching-disc scene is blocked and the real push dies;
            /// over random blind depths and pulls both commit.
            #[test]
            fn random_depths_agree_with_the_real_push(
                over in 0.0..4.0f64,
                blind in 0.001..0.99998f64,
                pull in 0.01..2.0f64,
            ) {
                let (w, face) = scene(&CLASSES[0], Order::BothFirst);
                let through = -(1.0 + over);
                prop_assert_eq!(check(&w, face, through), Err(PushPullError::TouchingHolesThrough));
                prop_assert!(real(&w, face, through).is_some_and(|e| is_non_manifold(&e)));
                for d in [-blind, pull] {
                    prop_assert_eq!(check(&w, face, d), Ok(()));
                    prop_assert!(real(&w, face, d).is_none());
                }
            }
        }
    }
}
    };
}

mod top {
    use super::*;
    class_table!(Side::Top);
}

mod bottom {
    use super::*;
    class_table!(Side::Bottom);
}
