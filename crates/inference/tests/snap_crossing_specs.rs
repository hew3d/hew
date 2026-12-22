//! Executable specs: where two snap lines cross, the crossing itself is
//! offered as an `Intersection` (DEVELOPMENT.md rule 3).
//!
//! The resolver already offers drawing axis × edge, soft axis × edge,
//! guide × edge and guide × guide. These specs pin the pairs that were
//! missing: the hard-locked line through the anchor × an edge (the locked
//! sibling of the unlocked soft-axis crossing, and of the locked crossing
//! that already works when the lock line happens to be a drawing axis),
//! and a guide × a drawing axis or soft axis.

use inference::{
    ApertureMode, Axis, InferenceScene, PickRay, Snap, SnapKind, SnapLock, SnapQuery, SnapWeights,
};
use kernel::{Guide, GuideId, GuideSpan, Point3, SketchEdgeId, SketchId, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A sketch holding one slanted segment on the line y = x + 3 + `dy`.
fn slanted_edge_scene(dy: f64) -> InferenceScene {
    let mut sc = InferenceScene::new();
    sc.add_sketch(
        SketchId::default(),
        &[(
            SketchEdgeId::default(),
            p(1.0, 4.0 + dy, 0.0),
            p(4.0, 7.0 + dy, 0.0),
        )],
    );
    sc
}

/// A parallel Top-view query straight down onto (x, y, 0).
fn top(x: f64, y: f64, anchor: Option<Point3>, lock: Option<SnapLock>) -> SnapQuery {
    SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay {
            origin: p(x, y, 10.0),
            direction: Vec3::new(0.0, 0.0, -1.0),
        },
        anchor,
        lock,
        aperture: 0.08,
        aperture_mode: ApertureMode::Cylinder,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

fn assert_crossing(s: &Snap, at: Point3, what: &str) {
    assert!(
        s.position.approx_eq(at, 1e-9),
        "{what}: must land on the crossing {at:?}, got {:?} ({:?})",
        s.position,
        s.kind
    );
    assert_eq!(s.kind, SnapKind::Intersection, "{what}: got {s:?}");
}

// ── Locked line × edge ────────────────────────────────────────────────

/// Control: unlocked, the soft X axis through the anchor crosses the
/// slanted edge at (2,5,0) and the cursor beside it snaps there.
#[test]
fn unlocked_soft_axis_crossing_an_edge_snaps_to_the_crossing() {
    let s = slanted_edge_scene(0.0)
        .resolve(&top(2.03, 5.03, Some(p(0.0, 5.0, 0.0)), None))
        .unwrap();
    assert_crossing(&s, p(2.0, 5.0, 0.0), "unlocked soft axis");
}

/// Control: when the locked line is itself a drawing axis, the locked
/// gesture gets the crossing through the drawing-axis × edge candidate.
#[test]
fn locked_line_on_a_drawing_axis_snaps_to_the_edge_crossing() {
    let s = slanted_edge_scene(-5.0)
        .resolve(&top(
            2.03,
            0.03,
            Some(Point3::ORIGIN),
            Some(SnapLock::Axis(Axis::X)),
        ))
        .unwrap();
    assert_crossing(&s, p(2.0, 0.0, 0.0), "lock line on the red axis");
}

/// A red-locked line from an anchor off the drawing axes, hovering the
/// slanted edge beside where the lock line crosses it, must end ON the
/// edge, at the crossing. Projecting the hovered edge point onto the lock
/// line instead lands 3 cm past the edge, labelled `OnEdge`.
#[test]
fn axis_locked_line_off_the_drawing_axes_snaps_to_the_edge_crossing() {
    let s = slanted_edge_scene(0.0)
        .resolve(&top(
            2.03,
            5.03,
            Some(p(0.0, 5.0, 0.0)),
            Some(SnapLock::Axis(Axis::X)),
        ))
        .unwrap();
    assert_crossing(&s, p(2.0, 5.0, 0.0), "axis lock through (0,5,0)");
}

/// The same gesture under a direction lock (held inference): the locked
/// line is not a drawing axis at all.
#[test]
fn direction_locked_line_snaps_to_the_edge_crossing() {
    let s = slanted_edge_scene(0.0)
        .resolve(&top(
            2.03,
            5.03,
            Some(p(0.0, 5.0, 0.0)),
            Some(SnapLock::Direction(Vec3::new(1.0, 0.0, 0.0))),
        ))
        .unwrap();
    assert_crossing(&s, p(2.0, 5.0, 0.0), "direction lock through (0,5,0)");
}

/// A direction lock is not an axis: hiding the drawing axes must not take
/// its crossing away.
#[test]
fn direction_locked_line_snaps_to_the_edge_crossing_with_axes_hidden() {
    let mut sc = slanted_edge_scene(0.0);
    sc.set_axes_enabled(false);
    let s = sc
        .resolve(&top(
            2.03,
            5.03,
            Some(p(0.0, 5.0, 0.0)),
            Some(SnapLock::Direction(Vec3::new(1.0, 0.0, 0.0))),
        ))
        .unwrap();
    assert_crossing(&s, p(2.0, 5.0, 0.0), "direction lock, axes hidden");
}

/// The locked line crossing a slanted construction guide: same cause, the
/// guide sibling of the edge case above.
#[test]
fn axis_locked_line_snaps_to_a_guide_crossing() {
    let mut sc = InferenceScene::new();
    sc.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(1.0, 4.0, 0.0),
            direction: Vec3::new(1.0, 1.0, 0.0).normalized().unwrap(),
            span: GuideSpan::INFINITE,
        },
    );
    let s = sc
        .resolve(&top(
            2.03,
            5.03,
            Some(p(0.0, 5.0, 0.0)),
            Some(SnapLock::Axis(Axis::X)),
        ))
        .unwrap();
    assert_crossing(&s, p(2.0, 5.0, 0.0), "axis lock × guide");
}

