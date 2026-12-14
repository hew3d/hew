//! Oracle specs for the overlap-sliver scene (a new required behavior of
//! `Document::push_pull_check`).
//!
//! The scene: two shapes drawn as plain LINES on a plate's face, B overlapping
//! A in a small triangle (A's rim crosses B's outline). A's rest is tunneled
//! (through cut), which leaves the overlap triangle standing in the tunnel.
//! Pushing B's rest BLIND (any depth into the material) is refused after the
//! click with `NonManifoldResult` today, while the dry run says `Ok`: no valid
//! result exists (the triangle's column would stay joined to the solid only
//! along vertical lines), so the check must block it in red before the click,
//! at blind depths as well as at through depths.
//!
//! Decision left to the implementer: which error KIND the check reports. These
//! specs only require that the check returns an `Err` and that it is the SAME
//! error the real push dies with (both agree).
//!
//! The scene is built identically on the top and the bottom face: the polygons
//! are the ones the old c6 builder made on the bottom face (B mirrored about
//! the line y = 1, vertex 0 pinned at the midpoint of A's edge a0-a1), lifted
//! to the top for the top face.

use kernel::topo::WatertightState;
use kernel::{
    CurveGeom, Document, DocumentError, FaceId, KernelOp, KernelOpError, ObjectId, Point3,
    PushPullError, Vec3,
};

use crate::face_arrangement_support;
use face_arrangement_support::*;

type Poly = Vec<Point3>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Top,
    Bottom,
}
const SIDES: [Side; 2] = [Side::Top, Side::Bottom];

fn wall(side: Side) -> Wall {
    let nz = if side == Side::Top { 1.0 } else { -1.0 };
    wall_of_box(ground(), 2.0, 2.0, 1.0, move |_| Vec3::new(0.0, 0.0, nz))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    /// Draw A and B, then tunnel A.
    BothFirst,
    /// Draw A, tunnel A, then draw B on the holed face.
    TunnelFirst,
}

/// Fractions of the 1 m thickness for the blind depths.
const FRACTIONS: [f64; 7] = [0.001, 0.01, 0.1, 0.25, 0.5, 0.9, 0.99];
const THROUGH: [f64; 2] = [-1.0, -1.01];

fn blind() -> Vec<f64> {
    FRACTIONS.iter().map(|f| -f).collect()
}
fn pulls() -> [f64; 3] {
    [0.001, 0.1, 0.5]
}

// ------------------------------------------------------------ the scenes

struct Spec {
    a: Poly,
    a_claim: Option<CurveGeom>,
    b: Poly,
    b_claim: Option<CurveGeom>,
    /// A point inside A (outside B) and one inside B (outside A).
    a_pt: Point3,
    b_pt: Point3,
}

/// The old c6 builder, verbatim (world x/y read as frame (u, v)): on the
/// bottom face it makes the overlap-sliver scene.
fn old_c6(w: &Wall) -> (Poly, Poly, Point3) {
    let r = 0.3;
    let a = w.ring(0.6, 1.0, r, 24, 0.0);
    let m = Point3::new(
        (a[0].x + a[1].x) / 2.0,
        (a[0].y + a[1].y) / 2.0,
        (a[0].z + a[1].z) / 2.0,
    );
    let d = (m.x - w.at(0.6, 1.0).x, m.y - w.at(0.6, 1.0).y);
    let len = (d.0 * d.0 + d.1 * d.1).sqrt();
    let (cx, cy) = (m.x + r * d.0 / len, m.y + r * d.1 / len);
    let phase = kernel::trig::atan2(m.y - cy, m.x - cx);
    let mut b = w.ring(cx, cy, r, 24, phase);
    b[0] = m;
    (a, b, w.at(cx, cy))
}

/// The sliver scene on `side`, plain lines (no curve claim).
fn sliver(side: Side) -> Spec {
    let bw = wall(Side::Bottom);
    let (a, b, pb) = old_c6(&bw);
    // A point inside B and outside A: the bottom frame point (cx, cy) read as
    // world is what the diagnosis scene used; use B's world-side probe.
    let b_pt = Point3::new(1.1923, 0.9220, 0.0);
    let _ = pb;
    match side {
        Side::Bottom => Spec {
            a,
            a_claim: None,
            b,
            b_claim: None,
            a_pt: Point3::new(0.6, 1.0, 0.0),
            b_pt,
        },
        Side::Top => {
            let up = |p: &Point3| Point3::new(p.x, p.y, 1.0);
            let mut a: Poly = a.iter().map(up).collect();
            let mut b: Poly = b.iter().map(up).collect();
            a.reverse();
            b.reverse();
            Spec {
                a,
                a_claim: None,
                b,
                b_claim: None,
                a_pt: Point3::new(0.6, 1.0, 1.0),
                b_pt: Point3::new(b_pt.x, b_pt.y, 1.0),
            }
        }
    }
}

