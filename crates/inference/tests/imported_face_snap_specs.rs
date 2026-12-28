//! Executable specs: snapping on imported faces that are only flat within
//! the owning object's planarity tolerance (DEVELOPMENT.md rule 3).
//!
//! An imported Object is built at `tol::IMPORT_PLANE_DIST` and keeps its
//! source vertices unflattened (no silent repair), so a face's own corners,
//! edges and midpoints may sit off the face's fitted plane by more than
//! `tol::PLANE_DIST`. Those are still that face's own geometry: drawing on
//! the face (a constraint plane built from the face) must still snap to
//! them, and the face must not hide them from the eye. Natively drawn
//! objects keep the exact `tol::PLANE_DIST` behavior.

// The rotation angles are arbitrary tilts, not approximations of named
// constants.
#![allow(clippy::approx_constant)]

use inference::{
    ApertureMode, InferenceScene, PickRay, SketchRegionFace, Snap, SnapKind, SnapQuery, SnapWeights,
};
use kernel::{
    InstanceId, Object, ObjectId, Plane, Point3, SketchId, SketchRegionId, Transform, Vec3, tol,
    trig,
};
use slotmap::SlotMap;

const BOX_FACES: [[usize; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [1, 2, 6, 5],
    [2, 3, 7, 6],
    [3, 0, 4, 7],
];

fn box_faces() -> Vec<Vec<usize>> {
    BOX_FACES.iter().map(|f| f.to_vec()).collect()
}

/// Unit box corners, with the top corner over (1, 1) lowered by `bend`.
fn box_positions(bend: f64) -> Vec<Point3> {
    let p = Point3::new;
    vec![
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(1.0, 1.0, 0.0),
        p(0.0, 1.0, 0.0),
        p(0.0, 0.0, 1.0),
        p(1.0, 0.0, 1.0),
        p(1.0, 1.0, 1.0 - bend),
        p(0.0, 1.0, 1.0),
    ]
}

/// A unit box turned about X then Z and moved off the origin, every
/// coordinate rounded to f32 as a COLLADA / STL / SKP source delivers it.
fn f32_box() -> Object {
    let (a, b) = (0.5236_f64, 0.3491_f64);
    let place = |x: f64, y: f64, z: f64| {
        let (sa, ca) = trig::sin_cos(a);
        let (sb, cb) = trig::sin_cos(b);
        let (y, z) = (y * ca - z * sa, y * sa + z * ca);
        let (x, y) = (x * cb - y * sb, x * sb + y * cb);
        let r = |v: f64| v as f32 as f64;
        Point3::new(r(x + 3.1), r(y + 4.3), r(z + 1.7))
    };
    let pos: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|q| place(q.x, q.y, q.z))
        .collect();
    Object::from_polygons_import_for_test(&pos, &box_faces()).expect("import accepts the box")
}

fn scene(objs: &[&Object]) -> InferenceScene {
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    for o in objs {
        s.add_object(ids.insert(()), o, &Transform::IDENTITY);
    }
    s
}

fn query(eye: Point3, at: Point3, aperture: f64, plane: Option<Plane>) -> SnapQuery {
    SnapQuery {
        ray: PickRay {
            origin: eye,
            direction: at - eye,
        },
        anchor: None,
        lock: None,
        aperture,
        aperture_mode: ApertureMode::Cone,
        constraint_plane: plane,
        weights: SnapWeights::default(),
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

/// Resolves through both the indexed path and the linear reference, and
/// requires them to agree.
fn resolve(s: &InferenceScene, q: &SnapQuery) -> Option<Snap> {
    let r = s.resolve(q);
    let l = s.resolve_linear(q);
    assert_eq!(
        r.as_ref().map(|s| (s.kind, s.position)),
        l.as_ref().map(|s| (s.kind, s.position)),
        "indexed and linear resolve disagree"
    );
    r
}

fn is(r: &Option<Snap>, kind: SnapKind, at: Point3) -> bool {
    r.as_ref()
        .is_some_and(|r| r.kind == kind && r.position.approx_eq(at, 1e-9))
}

fn centroid(ring: &[Point3]) -> Point3 {
    let mut c = Vec3::new(0.0, 0.0, 0.0);
    for p in ring {
        c = c + p.to_vec();
    }
    let c = c * (1.0 / ring.len() as f64);
    Point3::new(c.x, c.y, c.z)
}

// ---------------------------------------------------------------------------
// Drawing on an imported face: the constraint plane keeps the face's own
// geometry.
// ---------------------------------------------------------------------------

/// The minimal case: one tilted quad whose last corner is 2e-7 m off the
/// others' plane. The constraint plane is the face plane through the first
/// loop vertex (what `face_plane` hands the Line tool's face stage).
#[test]
fn drawing_on_a_tilted_imported_quad_snaps_to_its_own_corners() {
    let pos = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 2.0, 1.0),
        Point3::new(0.0, 2.0, 1.0 + 2e-7),
    ];
    let obj = Object::from_polygons_import_for_test(&pos, &[vec![0, 1, 2, 3]]).expect("import");
    let s = scene(&[&obj]);
    let (_, f) = obj.faces().iter().next().expect("one face");
    let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
    let n = f.plane.normal();
    let plane = Plane::from_point_normal(ring[0], n).unwrap();
    let eye = centroid(&ring) + n * 6.0;
    let mut lost = Vec::new();
    for &corner in &ring {
        let free = resolve(&s, &query(eye, corner, 0.01, None));
        assert!(
            is(&free, SnapKind::Endpoint, corner),
            "control: unconstrained"
        );
        let held = resolve(&s, &query(eye, corner, 0.01, Some(plane)));
        if !is(&held, SnapKind::Endpoint, corner) {
            lost.push((plane.signed_distance(corner).abs(), held.map(|h| h.kind)));
        }
    }
    assert!(
        lost.is_empty(),
        "corners of the face being drawn on must snap: lost {lost:?}"
    );
}

/// Every face of an f32-rounded rotated box: drawing on the face anchored at
/// any one of its corners still snaps to its other corners.
#[test]
fn drawing_on_an_f32_imported_face_snaps_to_its_own_corners() {
    let obj = f32_box();
    let s = scene(&[&obj]);
    let (mut total, mut lost, mut worst) = (0, 0, 0.0_f64);
    for (_, f) in obj.faces().iter() {
        let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
        let n = f.plane.normal();
        let eye = centroid(&ring) + n * 5.0;
        for (i, &anchor) in ring.iter().enumerate() {
            let plane = Plane::from_point_normal(anchor, n).unwrap();
            for (j, &corner) in ring.iter().enumerate() {
                if i == j {
                    continue;
                }
                let free = resolve(&s, &query(eye, corner, 0.01, None));
                assert!(
                    is(&free, SnapKind::Endpoint, corner),
                    "control: unconstrained"
                );
                let held = resolve(&s, &query(eye, corner, 0.01, Some(plane)));
                total += 1;
                if !is(&held, SnapKind::Endpoint, corner) {
                    lost += 1;
                    worst = worst.max(plane.signed_distance(corner).abs());
                }
            }
        }
    }
    assert_eq!(
        lost, 0,
        "lost {lost}/{total} own-corner snaps (worst {worst:e} m off the plane)"
    );
}