// ── Guide × axis ──────────────────────────────────────────────────────

fn vertical_guide_scene() -> InferenceScene {
    let mut sc = InferenceScene::new();
    sc.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(2.0, 3.0, 0.0),
            direction: Vec3::new(0.0, 1.0, 0.0),
            span: GuideSpan::INFINITE,
        },
    );
    sc
}

/// An infinite guide along +Y through x = 2 crosses the red drawing axis at
/// (2,0,0). Hovering beside the crossing, and dead on it, snaps there.
#[test]
fn guide_crossing_a_drawing_axis_snaps_to_the_crossing() {
    let sc = vertical_guide_scene();
    for (x, y) in [(2.01, 0.04), (2.0, 0.0)] {
        let s = sc.resolve(&top(x, y, None, None)).unwrap();
        assert_crossing(
            &s,
            p(2.0, 0.0, 0.0),
            &format!("guide × red axis, cursor ({x},{y})"),
        );
    }
}

/// The same guide crosses the soft X axis through an anchor at (0,5,0) at
/// (2,5,0).
#[test]
fn guide_crossing_a_soft_axis_snaps_to_the_crossing() {
    let s = vertical_guide_scene()
        .resolve(&top(2.01, 5.04, Some(p(0.0, 5.0, 0.0)), None))
        .unwrap();
    assert_crossing(&s, p(2.0, 5.0, 0.0), "guide × soft axis");
}

// ── No crossing at the anchor itself ──────────────────────────────────

/// A guide through the anchor crosses the soft axes through the anchor at the
/// anchor itself. That point is where the gesture started, not a crossing
/// worth offering: the cursor a few pixels along the guide keeps the guide.
#[test]
fn no_intersection_at_the_anchor() {
    let mut sc = InferenceScene::new();
    let d = Vec3::new(1.0, 1.0, 0.0).normalized().unwrap();
    sc.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(2.0, 3.0, 0.0),
            direction: d,
            span: GuideSpan::INFINITE,
        },
    );
    let anchor = p(5.0, 6.0, 0.0);
    let t = 0.03;
    let s = sc
        .resolve(&top(5.0 + d.x * t, 6.0 + d.y * t, Some(anchor), None))
        .expect("a snap");
    assert!(
        !(s.kind == SnapKind::Intersection && s.position.approx_eq(anchor, 1e-9)),
        "cursor along the guide snapped back to the anchor as {:?}",
        s.kind
    );
}
