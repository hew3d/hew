//! Round-2 oracle specs for the touching-holes dry run
//! (`Document::push_pull_check`, `PushPullError::TouchingHolesThrough`).
//! Companion of `touching_holes_specs.rs`, which stays as it is.
//!
//! 1. A pocket cut from the OPPOSITE face, then a through push of a face
//!    whose rim vertex coincides with the pocket rim: the real push dies
//!    `NonManifoldResult` for the touching reason, so the check must say
//!    `TouchingHolesThrough` (it said the raw `NonManifoldResult`, and the
//!    tool showed no red before the click).
//! 2. A `NonManifoldResult` that has nothing to do with touching holes is
//!    not labeled `TouchingHolesThrough`: a through push on an imported box
//!    whose top is bent by 1e-5 m dies for the bend, not for any hole.
//!    These pin that such pushes stay plain. The WouldVanish guard kills
//!    the arm widened to any error; the bent-face guards do NOT kill the
//!    witness replaced by `true` (the cause gate keeps them plain on its
//!    own), and the cause arm is pinned only by the in-crate test in
//!    `document.rs`.
//! 3. A cost guard: the dry run of a through push on a plate of 223 faces
//!    stays within a generous multiple of one real push (a ratio, so the
//!    machine's speed does not matter).

use std::time::Instant;

use kernel::import::{ImportNode, ImportScene, MeshRecipe};
use kernel::topo::WatertightState;
use kernel::{
    CurveGeom, Document, DocumentError, FaceId, KernelOp, KernelOpError, ObjectId, Point3,
    PushPullError, Vec3,
};

use crate::face_arrangement_support;
use face_arrangement_support::*;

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