/// Siblings of the corner case: a point part-way along the face's own edge
/// (OnEdge), the edge's midpoint (Midpoint) and the face interior (OnFace)
/// all survive the constraint plane built from the face's first loop vertex.
#[test]
fn drawing_on_an_f32_imported_face_snaps_to_its_own_edges_midpoints_and_interior() {
    let obj = f32_box();
    let s = scene(&[&obj]);
    let mut lost = Vec::new();
    for (_, f) in obj.faces().iter() {
        let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
        let n = f.plane.normal();
        let c = centroid(&ring);
        let eye = c + n * 5.0;
        let plane = Plane::from_point_normal(ring[0], n).unwrap();
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            for (t, kind) in [(0.23, SnapKind::OnEdge), (0.5, SnapKind::Midpoint)] {
                let at = a + (b - a) * t;
                let free = resolve(&s, &query(eye, at, 0.01, None));
                assert!(
                    free.as_ref().is_some_and(|r| r.kind == kind),
                    "control: unconstrained {kind:?}"
                );
                let held = resolve(&s, &query(eye, at, 0.01, Some(plane)));
                if !held.as_ref().is_some_and(|r| r.kind == kind) {
                    lost.push((kind, held.map(|h| h.kind)));
                }
            }
        }
        // Interior, well clear of every edge and vertex.
        let at = c + (ring[1] - c) * 0.1;
        let held = resolve(&s, &query(eye, at, 0.001, Some(plane)));
        if !held.as_ref().is_some_and(|r| r.kind == SnapKind::OnFace) {
            lost.push((SnapKind::OnFace, held.map(|h| h.kind)));
        }
    }
    assert!(
        lost.is_empty(),
        "the face's own edges, midpoints and interior must snap: lost {lost:?}"
    );
}

/// Guard: a natively drawn object keeps the exact plane filter. A constraint
/// plane 1e-6 m above a native box's top face drops its corners.
#[test]
fn native_object_corners_off_the_constraint_plane_stay_filtered() {
    let obj = Object::from_polygons(&box_positions(0.0), &box_faces()).expect("box");
    let s = scene(&[&obj]);
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0 + 1e-6), Vec3::new(0.0, 0.0, 1.0))
            .unwrap();
    let eye = Point3::new(0.5, 0.5, 6.0);
    let corner = Point3::new(1.0, 1.0, 1.0);
    let free = resolve(&s, &query(eye, corner, 0.01, None));
    assert!(
        is(&free, SnapKind::Endpoint, corner),
        "control: unconstrained"
    );
    let held = resolve(&s, &query(eye, corner, 0.01, Some(plane)));
    assert!(
        !held.as_ref().is_some_and(|r| r.kind == SnapKind::Endpoint),
        "a native corner {} m off the plane must stay filtered",
        plane.signed_distance(corner).abs()
    );
    const { assert!(1e-6 > tol::PLANE_DIST) };
}

// ---------------------------------------------------------------------------
// Occlusion: an imported face does not hide its own off-plane corners.
// ---------------------------------------------------------------------------

const EYES: [(f64, f64, f64); 5] = [
    (4.0, 5.0, 4.0),
    (-3.0, -4.0, 4.0),
    (0.5, 0.5, 6.0),
    (-3.0, 4.0, 3.0),
    (4.0, -3.0, 5.0),
];

/// Counts visible point snaps (corners and edge midpoints) that the bent
/// imported box loses. "Visible" is decided by a flat native box of the
/// same shape: only pairs it resolves exactly are counted.
fn lost_visible_points(bend: f64) -> (usize, usize, Vec<String>) {
    let bent =
        Object::from_polygons_import_for_test(&box_positions(bend), &box_faces()).expect("import");
    let flat = Object::from_polygons(&box_positions(0.0), &box_faces()).expect("box");
    let (bs, fs) = (scene(&[&bent]), scene(&[&flat]));
    let bent_pts = box_positions(bend);
    let flat_pts = box_positions(0.0);
    // Corners, then the midpoints of the top face's edges.
    let mut targets: Vec<(SnapKind, Point3, Point3)> = (0..8)
        .map(|i| (SnapKind::Endpoint, bent_pts[i], flat_pts[i]))
        .collect();
    let top = BOX_FACES[1];
    for k in 0..4 {
        let (a, b) = (top[k], top[(k + 1) % 4]);
        let mid = |p: &[Point3]| p[a] + (p[b] - p[a]) * 0.5;
        targets.push((SnapKind::Midpoint, mid(&bent_pts), mid(&flat_pts)));
    }
    let (mut visible, mut lost, mut notes) = (0, 0, Vec::new());
    for &(x, y, z) in &EYES {
        let eye = Point3::new(x, y, z);
        for &(kind, at, flat_at) in &targets {
            if !is(
                &resolve(&fs, &query(eye, flat_at, 0.008, None)),
                kind,
                flat_at,
            ) {
                continue;
            }
            visible += 1;
            let r = resolve(&bs, &query(eye, at, 0.008, None));
            if !is(&r, kind, at) {
                lost += 1;
                notes.push(format!(
                    "eye {eye:?} {kind:?} {at:?} -> {:?}",
                    r.map(|r| (r.kind, r.position))
                ));
            }
        }
    }
    (lost, visible, notes)
}

#[test]
fn imported_face_does_not_hide_its_own_lowered_corner() {
    for bend in [1e-5, 1e-4, 8e-4] {
        let (lost, visible, notes) = lost_visible_points(bend);
        assert!(visible > 0);
        assert_eq!(
            lost, 0,
            "bend {bend:e}: lost {lost}/{visible} visible point snaps: {notes:#?}"
        );
    }
}

/// Guard: the far corner of an imported box, genuinely behind the box, is
/// still hidden from an eye on the other side.
#[test]
fn imported_box_back_corner_stays_hidden() {
    let obj =
        Object::from_polygons_import_for_test(&box_positions(1e-4), &box_faces()).expect("import");
    let s = scene(&[&obj]);
    let eye = Point3::new(4.0, 5.0, 4.0);
    let back = Point3::new(0.0, 0.0, 0.0);
    let r = resolve(&s, &query(eye, back, 0.008, None));
    assert!(
        !is(&r, SnapKind::Endpoint, back),
        "the corner behind the box must stay hidden"
    );
}

// ---------------------------------------------------------------------------
// Second-round regressions: crossings, other owners' points, non-uniform
// placements and duplicated placements.
// ---------------------------------------------------------------------------

/// A tilted imported quad whose last corner sits `off` m off the others'
/// plane, plus its face-built constraint plane.
fn tilted_quad(off: f64) -> (Object, Plane, Vec3) {
    let pos = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 2.0, 1.0),
        Point3::new(0.0, 2.0, 1.0 + off),
    ];
    let obj = Object::from_polygons_import_for_test(&pos, &[vec![0, 1, 2, 3]]).expect("import");
    let (_, f) = obj.faces().iter().next().expect("one face");
    let n = f.plane.normal();
    let plane = Plane::from_point_normal(pos[0], n).unwrap();
    (obj, plane, n)
}