/// Frame-native disc scenes (identical on both faces).
fn discs(w: &Wall, b_center: (f64, f64), claims: bool) -> Spec {
    let r = 0.3;
    let (a, b) = (
        w.ring(0.6, 1.0, r, 24, 0.0),
        w.ring(b_center.0, b_center.1, r, 24, 0.0),
    );
    Spec {
        a,
        a_claim: claims.then(|| w.circle_geom(0.6, 1.0, r)),
        b,
        b_claim: claims.then(|| w.circle_geom(b_center.0, b_center.1, r)),
        a_pt: w.at(0.6, 1.0),
        b_pt: w.at(b_center.0 + 0.1, b_center.1),
    }
}

/// True c6 in the face's own frame: B's vertex 0 on the middle of A's polygon
/// edge a0-a1, B's center straight out from A's center.
fn true_c6(w: &Wall) -> Spec {
    let r = 0.3;
    let a = w.ring(0.6, 1.0, r, 24, 0.0);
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
    Spec {
        a_claim: Some(w.circle_geom(0.6, 1.0, r)),
        a,
        b,
        b_claim: Some(w.circle_geom(cx, cy, r)),
        a_pt: w.at(0.6, 1.0),
        b_pt: w.at(cx, cy),
    }
}

fn face_at_point(w: &Wall, p: Point3) -> FaceId {
    group_faces(w.obj(), &w.plane)
        .into_iter()
        .find(|&f| w.obj().face_contains_point(f, p))
        .unwrap_or_else(|| panic!("no group face holds {p:?}"))
}

/// How the app pushes `face` by `d` (`Scene::push_pull`).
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

/// What to tunnel before B is pushed.
#[derive(Clone, Copy, PartialEq)]
enum Tunnel {
    /// A's rest only.
    ARest,
    /// Nothing.
    None,
}

fn tunnel(w: &mut Wall, face: FaceId, what: &str) {
    let r = app_push(&mut w.doc, w.id, face, -1.0)
        .unwrap_or_else(|e| panic!("{what}: the tunnel is refused: {e:?}"));
    w.id = r[0];
}

/// Builds the scene; returns the wall (with A tunneled as asked) and B's face.
fn build(mut w: Wall, s: &Spec, order: Order, what: Tunnel) -> (Wall, FaceId) {
    let seed = w.face;
    let a_face = draw_region(&mut w, seed, s.a.clone(), s.a_claim);
    let far = w.at(1.9, 1.9);
    match order {
        Order::BothFirst => {
            let seed = face_at_point(&w, far);
            w.draw_loop(seed, &s.b, s.b_claim).expect("B draws");
            if what != Tunnel::None {
                let af = face_at_point(&w, s.a_pt);
                tunnel(&mut w, af, "A's rest");
            }
        }
        Order::TunnelFirst => {
            if what != Tunnel::None {
                tunnel(&mut w, a_face, "A");
            }
            let seed = face_at_point(&w, far);
            w.draw_loop(seed, &s.b, s.b_claim).expect("B draws");
        }
    }
    let face = face_at_point(&w, s.b_pt);
    (w, face)
}

/// The app's push on a copy: Ok only for a committed, valid, watertight result.
fn real(w: &Wall, face: FaceId, d: f64) -> Result<(), DocumentError> {
    let mut doc = w.doc.clone();
    for r in app_push(&mut doc, w.id, face, d)? {
        let obj = doc.object(r).expect("result");
        obj.validate().expect("a committed push validates");
        assert_eq!(obj.watertight(), WatertightState::Watertight);
    }
    Ok(())
}

fn check(w: &Wall, face: FaceId, d: f64) -> Result<(), PushPullError> {
    w.doc.push_pull_check(w.id, face, d)
}

fn all_depths() -> Vec<f64> {
    blind().into_iter().chain(THROUGH).collect()
}

