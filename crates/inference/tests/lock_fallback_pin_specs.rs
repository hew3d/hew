//! Oracle specs (S37 review finding F4): pin the numbers of the end-on lock
//! fallback and of the guide-end dedupe, so a mutation of any of them goes
//! red. Every spec is green on the current code; the result file lists the
//! mutant each one kills.
//!
//! Perspective rows: eye at the origin, ray along +X, blue-free lock along Y
//! through an anchor `(x0, y0, 0)`. The lock line is perpendicular to the
//! ray, so the point of it nearest the ray is `(x0, 0, 0)` at depth `x0`
//! along the ray, and the anchor's distance from the eye is
//! `D = sqrt(x0^2 + y0^2)`. The guard keeps that point when `x0` is more
//! than `1e-3 * D` and answers the anchor otherwise.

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

fn bare() -> InferenceScene {
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s
}

fn locked(
    scene: &InferenceScene,
    origin: Point3,
    dir: Vec3,
    anchor: Point3,
    lock: SnapLock,
    mode: ApertureMode,
    aperture: f64,
) -> Snap {
    let mut q = query(origin, dir, mode, aperture);
    q.anchor = Some(anchor);
    q.lock = Some(lock);
    scene.resolve(&q).expect("an anchored lock always resolves")
}

/// Perspective resolve for the geometry described in the module doc.
fn perspective(x0: f64, y0: f64) -> Snap {
    locked(
        &bare(),
        Point3::ORIGIN,
        Vec3::new(1.0, 0.0, 0.0),
        p(x0, y0, 0.0),
        SnapLock::Axis(Axis::Y),
        ApertureMode::Cone,
        0.01,
    )
}

// ── Perspective depth fraction, both sides, and the value returned ───

/// Fallback points whose depth is above 1e-3 of the anchor distance are
/// kept, and the value returned is the nearest lock point `(x0, 0, 0)`.
/// Kills: fraction 0.5, fraction 1e-2 (the 5e-3 and 0.1 rows), and
/// "perspective always returns the anchor" (every row).
#[test]
fn perspective_fallback_above_the_depth_floor_is_the_nearest_lock_point() {
    for y0 in [10.0, 1000.0] {
        for k in [1.1e-3, 5e-3, 0.1, 0.4] {
            let x0 = k * y0;
            let s = perspective(x0, y0);
            assert!(
                s.position.approx_eq(p(x0, 0.0, 0.0), 1e-9),
                "depth {k} x anchor distance (anchor y {y0}): expected the nearest lock \
                 point ({x0}, 0, 0), got {:?}",
                s.position
            );
            assert_eq!(s.kind, SnapKind::OnAxis);
        }
    }
}

/// Fallback points whose depth is below 1e-3 of the anchor distance are
/// beside the eye: the answer is the anchor. Kills: fraction 1e-5 (the 1e-4
/// and 5e-4 rows) and fraction 0.
#[test]
fn perspective_fallback_below_the_depth_floor_is_the_anchor() {
    for y0 in [10.0, 1000.0] {
        for k in [9e-4, 5e-4, 1e-4] {
            let x0 = k * y0;
            let anchor = p(x0, y0, 0.0);
            let s = perspective(x0, y0);
            assert!(
                s.position.approx_eq(anchor, 1e-9),
                "depth {k} x anchor distance (anchor y {y0}): expected the anchor, got {:?}",
                s.position
            );
        }
    }
}

/// A fallback behind the eye is the anchor (control; green on every mutant
/// except one that drops the guard).
#[test]
fn perspective_fallback_behind_the_eye_is_the_anchor() {
    let anchor = p(-5.0, 10.0, 0.0);
    let s = perspective(-5.0, 10.0);
    assert!(s.position.approx_eq(anchor, 1e-9), "got {:?}", s.position);
}