/// T-F2: the crossing of two imported edges that lie on the face's plane
/// only within the owner's tolerance must survive the constraint filter.
#[test]
fn imported_edge_crossing_on_the_constraint_plane_is_kept() {
    // Two coplanar quads' edges would cross in the face; use one quad's
    // diagonal-free crossing: a second imported quad whose edge crosses the
    // first quad's edge at the lowered corner's neighborhood.
    let (obj, plane, n) = tilted_quad(2e-7);
    // A second imported triangle sharing the face's plane (within tol) whose
    // edge crosses the quad's top edge (y = 2) at x = 1.
    let a = Point3::new(1.0, 1.0, 0.5 + 1e-7);
    let b = Point3::new(1.0, 3.0, 1.5 + 1e-7);
    let c = Point3::new(3.0, 1.0, 0.5);
    let tri = Object::from_polygons_import_for_test(&[a, b, c], &[vec![0, 1, 2]]).expect("import");
    let s = scene(&[&obj, &tri]);
    // Crossing of the triangle's edge a-b with the quad's top edge (y = 2).
    let at = Point3::new(1.0, 2.0, 1.0 + 1e-7);
    let eye = at + n * 6.0;
    let free = resolve(&s, &query(eye, at, 0.002, None));
    assert!(
        free.as_ref()
            .is_some_and(|r| r.kind == SnapKind::Intersection),
        "control: unconstrained crossing, got {:?}",
        free.map(|r| r.kind)
    );
    let held = resolve(&s, &query(eye, at, 0.002, Some(plane)));
    assert!(
        held.as_ref()
            .is_some_and(|r| r.kind == SnapKind::Intersection && r.position.approx_eq(at, 1e-6)),
        "the crossing must survive the constraint plane at {at:?}: got {:?} ({} m off)",
        held.map(|r| (r.kind, r.position)),
        plane.signed_distance(at).abs()
    );
}

/// Placements for the T-F3 / T-F5 specs: a thin imported board, a box scaled
/// by `scale`.
fn board_scene(ids: &mut SlotMap<ObjectId, ()>, scale: Vec3) -> (InferenceScene, Object) {
    let board =
        Object::from_polygons_import_for_test(&box_positions(0.0), &box_faces()).expect("import");
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    let m = Transform::scale(scale);
    s.add_object(ids.insert(()), &board, &m);
    (s, board)
}