/// Neighbors: the check is Ok and the real push commits at every depth.
fn assert_commits(label: &str, w: &Wall, face: FaceId, depths: &[f64]) {
    let mut bad = Vec::new();
    for &d in depths {
        let (r, c) = (real(w, face, d), check(w, face, d));
        if r.is_err() || c.is_err() {
            bad.push(format!("{label} d={d}: real={r:?} check={c:?}"));
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

fn every_depth() -> Vec<f64> {
    all_depths().into_iter().chain(pulls()).collect()
}

// -------------------------------------------------- (a) the sliver: blocked

/// Pinned (green today): the real push is refused at every depth into the
/// material, blind and through, on both faces. This is what makes the dry run's
/// `Ok` a defect, and it contradicts nothing if a fix later changes the
/// refusal (then this is the spec to revisit with the maintainer).
#[test]
fn sliver_the_real_push_refuses_at_every_depth() {
    for side in SIDES {
        let w = wall(side);
        let (w, face) = build(w, &sliver(side), Order::BothFirst, Tunnel::ARest);
        for d in all_depths() {
            let r = real(&w, face, d);
            assert!(
                matches!(
                    r,
                    Err(DocumentError::Op(KernelOpError::PushPull(
                        PushPullError::NonManifoldResult
                    )))
                ),
                "{side:?} d={d}: {r:?}"
            );
        }
    }
}

/// RED today: the check must return `Err` at every blind depth and at the
/// through depths, on the top and the bottom face, and it must be the SAME
/// refusal the real push dies with.
#[test]
fn sliver_the_check_blocks_every_depth_with_the_same_refusal_as_the_push() {
    let mut bad = Vec::new();
    for side in SIDES {
        let (w, face) = build(wall(side), &sliver(side), Order::BothFirst, Tunnel::ARest);
        for d in all_depths() {
            let real_err = match real(&w, face, d) {
                Err(DocumentError::Op(KernelOpError::PushPull(e))) => e,
                other => {
                    bad.push(format!(
                        "{side:?} d={d}: real push is {other:?}, not a push refusal"
                    ));
                    continue;
                }
            };
            let c = check(&w, face, d);
            // Blind depths: exactly the refusal the push dies with. Through
            // depths keep the established pairing: a push that dies
            // NonManifoldResult is reported by the check as
            // TouchingHolesThrough there.
            let is_blind = blind().contains(&d);
            let same = if is_blind {
                c == Err(real_err)
            } else {
                c == Err(real_err)
                    || (real_err == PushPullError::NonManifoldResult
                        && c == Err(PushPullError::TouchingHolesThrough))
            };
            if !same {
                bad.push(format!("{side:?} d={d}: check={c:?}, real={real_err:?}"));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} not blocked as the push is:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// RED today: the blind depths alone (the through depths already agree),
/// so a fix that only blocks through depths shows up here.
#[test]
fn sliver_the_check_blocks_blind_depths() {
    let mut bad = Vec::new();
    for side in SIDES {
        let (w, face) = build(wall(side), &sliver(side), Order::BothFirst, Tunnel::ARest);
        for d in blind() {
            if check(&w, face, d).is_ok() {
                bad.push(format!("{side:?} d={d}: check Ok"));
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

// ------------------------------------- (b) neighbors that must not block

// Not written: "the triangle pushed together with B's rest as one region".
// The kernel API has no multi-face push, and the triangle cannot be tunneled
// on its own (NonManifoldResult) nor before A's rest (A's rest is then refused
// NonManifoldResult), so that scene is not constructible.

/// The same shapes, A tunneled first, B drawn afterwards: commits everywhere.
#[test]
fn guard_tunnel_first_order_commits() {
    for side in SIDES {
        let (w, face) = build(wall(side), &sliver(side), Order::TunnelFirst, Tunnel::ARest);
        assert_commits(&format!("{side:?}"), &w, face, &every_depth());
    }
}

/// The same shapes with nothing tunneled yet (B's rest pushed into the plain
/// plate): commits everywhere.
#[test]
fn guard_nothing_tunneled_commits() {
    for side in SIDES {
        let (w, face) = build(wall(side), &sliver(side), Order::BothFirst, Tunnel::None);
        assert_commits(&format!("{side:?}"), &w, face, &every_depth());
    }
}

/// B far from A, drawn as plain lines, A tunneled: commits everywhere.
#[test]
fn guard_b_far_from_a_commits() {
    for side in SIDES {
        for order in [Order::BothFirst, Order::TunnelFirst] {
            let w = wall(side);
            let s = discs(&w, (1.5, 1.0), false);
            let (w, face) = build(w, &s, order, Tunnel::ARest);
            assert_commits(&format!("{side:?} {order:?}"), &w, face, &every_depth());
        }
    }
}

/// c7, a plain overlapping pair that already commits (A tunneled first, B
/// overlapping the hole), with and without the circle claims.
#[test]
fn guard_c7_plain_overlap_commits() {
    for side in SIDES {
        for claims in [false, true] {
            let w = wall(side);
            let mut s = discs(&w, (1.0, 1.0), claims);
            s.b_pt = w.at(1.25, 1.0);
            let (w, face) = build(w, &s, Order::TunnelFirst, Tunnel::ARest);
            assert_commits(
                &format!("{side:?} claims={claims}"),
                &w,
                face,
                &every_depth(),
            );
        }
    }
}

/// True c6 (B's vertex on the middle of A's polygon edge), built in the face's
/// own frame, on both faces and in both orders: commits everywhere.
#[test]
fn guard_true_c6_commits_on_both_faces() {
    for side in SIDES {
        for order in [Order::BothFirst, Order::TunnelFirst] {
            let w = wall(side);
            let s = true_c6(&w);
            let (w, face) = build(w, &s, order, Tunnel::ARest);
            assert_commits(&format!("{side:?} {order:?}"), &w, face, &every_depth());
        }
    }
}
