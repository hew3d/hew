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
    BooleanOp, CurveGeom, Document, DocumentError, FaceId, KernelOp, KernelOpError, ObjectId,
    Plane, Point3, PushPullError, Vec3,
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

/// Stairs in x: tops at 2.5 (x 0..1), 3 (x 1..2) and 3.5 (x 2..3), 1 deep
/// in y, with a notch cut in the tall end's side: x 2..3, z 1..2, over half
/// the depth. No hole anywhere. Returns the middle step's top.
fn step_beside_a_notch() -> (Document, ObjectId, FaceId) {
    let mut doc = Document::new();
    let mut prism = |y: f64, depth: f64, ring: &[(f64, f64)]| {
        let pts: Vec<Point3> = ring.iter().map(|&(x, z)| Point3::new(x, y, z)).collect();
        let plane = Plane::from_point_normal(pts[0], Vec3::new(0.0, -1.0, 0.0)).expect("a plane");
        let s = doc.add_sketch(plane);
        for k in 0..pts.len() {
            let sk = doc.sketch_mut(s).expect("sketch");
            sk.add_segment(pts[k], pts[(k + 1) % pts.len()])
                .expect("segment");
        }
        let region = doc.extrudable_regions(s).expect("regions")[0];
        doc.extrude_region(s, region, -depth).expect("a prism").0
    };
    let stairs = prism(
        0.0,
        1.0,
        &[
            (0.0, 0.0),
            (3.0, 0.0),
            (3.0, 3.5),
            (2.0, 3.5),
            (2.0, 3.0),
            (1.0, 3.0),
            (1.0, 2.5),
            (0.0, 2.5),
        ],
    );
    let notch = prism(-1.0, 1.5, &[(2.0, 1.0), (4.0, 1.0), (4.0, 2.0), (2.0, 2.0)]);
    let (id, _) = doc
        .boolean(BooleanOp::Subtract, stairs, notch)
        .expect("the notch cuts");
    let obj = doc.object(id).expect("object");
    let step = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(1.5, 0.5, 3.0)))
        .expect("the middle step");
    (doc, id, step)
}

/// On a box imported with its top bent by 1e-5 m, a through push of a SIDE
/// face removes the whole box: it dies `WouldVanish` (a flat box answers
/// the same) or, as it did before the small-angle boolean fix,
/// `NonManifoldResult` for the bent top. Either way the label must not be
/// `TouchingHolesThrough`.
///
/// The case the test exists for is a push that dies `NonManifoldResult`
/// with no hole anywhere. Two do: the bent top of an imported L pushed
/// through (it has no flat profile to sweep), and a stair pushed down to
/// end exactly on the edge of a notch, which would leave four faces on that
/// edge. The second dies in the boolean with `DegenerateContact`, the cause
/// a touching hole has, and only the missing wall line along the push keeps
/// the label off. (The end of the bent L's arm used to be the case; that
/// push commits, see `a_push_on_the_arm_of_a_bent_ell_leaves_no_film`.)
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

    // The whole bent top of the L: no plane holds its outline.
    let (doc, id) = imported_ell(1e-5);
    let top = face_facing(&doc, id, [0.0, 0.0, 1.0]);
    for d in [-1.5, -3.0, -5.0] {
        let e =
            real(&doc, id, top, d).unwrap_or_else(|| panic!("ell d={d}: the real push committed"));
        assert!(is_non_manifold(&e), "ell d={d}: precondition: {e:?}");
        assert_eq!(
            doc.push_pull_check(id, top, d),
            Err(PushPullError::NonManifoldResult),
            "ell d={d}: a bent import is not two holes touching"
        );
    }

    // The boolean itself refuses this one: four faces on one edge.
    let (doc, id, step) = step_beside_a_notch();
    let obj = doc.object(id).expect("object");
    assert!(obj.push_pull_overshoots(step, -1.0), "precondition");
    let e = real(&doc, id, step, -1.0).expect("the real push refuses");
    assert!(is_non_manifold(&e), "step: precondition: {e:?}");
    assert_eq!(
        doc.push_pull_check(id, step, -1.0),
        Err(PushPullError::NonManifoldResult),
        "a step ending on a notch's edge is not two holes touching"
    );
    for d in [-0.9, -1.1] {
        assert!(real(&doc, id, step, d).is_none(), "step d={d}: control");
    }
}