/// T-F3: a point of ANOTHER object lying just behind a thin imported board
/// must stay hidden by it.
#[test]
fn point_of_another_object_behind_a_thin_imported_board_stays_hidden() {
    // One id source for both objects: ids from two maps would collide and
    // the second object would replace the first.
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let (mut s, _) = board_scene(&mut ids, Vec3::new(50.0, 1.0, 0.02));
    // A native tetra-ish point cloud: a tiny native box whose corner sits
    // 0.03 m behind the board's bottom face (z = 0), well inside its
    // footprint.
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(10.0 + p.x * 0.1, 0.3 + p.y * 0.1, -0.13 + p.z * 0.1))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    let id = ids.insert(());
    s.add_object(id, &native, &Transform::IDENTITY);
    let corner = pts[4]; // top corner, 0.03 m below the board
    let eye = Point3::new(10.05, 0.35, 5.0);
    let r = resolve(&s, &query(eye, corner, 0.002, None));
    assert!(
        !is(&r, SnapKind::Endpoint, corner),
        "a point 0.03 m behind a 0.02 m board must stay hidden: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

/// T-F5: a non-uniformly scaled imported board must not hide-or-reveal by the
/// largest column. A point 0.03 m behind the board's face (normal stretch
/// 0.02) of ANOTHER owner stays hidden even though the X stretch is 50.
/// (Same scene as above, through a component placement.)
#[test]
fn non_uniform_placement_scales_the_tolerance_by_the_face_normal_stretch() {
    let board =
        Object::from_polygons_import_for_test(&box_positions(0.0), &box_faces()).expect("import");
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut iids: SlotMap<InstanceId, ()> = SlotMap::with_key();
    let m = ids.insert(());
    let n_id = ids.insert(());
    let i = iids.insert(());
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.set_def_member(m, &board);
    s.add_placement(i, m, &Transform::scale(Vec3::new(50.0, 1.0, 0.02)));
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(10.0 + p.x * 0.1, 0.3 + p.y * 0.1, -0.13 + p.z * 0.1))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    s.add_object(n_id, &native, &Transform::IDENTITY);
    let corner = pts[4];
    let eye = Point3::new(10.05, 0.35, 5.0);
    let r = resolve(&s, &query(eye, corner, 0.002, None));
    assert!(
        !is(&r, SnapKind::Endpoint, corner),
        "hidden behind the board: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

/// T-F5 (constraint side): with a stretch below 1 the tolerance must not be
/// floored at the definition value. A native-looking point 5e-4 m off a
/// constraint plane through a board scaled 0.02 along that plane's normal
/// is still filtered.
#[test]
fn shrunk_placement_does_not_floor_the_constraint_tolerance() {
    let board =
        Object::from_polygons_import_for_test(&box_positions(0.0), &box_faces()).expect("import");
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    // Flatten z to 0.0004: top face corners sit 4e-4 above z = 0 plane,
    // which is outside the shrunk tolerance (1e-3 * 0.0004) of that plane.
    s.add_object(
        ids.insert(()),
        &board,
        &Transform::scale(Vec3::new(1.0, 1.0, 0.0004)),
    );
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let corner = Point3::new(1.0, 1.0, 0.0004);
    let eye = Point3::new(1.0, 1.0, 6.0);
    let held = resolve(&s, &query(eye, corner, 0.002, Some(plane)));
    assert!(
        !is(&held, SnapKind::Endpoint, corner),
        "a corner 4e-4 m off the plane must be filtered; got {:?}",
        held.map(|r| (r.kind, r.position))
    );
}

/// T-F6: the held-corner result must not depend on the order two placements
/// of one member were registered in (the tolerance comes from the placement
/// that produced the corner).
fn held_kind(first_small: bool, corner: usize) -> Option<(SnapKind, Point3)> {
    let pos = [
        Point3::new(0., 0., 0.),
        Point3::new(2., 0., 0.),
        Point3::new(2., 2., 1.),
        Point3::new(0., 2., 1.0 + 2e-5),
    ];
    let quad = Object::from_polygons_import_for_test(&pos, &[vec![0, 1, 2, 3]]).unwrap();
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut iids: SlotMap<InstanceId, ()> = SlotMap::with_key();
    let m = ids.insert(());
    let i = iids.insert(());
    let big = Transform::uniform_scale(200.0);
    let small = Transform::translation(Vec3::new(-100.0, 0.0, 0.0));
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.set_def_member(m, &quad);
    if first_small {
        s.add_placement(i, m, &small);
        s.add_placement(i, m, &big);
    } else {
        s.add_placement(i, m, &big);
        s.add_placement(i, m, &small);
    }
    let (_, f) = quad.faces().iter().next().unwrap();
    let ring: Vec<Point3> = quad
        .loop_positions(f.outer_loop)
        .map(|p| big.apply_point(p))
        .collect();
    let plane_w = big.apply_plane_following_winding(&f.plane).unwrap();
    let plane = Plane::from_point_normal(ring[0], plane_w.normal()).unwrap();
    let c = Point3::new(200., 200., 100.);
    let eye = c + plane_w.normal() * 600.0;
    s.resolve(&query(eye, ring[corner], 0.002, Some(plane)))
        .map(|snap| (snap.kind, snap.position))
}

#[test]
fn held_snap_is_independent_of_placement_order() {
    let a = held_kind(true, 1);
    let b = held_kind(false, 1);
    assert_eq!(a, b, "same corner, same placements, different order");
    let (kind, at) = a.expect("a snap");
    assert_eq!(kind, SnapKind::Endpoint, "the big placement's own corner");
    assert!(
        at.approx_eq(Point3::new(400.0, 0.0, 0.0), 1e-6),
        "at the big placement's corner, got {at:?}"
    );
}

/// F1: geometry of another object resting on the real surface of a warped
/// imported face (fitted plane up to 1 mm off its vertices) stays visible.
#[test]
fn other_objects_corner_resting_on_a_warped_imported_floor_stays_visible() {
    let floor = Object::from_polygons_import_for_test(
        &[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0008),
            Point3::new(0.0, 4.0, 0.0),
        ],
        &[vec![0, 1, 2, 3]],
    )
    .expect("import");
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(1.5 + p.x * 0.5, 1.5 + p.y * 0.5, p.z * 0.5))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    let s = scene(&[&floor, &native]);
    let corner = pts[2]; // (2, 2, 0): the base corner nearest the eye
    let eye = Point3::new(5.0, 5.0, 3.0);
    let r = resolve(&s, &query(eye, corner, 0.002, None));
    assert!(
        is(&r, SnapKind::Endpoint, corner),
        "the corner standing on the floor must stay visible: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

/// F3: pins the own-gating of the exemption. An unscaled imported plate
/// thinner than the import tolerance must still hide another object's point
/// 0.3 mm behind it, inside its footprint.
#[test]
fn point_of_another_object_behind_an_unscaled_thin_plate_stays_hidden() {
    let plate_pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(p.x * 4.0, p.y * 4.0, p.z * 0.0004))
        .collect();
    let plate = Object::from_polygons_import_for_test(&plate_pts, &box_faces()).expect("import");
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(1.9 + p.x * 0.1, 1.9 + p.y * 0.1, -0.1003 + p.z * 0.1))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    let s = scene(&[&plate, &native]);
    let corner = pts[4]; // z = -0.0003
    let eye = Point3::new(1.95, 1.95, 5.0);
    let r = resolve(&s, &query(eye, corner, 0.002, None));
    assert!(
        !is(&r, SnapKind::Endpoint, corner),
        "a point 0.3 mm behind a 0.4 mm plate must stay hidden: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

// ---------------------------------------------------------------------------
// A sketch region drawn on an imported face keeps that face's exemption.
// ---------------------------------------------------------------------------

/// A rectangle region on the warped top face (its fitted plane), over the
/// corner at (1, 1) that sits 8e-4 below that plane's reach: the region is
/// part of the same face, so it must not hide the object's own corner. Eyes
/// whose sight line crosses the region plane inside the region lost the
/// corner to an `OnFace` before the region took on the face's tolerance.
#[test]
fn sketch_region_on_an_imported_face_does_not_hide_its_own_corner() {
    use inference::SketchRegionFace;
    use kernel::{SketchId, SketchRegionId};
    let bend = 8e-4;
    let pts = box_positions(bend);
    let obj = Object::from_polygons_import_for_test(&pts, &box_faces()).expect("import");
    let top: Vec<Point3> = BOX_FACES[1].iter().map(|&i| pts[i]).collect();
    let plane = Plane::from_polygon(&top).expect("top plane");
    let n = plane.normal();
    let on_plane = |x: f64, y: f64| {
        let z = top[0].z - (n.x * (x - top[0].x) + n.y * (y - top[0].y)) / n.z;
        Point3::new(x, y, z)
    };
    let region = SketchRegionFace {
        region: SketchRegionId::default(),
        plane,
        boundary: vec![
            on_plane(0.5, 0.5),
            on_plane(1.0, 0.5),
            on_plane(1.0, 1.0),
            on_plane(0.5, 1.0),
        ],
        holes: Vec::new(),
    };
    let corner = pts[6];
    for eye in [Point3::new(0.3, 0.3, 3.0), Point3::new(0.7, 0.7, 3.0)] {
        let plain = scene(&[&obj]);
        assert!(
            is(
                &resolve(&plain, &query(eye, corner, 0.002, None)),
                SnapKind::Endpoint,
                corner
            ),
            "control: corner visible without the region from {eye:?}"
        );
        let mut s = scene(&[&obj]);
        s.add_sketch_faces(SketchId::default(), std::slice::from_ref(&region));
        let r = resolve(&s, &query(eye, corner, 0.002, None));
        assert!(
            is(&r, SnapKind::Endpoint, corner),
            "region hid the object's own corner from {eye:?}: {:?}",
            r.map(|r| (r.kind, r.position))
        );
    }
}

// ---------------------------------------------------------------------------
// The same exemption for a region on an imported face of a PLACED member
// (a component instance), and the controls that keep it narrow.
// ---------------------------------------------------------------------------

/// The pose of the placed-member specs: a tilted turn plus a move, so the
/// placed corner, plane and eyes all differ from the member's own space.
fn tilted_pose() -> Transform {
    Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7)
        .expect("axis")
        .then(&Transform::translation(Vec3::new(3.0, -2.0, 1.0)))
}

/// A region rectangle on the member's fitted top plane (member space), over
/// the quadrant around the lowered corner, mapped through `pose`.
fn region_on_top(pts: &[Point3], pose: &Transform) -> inference::SketchRegionFace {
    let top: Vec<Point3> = BOX_FACES[1].iter().map(|&i| pts[i]).collect();
    let mplane = Plane::from_polygon(&top).expect("top plane");
    let mn = mplane.normal();
    let member_on = |x: f64, y: f64| {
        let z = top[0].z - (mn.x * (x - top[0].x) + mn.y * (y - top[0].y)) / mn.z;
        pose.apply_point(Point3::new(x, y, z))
    };
    let world_top: Vec<Point3> = top.iter().map(|&p| pose.apply_point(p)).collect();
    inference::SketchRegionFace {
        region: kernel::SketchRegionId::default(),
        plane: Plane::from_polygon(&world_top).expect("world top plane"),
        boundary: vec![
            member_on(0.5, 0.5),
            member_on(1.0, 0.5),
            member_on(1.0, 1.0),
            member_on(0.5, 1.0),
        ],
        holes: Vec::new(),
    }
}

fn placed_scene(obj: &Object, pose: &Transform) -> InferenceScene {
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut iids: SlotMap<InstanceId, ()> = SlotMap::with_key();
    let m = ids.insert(());
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.set_def_member(m, obj);
    s.add_placement(iids.insert(()), m, pose);
    s
}

/// B7 for an instanced member: the region lies on the placed member's own
/// imported face, so it must not hide that member's lowered corner.
#[test]
fn sketch_region_on_a_placed_imported_face_does_not_hide_its_own_corner() {
    use kernel::SketchId;
    let pose = tilted_pose();
    let pts = box_positions(8e-4);
    let obj = Object::from_polygons_import_for_test(&pts, &box_faces()).expect("import");
    let region = region_on_top(&pts, &pose);
    let corner = pose.apply_point(pts[6]);
    for local in [Point3::new(0.3, 0.3, 3.0), Point3::new(0.7, 0.7, 3.0)] {
        let eye = pose.apply_point(local);
        let plain = placed_scene(&obj, &pose);
        assert!(
            is(
                &resolve(&plain, &query(eye, corner, 0.002, None)),
                SnapKind::Endpoint,
                corner
            ),
            "control: placed corner visible without the region from {eye:?}"
        );
        let mut s = placed_scene(&obj, &pose);
        s.add_sketch_faces(SketchId::default(), std::slice::from_ref(&region));
        let r = resolve(&s, &query(eye, corner, 0.002, None));
        assert!(
            is(&r, SnapKind::Endpoint, corner),
            "region hid the placed member's own corner from {eye:?}: {:?}",
            r.map(|r| (r.kind, r.position))
        );
    }
}

/// A small native box whose first corner is `corner`, axis-aligned.
fn tiny_native_at(corner: Point3) -> Object {
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| corner + p.to_vec() * 0.004)
        .collect();
    Object::from_polygons(&pts, &box_faces()).expect("box")
}