/// The real outcome of the app's push on a COPY of the document.
fn real(doc: &Document, id: ObjectId, face: FaceId, d: f64) -> Option<DocumentError> {
    let mut doc = doc.clone();
    match app_push(&mut doc, id, face, d) {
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

fn face_at_opt(w: &Wall, x: f64, y: f64) -> Option<FaceId> {
    let p = w.at(x, y);
    group_faces(w.obj(), &w.plane)
        .into_iter()
        .find(|&f| w.obj().face_contains_point(f, p))
}

fn disc(w: &Wall, cx: f64, cy: f64, r: f64) -> (Vec<Point3>, CurveGeom) {
    (w.ring(cx, cy, r, 24, 0.0), w.circle_geom(cx, cy, r))
}

// ------------------------------------------- 1. the opposite-face pocket

struct Opposite {
    doc: Document,
    id: ObjectId,
    /// The top face B, whose rim vertex coincides with the pocket's rim.
    b_face: FaceId,
}

/// A 2 x 2 x 1 box. Disc A (r 0.3, 24 points) is drawn on the BOTTOM face
/// and pushed blind -0.5 (a pocket from below). Disc B is drawn on the TOP
/// with the rim vertex nearest A's vertex 0 moved onto that vertex's xy.
fn opposite_pocket() -> Opposite {
    let top = wall_of_box(ground(), 2.0, 2.0, 1.0, |_| Vec3::new(0.0, 0.0, 1.0));
    let bot = wall_of_box(ground(), 2.0, 2.0, 1.0, |n| Vec3::new(-n.x, -n.y, -n.z));
    // One document, two frames: the bottom's to draw A, the top's to draw B.
    let (doc, id) = (top.doc.clone(), top.id);
    let mut wb = Wall {
        doc,
        id,
        face: bot.face,
        plane: bot.plane,
        origin: bot.origin,
        u: bot.u,
        v: bot.v,
    };
    let r = 0.3;
    let (a, ga) = disc(&wb, 0.6, 1.0, r);
    let a_face = draw_region(&mut wb, bot.face, a.clone(), Some(ga));
    let pocket = app_push(&mut wb.doc, wb.id, a_face, -0.5).expect("the blind pocket commits");
    wb.id = pocket[0];

    let c = wb.at(0.6, 1.0);
    let mut wt = Wall {
        doc: wb.doc,
        id: wb.id,
        face: top.face,
        plane: top.plane,
        origin: top.origin,
        u: top.u,
        v: top.v,
    };
    // B's center: out from A's center through A's vertex 0, one radius.
    let (dx, dy) = (a[0].x - c.x, a[0].y - c.y);
    let len = (dx * dx + dy * dy).sqrt();
    let world = (a[0].x + r * dx / len, a[0].y + r * dy / len);
    let rel = Point3::new(world.0, world.1, wt.origin.z) - wt.origin;
    let (bx, by) = (rel.dot(wt.u), rel.dot(wt.v));
    let mut b = wt.ring(bx, by, r, 24, 0.0);
    let target = Point3::new(a[0].x, a[0].y, wt.origin.z);
    let k = (0..b.len())
        .min_by(|&i, &j| {
            let di = (b[i] - target).length();
            let dj = (b[j] - target).length();
            di.partial_cmp(&dj).expect("finite")
        })
        .expect("a ring");
    b[k] = target;
    let seed = face_at_opt(&wt, 1.9, 1.9).expect("the top face");
    let geom = wt.circle_geom(bx, by, r);
    let b_face = draw_region(&mut wt, seed, b, Some(geom));
    Opposite {
        doc: wt.doc,
        id: wt.id,
        b_face,
    }
}

/// Green today: the scene is the one the review reproduced. The through
/// push dies `NonManifoldResult` at every through depth; every pocket and
/// pull of B commits.
#[test]
fn the_opposite_pocket_scene_has_the_probed_outcomes() {
    let s = opposite_pocket();
    for d in [-1.0, -1.00001, -1.01, -5.0] {
        let e = real(&s.doc, s.id, s.b_face, d)
            .unwrap_or_else(|| panic!("d={d}: the through push committed"));
        assert!(is_non_manifold(&e), "d={d}: {e:?}");
    }
    for d in [-0.5, -0.9, -0.99, 0.25] {
        let got = real(&s.doc, s.id, s.b_face, d);
        assert!(got.is_none(), "d={d}: {got:?}");
    }
}

/// RED today: the check returns the raw `NonManifoldResult` where the real
/// push dies the touching way, so the tool shows nothing before the click.
/// Blocked exactly at the through depths; pockets and pulls pass.
#[test]
fn a_through_push_whose_rim_meets_an_opposite_pocket_is_blocked_before_the_click() {
    let s = opposite_pocket();
    for d in [-1.0, -1.00001, -1.01, -5.0] {
        assert_eq!(
            s.doc.push_pull_check(s.id, s.b_face, d),
            Err(PushPullError::TouchingHolesThrough),
            "d={d}"
        );
    }
    for d in [-0.5, -0.9, -0.99, 0.25] {
        assert_eq!(s.doc.push_pull_check(s.id, s.b_face, d), Ok(()), "d={d}");
    }
}

/// The check and the real push agree at every depth of the scene: the
/// touching label exactly when the real push dies `NonManifoldResult`.
/// (Same law as `the_check_is_consistent_with_the_real_push`, in the scene
/// the 11-class table does not build.) RED today at the through depths.
#[test]
fn the_check_agrees_with_the_real_push_in_the_opposite_pocket_scene() {
    let s = opposite_pocket();
    for d in [-5.0, -1.01, -1.0, -0.99, -0.9, -0.5, 0.25, 0.5] {
        let v = s.doc.push_pull_check(s.id, s.b_face, d);
        match real(&s.doc, s.id, s.b_face, d) {
            None => assert_eq!(v, Ok(()), "d={d}"),
            Some(e) if is_non_manifold(&e) => {
                assert_eq!(v, Err(PushPullError::TouchingHolesThrough), "d={d}")
            }
            Some(_) => assert_ne!(v, Err(PushPullError::TouchingHolesThrough), "d={d}"),
        }
    }
}

// ------------------------------------- 2. a non-touching NonManifoldResult

/// A 2 x 2 x 1 box built as an imported mesh, its top corner (2, 2, 1)
/// raised by `bend` (flat only to the import tolerance). No hole anywhere.
fn imported_box(bend: f64) -> (Document, ObjectId) {
    let mut pts = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(2.0, 0.0, 1.0),
        Point3::new(2.0, 2.0, 1.0),
        Point3::new(0.0, 2.0, 1.0),
    ];
    pts[6].z += bend;
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let count = faces.len();
    let mesh = MeshRecipe {
        name: "bent box".into(),
        positions: pts,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; count],
        face_uv_frames: vec![None; count],
        face_holes: vec![vec![]; count],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: vec![],
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: vec![],
        tags: vec![],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).expect("the bent box is taken in");
    let id = doc.visible_object_ids()[0];
    (doc, id)
}