/// The arm of an L whose top corner is bent up to 0.01 mm pushes in and off
/// like the arm of a true L. The push follows the bent end face, so its top
/// and the arm's own drift apart by a few microns; nothing of that film
/// stays behind. (The top comes out in the flat pieces a bent face is cut
/// as, so it may count more than one face.)
#[test]
fn a_push_on_the_arm_of_a_bent_ell_leaves_no_film() {
    let mut bad = Vec::new();
    // At 2e-5 the film is 0.01 mm thick, the most nobody can measure.
    for bend in [
        0.0, 1e-8, 1e-7, 1e-6, 5e-6, 1e-5, 2e-5, -1e-8, -1e-7, -1e-6, -5e-6, -1e-5,
    ] {
        let (doc, id) = imported_ell(bend);
        let arm_end = arm_end(&doc, id);
        for (d, len) in [
            (-0.001, 0.999),
            (-0.5, 0.5),
            (-0.999, 0.001),
            (-1.0, 0.0),
            (-1.5, 0.0),
            (-3.0, 0.0),
            (-5.0, 0.0),
        ] {
            let tag = format!("bend {bend:e} d={d}");
            let check = doc.push_pull_check(id, arm_end, d);
            if check.is_err() {
                bad.push(format!("{tag}: check {check:?}"));
            }
            let mut doc = doc.clone();
            let ids = match app_push(&mut doc, id, arm_end, d) {
                Ok(ids) => ids,
                Err(e) => {
                    bad.push(format!("{tag}: {e:?}"));
                    continue;
                }
            };
            assert_eq!(ids.len(), 1, "{tag}: pieces");
            let obj = doc.object(ids[0]).expect("result");
            obj.validate().expect("a committed push validates");
            assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
            let near = |a: f64, b: f64| (a - b).abs() <= 2.1e-5;
            let v = obj.volume().expect("a solid");
            if !near(v, 2.0 + len) {
                bad.push(format!("{tag}: volume {v}"));
            }
            // Nothing stands past the cut.
            for p in obj.vertices().values().map(|v| v.position) {
                if p.x > 1.0 + 1e-9 && p.y > len + 1e-9 {
                    bad.push(format!("{tag}: corner {p:?} past the cut"));
                }
                if !near(p.z, 0.0) && !near(p.z, 1.0) {
                    bad.push(format!("{tag}: corner {p:?} between top and bottom"));
                }
            }
            // Outside the top, exactly the true result's faces: a film would
            // leave one of its own, or a sliver beside a wall.
            let mut walls = 0;
            for (f, face) in obj.faces() {
                let ring: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
                let area = (1..ring.len() - 1).fold(Vec3::new(0.0, 0.0, 0.0), |s, i| {
                    s + (ring[i] - ring[0]).cross(ring[i + 1] - ring[0]) * 0.5
                });
                if face.plane.normal().z < 0.5 {
                    walls += 1;
                }
                if area.length() < 1e-4 {
                    bad.push(format!("{tag}: sliver {f:?} {ring:?}"));
                }
            }
            let want = if len > 0.0 { 7 } else { 5 };
            if walls != want {
                bad.push(format!("{tag}: {walls} faces beside the top, not {want}"));
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The solid of these corners and faces, taken in as an imported mesh.
fn imported_mesh(positions: Vec<Point3>, faces: Vec<Vec<usize>>) -> (Document, ObjectId) {
    let count = faces.len();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(MeshRecipe {
            name: "mesh".into(),
            positions,
            faces,
            face_materials: vec![kernel::serialize::NO_MATERIAL; count],
            face_uv_frames: vec![None; count],
            face_holes: vec![vec![]; count],
            base_material: kernel::serialize::NO_MATERIAL,
            tags: vec![],
            extra: Default::default(),
        })],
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
    doc.ingest(scene, vec![]).expect("the mesh is taken in");
    let id = doc.visible_object_ids()[0];
    (doc, id)
}

/// [`imported_ell`] turned by quarter turns about z, mirrored in x first when
/// `mirrored`, with the outline of its bent top listed from corner `start`
/// (which decides the diagonals it is cut along). Also the arm's end face.
fn placed_ell(turns: u32, mirrored: bool, start: usize, bend: f64) -> (Document, ObjectId, FaceId) {
    let place = |x: f64, y: f64| {
        let mut p = (if mirrored { -x } else { x }, y);
        for _ in 0..turns {
            p = (-p.1, p.0);
        }
        p
    };
    let mut foot = [
        (0.0, 0.0, 0.0),
        (2.0, 0.0, 0.0),
        (2.0, 1.0, bend),
        (1.0, 1.0, 0.0),
        (1.0, 2.0, 0.0),
        (0.0, 2.0, 0.0),
    ];
    if mirrored {
        foot.reverse();
    }
    let n = foot.len();
    let at = |z: f64| {
        foot.iter().map(move |&(x, y, up)| {
            let (px, py) = place(x, y);
            Point3::new(px, py, z + if z > 0.0 { up } else { 0.0 })
        })
    };
    let positions: Vec<Point3> = at(0.0).chain(at(1.0)).collect();
    let mut faces = vec![
        (0..n).rev().collect::<Vec<_>>(),
        (0..n).map(|i| n + (start + i) % n).collect(),
    ];
    faces.extend((0..n).map(|i| {
        let j = (i + 1) % n;
        vec![i, j, n + j, n + i]
    }));
    let (doc, id) = imported_mesh(positions, faces);
    let (x, y) = place(1.5, 1.0);
    let obj = doc.object(id).expect("object");
    let end = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(x, y, 0.5)))
        .expect("the arm's end face");
    (doc, id, end)
}

/// Where the bend is over 0.01 mm the arm's top can lie wholly inside the
/// side the push sweeps, by more than a film. Sweeping the end face in place
/// would hang a wall outside the solid there, so the push cuts the arm
/// instead. It commits however the L is turned, mirrored or listed, as one
/// piece with the true L's volume, and the check says so first.
#[test]
fn a_push_on_the_arm_of_an_ell_bent_past_a_film_commits() {
    let mut bad = Vec::new();
    for (turns, mirrored) in [(0, false), (0, true), (1, false), (1, true), (3, true)] {
        for start in 0..6 {
            for bend in [1.2e-5, 2e-5, 5e-5, 5e-4] {
                let (doc, id, end) = placed_ell(turns, mirrored, start, bend);
                for d in [-0.1, -0.5, -0.9, -1.5] {
                    let tag = format!("{turns} {mirrored} {start} {bend:e} {d}");
                    let check = doc.push_pull_check(id, end, d);
                    let mut doc = doc.clone();
                    let ids = match app_push(&mut doc, id, end, d) {
                        Ok(ids) => ids,
                        Err(e) => {
                            bad.push(format!("{tag}: check {check:?}, push {e:?}"));
                            continue;
                        }
                    };
                    assert_eq!(check, Ok(()), "{tag}");
                    assert_eq!(ids.len(), 1, "{tag}: pieces");
                    let obj = doc.object(ids[0]).expect("result");
                    obj.validate().expect("a committed push validates");
                    assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
                    let want = 2.0 + (1.0 + d).max(0.0);
                    let v = obj.volume().expect("a solid");
                    assert!((v - want).abs() <= bend + 1e-9, "{tag}: volume {v}");
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The same with the corner bent down, short of the arm's root: the push
/// commits as one piece, and what the check allowed is never refused after.
/// (What stands above the cut there is the solid's own material, so only the
/// volume is pinned.)
#[test]
fn a_push_short_of_the_root_of_an_ell_bent_down_commits() {
    let mut bad = Vec::new();
    for (turns, mirrored) in [(0, false), (0, true), (1, true)] {
        for start in 0..6 {
            for bend in [-1.2e-5, -2e-5, -1e-4] {
                let (doc, id, end) = placed_ell(turns, mirrored, start, bend);
                for d in [-0.25, -0.5, -0.9] {
                    let tag = format!("{turns} {mirrored} {start} {bend:e} {d}");
                    let check = doc.push_pull_check(id, end, d);
                    let mut doc = doc.clone();
                    let ids = match app_push(&mut doc, id, end, d) {
                        Ok(ids) => ids,
                        Err(e) => {
                            bad.push(format!("{tag}: check {check:?}, push {e:?}"));
                            continue;
                        }
                    };
                    assert_eq!(check, Ok(()), "{tag}");
                    assert_eq!(ids.len(), 1, "{tag}: pieces");
                    let obj = doc.object(ids[0]).expect("result");
                    obj.validate().expect("a committed push validates");
                    assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
                    let v = obj.volume().expect("a solid");
                    assert!((v - 3.0 - d).abs() <= -bend + 1e-9, "{tag}: volume {v}");
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The volume of [`placed_ell`] with its corner bent down by `drop`, after
/// its arm is pushed in by `d`: the push takes what is under the slope of the
/// end face's top edge and leaves what is over it. Two answers, for the two
/// ways the bent top can be cut in triangles: only the triangle at the low
/// corner slopes, or a diagonal runs from it across the L.
fn flapped_ell_volumes(drop: f64, d: f64) -> [f64; 2] {
    let corner_only = 3.0 - d + drop * (d / 2.0 - 1.0 / 6.0);
    let under = if d <= 0.5 {
        (d + d * d - d * d * d) / 2.0
    } else {
        0.3125 + (d - 0.5) / 2.0 + (0.125 - (1.0 - d).powi(3)) / 6.0
    };
    [corner_only, 3.0 - d + drop * (under - 0.5)]
}

/// An L whose corner is bent down leaves a flap of the arm's top over the
/// cut, attached to the rest: material of the solid, as thick at the cut as
/// the corner is low times the part of the arm pushed. From 12 microns to
/// 0.1 mm thick it stays, one watertight solid of exactly the volume the
/// push should leave, and Undo gives the L back. Under 0.01 mm the push
/// takes it along.
#[test]
fn a_push_on_the_arm_of_an_ell_bent_down_keeps_its_flap() {
    let mut bad = Vec::new();
    for thick in [9e-6, 1.2e-5, 2e-5, 3.5e-5, 5e-5, 1e-4] {
        for d in [0.25, 0.5, 0.9] {
            let drop = thick / d;
            for (turns, mirrored) in (0..4).flat_map(|t| [(t, false), (t, true)]) {
                for start in [0, 3] {
                    let tag = format!("{thick:e} {d} {turns} {mirrored} {start}");
                    let (mut doc, id, end) = placed_ell(turns, mirrored, start, -drop);
                    let before = (doc.save(), doc.object(id).expect("object").clone());
                    assert_eq!(doc.push_pull_check(id, end, -d), Ok(()), "{tag}");
                    let ids = match app_push(&mut doc, id, end, -d) {
                        Ok(ids) => ids,
                        Err(e) => {
                            bad.push(format!("{tag}: {e:?}"));
                            continue;
                        }
                    };
                    assert_eq!(ids.len(), 1, "{tag}: pieces");
                    assert_eq!(doc.visible_object_ids(), ids, "{tag}");
                    let obj = doc.object(ids[0]).expect("result");
                    obj.validate().expect("a committed push validates");
                    assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");

                    // The flap's underside is the one face up there that
                    // looks down.
                    let under: Vec<Vec<Point3>> = obj
                        .faces()
                        .values()
                        .filter(|f| f.plane.normal().z < -0.5)
                        .map(|f| obj.loop_positions(f.outer_loop).collect::<Vec<_>>())
                        .filter(|ring| ring[0].z > 0.5)
                        .collect();
                    let v = obj.volume().expect("a solid");
                    if thick < 1e-5 {
                        assert!(under.is_empty(), "{tag}: a flap");
                        assert!((v - 3.0 + d).abs() <= drop, "{tag}: volume {v}");
                    } else {
                        assert_eq!(under.len(), 1, "{tag}: undersides");
                        let off = flapped_ell_volumes(drop, d)
                            .map(|want| (v - want).abs())
                            .into_iter()
                            .fold(f64::INFINITY, f64::min);
                        if off > 1e-9 {
                            bad.push(format!("{tag}: volume {v} off by {off:e}"));
                        }
                    }
                    // Nothing in the result is near what the kernel cannot
                    // hold: every edge is far longer than two points that
                    // merge, every face far wider than the least one kept.
                    for f in obj.faces().values() {
                        let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
                        let n = ring.len();
                        let (mut round, mut area) = (0.0, Vec3::new(0.0, 0.0, 0.0));
                        for i in 0..n {
                            let (p, q) = (ring[i], ring[(i + 1) % n]);
                            assert!((q - p).length() > 1e-3, "{tag}: edge {p:?} {q:?}");
                            round += (q - p).length();
                            area = area + (p - ring[0]).cross(q - ring[0]);
                        }
                        assert!(area.length() / (round / 2.0) > 1e-3, "{tag}: {ring:?}");
                    }

                    doc.undo().expect("undo");
                    assert_eq!(doc.visible_object_ids(), vec![id], "{tag}");
                    assert_eq!(doc.save(), before.0, "{tag}: undo");
                    let back = doc.object(id).expect("the L is back");
                    assert_eq!(back.volume(), before.1.volume(), "{tag}: undo");
                    assert_eq!(back.faces().len(), before.1.faces().len(), "{tag}: undo");
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// An L with the thin flap a push leaves of a bent top: [`placed_ell`] turned once and mirrored, its corner low by 0.08 mm,
/// after a push of 0.25 m on its arm (saved, so a later change to the push
/// does not change what is pulled).
const FLAPPED_ELL: &[u8] = include_bytes!("fixtures/flapped-ell.hew");

/// The flap's top is a face like any other: pulled up by 1 or 2 cm it
/// commits, one watertight solid that grew by the pull. The flap is 0.02 mm
/// thick at the cut, well over what the kernel cannot hold.
#[test]
fn a_pull_on_the_top_of_a_flap_commits() {
    let mut bad = Vec::new();
    for (d, want) in [(0.01, 2.754_996_666_698_67), (0.02, 2.759_996_666_730_67)] {
        let mut doc = Document::load(FLAPPED_ELL).expect("the flapped L loads");
        let id = doc.visible_object_ids()[0];
        let obj = doc.object(id).expect("object");
        obj.validate().expect("the flapped L is a valid solid");
        assert_eq!(obj.watertight(), WatertightState::Watertight);
        // The one face that looks up and is not level.
        let tops: Vec<FaceId> = obj
            .faces()
            .iter()
            .filter(|(_, f)| {
                let n = f.plane.normal();
                n.z > 0.5 && n.x.abs() + n.y.abs() > 1e-7
            })
            .map(|(f, _)| f)
            .collect();
        assert_eq!(tops.len(), 1, "the flap's top");
        let check = doc.push_pull_check(id, tops[0], d);
        let ids = match app_push(&mut doc, id, tops[0], d) {
            Ok(ids) => ids,
            Err(e) => {
                bad.push(format!("{d}: check {check:?}, pull {e:?}"));
                continue;
            }
        };
        assert_eq!(check, Ok(()), "{d}");
        assert_eq!(ids.len(), 1, "{d}: pieces");
        let obj = doc.object(ids[0]).expect("result");
        obj.validate().expect("a committed pull validates");
        assert_eq!(obj.watertight(), WatertightState::Watertight, "{d}");
        let v = obj.volume().expect("a solid");
        assert!((v - want).abs() < 1e-9, "{d}: volume {v}");
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

type Outline = &'static [(f64, f64)];
const ELL: Outline = &[
    (0.0, 0.0),
    (2.0, 0.0),
    (2.0, 1.0),
    (1.0, 1.0),
    (1.0, 2.0),
    (0.0, 2.0),
];
const YOU: Outline = &[
    (0.0, 0.0),
    (3.0, 0.0),
    (3.0, 2.0),
    (2.0, 2.0),
    (2.0, 1.0),
    (1.0, 1.0),
    (1.0, 2.0),
    (0.0, 2.0),
];
const TEE: Outline = &[
    (0.0, 0.0),
    (3.0, 0.0),
    (3.0, 1.0),
    (2.0, 1.0),
    (2.0, 2.0),
    (1.0, 2.0),
    (1.0, 1.0),
    (0.0, 1.0),
];

/// Outline, turns, mirrored, start, bends, side, depth, volumes left.
type TwoBends = (
    Outline,
    u32,
    bool,
    usize,
    [(usize, f64); 2],
    usize,
    f64,
    [f64; 2],
);

/// A push that would leave a wedge of a bent top loose is refused only where
/// one corner of it is off. With two corners off it commits. Each row is
/// a push of the side on edge `side` of the outline, placed as
/// [`placed_ell`] places its own, and the volumes of the pieces it leaves,
/// smallest first (a first volume of 0 for one piece): the wedge is a solid
/// of its own, or on some L's and T's stays joined to the rest. Which one
/// depends on the corner the top is listed from.
#[test]
fn a_push_that_leaves_a_wedge_of_a_top_bent_at_two_corners_commits() {
    #[rustfmt::skip]
    let rows: &[TwoBends] = &[
        (ELL, 0, false, 0, [(3, -0.001), (5, -0.001)], 4, -2.5, [0.0003333333333, 0.9997500000000]),
        (ELL, 0, false, 3, [(1, -0.0001), (3, -1.2e-5)], 1, -2.5, [0.0000630952381, 0.9999960000000]),
        (ELL, 0, false, 3, [(1, -0.0001), (3, 0.001)], 1, -2.0, [0.0, 1.0007333333333]),
        (ELL, 0, false, 3, [(1, -0.001), (3, 0.001)], 1, -2.5, [0.0, 1.0013333333333]),
        (ELL, 0, false, 3, [(1, -1.2e-5), (3, 0.0001)], 1, -2.5, [0.0, 1.0000746666667]),
        (ELL, 0, false, 3, [(2, 0.0001), (5, -0.001)], 4, -2.0, [0.0, 1.0005500000000]),
        (ELL, 0, false, 3, [(2, 0.001), (5, -0.001)], 4, -2.0, [0.0, 1.0010000000000]),
        (ELL, 0, false, 3, [(2, 1.2e-5), (5, -0.001)], 4, -2.0, [0.0, 1.0005060000000]),
        (ELL, 0, true, 0, [(0, -0.0001), (2, -0.0001)], 5, -1.5, [0.0, 0.5000375000000]),
        (ELL, 0, true, 0, [(0, -0.001), (2, -0.001)], 5, -1.5, [0.0, 0.5003750000000]),
        (ELL, 0, true, 0, [(1, -0.001), (4, -0.0001)], 1, -2.5, [0.0004920634921, 0.9999583333330]),
        (ELL, 0, true, 0, [(2, -0.001), (5, -0.001)], 5, -1.5, [0.0, 0.5006250000000]),
        (ELL, 0, true, 3, [(0, -0.0001), (2, -0.0001)], 5, -1.5, [0.0, 0.5000375000000]),
        (ELL, 0, true, 3, [(2, -0.0001), (5, -0.0001)], 5, -1.5, [0.0, 0.5000625000000]),
        (ELL, 0, true, 3, [(2, -1.2e-5), (5, -1.2e-5)], 5, -1.5, [0.0, 0.5000075000000]),
        (ELL, 1, false, 0, [(0, -0.0001), (4, -0.0001)], 0, -1.5, [0.0, 0.5000375000000]),
        (ELL, 1, false, 0, [(0, -0.001), (4, -0.001)], 0, -1.5, [0.0, 0.5003750000000]),
        (ELL, 1, false, 0, [(1, -0.0001), (4, -0.0001)], 0, -1.5, [0.0, 0.5000625000000]),
        (ELL, 1, false, 0, [(1, -1.2e-5), (4, -1.2e-5)], 0, -1.5, [0.0, 0.5000075000000]),
        (ELL, 1, false, 0, [(1, 0.0001), (4, -0.0001)], 3, -1.5, [0.0, 2.0001166666669]),
        (ELL, 1, false, 0, [(1, 0.0001), (4, -0.001)], 3, -2.0, [0.0, 2.0004166666667]),
        (ELL, 1, false, 0, [(1, 0.001), (4, -0.001)], 3, -2.5, [0.0, 2.0011666666667]),
        (ELL, 1, false, 0, [(2, -0.0001), (5, 0.0001)], 2, -2.0, [0.0, 2.0001166666667]),
        (ELL, 1, false, 0, [(2, -0.001), (5, 1.2e-5)], 2, -1.5, [0.0, 2.0003433333333]),
        (ELL, 1, false, 0, [(2, -1.2e-5), (5, -0.0001)], 4, -2.5, [0.0000490566038, 0.9999950000001]),
        (ELL, 1, false, 3, [(0, -0.001), (4, -0.001)], 0, -1.5, [0.0, 0.5003750000000]),
        (ELL, 1, false, 3, [(1, -0.001), (4, -0.001)], 0, -1.5, [0.0, 0.5006250000000]),
        (ELL, 1, false, 3, [(1, -1.2e-5), (3, -0.001)], 1, -2.0, [0.0000040474308, 0.9996666666666]),
        (ELL, 1, true, 0, [(3, -1.2e-5), (5, -0.0001)], 4, -2.5, [0.0000630952381, 0.9999960000000]),
        (ELL, 1, true, 3, [(1, -0.0001), (4, -1.2e-5)], 1, -2.5, [0.0000490566038, 0.9999950000000]),
        (ELL, 2, false, 3, [(2, -1.2e-5), (5, -0.0001)], 4, -2.0, [0.0000490566038, 0.9999950000000]),
        (ELL, 2, true, 3, [(1, -0.001), (4, -1.2e-5)], 1, -2.5, [0.0004990059642, 0.9999950000000]),
        (ELL, 2, true, 3, [(3, -0.001), (5, -1.2e-5)], 4, -2.0, [0.0000040474308, 0.9996666666666]),
        (ELL, 3, false, 0, [(1, -0.001), (3, -0.001)], 1, -2.5, [0.0003333333333, 0.9997499999999]),
        (ELL, 3, false, 0, [(2, -0.001), (5, 0.001)], 2, -1.0, [0.0, 2.0011666666667]),
        (ELL, 3, false, 3, [(2, -1.2e-5), (5, -0.001)], 4, -2.5, [0.0004990059642, 0.9999950000000]),
        (ELL, 3, true, 0, [(1, -0.0001), (4, 0.001)], 1, -2.0, [0.0, 1.0005500000000]),
        (ELL, 3, true, 0, [(1, -1.2e-5), (4, 0.001)], 1, -2.0, [0.0, 1.0005060000000]),
        (ELL, 3, true, 0, [(3, 0.001), (5, -0.0001)], 4, -2.5, [0.0, 1.0007333333333]),
        (ELL, 3, true, 3, [(1, -0.001), (4, 0.001)], 1, -2.0, [0.0, 1.0010000000000]),
        (ELL, 3, true, 3, [(3, 0.0001), (5, -0.001)], 4, -2.0, [0.0, 1.0007333333333]),
        (ELL, 3, true, 3, [(3, 0.001), (5, -1.2e-5)], 4, -2.5, [0.0, 1.0006746666667]),
        (TEE, 0, true, 0, [(2, -0.0001), (6, -1.2e-5)], 2, -2.0, [0.0000323899371, 2.9999870000001]),
        (TEE, 0, true, 0, [(2, -0.001), (6, 0.0001)], 2, -1.5, [0.0, 3.0004500000000]),
        (TEE, 0, true, 0, [(2, -0.001), (6, 1.2e-5)], 2, -1.5, [0.0, 3.0003473333333]),
        (TEE, 1, false, 0, [(5, -0.001), (7, -0.001)], 6, -1.0, [0.0001666666667, 2.9994444444444]),
        (TEE, 1, true, 0, [(2, -0.001), (6, -0.0001)], 2, -2.0, [0.0003253968254, 2.9998916666659]),
        (TEE, 2, false, 0, [(5, -1.2e-5), (7, -1.2e-5)], 6, -1.0, [0.0000020000000, 2.9999933333338]),
        (YOU, 0, false, 3, [(4, -1.2e-5), (7, -0.0001)], 6, -2.0, [0.0000490566038, 2.9999870000001]),
        (YOU, 0, true, 0, [(2, -0.001), (5, -1.2e-5)], 2, -2.0, [0.0004990059642, 2.9999910000000]),
        (YOU, 0, true, 3, [(5, -0.001), (7, -0.0001)], 6, -2.0, [0.0000363636364, 2.9995000000000]),
        (YOU, 1, false, 0, [(2, -0.0001), (4, -1.2e-5)], 2, -2.5, [0.0000630952381, 2.9999940000000]),
        (YOU, 1, true, 3, [(2, -0.001), (5, -0.0001)], 2, -2.0, [0.0004920634921, 2.9999249999993]),
        (YOU, 2, false, 0, [(2, -0.001), (4, -1.2e-5)], 2, -2.0, [0.0006627140975, 2.9999940000000]),
        (YOU, 2, false, 0, [(4, -0.0001), (7, -0.001)], 6, -2.0, [0.0004920634921, 2.9999249999993]),
        (YOU, 2, true, 0, [(5, -0.0001), (7, -0.0001)], 6, -2.0, [0.0000500000000, 2.9999499999993]),
        (YOU, 3, false, 0, [(2, -1.2e-5), (4, -1.2e-5)], 2, -2.5, [0.0000060000000, 2.9999940000000]),
        (YOU, 3, false, 0, [(4, -1.2e-5), (7, -0.001)], 6, -2.5, [0.0004990059642, 2.9999910000012]),
        (YOU, 3, true, 0, [(2, -0.0001), (5, -0.0001)], 2, -2.0, [0.0000444444444, 2.9999250000001]),
        (YOU, 3, true, 0, [(5, -1.2e-5), (7, -0.0001)], 6, -2.5, [0.0000630952381, 2.9999940000000]),
    ];
    let mut bad = Vec::new();
    for &(foot, turns, mirrored, start, bends, side, d, want) in rows {
        let tag = format!(
            "{} corners {turns} {mirrored} {start} {bends:?} {side} {d}",
            foot.len()
        );
        let place = |x: f64, y: f64| {
            let mut p = (if mirrored { -x } else { x }, y);
            for _ in 0..turns {
                p = (-p.1, p.0);
            }
            p
        };
        let n = foot.len();
        let mut top: Vec<(f64, f64, f64)> = foot.iter().map(|&(x, y)| (x, y, 1.0)).collect();
        for (corner, bend) in bends {
            top[corner].2 += bend;
        }
        if mirrored {
            top.reverse();
        }
        let at = |high: bool| {
            top.iter().map(move |&(x, y, z)| {
                let (px, py) = place(x, y);
                Point3::new(px, py, if high { z } else { 0.0 })
            })
        };
        let positions: Vec<Point3> = at(false).chain(at(true)).collect();
        let mut faces = vec![
            (0..n).rev().collect::<Vec<_>>(),
            (0..n).map(|i| n + (start + i) % n).collect(),
        ];
        faces.extend((0..n).map(|i| {
            let j = (i + 1) % n;
            vec![i, j, n + j, n + i]
        }));
        let (mut doc, id) = imported_mesh(positions, faces);
        let (a, b) = (foot[side], foot[(side + 1) % n]);
        let (x, y) = place((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let obj = doc.object(id).expect("object");
        let end = obj
            .faces()
            .keys()
            .find(|&f| obj.face_contains_point(f, Point3::new(x, y, 0.5)))
            .expect("the pushed face");
        let check = doc.push_pull_check(id, end, d);
        let ids = match app_push(&mut doc, id, end, d) {
            Ok(ids) => ids,
            Err(e) => {
                bad.push(format!("{tag}: check {check:?}, push {e:?}"));
                continue;
            }
        };
        assert_eq!(check, Ok(()), "{tag}");
        let mut got: Vec<f64> = ids
            .iter()
            .map(|&id| {
                let obj = doc.object(id).expect("a piece");
                obj.validate().expect("a committed push validates");
                assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
                obj.volume().expect("a solid")
            })
            .collect();
        got.sort_by(f64::total_cmp);
        let want: Vec<f64> = want.into_iter().filter(|&v| v > 0.0).collect();
        let same =
            got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-9);
        if !same {
            bad.push(format!("{tag}: {got:?}, not {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// `foot` from z = 0 up to 1 with its top corners off by `off`, turned,
/// mirrored and listed as [`placed_ell`] does, and the side face on edge
/// `side` of the outline.
fn placed_prism(
    foot: Outline,
    (turns, mirrored, start): (u32, bool, usize),
    off: &[(usize, f64)],
    side: usize,
) -> (Document, ObjectId, FaceId) {
    let place = |x: f64, y: f64| {
        let mut p = (if mirrored { -x } else { x }, y);
        for _ in 0..turns {
            p = (-p.1, p.0);
        }
        p
    };
    let n = foot.len();
    let mut top: Vec<(f64, f64, f64)> = foot.iter().map(|&(x, y)| (x, y, 1.0)).collect();
    for &(corner, by) in off {
        top[corner].2 += by;
    }
    if mirrored {
        top.reverse();
    }
    let at = |high: bool| {
        top.iter().map(move |&(x, y, z)| {
            let (px, py) = place(x, y);
            Point3::new(px, py, if high { z } else { 0.0 })
        })
    };
    let positions: Vec<Point3> = at(false).chain(at(true)).collect();
    let mut faces = vec![
        (0..n).rev().collect::<Vec<_>>(),
        (0..n).map(|i| n + (start + i) % n).collect(),
    ];
    faces.extend((0..n).map(|i| {
        let j = (i + 1) % n;
        vec![i, j, n + j, n + i]
    }));
    let (doc, id) = imported_mesh(positions, faces);
    let (a, b) = (foot[side], foot[(side + 1) % n]);
    let (x, y) = place((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let obj = doc.object(id).expect("object");
    let face = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(x, y, 0.5)))
        .expect("the pushed face");
    (doc, id, face)
}

/// The volumes a push leaves, smallest first, or why it refused. The check
/// before the click says the same.
fn push_volumes(
    doc: &Document,
    id: ObjectId,
    face: FaceId,
    d: f64,
) -> Result<Vec<f64>, DocumentError> {
    let check = doc.push_pull_check(id, face, d);
    let mut doc = doc.clone();
    let ids = app_push(&mut doc, id, face, d)?;
    assert_eq!(check, Ok(()), "the check before a push that commits");
    let mut volumes: Vec<f64> = ids
        .iter()
        .map(|&id| {
            let obj = doc.object(id).expect("a piece");
            obj.validate().expect("a committed push validates");
            assert_eq!(obj.watertight(), WatertightState::Watertight);
            obj.volume().expect("a solid")
        })
        .collect();
    volumes.sort_by(f64::total_cmp);
    Ok(volumes)
}

/// Rounding noise on a second corner of a bent top does not stop a push. The
/// tool's top then crosses a piece of the bent top at a few nanoradians,
/// where the rounding of a distance to a plane, 1e-16 m, moves the point
/// where the two meet by 1e-8 m. Rows as in
/// [`a_push_that_leaves_a_wedge_of_a_top_bent_at_two_corners_commits`]. Noise of
/// 1.5e-9 m is just past what counts as flat.
#[test]
fn a_push_beside_a_bent_top_with_rounding_noise_commits() {
    #[rustfmt::skip]
    let rows: &[TwoBends] = &[
        (ELL, 0, false, 0, [(0, 0.0001), (4, -1e-8)], 3, -1.0, [0.0, 2.0000833366667]),
        (ELL, 0, false, 0, [(0, -1.5e-9), (1, -1.2e-5)], 0, -2.0, [0.0, 0.0000110013750]),
        (ELL, 0, false, 0, [(0, -1e-8), (5, 0.001)], 0, -2.0, [0.0, 0.0008333400000]),
        (ELL, 0, false, 3, [(1, 1e-8), (5, -0.0001)], 5, -2.0, [0.0, 0.0000750033333]),
        (ELL, 0, true, 3, [(1, -1.5e-9), (2, -0.0001)], 1, -2.5, [0.0, 1.0000833335833]),
        (ELL, 1, false, 3, [(0, 1.5e-9), (2, 0.001)], 4, -2.0, [0.0, 1.0005000012500]),
        (ELL, 2, true, 0, [(0, -1e-8), (5, -0.0001)], 5, -1.5, [0.0, 0.5000791720833]),
        (ELL, 2, true, 0, [(1, 0.001), (5, -1e-8)], 4, -2.0, [0.0, 1.0005000066667]),
        (ELL, 2, true, 3, [(3, -0.0001), (4, -1e-8)], 3, -1.0, [0.0, 1.9999833333333]),
        (ELL, 3, false, 0, [(3, 1.2e-5), (5, -1e-8)], 4, -1.5, [0.0, 1.5000080025000]),
        (ELL, 3, false, 3, [(3, 0.0001), (5, 1e-8)], 0, -2.0, [0.0, 0.0000666716667]),
        (ELL, 3, true, 0, [(0, -1e-8), (2, 0.0001)], 5, -2.0, [0.0, 0.0000166766667]),
        (ELL, 3, true, 3, [(0, 1e-8), (4, -1.2e-5)], 4, -1.5, [0.0, 1.5000030083333]),
        (ELL, 3, true, 3, [(1, 1.5e-9), (5, -1.2e-5)], 5, -2.0, [0.0, 0.0000110007500]),
        (TEE, 0, false, 0, [(0, -0.0001), (6, 1.5e-9)], 7, -1.0, [0.0, 3.0000000007500]),
        (TEE, 0, false, 0, [(0, -0.0001), (7, -1e-8)], 7, -1.0, [0.0, 2.9999999983333]),
        (TEE, 0, false, 0, [(4, -1e-8), (6, 1.2e-5)], 3, -1.0, [0.0, 3.0000060033333]),
        (TEE, 0, false, 3, [(0, -1.5e-9), (7, -1.2e-5)], 7, -1.5, [0.0, 2.5000069996250]),
        (TEE, 0, false, 3, [(3, -1e-8), (5, 1.2e-5)], 3, -1.5, [0.0, 3.0000039983333]),
        (TEE, 1, false, 0, [(5, 1.2e-5), (7, 1.5e-9)], 0, -2.5, [0.0, 0.0000040000000]),
        (TEE, 1, false, 3, [(0, -0.0001), (1, -1e-8)], 0, -1.0, [0.0, 1.0000500100000]),
        (TEE, 1, true, 3, [(3, -0.001), (4, -1e-8)], 3, -1.0, [0.0, 3.0001666700000]),
        (TEE, 2, false, 0, [(4, 0.0001), (6, -1e-8)], 5, -1.5, [0.0, 3.0000166666667]),
        (TEE, 2, true, 0, [(1, -0.0001), (2, -1e-8)], 1, -1.0, [0.0, 2.9999666700000]),
        (TEE, 2, true, 0, [(1, 1e-8), (7, -1.2e-5)], 7, -1.0, [0.0, 3.0000040083333]),
        (TEE, 3, false, 3, [(0, -0.0001), (2, 1e-8)], 7, -2.5, [0.5000250066667, 1.0000000000000]),
        (TEE, 3, false, 3, [(4, -1e-8), (5, -0.0001)], 4, -1.0, [0.0, 3.0000166700000]),
        (TEE, 3, true, 3, [(0, 1e-8), (2, -0.001)], 1, -1.5, [0.0, 2.5005833383333]),
        (YOU, 0, false, 0, [(0, -0.0001), (2, 1.5e-9)], 0, -1.5, [0.0, 1.0001000005000]),
        (YOU, 0, false, 0, [(0, 0.0001), (6, -1e-8)], 5, -1.0, [0.0, 4.0001000033333]),
        (YOU, 0, false, 3, [(0, -1e-8), (6, 0.001)], 7, -2.5, [0.0, 1.0001666783333]),
        (YOU, 0, true, 0, [(1, 1e-8), (7, -0.001)], 7, -1.5, [0.0, 2.5007916766667]),
        (YOU, 0, true, 3, [(1, 1e-8), (7, -0.001)], 7, -2.5, [0.0, 1.0014166766667]),
        (YOU, 1, false, 0, [(0, 1.5e-9), (6, -0.001)], 6, -1.0, [0.0, 4.0003333348333]),
        (YOU, 1, true, 0, [(2, -1.5e-9), (3, -1.2e-5)], 2, -2.0, [0.0, 3.0000100007500]),
        (YOU, 2, false, 0, [(1, -1e-8), (3, 0.001)], 0, -2.0, [0.0, 0.0005000133333]),
        (YOU, 2, true, 0, [(0, -1e-8), (2, 0.001)], 7, -2.5, [0.0, 1.0005000150000]),
        (YOU, 2, true, 3, [(0, -1e-8), (3, 1.2e-5)], 7, -2.5, [0.0, 1.0000020150000]),
        (YOU, 3, false, 0, [(2, 1e-8), (4, -0.001)], 3, -1.0, [0.0, 3.9996666700000]),
        (YOU, 3, true, 0, [(0, -1e-8), (4, 0.0001)], 7, -2.0, [0.0, 2.0000666750000]),
        (YOU, 3, true, 3, [(6, -1e-8), (7, -0.0001)], 6, -1.0, [0.0, 4.0000166666667]),
    ];
    let mut bad = Vec::new();
    for &(foot, turns, mirrored, start, bends, side, d, want) in rows {
        let tag = format!(
            "{} corners {turns} {mirrored} {start} {bends:?} {side} {d}",
            foot.len()
        );
        let (doc, id, face) = placed_prism(foot, (turns, mirrored, start), &bends, side);
        match push_volumes(&doc, id, face, d) {
            Ok(got) => {
                let want: Vec<f64> = want.into_iter().filter(|&v| v > 0.0).collect();
                let near = |(a, b): (&f64, &f64)| (a - b).abs() < 1e-9;
                if got.len() != want.len() || !got.iter().zip(&want).all(near) {
                    bad.push(format!("{tag}: {got:?}, not {want:?}"));
                }
            }
            Err(e) => bad.push(format!("{tag}: push {e:?}")),
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// Which pushes commit in the released kernel, for
/// [`a_push_the_released_kernel_makes_beside_a_noisy_bent_top_commits`]: one
/// number per solid, bit `5 * side + depth`. Pushes that leave only a film
/// (`WouldVanish` here) are left out.
#[rustfmt::skip]
const MAIN_COMMITS_ELL: &[u64] = &[
    0xd8f7906, 0x5af0380, 0x5e003c6, 0x25bf7a5c, 0x3c6f6386, 0x3d6f0bd8,
    0x3fef7bdf, 0x31ef793e, 0xdef7bd2, 0xcef7bde, 0xc007bc6, 0xdeffbc6,
    0xf7b06, 0x382f0106, 0x1e001c0, 0x381f0bde, 0x3c6f0382, 0x39e07b5a,
    0x3def7bde, 0x3c007bfe, 0xc007810, 0x82f0180, 0x2f0206, 0xdef7fc6,
    0xd8f7a00, 0x3dc07b46, 0x5ee7800,
];
#[rustfmt::skip]
const MAIN_COMMITS_YOU: &[u64] = &[
    0xc7bc0f7bc6, 0x87bdef0c3e, 0xbc0f7b86, 0x37bd8f781e, 0x60bc0f23c6, 0xf7bdef021e,
    0x17bdef03de, 0xfffde17800, 0x1781ef0000, 0xe101fffbc6, 0x781e079c0, 0x17840f8da8,
    0xf781ef79de, 0xf873e079d0, 0xf23def0804, 0xf7bff073c0, 0x17bc0f7bc6, 0x17bdee06be,
    0xe0bdef0306, 0xf7bdef1bde, 0x77bc0f0004, 0xf73de0035a, 0x1781ef7bde, 0x687def6850,
    0x37f80f0800, 0xf601fffbc6, 0x7781e079c0, 0xd03deffdfe, 0xf7bdef3bde, 0xf87a0f791a,
    0x163de001c6, 0xf7bfff03c6, 0x77bdef5bc2, 0x75bc0c3ff0, 0xf1bdec03c6, 0xf7bc0f6bdc,
    0x3def60c0, 0xf73c000b9e, 0xf631ef7bde, 0xcf800f4a5e, 0xf7bdef79c6, 0xf03dfffbc6,
    0x4ffc2f1b98, 0x743def0980, 0xf7bdfffbc6, 0x77bde14080, 0x1781ef8528, 0xf7bde0011e,
    0xffff8f7850, 0x343c000182,
];
#[rustfmt::skip]
const MAIN_COMMITS_TEE: &[u64] = &[
    0x7bc2f0006, 0xe3de07adc, 0xb03c2f0006, 0x3fff001e, 0x17bc200200, 0xb6bc3f82de,
    0xb781ee7adc, 0x1781e1183c, 0x7bd0e0002, 0x17c1ef7ac6, 0x380f7802, 0xb7bc6e828a,
    0xb03c2f001e, 0xa03e2f781e, 0xb03c2f7ac2, 0xb7bdef7442, 0x3c2f0006, 0xf3de0781e,
    0xb03c2f7002, 0x17ba157adc, 0x17806f7800, 0xb7b81580dc, 0xb7b9c07ade, 0xb7bc0f7afe,
    0xb7bde07ac2, 0x37c1ce7846, 0x273c2f7802, 0x303c2f8298, 0xb7bdef02de, 0x7820f001c,
    0x3c2f7a02, 0xb7bdef06c6, 0x17800f02c0, 0xbfbdef021e, 0xb0000f7242, 0xb7ba307ade,
    0xb7bde07ac2, 0xb03870821e, 0x78000781e, 0x1dee003c, 0x7bc0c0000, 0xb07def7a06,
    0x303d6f787c, 0x7bdce6000, 0x17fdef7ac6, 0x739cf7800, 0x37bdef8200, 0x17b00102de,
    0xb7be2f7ade, 0xb7b8207804,
];

/// One corner of the top off by 12 microns to 1 mm and 1e-8 m of rounding
/// noise on another: every push the released kernel makes commits. Every
/// 211th solid of all placements, corners and signs, every side, five depths.
#[test]
fn a_push_the_released_kernel_makes_beside_a_noisy_bent_top_commits() {
    let mut bad = Vec::new();
    let mut pushes = 0;
    for (foot, commits) in [
        (ELL, MAIN_COMMITS_ELL),
        (YOU, MAIN_COMMITS_YOU),
        (TEE, MAIN_COMMITS_TEE),
    ] {
        let n = foot.len();
        let mut solids = Vec::new();
        for turns in 0..4 {
            for mirrored in [false, true] {
                for start in [0, 3] {
                    for corner in 0..n {
                        for bend in [1.2e-5, 1e-4, 1e-3, -1.2e-5, -1e-4, -1e-3] {
                            for other in (0..n).filter(|&other| other != corner) {
                                for noise in [1e-8, -1e-8] {
                                    let off = [(corner, bend), (other, noise)];
                                    solids.push(((turns, mirrored, start), off));
                                }
                            }
                        }
                    }
                }
            }
        }
        let every_211th: Vec<_> = solids.into_iter().skip(210).step_by(211).collect();
        assert_eq!(every_211th.len(), commits.len());
        for ((at, off), &mask) in every_211th.iter().zip(commits) {
            for side in 0..n {
                for (i, d) in [-0.5, -1.0, -1.5, -2.0, -2.5].into_iter().enumerate() {
                    if mask >> (5 * side + i) & 1 == 0 {
                        continue;
                    }
                    pushes += 1;
                    let (doc, id, face) = placed_prism(foot, *at, off, side);
                    if let Err(e) = push_volumes(&doc, id, face, d) {
                        bad.push(format!("{n} corners {at:?} {off:?} {side} {d}: {e:?}"));
                    }
                }
            }
        }
    }
    assert_eq!(pushes, 2460);
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The volumes a push leaves, smallest first, each piece one solid: one
/// watertight shell.
fn push_solids(doc: &Document, id: ObjectId, face: FaceId, d: f64) -> Result<Vec<f64>, String> {
    let volumes = push_volumes(doc, id, face, d).map_err(|e| format!("{e:?}"))?;
    let mut doc = doc.clone();
    for id in app_push(&mut doc, id, face, d).map_err(|e| format!("{e:?}"))? {
        let shells = doc.object(id).expect("a piece").shells().len();
        if shells != 1 {
            return Err(format!("{shells} shells in one object: {volumes:?}"));
        }
    }
    Ok(volumes)
}

/// Pushes that rounding noise used to refuse, and that leave other volumes
/// than the released kernel does: its result follows the diagonals the file
/// happens to list the bent top along. Here every piece is one watertight
/// solid, and the result is the same from whichever corner the top is listed.
#[test]
fn a_push_beside_a_noisy_bent_top_leaves_solids_whatever_the_corner_order() {
    type Row = (Outline, u32, bool, [(usize, f64); 2], usize, f64);
    #[rustfmt::skip]
    let rows: &[Row] = &[
        (ELL, 0, false, [(0, -1e-8), (1, -0.001)], 0, -2.5),
        (ELL, 0, false, [(1, 1e-8), (5, -0.001)], 5, -1.0),
        (ELL, 0, true, [(0, -1e-8), (2, 1.2e-5)], 5, -2.0),
        (ELL, 0, true, [(1, 1e-8), (3, -0.001)], 2, -1.0),
        (ELL, 0, true, [(1, 1e-8), (5, -0.001)], 5, -2.0),
        (ELL, 1, false, [(0, 1e-8), (2, -0.0001)], 1, -2.0),
        (ELL, 1, false, [(0, -1e-8), (4, 0.001)], 0, -1.5),
        (ELL, 1, false, [(1, -1e-8), (3, 0.001)], 1, -1.0),
        (ELL, 1, true, [(0, 1e-8), (2, -0.0001)], 1, -1.5),
        (ELL, 1, true, [(1, 1e-8), (5, -0.0001)], 5, -1.5),
        (ELL, 2, false, [(0, 1e-8), (2, -1.2e-5)], 1, -2.0),
        (ELL, 2, false, [(1, -1e-8), (4, 0.001)], 5, -1.0),
        (ELL, 3, false, [(1, -0.001), (5, 1e-8)], 0, -1.5),
        (ELL, 3, true, [(1, -0.001), (5, 1e-8)], 0, -1.5),
        (TEE, 0, false, [(0, -1e-8), (3, 0.0001)], 0, -2.0),
        (TEE, 0, false, [(3, -1e-8), (7, 0.0001)], 3, -1.5),
        (TEE, 0, true, [(5, -0.001), (6, -1e-8)], 5, -1.5),
        (TEE, 0, true, [(3, 1e-8), (5, -0.0001)], 5, -1.5),
        (TEE, 1, false, [(2, 0.001), (6, -1e-8)], 0, -1.5),
        (TEE, 1, false, [(4, -1e-8), (6, 0.001)], 3, -1.0),
        (TEE, 1, true, [(0, 1e-8), (2, -0.0001)], 1, -1.5),
        (TEE, 1, true, [(5, -1e-8), (6, -0.001)], 5, -1.0),
        (TEE, 2, false, [(3, -1e-8), (5, 1.2e-5)], 3, -1.5),
        (TEE, 2, false, [(1, -1e-8), (3, 0.001)], 1, -2.5),
        (TEE, 2, true, [(4, 0.001), (6, -1e-8)], 5, -1.5),
        (TEE, 2, true, [(0, -1e-8), (7, 0.001)], 0, -1.0),
        (TEE, 3, false, [(6, -0.0001), (7, -1e-8)], 6, -1.0),
        (TEE, 3, true, [(4, -0.001), (6, 1e-8)], 4, -1.0),
        (YOU, 0, false, [(1, -1e-8), (3, -1.2e-5)], 7, -2.0),
        (YOU, 0, false, [(0, -1e-8), (2, 0.001)], 0, -1.0),
        (YOU, 0, false, [(1, 1e-8), (4, 0.0001)], 7, -1.5),
        (YOU, 0, false, [(1, 1e-8), (7, -0.0001)], 7, -1.0),
        (YOU, 1, false, [(0, 1e-8), (2, -1.2e-5)], 1, -2.5),
        (YOU, 1, false, [(4, 1e-8), (5, -0.001)], 4, -2.0),
        (YOU, 1, false, [(1, 1e-8), (7, -0.001)], 7, -2.0),
        (YOU, 1, false, [(3, -1e-8), (4, -0.001)], 3, -1.0),
        (YOU, 1, true, [(0, -1e-8), (4, 1.2e-5)], 0, -1.5),
        (YOU, 1, true, [(1, 1e-8), (7, -0.0001)], 7, -2.0),
        (YOU, 2, false, [(0, -1e-8), (3, 1.2e-5)], 1, -2.0),
        (YOU, 2, false, [(2, 1e-8), (4, -0.001)], 3, -1.0),
        (YOU, 3, false, [(0, 0.001), (2, -1e-8)], 2, -1.5),
        (YOU, 3, false, [(2, -1e-8), (4, 1.2e-5)], 2, -2.0),
    ];
    let mut bad = Vec::new();
    for &(foot, turns, mirrored, off, side, d) in rows {
        let tag = format!(
            "{} corners {turns} {mirrored} {off:?} {side} {d}",
            foot.len()
        );
        let mut first: Option<Vec<f64>> = None;
        for start in 0..foot.len() {
            let (doc, id, face) = placed_prism(foot, (turns, mirrored, start), &off, side);
            let got = match push_solids(&doc, id, face, d) {
                Ok(got) => got,
                Err(e) => {
                    bad.push(format!("{tag} from {start}: {e}"));
                    continue;
                }
            };
            let want = first.get_or_insert_with(|| got.clone());
            let near = |(a, b): (&f64, &f64)| (a - b).abs() < 1e-7;
            if got.len() != want.len() || !got.iter().zip(want.iter()).all(near) {
                bad.push(format!("{tag} from {start}: {got:?}, not {want:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// Noise of 1.5e-9 m, just past the 1e-9 m within which a corner counts as
/// on a plane. The released kernel makes this push and leaves the arm's rest.
#[test]
fn a_push_beside_a_bent_top_with_noise_at_the_plane_tolerance_commits() {
    let off = [(0, 1.5e-9), (1, 1e-4)];
    let (doc, id, face) = placed_prism(ELL, (0, false, 0), &off, 1);
    let got = push_solids(&doc, id, face, -2.5).expect("the arm comes off");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!((got[0] - 1.0).abs() < 1e-4, "{got:?}");
}

/// The same on a T of other proportions with noise of 3e-8 m, pushed through.
/// The released kernel makes this push.
#[test]
fn a_push_through_a_stretched_tee_with_a_noisy_bent_top_commits() {
    const STRETCHED: Outline = &[
        (0.0, 0.0),
        (3.8171262966915407, 0.0),
        (3.8171262966915407, 0.5087800495736028),
        (2.3415554492441863, 0.5087800495736028),
        (2.3415554492441863, 1.1657009697461875),
        (0.9634644839359878, 1.1657009697461875),
        (0.9634644839359878, 0.5087800495736028),
        (0.0, 0.5087800495736028),
    ];
    let off = [(1, -3e-8), (3, 1e-4)];
    let (doc, id, face) = placed_prism(STRETCHED, (3, true, 3), &off, 1);
    let got = push_solids(&doc, id, face, -9.0).expect("the bar comes off");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!((got[0] - 0.9053).abs() < 1e-4, "{got:?}");
}

/// No noise: the arm of an L of these proportions, one corner 12 microns
/// low, pushed off. The released kernel makes this push when the file lists
/// the top from this corner, and refuses it from the other five.
#[test]
#[ignore = "refused: the loose-wedge rule for one bent corner also covers a few pushes the released kernel makes"]
fn a_push_that_takes_the_arm_off_a_stretched_bent_ell_commits() {
    const STRETCHED: Outline = &[
        (0.0, 0.0),
        (3.1975408002437327, 0.0),
        (3.1975408002437327, 1.137409257942352),
        (2.0752736921321677, 1.137409257942352),
        (2.0752736921321677, 3.1801522128066466),
        (0.0, 3.1801522128066466),
    ];
    let (doc, id, face) = placed_prism(STRETCHED, (2, false, 0), &[(1, -1.2e-5)], 1);
    let got = push_solids(&doc, id, face, -9.0).expect("the arm comes off");
    let rest = *got.last().expect("a piece");
    assert!((rest - 4.23924526793).abs() < 1e-4, "{got:?}");
}

/// Without the noise this push leaves the two parts of the T it cuts apart.
/// With it, a film no thicker than the noise stays over the cut, and its
/// volume, rounding to nothing or less, reads as a cavity no piece holds, so
/// the parts stay one object.
#[test]
#[ignore = "a film as thin as the noise keeps two separate solids in one object"]
fn a_push_that_splits_a_noisy_bent_tee_leaves_two_solids() {
    let clean = [0.50025, 0.9999166667];
    let mut bad = Vec::new();
    for start in 0..8 {
        for noise in [0.0, 1e-8, 1e-7] {
            let off = [(0, -1e-3), (6, noise)];
            let (doc, id, face) = placed_prism(TEE, (0, true, start), &off, 7);
            let got = push_solids(&doc, id, face, -2.5);
            let same = got.as_ref().is_ok_and(|got| {
                got.len() == 2 && got.iter().zip(&clean).all(|(a, b)| (a - b).abs() < 1e-6)
            });
            if !same {
                bad.push(format!("from {start}, noise {noise:e}: {got:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The same L with and without the noise: the push leaves the same solid.
#[test]
fn rounding_noise_on_a_bent_ell_does_not_change_what_a_push_leaves() {
    for (turns, mirrored) in [(0, false), (0, true), (1, false), (2, false), (3, true)] {
        for start in [0, 3] {
            let at = (turns, mirrored, start);
            let (doc, id, face) = placed_prism(ELL, at, &[(1, -1e-3)], 0);
            let clean = push_volumes(&doc, id, face, -1.0).expect("without noise");
            for noise in [1e-8, -1e-8] {
                let (doc, id, face) = placed_prism(ELL, at, &[(1, -1e-3), (5, noise)], 0);
                let got = push_volumes(&doc, id, face, -1.0)
                    .unwrap_or_else(|e| panic!("{at:?} {noise:e}: {e:?}"));
                assert_eq!(got.len(), clean.len(), "{at:?} {noise:e}: {got:?}");
                for (a, b) in got.iter().zip(&clean) {
                    assert!(
                        (a - b).abs() <= 1e-7,
                        "{at:?} {noise:e}: {got:?}, {clean:?}"
                    );
                }
            }
        }
    }
}

/// On these four footprints (quarter turns, mirrored) the arm of an L whose
/// corner is bent down by 1.2e-5 or 2e-5 m does not come off cleanly: over
/// the cut a wedge of its top stays, thicker than 0.01 mm, that touches the
/// rest of the solid at one point. The push refuses plainly, the check
/// says so first, and nothing changes. A bend anyone could see leaves the
/// same wedge and refuses the same; under 0.01 mm the arm comes off whole.
#[test]
fn a_push_that_cuts_a_wedge_loose_from_the_arm_of_a_bent_ell_refuses() {
    let mut bad = Vec::new();
    for (turns, mirrored) in [(0, false), (0, true), (1, false), (3, false)] {
        for start in 0..6 {
            for bend in [-1.2e-5, -2e-5, -1e-4, -1e-3] {
                let (mut doc, id, end) = placed_ell(turns, mirrored, start, bend);
                for d in [-1.0, -1.5, -5.0] {
                    let tag = format!("{turns} {mirrored} {start} {bend:e} {d}");
                    let check = doc.push_pull_check(id, end, d);
                    if check != Err(PushPullError::NonManifoldResult) {
                        bad.push(format!("{tag}: check {check:?}"));
                    }
                    match real(&doc, id, end, d) {
                        Some(e) if is_non_manifold(&e) => {}
                        e => bad.push(format!("{tag}: push {e:?}")),
                    }
                }
                let _ = app_push(&mut doc, id, end, -1.0);
                if doc.visible_object_ids() != vec![id] {
                    bad.push(format!("{turns} {mirrored} {start} {bend:e}: changed"));
                }
            }
            for bend in [-1e-5, -1e-6] {
                let (mut doc, id, end) = placed_ell(turns, mirrored, start, bend);
                assert_eq!(doc.push_pull_check(id, end, -1.0), Ok(()));
                let ids = app_push(&mut doc, id, end, -1.0).expect("the arm comes off");
                assert_eq!(ids.len(), 1, "{turns} {mirrored} {start} {bend:e}");
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The stem of a T pushed out through its bar leaves the bar's two ends,
/// also when the T's top is bent: each is a real piece of the solid, not
/// what a bend left over the cut.
#[test]
fn a_push_that_splits_a_bent_tee_in_two_commits() {
    let foot = [
        (0.0, 0.0),
        (3.0, 0.0),
        (3.0, 1.0),
        (2.0, 1.0),
        (2.0, 2.0),
        (1.0, 2.0),
        (1.0, 1.0),
        (0.0, 1.0),
    ];
    let n = foot.len();
    // Which corner of the top is bent: the bar's far one, or the stem's.
    for (corner, bend) in [
        (1, 0.0),
        (1, -1.2e-5),
        (1, -2e-5),
        (1, -1e-3),
        (4, 1.2e-5),
        (4, 2e-5),
        (4, 1e-3),
    ] {
        let at = |z: f64| foot.iter().map(move |&(x, y)| Point3::new(x, y, z));
        let mut positions: Vec<Point3> = at(0.0).chain(at(1.0)).collect();
        positions[n + corner].z += bend;
        let mut faces = vec![(0..n).rev().collect::<Vec<_>>(), (n..2 * n).collect()];
        faces.extend((0..n).map(|i| {
            let j = (i + 1) % n;
            vec![i, j, n + j, n + i]
        }));
        let (mut doc, id) = imported_mesh(positions, faces);
        let end = doc
            .object(id)
            .expect("object")
            .faces()
            .keys()
            .find(|&f| {
                let obj = doc.object(id).expect("object");
                obj.face_contains_point(f, Point3::new(1.5, 2.0, 0.5))
            })
            .expect("the stem's end face");
        let tag = format!("corner {corner} {bend:e}");
        assert_eq!(doc.push_pull_check(id, end, -2.0), Ok(()), "{tag}");
        let ids = app_push(&mut doc, id, end, -2.0).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        assert_eq!(ids.len(), 2, "{tag}: pieces");
        for id in ids {
            let obj = doc.object(id).expect("a piece");
            obj.validate().expect("a committed push validates");
            let v = obj.volume().expect("a solid");
            assert!((v - 1.0).abs() <= bend.abs() + 1e-9, "{tag}: volume {v}");
        }
    }
}

/// A T, 3 long over the bar with a 1 by 1 stem, turned by quarter turns
/// about z, mirrored in x first when `mirrored`, its top listed from corner
/// `start` and the corners in `bends` raised by so much. Also the stem's end
/// face.
fn placed_tee(
    turns: u32,
    mirrored: bool,
    start: usize,
    bends: [(usize, f64); 2],
) -> (Document, ObjectId, FaceId) {
    let place = |x: f64, y: f64| {
        let mut p = (if mirrored { -x } else { x }, y);
        for _ in 0..turns {
            p = (-p.1, p.0);
        }
        p
    };
    let mut foot = [
        (0.0, 0.0, 0.0),
        (3.0, 0.0, 0.0),
        (3.0, 1.0, 0.0),
        (2.0, 1.0, 0.0),
        (2.0, 2.0, 0.0),
        (1.0, 2.0, 0.0),
        (1.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
    ];
    for (corner, bend) in bends {
        foot[corner].2 += bend;
    }
    if mirrored {
        foot.reverse();
    }
    let n = foot.len();
    let at = |z: f64| {
        foot.iter().map(move |&(x, y, up)| {
            let (px, py) = place(x, y);
            Point3::new(px, py, z + if z > 0.0 { up } else { 0.0 })
        })
    };
    let positions: Vec<Point3> = at(0.0).chain(at(1.0)).collect();
    let mut faces = vec![
        (0..n).rev().collect::<Vec<_>>(),
        (0..n).map(|i| n + (start + i) % n).collect(),
    ];
    faces.extend((0..n).map(|i| {
        let j = (i + 1) % n;
        vec![i, j, n + j, n + i]
    }));
    let (doc, id) = imported_mesh(positions, faces);
    let (x, y) = place(1.5, 2.0);
    let obj = doc.object(id).expect("object");
    let end = obj
        .faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(x, y, 0.5)))
        .expect("the stem's end face");
    (doc, id, end)
}

/// The stem of a T whose top is bent at two corners, pushed out through the
/// bar: the bar's two ends stay, as two solids. Every row is a push that is
/// refused when the bent top is cut along one set of diagonals only, because
/// what it leaves over the cut then touches a neighbor along a line.
#[test]
fn a_push_that_splits_a_tee_bent_at_two_corners_commits() {
    let mut bad = Vec::new();
    for (turns, mirrored, start, bends) in [
        (0, true, 0, [(0, -1.2e-5), (3, 1.2e-5)]),
        (2, false, 3, [(0, -1e-4), (3, 1e-4)]),
        (0, false, 3, [(0, -1.2e-5), (4, -1.2e-5)]),
        (1, true, 0, [(0, -1e-3), (4, -2e-5)]),
        (0, false, 3, [(0, -1e-4), (5, -1.2e-5)]),
        (0, true, 0, [(1, -1.2e-5), (4, -1.2e-5)]),
        (1, false, 0, [(1, -1e-4), (5, -1.2e-5)]),
        (0, false, 3, [(1, -1.2e-5), (6, 1.2e-5)]),
        (2, true, 3, [(1, -1e-4), (6, 1e-4)]),
        (1, true, 0, [(3, 1.2e-5), (7, 1.2e-5)]),
        (3, true, 0, [(3, 1e-6), (7, 1e-4)]),
        (0, true, 0, [(4, -1.2e-5), (6, -1.2e-5)]),
        (0, true, 0, [(4, -1e-3), (6, -2e-5)]),
    ] {
        let (doc, id, end) = placed_tee(turns, mirrored, start, bends);
        let off = bends[0].1.abs() + bends[1].1.abs();
        for d in [-2.0, -2.5] {
            let tag = format!("{turns} {mirrored} {start} {bends:?} {d}");
            let check = doc.push_pull_check(id, end, d);
            let mut doc = doc.clone();
            let ids = match app_push(&mut doc, id, end, d) {
                Ok(ids) => ids,
                Err(e) => {
                    bad.push(format!("{tag}: check {check:?}, push {e:?}"));
                    continue;
                }
            };
            assert_eq!(check, Ok(()), "{tag}");
            if ids.len() != 2 {
                bad.push(format!("{tag}: {} pieces", ids.len()));
                continue;
            }
            for id in ids {
                let obj = doc.object(id).expect("a piece");
                obj.validate().expect("a committed push validates");
                assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
                let v = obj.volume().expect("a solid");
                assert!((v - 1.0).abs() <= off + 1e-9, "{tag}: volume {v}");
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// A tab on the middle of a wall (the T's stem) taken off by pushing its side
/// face, its far corner bent down: the wedge of its top left over the cut
/// meets the rest at a corner the solid had, so it stays, a solid of its own.
/// A file may list the solid's corners from any one of them, and the outline
/// of its top from any one too. Every listing gives the same result, to the
/// last corner.
#[test]
fn a_push_that_takes_a_bent_tab_off_a_wall_ignores_the_corner_order() {
    // The bar, the tab's near side, its far corner (the bent one).
    let foot = [
        (0.0, 0.0),
        (3.0, 0.0),
        (3.0, 1.0),
        (2.0, 1.0),
        (2.0, 2.0),
        (1.0, 2.0),
        (1.0, 1.0),
        (0.0, 1.0),
    ];
    let n = foot.len();
    let mut bad = Vec::new();
    for (mirrored, drop) in [false, true]
        .into_iter()
        .flat_map(|m| [1.2e-5, 2e-5, 1e-4, 1e-3].map(|drop| (m, drop)))
    {
        for d in [-1.0, -1.5] {
            let mut first: Option<Vec<(f64, Vec<[f64; 3]>)>> = None;
            for (list, top) in (0..n).flat_map(|l| (0..n).map(move |t| (l, t))) {
                let tag = format!("{mirrored} {drop:e} {d} {list} {top}");
                let side = if mirrored { -1.0 } else { 1.0 };
                let mut corners: Vec<(f64, f64, f64)> = foot
                    .iter()
                    .enumerate()
                    .map(|(i, &(x, y))| (side * x, y, if i == 4 { 1.0 - drop } else { 1.0 }))
                    .collect();
                if mirrored {
                    corners.reverse();
                }
                corners.rotate_left(list);
                let positions: Vec<Point3> = corners
                    .iter()
                    .map(|&(x, y, _)| Point3::new(x, y, 0.0))
                    .chain(corners.iter().map(|&(x, y, z)| Point3::new(x, y, z)))
                    .collect();
                let mut faces = vec![
                    (0..n).rev().collect::<Vec<_>>(),
                    (0..n).map(|i| n + (top + i) % n).collect(),
                ];
                faces.extend((0..n).map(|i| {
                    let j = (i + 1) % n;
                    vec![i, j, n + j, n + i]
                }));
                let (mut doc, id) = imported_mesh(positions, faces);
                let obj = doc.object(id).expect("object");
                let end = obj
                    .faces()
                    .keys()
                    .find(|&f| obj.face_contains_point(f, Point3::new(side * 2.0, 1.5, 0.5)))
                    .expect("the tab's side face");
                let check = doc.push_pull_check(id, end, d);
                let ids = match app_push(&mut doc, id, end, d) {
                    Ok(ids) => ids,
                    Err(e) => {
                        bad.push(format!("{tag}: check {check:?}, push {e:?}"));
                        continue;
                    }
                };
                assert_eq!(check, Ok(()), "{tag}");
                // Each piece's volume and corners, smallest piece first.
                let mut pieces: Vec<(f64, Vec<[f64; 3]>)> = ids
                    .iter()
                    .map(|&id| {
                        let obj = doc.object(id).expect("a piece");
                        obj.validate().expect("a committed push validates");
                        assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
                        let mut at: Vec<[f64; 3]> = obj
                            .vertices()
                            .values()
                            .map(|v| [v.position.x, v.position.y, v.position.z])
                            .collect();
                        at.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
                        (obj.volume().expect("a solid"), at)
                    })
                    .collect();
                pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
                assert_eq!(pieces.len(), 2, "{tag}: pieces");
                let (wedge, bar) = (pieces[0].0, pieces[1].0);
                assert!((wedge - drop / 6.0).abs() < 1e-9, "{tag}: wedge {wedge}");
                assert!((bar - 3.0).abs() < 1e-9, "{tag}: bar {bar}");
                let same = |a: &[(f64, Vec<[f64; 3]>)], b: &[(f64, Vec<[f64; 3]>)]| {
                    a.iter().zip(b).all(|((_, p), (_, q))| {
                        p.len() == q.len()
                            && p.iter()
                                .zip(q)
                                .all(|(p, q)| p.iter().zip(q).all(|(u, v)| (u - v).abs() < 1e-9))
                    })
                };
                match &first {
                    None => first = Some(pieces),
                    Some(first) if !same(first, &pieces) => {
                        bad.push(format!("{tag}: {pieces:?}, not {first:?}"));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The same T with its stem pushed to the bar or halfway into it: one solid.
#[test]
fn a_push_into_the_bar_of_a_tee_bent_at_two_corners_commits() {
    let mut bad = Vec::new();
    for (turns, mirrored, start, bends, d) in [
        (1, false, 0, [(0, -1.2e-5), (3, 1e-3)], -1.0),
        (1, true, 0, [(2, -1.2e-5), (6, 1e-3)], -1.0),
        (3, true, 0, [(3, 1e-3), (6, 1e-4)], -1.0),
        (0, true, 0, [(0, -1.2e-5), (3, 1.2e-5)], -1.5),
        (0, false, 3, [(0, -1.2e-5), (4, -1.2e-5)], -1.5),
        (0, true, 0, [(1, -1.2e-5), (4, -1.2e-5)], -1.5),
        (1, false, 0, [(3, -1e-3), (5, -1e-3)], -1.5),
        (0, true, 3, [(5, -1e-3), (7, 1e-4)], -1.5),
    ] {
        let (mut doc, id, end) = placed_tee(turns, mirrored, start, bends);
        let off = bends[0].1.abs() + bends[1].1.abs();
        let tag = format!("{turns} {mirrored} {start} {bends:?} {d}");
        let check = doc.push_pull_check(id, end, d);
        let ids = match app_push(&mut doc, id, end, d) {
            Ok(ids) => ids,
            Err(e) => {
                bad.push(format!("{tag}: check {check:?}, push {e:?}"));
                continue;
            }
        };
        assert_eq!(check, Ok(()), "{tag}");
        assert_eq!(ids.len(), 1, "{tag}: pieces");
        let obj = doc.object(ids[0]).expect("result");
        obj.validate().expect("a committed push validates");
        assert_eq!(obj.watertight(), WatertightState::Watertight, "{tag}");
        let v = obj.volume().expect("a solid");
        assert!((v - 4.0 - d).abs() <= 2.0 * off, "{tag}: volume {v}");
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// An arm whose top climbs to a step above the body behind it: pushed off at
/// its end, it leaves the part above the cut, step and all. That is a piece
/// of the solid as drawn, however low the step and also when the end is
/// bent, so the push commits as two.
#[test]
fn a_push_under_a_low_step_with_a_bent_top_leaves_the_step() {
    for step in [2e-5, 1e-4, 1e-3] {
        for bend in [1e-3, 2e-3] {
            let side = [
                (-1.0, 0.0),
                (1.0, 0.0),
                (1.0, 1.0),
                (0.0, 1.0 + step),
                (0.0, 1.0),
                (-1.0, 1.0),
            ];
            let n = side.len();
            let at = |x: f64| side.iter().map(move |&(y, z)| Point3::new(x, y, z));
            let mut positions: Vec<Point3> = at(0.0).chain(at(1.0)).collect();
            positions[2].z += bend;
            let mut faces = vec![(0..n).rev().collect::<Vec<_>>(), (n..2 * n).collect()];
            faces.extend((0..n).map(|i| {
                let j = (i + 1) % n;
                vec![i, j, n + j, n + i]
            }));
            let (mut doc, id) = imported_mesh(positions, faces);
            let end = face_facing(&doc, id, [0.0, 1.0, 0.0]);
            let tag = format!("step {step:e} bend {bend:e}");
            assert_eq!(doc.push_pull_check(id, end, -1.0), Ok(()), "{tag}");
            let ids = app_push(&mut doc, id, end, -1.0).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
            assert_eq!(ids.len(), 2, "{tag}: pieces");
        }
    }
}

/// A side of a box whose top corner is 0.01 mm high, pushed through its full
/// depth, takes the box away: what the bend would leave over the cut is a
/// film nobody can see, not an object. The check says so before the click,
/// and nothing changes.
#[test]
fn a_push_of_a_bent_box_away_whole_would_vanish() {
    let (mut doc, id) = imported_box(1e-5);
    let side = face_facing(&doc, id, [0.0, -1.0, 0.0]);
    assert_eq!(
        doc.push_pull_check(id, side, -2.0),
        Err(PushPullError::WouldVanish)
    );
    assert_eq!(
        app_push(&mut doc, id, side, -2.0),
        Err(DocumentError::Op(KernelOpError::PushPull(
            PushPullError::WouldVanish
        )))
    );
    assert_eq!(doc.visible_object_ids(), vec![id]);
}

/// The same with a slope anyone can see: the long face of a wedge, whose two
/// neighbors slant away under it, pushes in and leaves the smaller wedge.
#[test]
fn a_push_on_the_long_face_of_a_wedge_commits() {
    let mut doc = Document::new();
    let ring = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)].map(|(x, z)| Point3::new(x, 0.0, z));
    let plane = Plane::from_point_normal(ring[0], Vec3::new(0.0, -1.0, 0.0)).expect("a plane");
    let s = doc.add_sketch(plane);
    for k in 0..3 {
        let sk = doc.sketch_mut(s).expect("sketch");
        sk.add_segment(ring[k], ring[(k + 1) % 3]).expect("segment");
    }
    let region = doc.extrudable_regions(s).expect("regions")[0];
    let (id, _) = doc.extrude_region(s, region, -1.0).expect("a wedge");
    let long = face_facing(&doc, id, [1.0, 0.0, 1.0]);
    for d in [0.001, 0.2, 0.5] {
        assert_eq!(doc.push_pull_check(id, long, -d), Ok(()), "d={d}");
        let mut doc = doc.clone();
        let ids = app_push(&mut doc, id, long, -d).unwrap_or_else(|e| panic!("d={d}: {e:?}"));
        assert_eq!(ids.len(), 1, "d={d}: pieces");
        let obj = doc.object(ids[0]).expect("result");
        obj.validate().expect("a committed push validates");
        assert_eq!(obj.watertight(), WatertightState::Watertight, "d={d}");
        let want = (1.0 - d * std::f64::consts::SQRT_2).powi(2) / 2.0;
        let v = obj.volume().expect("a solid");
        assert!((v - want).abs() < 1e-9, "d={d}: volume {v}, not {want}");
    }
}

fn arm_end(doc: &Document, id: ObjectId) -> FaceId {
    let obj = doc.object(id).expect("object");
    obj.faces()
        .keys()
        .find(|&f| obj.face_contains_point(f, Point3::new(1.5, 1.0, 0.5)))
        .expect("the arm's end face")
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