/// Another object's point `behind` meters behind `region` (clear of the host
/// solid's footprint, so only the region can hide it) is visible without the
/// region and hidden with it.
fn assert_hides_native_point(
    s: &mut InferenceScene,
    ids: &mut SlotMap<ObjectId, ()>,
    region: &inference::SketchRegionFace,
    behind: f64,
    what: &str,
) {
    use kernel::SketchId;
    let n = region.plane.normal();
    // The region's centroid, brought onto its plane (the boundary of a
    // region on a warped imported face sits off the fitted plane).
    let c0 = centroid(&region.boundary);
    let c = c0 - n * region.plane.signed_distance(c0);
    // Its top corner lies `behind` the region's plane, along its normal.
    let corner = c - n * behind;
    let native = tiny_native_at(corner - Vec3::new(0.0, 0.0, 0.004));
    s.add_object(ids.insert(()), &native, &Transform::IDENTITY);
    let q = query(c + n * 3.0, corner, 0.002, None);
    let before = resolve(s, &q);
    assert!(
        is(&before, SnapKind::Endpoint, corner),
        "{what}: control, point visible without the region: {:?}",
        before.map(|r| (r.kind, r.position))
    );
    s.add_sketch_faces(SketchId::default(), std::slice::from_ref(region));
    let after = resolve(s, &q);
    assert!(
        !is(&after, SnapKind::Endpoint, corner),
        "{what}: another object's point {behind} m behind the region must stay hidden: {:?}",
        after.map(|r| (r.kind, r.position))
    );
}

fn region_clear_of_box(pts: &[Point3], pose: &Transform) -> inference::SketchRegionFace {
    let mut region = region_on_top(pts, pose);
    let shift = pose.apply_vector(Vec3::new(2.0, 0.0, 0.0));
    for v in &mut region.boundary {
        *v = *v + shift;
    }
    region
}

#[test]
fn another_objects_point_behind_a_region_on_an_imported_face_stays_hidden() {
    let pts = box_positions(8e-4);
    let obj = Object::from_polygons_import_for_test(&pts, &box_faces()).expect("import");
    let region = region_clear_of_box(&pts, &Transform::IDENTITY);
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_object(ids.insert(()), &obj, &Transform::IDENTITY);
    assert_hides_native_point(&mut s, &mut ids, &region, 0.0004, "world imported");
}

#[test]
fn another_objects_point_behind_a_region_on_a_placed_imported_face_stays_hidden() {
    let pose = tilted_pose();
    let pts = box_positions(8e-4);
    let obj = Object::from_polygons_import_for_test(&pts, &box_faces()).expect("import");
    let region = region_clear_of_box(&pts, &pose);
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut iids: SlotMap<InstanceId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    let m = ids.insert(());
    s.set_def_member(m, &obj);
    s.add_placement(iids.insert(()), m, &pose);
    assert_hides_native_point(&mut s, &mut ids, &region, 0.0004, "placed imported");
}

/// A region over a native face is unchanged: the native object's own corner
/// on the plane still snaps, and another object's point behind it is hidden.
#[test]
fn native_region_over_a_native_face_is_unchanged() {
    use kernel::SketchId;
    let pts = box_positions(0.0);
    let obj = Object::from_polygons(&pts, &box_faces()).expect("box");
    let mut region = region_on_top(&pts, &Transform::IDENTITY);
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_object(ids.insert(()), &obj, &Transform::IDENTITY);
    s.add_sketch_faces(SketchId::default(), std::slice::from_ref(&region));
    let corner = pts[6];
    let r = resolve(&s, &query(Point3::new(0.7, 0.7, 3.0), corner, 0.002, None));
    assert!(
        is(&r, SnapKind::Endpoint, corner),
        "native corner on the region plane stays visible: {:?}",
        r.map(|r| (r.kind, r.position))
    );
    let mut s = scene(&[&obj]);
    for v in &mut region.boundary {
        *v = *v + Vec3::new(2.0, 0.0, 0.0);
    }
    assert_hides_native_point(&mut s, &mut ids, &region, 0.03, "native");
}

// ---------------------------------------------------------------------------
// A world object registered deferred (as the app registers every world
// object) keeps the imported-face tolerance: its faces reach the scene as
// its own placement by no instance, not through the eager tables.
// ---------------------------------------------------------------------------

