//! Oracle specs added after the S37 audit of the end-on lock fallback and
//! the guide-end snaps (`docs/design/_local/post-152/review/S37/AUDIT.md`).
//! They pin behavior the first spec files leave open.
//!
//! * `end_on_threshold_*`: pin `LOCK_END_ON_PARALLEL_DEG` (0.1 degrees).
//!   Audit finding 3: widening it to 30 degrees kept the whole suite green.
//! * `perspective_near_parallel_*`: audit finding 4. A ray within about 1e-6
//!   rad of parallel to the lock hits the parallel branch of
//!   `closest_point_on_line_to_ray`, which returns the eye's projection onto
//!   the lock (eye height, depth ~0).
//! * `guide_end_*`: audit finding 6, the snap kind and the one-ended and
//!   guides-off cases.
//! * `guide_end_near_model_vertex_keeps_vertex_identity`: the audit's LOW
//!   finding 5. A guide end within 1 micrometre of a model vertex can win
//!   the tie and drop the vertex's provenance (`source` becomes `None`).

use inference::{
    ApertureMode, Axis, ElementRef, InferenceScene, PickRay, Snap, SnapKind, SnapLock, SnapQuery,
    SnapWeights,
};
use kernel::{Guide, GuideId, GuideSpan, Object, ObjectId, Point3, Transform, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn query(origin: Point3, direction: Vec3, mode: ApertureMode, aperture: f64) -> SnapQuery {
    SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay { origin, direction },
        anchor: None,
        lock: None,
        aperture,
        aperture_mode: mode,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

fn locked_z(origin: Point3, direction: Vec3, anchor: Point3, mode: ApertureMode) -> Snap {
    let mut q = query(origin, direction, mode, 0.01);
    q.anchor = Some(anchor);
    q.lock = Some(SnapLock::Axis(Axis::Z));
    InferenceScene::new()
        .resolve(&q)
        .expect("an anchored lock always resolves")
}

// ── 1. The end-on threshold ──────────────────────────────────────────

/// Parallel view whose direction is tilted `deg` degrees off the blue lock.
/// Anchor (1,1,0); the ray starts on the plane z=10, half a metre off.
fn tilted_parallel(deg: f64) -> (Snap, Point3, Point3, Vec3) {
    let anchor = p(1.0, 1.0, 0.0);
    let th = deg.to_radians();
    let dir = Vec3::new(kernel::trig::sin(th), 0.0, -kernel::trig::cos(th));
    let origin = p(1.5, 1.0, 10.0);
    (
        locked_z(origin, dir, anchor, ApertureMode::Cylinder),
        anchor,
        origin,
        dir,
    )
}

/// z of the point of the line `anchor + t*Z` nearest the ray, computed
/// independently of the crate (the closed form for two skew lines).
fn nearest_z(anchor: Point3, origin: Point3, dir: Vec3) -> f64 {
    // Lines: anchor + t*e (e = Z) and origin + s*dir. With w = anchor-origin,
    // b = e.dir, d = e.w, e2 = dir.w: t = (b*e2 - d) / (1 - b^2).
    let e = Vec3::new(0.0, 0.0, 1.0);
    let w = anchor - origin;
    let b = e.dot(dir);
    let t = (b * dir.dot(w) - e.dot(w)) / (1.0 - b * b);
    anchor.z + t
}

/// Inside the threshold (0.05 degrees) the lock is end-on: the anchor.
#[test]
fn end_on_threshold_inside_returns_the_anchor() {
    let (s, anchor, _, _) = tilted_parallel(0.05);
    assert!(
        s.position.approx_eq(anchor, 1e-9),
        "0.05 degrees off the view is end-on: the anchor, got {:?}",
        s.position
    );
}

/// A few degrees off the view is a tilted view, not an end-on one: the
/// answer is the lock line's point nearest the ray, not the anchor. Fails
/// if the threshold is widened to 30 degrees (checked in the S37 oracle
/// result file).
#[test]
fn end_on_threshold_outside_returns_nearest_point_on_lock() {
    for deg in [2.0, 30.0] {
        let (s, anchor, origin, dir) = tilted_parallel(deg);
        let z = nearest_z(anchor, origin, dir);
        assert!(
            z.abs() > 1.0,
            "{deg} deg: the oracle must differ from the anchor, z={z}"
        );
        assert!(
            (s.position.x - 1.0).abs() < 1e-9 && (s.position.y - 1.0).abs() < 1e-9,
            "{deg} deg: the result must stay on the lock line, got {:?}",
            s.position
        );
        assert!(
            (s.position.z - z).abs() < 1e-6,
            "{deg} deg: expected the nearest lock point z={z}, got {:?}",
            s.position
        );
    }
}

// ── 2. Perspective, ray within ~1e-6 rad of the lock ─────────────────

/// Eye (0,0,10), blue lock through (5,0,0), ray (a,0,-1) with |a| about
/// 1e-7..1e-6. The audit's probe returned z=10.0, the eye's own height,
/// with depth 5e-7 along the ray: a point beside the eye that the cursor is
/// not indicating. Bound chosen: the result is finite, on the lock line
/// (x=5, y=0), and is either the anchor or a point at least 1 m in front of
/// the eye along the ray. The 1 m floor is far above the probe's ~5e-7
/// depth and far below every legitimate answer (the anchor is 10 m deep,
/// the clamp-bound point 65.9 m).
#[test]
fn perspective_near_parallel_does_not_return_an_eye_height_point() {
    let eye = p(0.0, 0.0, 10.0);
    let anchor = p(5.0, 0.0, 0.0);
    let mut bad = Vec::new();
    for a in [1e-6, 1e-7, 1e-8, -1e-8, -1e-7, -1e-6] {
        let dir = Vec3::new(a, 0.0, -1.0).normalized().unwrap();
        let s = locked_z(eye, dir, anchor, ApertureMode::Cone);
        let q = s.position;
        let finite = q.x.is_finite() && q.y.is_finite() && q.z.is_finite();
        let on_lock = (q.x - 5.0).abs() < 1e-9 && q.y.abs() < 1e-9;
        let depth = (q - eye).dot(dir);
        let is_anchor = q.approx_eq(anchor, 1e-9);
        if !(finite && on_lock && (is_anchor || depth >= 1.0)) {
            bad.push((a, q.z, depth));
        }
    }
    assert!(
        bad.is_empty(),
        "near-parallel fallback gave a sub-metre-depth point, (a, z, depth): {bad:?}"
    );
}

// ── 3. Guide-end snaps ───────────────────────────────────────────────

fn segment_scene(from: Option<f64>, to: Option<f64>) -> InferenceScene {
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(2.0, 3.0, 0.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span: GuideSpan { from, to },
        },
    );
    s
}

fn down(x: f64, y: f64) -> SnapQuery {
    query(
        p(x, y, 10.0),
        Vec3::new(0.0, 0.0, -1.0),
        ApertureMode::Cylinder,
        0.08,
    )
}

/// Both ends of a finite guide snap as Endpoint, not OnGuide.
#[test]
fn guide_end_snap_kind_is_endpoint() {
    let s = segment_scene(Some(0.0), Some(1.0));
    for (x, end) in [(3.02, 3.0), (2.98, 3.0), (1.98, 2.0), (2.02, 2.0)] {
        let r = s.resolve(&down(x, 3.0)).expect("guide end snaps");
        assert!(r.position.approx_eq(p(end, 3.0, 0.0), 1e-9), "x={x}");
        assert_eq!(r.kind, SnapKind::Endpoint, "x={x}: kind {:?}", r.kind);
    }
}

/// A one-ended (ray) guide: the finite end is an Endpoint from either side,
/// the open end offers none, and mid-span is OnGuide.
#[test]
fn guide_end_one_ended_guide_snaps_only_its_finite_end() {
    let s = segment_scene(Some(0.0), None);
    for x in [1.98, 2.02] {
        let r = s.resolve(&down(x, 3.0)).expect("finite end snaps");
        assert!(r.position.approx_eq(p(2.0, 3.0, 0.0), 1e-9), "x={x}");
        assert_eq!(r.kind, SnapKind::Endpoint, "x={x}");
    }
    let mid = s.resolve(&down(2.15, 3.0)).expect("on the guide");
    assert_eq!(mid.kind, SnapKind::OnGuide, "mid-span is OnGuide");
    let far = s.resolve(&down(40.0, 3.0)).expect("on the guide");
    assert_eq!(far.kind, SnapKind::OnGuide, "no end snap far along a ray");
}

/// With guides off there is no guide-end snap at all.
#[test]
fn guide_end_absent_when_guides_are_off() {
    let mut s = segment_scene(Some(0.0), Some(1.0));
    s.set_guides_enabled(false);
    for x in [1.98, 2.02, 3.02, 2.5] {
        assert!(
            s.resolve(&down(x, 3.0)).is_none(),
            "x={x}: guides off, nothing to snap"
        );
    }
}

// ── 4. LOW finding 5: guide end next to a model vertex ───────────────

fn unit_cube() -> Object {
    Object::from_polygons(
        &[
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
        ],
        &[
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
    )
    .unwrap()
}

/// AUDIT LOW finding 5: a guide end less
/// than a micrometre from the cube's (1,1,1) vertex must still snap as that
/// vertex, with its `SnapSource`. The audit saw the guide end win with
/// `source: None` for offsets of +1e-12, +1e-10 and +1e-7.
#[test]
fn guide_end_near_model_vertex_keeps_vertex_identity() {
    let eye = p(3.0, 2.5, 4.0);
    let dir = p(1.0, 1.0, 1.0) - eye;
    let mut lost = Vec::new();
    for off in [0.0, 1e-12, 1e-10, 1e-7, -1e-12, -1e-10, -1e-7] {
        let mut s = InferenceScene::new();
        s.set_axes_enabled(false);
        s.add_object(ObjectId::default(), &unit_cube(), &Transform::IDENTITY);
        // Segment along x on the top back edge line, ending at the vertex
        // offset along x by `off`.
        s.add_guide(
            GuideId::default(),
            &Guide::Line {
                origin: p(1.0 + off, 1.0, 1.0),
                direction: Vec3::new(1.0, 0.0, 0.0),
                span: GuideSpan {
                    from: Some(-1.0),
                    to: Some(0.0),
                },
            },
        );
        let r = s
            .resolve(&query(eye, dir, ApertureMode::Cone, 0.02))
            .expect("the vertex or guide end snaps");
        let keeps = r.kind == SnapKind::Endpoint
            && matches!(r.source.map(|x| x.element), Some(ElementRef::Vertex(_)));
        if !keeps {
            lost.push((off, r.kind, r.source.is_some()));
        }
    }
    assert!(
        lost.is_empty(),
        "vertex identity lost, (offset, kind, has source): {lost:?}"
    );
}