/// The boundary itself: a fallback whose depth EQUALS the floor is the
/// anchor (`<=`). The four anchors below were found by scanning the doubles
/// around `x0 = 1e-3 * sqrt(x0^2 + y0^2)`; each is the last `x0` for which
/// the depth equals the floor in IEEE-754 double arithmetic (one ulp above
/// it the depth is over the floor and the fallback is kept). Kills `<`.
#[test]
fn perspective_fallback_exactly_at_the_depth_floor_is_the_anchor() {
    for (y0, bits) in [
        (1.0f64, 4562254511223214079u64),
        (2.0, 4566758110850584575),
        (10.0, 4576918232186393598),
        (0.5, 4557750911595843583),
    ] {
        let x0 = f64::from_bits(bits);
        let anchor = p(x0, y0, 0.0);
        let s = perspective(x0, y0);
        assert!(
            s.position.approx_eq(anchor, 1e-12),
            "y0 {y0}: depth == floor must answer the anchor, got {:?}",
            s.position
        );
        // One ulp deeper is over the floor: the nearest lock point.
        let x1 = f64::from_bits(bits + 2);
        let s1 = perspective(x1, y0);
        assert!(
            s1.position.approx_eq(p(x1, 0.0, 0.0), 1e-12),
            "y0 {y0}: just over the floor must keep the fallback, got {:?}",
            s1.position
        );
    }
}

// ── Parallel threshold edge ──────────────────────────────────────────

/// z of the point of the Z line through `anchor` nearest the ray, closed
/// form for two skew lines.
fn nearest_z(anchor: Point3, origin: Point3, dir: Vec3) -> f64 {
    let e = Vec3::new(0.0, 0.0, 1.0);
    let w = anchor - origin;
    let b = e.dot(dir);
    let t = (b * dir.dot(w) - e.dot(w)) / (1.0 - b * b);
    anchor.z + t
}

fn tilted(deg: f64) -> (Snap, Point3, Point3, Vec3) {
    let anchor = p(1.0, 1.0, 0.0);
    let th = deg.to_radians();
    let dir = Vec3::new(kernel::trig::sin(th), 0.0, -kernel::trig::cos(th));
    // 0.05 m off the anchor: outside the 0.02 m on-anchor ring, and near
    // enough that the nearest lock point stays inside the reach clamp.
    let origin = p(1.05, 1.0, 10.0);
    let s = locked(
        &bare(),
        origin,
        dir,
        anchor,
        SnapLock::Axis(Axis::Z),
        ApertureMode::Cylinder,
        0.08,
    );
    (s, anchor, origin, dir)
}

/// Just inside 0.1 degree (0.09, 0.099) the lock is end-on: the anchor.
/// Kills a threshold below 0.099 degrees (0.01, 0.05 and 0 mutants).
#[test]
fn parallel_threshold_just_inside_a_tenth_of_a_degree_is_end_on() {
    for deg in [0.09, 0.099] {
        let (s, anchor, _, _) = tilted(deg);
        assert!(
            s.position.approx_eq(anchor, 1e-9),
            "{deg} deg: expected the anchor, got {:?}",
            s.position
        );
    }
}

/// Just outside 0.1 degree (0.11, 0.2, 0.5, 0.99) the view is tilted: the
/// answer is the nearest lock point, computed independently. Kills a
/// threshold of 1 degree (every row) and 0.5 degrees (0.5 and 0.99 rows).
#[test]
fn parallel_threshold_just_outside_a_tenth_of_a_degree_is_not_end_on() {
    for deg in [0.11, 0.2, 0.5, 0.99] {
        let (s, anchor, origin, dir) = tilted(deg);
        let z = nearest_z(anchor, origin, dir);
        assert!(
            z.abs() > 1.0,
            "{deg} deg: oracle must leave the anchor, z={z}"
        );
        assert!(
            (s.position.x - 1.0).abs() < 1e-9 && (s.position.y - 1.0).abs() < 1e-9,
            "{deg} deg: must stay on the lock line, got {:?}",
            s.position
        );
        assert!(
            (s.position.z - z).abs() < 1e-6,
            "{deg} deg: expected the nearest lock point z={z}, got {:?}",
            s.position
        );
    }
}