/// The occlusion, region and constraint-plane exemptions above, with the
/// object registered by `add_object_deferred` and resolved from its source.
#[test]
fn deferred_imported_world_object_keeps_its_face_tolerance() {
    use inference::SketchRegionFace;
    use kernel::{SketchId, SketchRegionId};
    let id = SlotMap::<ObjectId, ()>::with_key().insert(());
    let deferred = |obj: &Object| {
        let mut s = InferenceScene::new();
        s.set_axes_enabled(false);
        s.add_object_deferred(id, obj);
        s
    };
    let at = |s: &InferenceScene, obj: &Object, q: &SnapQuery| {
        s.resolve_from(q, &|i: ObjectId| (i == id).then_some(obj))
    };

    // Occlusion: the bent box's own visible corners and top midpoints stay
    // visible, as `lost_visible_points` counts them for eager registration.
    let bend = 8e-4;
    let pts = box_positions(bend);
    let bent = Object::from_polygons_import_for_test(&pts, &box_faces()).expect("import");
    let flat = Object::from_polygons(&box_positions(0.0), &box_faces()).expect("box");
    let (bs, fs) = (deferred(&bent), scene(&[&flat]));
    let flat_pts = box_positions(0.0);
    let mut targets: Vec<(SnapKind, Point3, Point3)> = (0..8)
        .map(|i| (SnapKind::Endpoint, pts[i], flat_pts[i]))
        .collect();
    let top = BOX_FACES[1];
    for k in 0..4 {
        let (a, b) = (top[k], top[(k + 1) % 4]);
        let mid = |p: &[Point3]| p[a] + (p[b] - p[a]) * 0.5;
        targets.push((SnapKind::Midpoint, mid(&pts), mid(&flat_pts)));
    }
    let (mut visible, mut lost) = (0, Vec::new());
    for &(x, y, z) in &EYES {
        let eye = Point3::new(x, y, z);
        for &(kind, p, flat_p) in &targets {
            if !is(
                &resolve(&fs, &query(eye, flat_p, 0.008, None)),
                kind,
                flat_p,
            ) {
                continue;
            }
            visible += 1;
            let r = at(&bs, &bent, &query(eye, p, 0.008, None));
            if !is(&r, kind, p) {
                lost.push((eye, kind, r.map(|r| (r.kind, r.position))));
            }
        }
    }
    assert!(visible > 0);
    assert!(lost.is_empty(), "lost {}/{visible}: {lost:#?}", lost.len());

    // A region on the warped top face does not hide the box's own corner.
    let top_ring: Vec<Point3> = top.iter().map(|&i| pts[i]).collect();
    let plane = Plane::from_polygon(&top_ring).expect("top plane");
    let n = plane.normal();
    let on_plane = |x: f64, y: f64| {
        let z = top_ring[0].z - (n.x * (x - top_ring[0].x) + n.y * (y - top_ring[0].y)) / n.z;
        Point3::new(x, y, z)
    };
    let region = SketchRegionFace {
        region: SketchRegionId::default(),
        plane,
        boundary: vec![
            on_plane(0.5, 0.5),
            on_plane(1.0, 0.5),
            on_plane(1.0, 1.0),
            on_plane(0.5, 1.0),
        ],
        holes: Vec::new(),
    };
    let corner = pts[6];
    for eye in [Point3::new(0.3, 0.3, 3.0), Point3::new(0.7, 0.7, 3.0)] {
        let mut s = deferred(&bent);
        s.add_sketch_faces(SketchId::default(), std::slice::from_ref(&region));
        let r = at(&s, &bent, &query(eye, corner, 0.002, None));
        assert!(
            is(&r, SnapKind::Endpoint, corner),
            "region hid the deferred object's own corner from {eye:?}: {:?}",
            r.map(|r| (r.kind, r.position))
        );
    }

    // Drawing on an f32 face keeps the face's own corners.
    let obj = f32_box();
    let s = deferred(&obj);
    let mut lost = 0;
    for (_, f) in obj.faces().iter() {
        let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
        let n = f.plane.normal();
        let eye = centroid(&ring) + n * 5.0;
        let plane = Plane::from_point_normal(ring[0], n).unwrap();
        for &corner in &ring[1..] {
            if !is(
                &at(&s, &obj, &query(eye, corner, 0.01, Some(plane))),
                SnapKind::Endpoint,
                corner,
            ) {
                lost += 1;
            }
        }
    }
    assert_eq!(
        lost, 0,
        "deferred f32 box lost {lost} own-corner snaps on its face planes"
    );
}

/// An imported eight-sided round post whose top is tilted up toward +y,
/// its walls claiming the cylinder about the z axis (radius 1). The rim's
/// quadrant at +y lies on the true circle, off every facet vertex (they sit
/// at pi/8 + k pi/4), so outside the object's boxes, and just under the
/// top's plane extended to it. Returns the object, the top plane and the
/// quadrant.
fn tilted_round_post() -> (Object, Plane, Point3) {
    use std::f64::consts::PI;
    let n = 8;
    let tilt = 0.01;
    let ring = |top: bool| -> Vec<Point3> {
        (0..n)
            .map(|i| {
                let a = PI / 8.0 + 2.0 * PI * (i as f64) / (n as f64);
                let (s, c) = trig::sin_cos(a);
                Point3::new(c, s, if top { 1.0 + tilt * s } else { 0.0 })
            })
            .collect()
    };
    let mut pts = ring(false);
    pts.extend(ring(true));
    let mut faces: Vec<Vec<usize>> = vec![(0..n).rev().collect(), (n..2 * n).collect()];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(vec![i, j, n + j, n + i]);
    }
    let mut obj = Object::from_polygons_import_for_test(&pts, &faces).expect("import");
    let walls: Vec<kernel::FaceId> = obj
        .faces()
        .iter()
        .filter(|(_, f)| f.plane.normal().z.abs() < 0.5)
        .map(|(id, _)| id)
        .collect();
    for w in walls {
        obj.set_face_surface_for_test(
            w,
            Some(kernel::SurfaceRef::Cylinder {
                axis_point: Point3::new(0.0, 0.0, 0.0),
                axis: Vec3::new(0.0, 0.0, 1.0),
                radius: 1.0,
            }),
        );
    }
    let top: Vec<Point3> = pts[n..].to_vec();
    let plane = Plane::from_polygon(&top).expect("top plane");
    let t_max = 1.0 + tilt * trig::sin_cos(PI / 2.0 - PI / 8.0).0;
    (obj, plane, Point3::new(0.0, 1.0, t_max))
}

/// A region drawn on the cap of a deferred imported round object (a circle
/// traced at the post's radius) does not hide the rim's quadrant, off every facet vertex and within the import
/// tolerance behind the region's plane, from a grazing eye: as with eager
/// registration.
#[test]
fn region_on_a_deferred_imported_cap_does_not_hide_its_off_vertex_quadrant() {
    use inference::SketchRegionFace;
    use kernel::{SketchId, SketchRegionId};
    let (obj, plane, quadrant) = tilted_round_post();
    let behind = plane.signed_distance(quadrant);
    assert!(
        behind < -tol::PLANE_DIST && behind > -tol::IMPORT_PLANE_DIST,
        "the quadrant sits just under the top's plane: {behind:e}"
    );
    let n = plane.normal();
    let on_plane = |x: f64, y: f64| {
        let p0 = Point3::new(0.0, 0.0, 1.0);
        let z = p0.z - (n.x * x + n.y * y) / n.z;
        Point3::new(x, y, z)
    };
    let region = SketchRegionFace {
        region: SketchRegionId::default(),
        plane: Plane::from_point_normal(on_plane(0.0, 0.0), n).unwrap(),
        // A circle traced on the cap at the post's own radius: its fine
        // facets reach past the post's eight.
        boundary: (0..64)
            .map(|i| {
                let (s, c) = trig::sin_cos(std::f64::consts::PI * (i as f64) / 32.0);
                on_plane(0.999 * c, 0.999 * s)
            })
            .collect(),
        holes: Vec::new(),
    };
    let id = SlotMap::<ObjectId, ()>::with_key().insert(());
    let eye = quadrant + Vec3::new(0.0, -6.0, 0.03);
    let q = query(eye, quadrant, 0.002, None);
    let mut eager = scene(&[&obj]);
    eager.add_sketch_faces(SketchId::default(), std::slice::from_ref(&region));
    assert!(
        is(&resolve(&eager, &q), SnapKind::Quadrant, quadrant),
        "control: eager registration keeps the quadrant"
    );
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_object_deferred(id, &obj);
    s.add_sketch_faces(SketchId::default(), std::slice::from_ref(&region));
    let r = s.resolve_from(&q, &|i: ObjectId| (i == id).then_some(&obj));
    assert!(
        is(&r, SnapKind::Quadrant, quadrant),
        "the region hid the deferred object's quadrant: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

// ---------------------------------------------------------------------------
// The specs above with every object registered deferred, as the app
// registers world objects, and resolved with the objects as the source.
// ---------------------------------------------------------------------------

/// Every object registered by `add_object_deferred`, ids in order.
fn deferred_scene(objs: &[&Object]) -> (InferenceScene, Vec<ObjectId>) {
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    let mut out = Vec::new();
    for o in objs {
        let id = ids.insert(());
        s.add_object_deferred(id, o);
        out.push(id);
    }
    (s, out)
}

/// Resolves a deferred scene with `objs` (in `ids` order) as the source.
fn resolve_deferred(
    s: &InferenceScene,
    objs: &[&Object],
    ids: &[ObjectId],
    q: &SnapQuery,
) -> Option<Snap> {
    s.resolve_from(q, &|id: ObjectId| {
        ids.iter().position(|&i| i == id).map(|k| objs[k])
    })
}

#[test]
fn deferred_drawing_on_a_tilted_imported_quad_snaps_to_its_own_corners() {
    let pos = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 2.0, 1.0),
        Point3::new(0.0, 2.0, 1.0 + 2e-7),
    ];
    let obj = Object::from_polygons_import_for_test(&pos, &[vec![0, 1, 2, 3]]).expect("import");
    let (s, ids) = deferred_scene(&[&obj]);
    let (_, f) = obj.faces().iter().next().expect("one face");
    let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
    let n = f.plane.normal();
    let plane = Plane::from_point_normal(ring[0], n).unwrap();
    let eye = centroid(&ring) + n * 6.0;
    let mut lost = Vec::new();
    for &corner in &ring {
        let free = resolve_deferred(&s, &[&obj], &ids, &query(eye, corner, 0.01, None));
        assert!(
            is(&free, SnapKind::Endpoint, corner),
            "control: unconstrained"
        );
        let held = resolve_deferred(&s, &[&obj], &ids, &query(eye, corner, 0.01, Some(plane)));
        if !is(&held, SnapKind::Endpoint, corner) {
            lost.push((plane.signed_distance(corner).abs(), held.map(|h| h.kind)));
        }
    }
    assert!(lost.is_empty(), "lost {lost:?}");
}