/// The face of `id` whose unit normal is nearest `n`.
fn face_facing(doc: &Document, id: ObjectId, n: [f64; 3]) -> FaceId {
    let obj = doc.object(id).expect("object");
    obj.faces()
        .keys()
        .max_by(|&a, &b| {
            let s = |f: FaceId| {
                let p = obj.faces()[f].plane.normal();
                p.x * n[0] + p.y * n[1] + p.z * n[2]
            };
            s(a).partial_cmp(&s(b)).expect("finite")
        })
        .expect("a face")
}

/// An L-shaped prism imported as a mesh, 1 tall, footprint (0, 0) (2, 0)
/// (2, 1) (1, 1) (1, 2) (0, 2), its top corner (2, 1, 1) raised by `bend`.
/// No hole anywhere.
fn imported_ell(bend: f64) -> (Document, ObjectId) {
    let foot = [
        (0.0, 0.0),
        (2.0, 0.0),
        (2.0, 1.0),
        (1.0, 1.0),
        (1.0, 2.0),
        (0.0, 2.0),
    ];
    let n = foot.len();
    let mut pts: Vec<Point3> = foot.iter().map(|&(x, y)| Point3::new(x, y, 0.0)).collect();
    pts.extend(foot.iter().map(|&(x, y)| Point3::new(x, y, 1.0)));
    pts[n + 2].z += bend;
    let mut faces = vec![(0..n).rev().collect::<Vec<_>>(), (n..2 * n).collect()];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(vec![i, j, n + j, n + i]);
    }
    let count = faces.len();
    let mesh = MeshRecipe {
        name: "bent ell".into(),
        positions: pts,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; count],
        face_uv_frames: vec![None; count],
        face_holes: vec![vec![]; count],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: vec![],
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: vec![],
        tags: vec![],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).expect("the bent ell is taken in");
    let id = doc.visible_object_ids()[0];
    (doc, id)
}

/// On a box imported with its top bent by 1e-5 m, a through push of a SIDE
/// face removes the whole box: it dies `WouldVanish` (a flat box answers
/// the same) or, as it did before the small-angle boolean fix,
/// `NonManifoldResult` for the bent top. Either way the label must not be
/// `TouchingHolesThrough`.
///
/// The case the test exists for, a through push that dies
/// `NonManifoldResult` with no hole anywhere, is the bent L: pushing the
/// end face of its arm through cuts the arm off and leaves the rest, and
/// that push dies `NonManifoldResult` for the bent corner (probed). The
/// label must not be `TouchingHolesThrough`. It does not pin the witness
/// or the cause arm separately.
#[test]
fn a_non_manifold_push_with_no_touching_hole_is_not_labeled_touching_holes() {
    let (doc, id) = imported_box(1e-5);
    for n in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        let face = face_facing(&doc, id, n);
        for d in [-3.0, -5.0] {
            let e = real(&doc, id, face, d)
                .unwrap_or_else(|| panic!("{n:?} d={d}: the real push committed"));
            assert!(
                is_non_manifold(&e)
                    || matches!(
                        e,
                        DocumentError::Op(KernelOpError::PushPull(PushPullError::WouldVanish))
                    ),
                "{n:?} d={d}: precondition: {e:?}"
            );
            assert_ne!(
                doc.push_pull_check(id, face, d),
                Err(PushPullError::TouchingHolesThrough),
                "{n:?} d={d}: a bent import is not two holes touching"
            );
        }
    }

    let (doc, id) = imported_ell(1e-5);
    let obj = doc.object(id).expect("object");
    let arm_end = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(1.5, 1.0, 0.5)))
        .expect("the arm's end face");
    for d in [-1.5, -3.0, -5.0] {
        let e = real(&doc, id, arm_end, d)
            .unwrap_or_else(|| panic!("ell d={d}: the real push committed"));
        assert!(is_non_manifold(&e), "ell d={d}: precondition: {e:?}");
        assert_ne!(
            doc.push_pull_check(id, arm_end, d),
            Err(PushPullError::TouchingHolesThrough),
            "ell d={d}: a bent import is not two holes touching"
        );
    }
}