/// The boundary of the parallel threshold: a ray whose |lock . dir| equals
/// cos(0.1 degree) exactly is end-on (`>=`). The direction is built with the
/// same expression as the crate's threshold, so the dot product equals it to
/// the last bit. Kills `>`.
#[test]
fn parallel_threshold_exactly_at_a_tenth_of_a_degree_is_end_on() {
    let th = 0.1f64 * std::f64::consts::PI / 180.0;
    let c = kernel::trig::cos(th);
    let dir = Vec3::new(kernel::trig::sin(th), 0.0, -c);
    let anchor = p(1.0, 1.0, 0.0);
    let s = locked(
        &bare(),
        p(1.05, 1.0, 10.0),
        dir,
        anchor,
        SnapLock::Axis(Axis::Z),
        ApertureMode::Cylinder,
        0.08,
    );
    assert!(
        s.position.approx_eq(anchor, 1e-9),
        "exactly 0.1 degree is end-on: the anchor, got {:?}",
        s.position
    );
}

// ── Guide-end dedupe radius and condition ────────────────────────────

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

/// A guide end 0.5 m from a model vertex is its own snap: the cursor over
/// it (a wide aperture puts the vertex in the candidate list too) gets the
/// guide end, an Endpoint without a source. Kills a dedupe radius of 1 m
/// (any radius above 0.5).
#[test]
fn guide_end_half_a_metre_from_a_vertex_still_snaps() {
    let mut s = bare();
    s.add_object(ObjectId::default(), &unit_cube(), &Transform::IDENTITY);
    // Segment along +X whose start is at (1.5, 1, 1): 0.5 m from the vertex
    // (1, 1, 1).
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(1.5, 1.0, 1.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span: GuideSpan {
                from: Some(0.0),
                to: Some(1.0),
            },
        },
    );
    let r = s
        .resolve(&query(
            p(1.5, 1.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            ApertureMode::Cylinder,
            0.8,
        ))
        .expect("a guide end under the cursor snaps");
    assert_eq!(r.kind, SnapKind::Endpoint);
    assert!(
        r.position.approx_eq(p(1.5, 1.0, 1.0), 1e-9),
        "expected the guide end (1.5, 1, 1), got {:?}",
        r.position
    );
    assert!(r.source.is_none(), "a guide end has no model source");
}

/// A guide end on a model vertex keeps the vertex (source kept): the other
/// side of the dedupe. Green on the tip; red if the dedupe is dropped (the
/// existing audit spec) and guards the radius from the other direction.
#[test]
fn guide_end_on_a_vertex_defers_to_the_vertex() {
    let mut s = bare();
    s.add_object(ObjectId::default(), &unit_cube(), &Transform::IDENTITY);
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(1.0, 1.0, 1.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span: GuideSpan {
                from: Some(-1.0),
                to: Some(0.0),
            },
        },
    );
    let eye = p(3.0, 2.5, 4.0);
    let r = s
        .resolve(&query(
            eye,
            p(1.0, 1.0, 1.0) - eye,
            ApertureMode::Cone,
            0.02,
        ))
        .expect("the vertex snaps");
    assert_eq!(r.kind, SnapKind::Endpoint);
    assert!(matches!(
        r.source.map(|x| x.element),
        Some(ElementRef::Vertex(_))
    ));
}

/// A guide end on the world origin (a sourceless Endpoint candidate, and on
/// another guide's end) still snaps, exactly once. Green on the tip; see the
/// result file on why dropping the `source.is_some()` condition cannot be
/// told apart by a resolve (equivalent mutant).
#[test]
fn guide_end_on_a_sourceless_endpoint_still_snaps() {
    let mut s = InferenceScene::new(); // axes on: the world origin is an Endpoint
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(0.0, 0.0, 0.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span: GuideSpan {
                from: Some(0.0),
                to: Some(1.0),
            },
        },
    );
    let r = s
        .resolve(&query(
            p(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            ApertureMode::Cylinder,
            0.08,
        ))
        .expect("the origin snaps");
    assert_eq!(r.kind, SnapKind::Endpoint);
    assert!(r.position.approx_eq(Point3::ORIGIN, 1e-9));
}