#[test]
fn deferred_drawing_on_an_f32_imported_face_snaps_to_its_own_edges_midpoints_and_interior() {
    let obj = f32_box();
    let (s, ids) = deferred_scene(&[&obj]);
    let r = |q: &SnapQuery| resolve_deferred(&s, &[&obj], &ids, q);
    let mut lost = Vec::new();
    for (_, f) in obj.faces().iter() {
        let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
        let n = f.plane.normal();
        let c = centroid(&ring);
        let eye = c + n * 5.0;
        let plane = Plane::from_point_normal(ring[0], n).unwrap();
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            for (t, kind) in [(0.23, SnapKind::OnEdge), (0.5, SnapKind::Midpoint)] {
                let at = a + (b - a) * t;
                let free = r(&query(eye, at, 0.01, None));
                assert!(
                    free.as_ref().is_some_and(|r| r.kind == kind),
                    "control: unconstrained {kind:?}"
                );
                let held = r(&query(eye, at, 0.01, Some(plane)));
                if !held.as_ref().is_some_and(|r| r.kind == kind) {
                    lost.push((kind, held.map(|h| h.kind)));
                }
            }
        }
        let at = c + (ring[1] - c) * 0.1;
        let held = r(&query(eye, at, 0.001, Some(plane)));
        if !held.as_ref().is_some_and(|r| r.kind == SnapKind::OnFace) {
            lost.push((SnapKind::OnFace, held.map(|h| h.kind)));
        }
    }
    assert!(lost.is_empty(), "lost {lost:?}");
}

#[test]
fn deferred_native_object_corners_off_the_constraint_plane_stay_filtered() {
    let obj = Object::from_polygons(&box_positions(0.0), &box_faces()).expect("box");
    let (s, ids) = deferred_scene(&[&obj]);
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0 + 1e-6), Vec3::new(0.0, 0.0, 1.0))
            .unwrap();
    let eye = Point3::new(0.5, 0.5, 6.0);
    let corner = Point3::new(1.0, 1.0, 1.0);
    let free = resolve_deferred(&s, &[&obj], &ids, &query(eye, corner, 0.01, None));
    assert!(
        is(&free, SnapKind::Endpoint, corner),
        "control: unconstrained"
    );
    let held = resolve_deferred(&s, &[&obj], &ids, &query(eye, corner, 0.01, Some(plane)));
    assert!(
        !held.as_ref().is_some_and(|r| r.kind == SnapKind::Endpoint),
        "a native corner 1e-6 m off the plane must stay filtered"
    );
}

#[test]
fn deferred_imported_face_does_not_hide_its_own_lowered_corner() {
    for bend in [1e-5, 1e-4] {
        let bent = Object::from_polygons_import_for_test(&box_positions(bend), &box_faces())
            .expect("import");
        let flat = Object::from_polygons(&box_positions(0.0), &box_faces()).expect("box");
        let (bs, ids) = deferred_scene(&[&bent]);
        let fs = scene(&[&flat]);
        let bent_pts = box_positions(bend);
        let flat_pts = box_positions(0.0);
        let mut targets: Vec<(SnapKind, Point3, Point3)> = (0..8)
            .map(|i| (SnapKind::Endpoint, bent_pts[i], flat_pts[i]))
            .collect();
        let top = BOX_FACES[1];
        for k in 0..4 {
            let (a, b) = (top[k], top[(k + 1) % 4]);
            let mid = |p: &[Point3]| p[a] + (p[b] - p[a]) * 0.5;
            targets.push((SnapKind::Midpoint, mid(&bent_pts), mid(&flat_pts)));
        }
        let (mut visible, mut lost) = (0, Vec::new());
        for &(x, y, z) in &EYES {
            let eye = Point3::new(x, y, z);
            for &(kind, at, flat_at) in &targets {
                if !is(
                    &resolve(&fs, &query(eye, flat_at, 0.008, None)),
                    kind,
                    flat_at,
                ) {
                    continue;
                }
                visible += 1;
                let r = resolve_deferred(&bs, &[&bent], &ids, &query(eye, at, 0.008, None));
                if !is(&r, kind, at) {
                    lost.push((eye, kind, r.map(|r| (r.kind, r.position))));
                }
            }
        }
        assert!(visible > 0);
        assert!(lost.is_empty(), "bend {bend:e}: lost {lost:#?}");
    }
}

#[test]
fn deferred_imported_box_back_corner_stays_hidden() {
    let obj =
        Object::from_polygons_import_for_test(&box_positions(1e-4), &box_faces()).expect("import");
    let (s, ids) = deferred_scene(&[&obj]);
    let eye = Point3::new(4.0, 5.0, 4.0);
    let back = Point3::new(0.0, 0.0, 0.0);
    let r = resolve_deferred(&s, &[&obj], &ids, &query(eye, back, 0.008, None));
    assert!(
        !is(&r, SnapKind::Endpoint, back),
        "the corner behind the box must stay hidden"
    );
}