/// Green today; pins that a bent face's `NonManifoldResult` stays plain. It
/// does not pin the witness: the bent-top push dies with no boolean cause,
/// so the cause gate alone keeps it plain (the mutant witness := true
/// survives; see `touching_holes_cause_specs.rs` and the in-crate test of
/// the cause arm in `document.rs`).
#[test]
fn a_bent_face_that_meets_no_wall_line_is_not_labeled_touching_holes() {
    let (doc, id) = imported_box(1e-5);
    let face = face_facing(&doc, id, [0.0, 0.0, 1.0]);
    for d in [-1.0, -1.5, -3.0] {
        let e = real(&doc, id, face, d).unwrap_or_else(|| panic!("d={d}: committed"));
        assert!(is_non_manifold(&e), "d={d}: precondition: {e:?}");
        assert_eq!(
            doc.push_pull_check(id, face, d),
            Err(PushPullError::NonManifoldResult),
            "d={d}"
        );
    }
}

/// Green today, kills "arm widened to any error" (K3): pushing the whole
/// top of a native box all the way through removes the solid
/// (`WouldVanish`). Every ring vertex starts a box edge along travel, so the
/// witness holds; only the error kind keeps the label off.
#[test]
fn a_through_push_that_would_vanish_is_not_labeled_touching_holes() {
    let w = wall_of_box(ground(), 2.0, 2.0, 1.0, |_| Vec3::new(0.0, 0.0, 1.0));
    for d in [-1.0, -1.5, -3.0] {
        let e = real(&w.doc, w.id, w.face, d).unwrap_or_else(|| panic!("d={d}: committed"));
        assert!(
            matches!(
                e,
                DocumentError::Op(KernelOpError::PushPull(PushPullError::WouldVanish))
            ),
            "d={d}: precondition: {e:?}"
        );
        assert_eq!(
            w.doc.push_pull_check(w.id, w.face, d),
            Err(PushPullError::WouldVanish),
            "d={d}"
        );
    }
}

// ---------------------------------------------------- 3. the cost guard

/// A 2 x 2 x 1 plate with a 3 x 3 grid of tunneled 24-gon holes (r 0.15,
/// centers 0.5 apart) and a small rectangle B on the top: 223 faces.
fn plate() -> (Document, ObjectId, FaceId, usize) {
    let mut w = wall_of_box(ground(), 2.0, 2.0, 1.0, |_| Vec3::new(0.0, 0.0, 1.0));
    for i in 1..=3 {
        for j in 1..=3 {
            let (cx, cy) = (0.5 * i as f64, 0.5 * j as f64);
            let seed = face_at_opt(&w, cx, cy).expect("the holed top");
            let (ring, geom) = disc(&w, cx, cy, 0.15);
            let f = draw_region(&mut w, seed, ring, Some(geom));
            let r = app_push(&mut w.doc, w.id, f, -1.0).expect("a hole tunnels");
            w.id = r[0];
        }
    }
    let seed = face_at_opt(&w, 0.07, 0.07).expect("the holed top");
    let b = w.rect(0.05, 0.05, 0.1, 0.1);
    let face = draw_region(&mut w, seed, b, None);
    let faces = w.obj().faces().len();
    (w.doc, w.id, face, faces)
}

/// Guard, green today (a ratio, not a wall-clock bound). The dry run of a
/// through push is one real boolean plus a validate, so its cost is about
/// that of the real push; a fix that makes the check dearer than 30 real
/// pushes (a retry, a search, a second boolean per ring vertex) fails here.
/// Measured when written (test profile, 223 faces): check about 60 ms, real
/// push about 60 ms, ratio about 1.
#[test]
fn the_dry_run_costs_about_one_real_push() {
    let (doc, id, face, faces) = plate();
    assert!(faces >= 200, "the plate has {faces} faces");
    assert_eq!(doc.push_pull_check(id, face, -1.0), Ok(()));
    const REPS: u32 = 5;
    let t = Instant::now();
    for _ in 0..REPS {
        assert_eq!(doc.push_pull_check(id, face, -1.0), Ok(()));
    }
    let check = t.elapsed().as_secs_f64() / f64::from(REPS);
    let mut pushes = 0.0;
    for _ in 0..REPS {
        let mut copy = doc.clone();
        let t = Instant::now();
        app_push(&mut copy, id, face, -1.0).expect("the through push commits");
        pushes += t.elapsed().as_secs_f64();
    }
    let push = pushes / f64::from(REPS);
    println!(
        "plate {faces} faces: check {:.1} ms, real push {:.1} ms, ratio {:.2}",
        check * 1e3,
        push * 1e3,
        check / push
    );
    assert!(
        check <= 30.0 * push,
        "the check ({:.1} ms) costs more than 30 real pushes ({:.1} ms)",
        check * 1e3,
        push * 1e3
    );
}
