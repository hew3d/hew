//! `Scene::push_pull_verdict` for a tunnel wall offset whose grown rim
//! meets a neighbor circle's rim vertex on vertex: blocked before the
//! click, with the code and sentence the click would refuse with.

use super::*;
use kernel::Point3;
use std::f64::consts::{PI, TAU};

const REASON: &str = "The walls this would create run into the object's other geometry. Try a different distance, or reshape the surrounding faces first.";

fn ring(cx: f64, cy: f64, r: f64, phase: f64) -> Vec<f64> {
    (0..24)
        .flat_map(|i| {
            let a = phase + TAU * f64::from(i) / 24.0;
            [cx + r * trig::cos(a), cy + r * trig::sin(a), 1.0]
        })
        .collect()
}

fn top_face_at(scene: &Scene, obj: u64, x: f64, y: f64) -> u64 {
    let o = scene.doc.object(object_id(obj)).unwrap();
    let p = Point3::new(x, y, 1.0);
    o.faces()
        .iter()
        .find(|(f, fc)| fc.plane.normal().z > 0.9 && o.face_contains_point(*f, p))
        .map(|(f, _)| f.data().as_ffi())
        .expect("a top face holds the point")
}

/// (center, radius) of two circles; the first is tunneled.
type Discs = [(f64, f64, f64); 2];

const PLACEMENTS: [Discs; 3] = [
    [(0.6, 1.0, 0.3), (1.4, 1.0, 0.3)],
    [(1.0, 0.6, 0.3), (1.0, 1.4, 0.3)],
    [(1.3, 1.0, 0.4), (0.6, 1.0, 0.2)],
];

/// The offset of the first disc's wall at which the rim vertices meet.
fn touch([a, b]: Discs) -> f64 {
    -(trig::hypot(b.0 - a.0, b.1 - a.1) - a.2 - b.2)
}

/// A 2 x 2 x 1 box with both circles on top, the first tunneled (both when
/// `both`), and the first tunnel's wall.
fn scene_with(discs: Discs, both: bool) -> (Scene, u64, u64) {
    let mut scene = Scene::new();
    let sketch = scene.begin_ground_sketch().unwrap();
    let mut region = None;
    for (ax, ay, bx, by) in [
        (0.0, 0.0, 2.0, 0.0),
        (2.0, 0.0, 2.0, 2.0),
        (2.0, 2.0, 0.0, 2.0),
        (0.0, 2.0, 0.0, 0.0),
    ] {
        let report = scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
        if let Some(&r) = report.inner.regions_created.first() {
            region = Some(r.data().as_ffi());
        }
    }
    let mut obj = scene.extrude_region(sketch, region.unwrap(), 1.0).unwrap();
    let [a, b] = discs;
    let phase = trig::atan2(b.1 - a.1, b.0 - a.0);
    let mut faces = Vec::new();
    for ((cx, cy, r), start) in [(a, phase), (b, phase + PI)] {
        // `b` starts opposite `a`, so each has a rim vertex facing the other.
        let seed = top_face_at(&scene, obj, 0.05, 1.95);
        faces.push(
            draft_loop_on_face(
                &mut scene,
                None,
                obj,
                seed,
                &ring(cx, cy, r, start),
                Some(([cx, cy, 1.0], r, 24)),
            )
            .unwrap(),
        );
    }
    obj = scene.push_pull(obj, faces[0], -1.0).unwrap().through[0];
    if both {
        let disc = top_face_at(&scene, obj, b.0, b.1);
        obj = scene.push_pull(obj, disc, -1.0).unwrap().through[0];
    }
    let wall = scene
        .doc
        .object(object_id(obj))
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| {
            matches!(f.surface, Some(kernel::SurfaceRef::Cylinder { axis_point, radius, .. })
                if (radius - a.2).abs() < 1e-9
                    && trig::hypot(axis_point.x - a.0, axis_point.y - a.1) < 1e-9)
        })
        .map(|(f, _)| f.data().as_ffi())
        .expect("the tunnel's wall");
    (scene, obj, wall)
}

fn assert_blocked_at_the_touch(both: bool) {
    let mut wrong = Vec::new();
    for discs in PLACEMENTS {
        let (scene, obj, wall) = scene_with(discs, both);
        let bytes = scene.save();
        let v = scene.push_pull_verdict(obj, wall, touch(discs)).unwrap();
        if !v.blocked()
            || v.code().as_deref() != Some("NonManifoldResult")
            || v.reason().as_deref() != Some(REASON)
        {
            wrong.push(format!(
                "{discs:?}: blocked={} code={:?} reason={:?}",
                v.blocked(),
                v.code(),
                v.reason()
            ));
        }
        assert_eq!(scene.save(), bytes, "the query changed the document");
    }
    assert!(wrong.is_empty(), "not blocked:\n{}", wrong.join("\n"));
}

#[test]
fn offset_to_the_rim_touch_verdict_is_blocked() {
    assert_blocked_at_the_touch(false);
}

#[test]
fn offset_to_the_touch_between_two_tunnels_verdict_is_blocked() {
    assert_blocked_at_the_touch(true);
}

#[test]
fn offset_short_of_and_past_the_touch_behaves_as_before() {
    for both in [false, true] {
        for discs in PLACEMENTS {
            let (mut scene, obj, wall) = scene_with(discs, both);
            let short = touch(discs) + 0.01;
            let v = scene.push_pull_verdict(obj, wall, short).unwrap();
            assert!(!v.blocked(), "{discs:?} both={both}: short is blocked");
            scene
                .push_pull(obj, wall, short)
                .unwrap_or_else(|e| panic!("{discs:?} both={both}: {}", e.0));

            let (mut scene, obj, wall) = scene_with(discs, both);
            let bytes = scene.save();
            let past = scene.push_pull(obj, wall, touch(discs) - 0.05);
            assert!(past.is_err(), "{discs:?} both={both}: past commits");
            assert_eq!(scene.save(), bytes, "{discs:?} both={both}: touched");
        }
    }
}