#[test]
fn deferred_imported_edge_crossing_on_the_constraint_plane_is_kept() {
    let (obj, plane, n) = tilted_quad(2e-7);
    let a = Point3::new(1.0, 1.0, 0.5 + 1e-7);
    let b = Point3::new(1.0, 3.0, 1.5 + 1e-7);
    let c = Point3::new(3.0, 1.0, 0.5);
    let tri = Object::from_polygons_import_for_test(&[a, b, c], &[vec![0, 1, 2]]).expect("import");
    let objs = [&obj, &tri];
    let (s, ids) = deferred_scene(&objs);
    let at = Point3::new(1.0, 2.0, 1.0 + 1e-7);
    let eye = at + n * 6.0;
    let free = resolve_deferred(&s, &objs, &ids, &query(eye, at, 0.002, None));
    assert!(
        free.as_ref()
            .is_some_and(|r| r.kind == SnapKind::Intersection),
        "control: unconstrained crossing, got {:?}",
        free.map(|r| r.kind)
    );
    let held = resolve_deferred(&s, &objs, &ids, &query(eye, at, 0.002, Some(plane)));
    assert!(
        held.as_ref()
            .is_some_and(|r| r.kind == SnapKind::Intersection && r.position.approx_eq(at, 1e-6)),
        "the crossing must survive the constraint plane: got {:?}",
        held.map(|r| (r.kind, r.position))
    );
}

/// The thin board of `point_of_another_object_behind_a_thin_imported_board_
/// stays_hidden`, its 50 x 1 x 0.02 baked into the geometry (a deferred
/// world object stands at identity).
#[test]
fn deferred_point_of_another_object_behind_a_thin_imported_board_stays_hidden() {
    let board_pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(p.x * 50.0, p.y, p.z * 0.02))
        .collect();
    let board = Object::from_polygons_import_for_test(&board_pts, &box_faces()).expect("import");
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(10.0 + p.x * 0.1, 0.3 + p.y * 0.1, -0.13 + p.z * 0.1))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    let objs = [&board, &native];
    let (s, ids) = deferred_scene(&objs);
    let corner = pts[4];
    let eye = Point3::new(10.05, 0.35, 5.0);
    let r = resolve_deferred(&s, &objs, &ids, &query(eye, corner, 0.002, None));
    assert!(
        !is(&r, SnapKind::Endpoint, corner),
        "a point 0.03 m behind a 0.02 m board must stay hidden: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

#[test]
fn deferred_other_objects_corner_resting_on_a_warped_imported_floor_stays_visible() {
    let floor = Object::from_polygons_import_for_test(
        &[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0008),
            Point3::new(0.0, 4.0, 0.0),
        ],
        &[vec![0, 1, 2, 3]],
    )
    .expect("import");
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(1.5 + p.x * 0.5, 1.5 + p.y * 0.5, p.z * 0.5))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    let objs = [&floor, &native];
    let (s, ids) = deferred_scene(&objs);
    let corner = pts[2];
    let eye = Point3::new(5.0, 5.0, 3.0);
    let r = resolve_deferred(&s, &objs, &ids, &query(eye, corner, 0.002, None));
    assert!(
        is(&r, SnapKind::Endpoint, corner),
        "the corner standing on the floor must stay visible: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

#[test]
fn deferred_point_of_another_object_behind_an_unscaled_thin_plate_stays_hidden() {
    let plate_pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(p.x * 4.0, p.y * 4.0, p.z * 0.0004))
        .collect();
    let plate = Object::from_polygons_import_for_test(&plate_pts, &box_faces()).expect("import");
    let pts: Vec<Point3> = box_positions(0.0)
        .into_iter()
        .map(|p| Point3::new(1.9 + p.x * 0.1, 1.9 + p.y * 0.1, -0.1003 + p.z * 0.1))
        .collect();
    let native = Object::from_polygons(&pts, &box_faces()).expect("box");
    let objs = [&plate, &native];
    let (s, ids) = deferred_scene(&objs);
    let corner = pts[4];
    let eye = Point3::new(1.95, 1.95, 5.0);
    let r = resolve_deferred(&s, &objs, &ids, &query(eye, corner, 0.002, None));
    assert!(
        !is(&r, SnapKind::Endpoint, corner),
        "a point 0.3 mm behind a 0.4 mm plate must stay hidden: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

/// `shrunk_placement_does_not_floor_the_constraint_tolerance` through an
/// instance, the only way the app places geometry at a scaled pose.
#[test]
fn shrunk_instance_placement_does_not_floor_the_constraint_tolerance() {
    let board =
        Object::from_polygons_import_for_test(&box_positions(0.0), &box_faces()).expect("import");
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut iids: SlotMap<InstanceId, ()> = SlotMap::with_key();
    let m = ids.insert(());
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.set_def_member(m, &board);
    s.add_placement(
        iids.insert(()),
        m,
        &Transform::scale(Vec3::new(1.0, 1.0, 0.0004)),
    );
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let corner = Point3::new(1.0, 1.0, 0.0004);
    let eye = Point3::new(1.0, 1.0, 6.0);
    let held = s.resolve(&query(eye, corner, 0.002, Some(plane)));
    assert!(
        !is(&held, SnapKind::Endpoint, corner),
        "a corner 4e-4 m off the plane must be filtered; got {:?}",
        held.map(|r| (r.kind, r.position))
    );
}

/// A drawn region that hides many imported candidates in a row is tried
/// first for the next one, as a solid's face is, rather than after every
/// other region in the drawing.
#[test]
fn a_drawn_region_hiding_many_imported_candidates_is_tried_first() {
    const ELSEWHERE: usize = 200;
    let obj = f32_box();
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    for k in 0..8 {
        let step = 0.001 * f64::from(k);
        s.add_object(
            ids.insert(()),
            &obj,
            &Transform::translation(Vec3::new(step, step, 0.0)),
        );
    }
    let mut regions: SlotMap<SketchRegionId, ()> = SlotMap::with_key();
    let mut square = |x: f64, y: f64, z: f64, half: f64| {
        let boundary = vec![
            Point3::new(x - half, y - half, z),
            Point3::new(x + half, y - half, z),
            Point3::new(x + half, y + half, z),
            Point3::new(x - half, y + half, z),
        ];
        SketchRegionFace {
            region: regions.insert(()),
            plane: Plane::from_polygon(&boundary).expect("a square"),
            boundary,
            holes: Vec::new(),
        }
    };
    let mut faces: Vec<SketchRegionFace> = (0..ELSEWHERE)
        .map(|i| square(100.0 + i as f64 * 3.0, 100.0, 0.0, 1.0))
        .collect();
    // The cover, registered last, between the eye and every copy.
    let at = centroid(&[obj.vertices().values().next().expect("a corner").position]);
    faces.push(square(at.x, at.y, 20.0, 50.0));
    s.add_sketch_faces(SketchId::default(), &faces);

    let q = query(Point3::new(at.x, at.y, 40.0), at, 0.2, None);
    let before = s.occlusion_face_tests();
    let hit = s.resolve(&q).expect("the cover");
    let tests = s.occlusion_face_tests() - before;
    assert_eq!(hit.kind, SnapKind::OnFace);
    assert!((hit.position.z - 20.0).abs() < 1e-9);
    assert!(
        tests < 10 * ELSEWHERE as u64,
        "{tests} face tests for one hover"
    );
}
