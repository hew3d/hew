//! `PushPullVerdictJs::same_from` (the reach bound the Push/Pull tool's memo
//! relies on): how far a push or pull of a face must go to leave nothing of
//! the object beyond its end, unsigned, in the object's own units. `NaN`
//! for an unknown object or face. A wrong value is silent in the app (a
//! missed red cue, or a lost memo), so these specs pin the numbers.

use wasm_api::Scene;

/// A `w` x 1 box (ground rectangle extruded by `h`), its handle, and the
/// top and bottom face handles found by picking.
fn plate(w: f64, h: f64) -> (Scene, u64, u64, u64) {
    let mut scene = Scene::new();
    let sketch = scene.begin_ground_sketch().unwrap();
    let corners = [
        (0.0, 0.0, w, 0.0),
        (w, 0.0, w, 1.0),
        (w, 1.0, 0.0, 1.0),
        (0.0, 1.0, 0.0, 0.0),
    ];
    for (ax, ay, bx, by) in corners {
        scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    let obj = scene.extrude_region(sketch, region, h).unwrap();
    let top = scene
        .pick_face(w / 2.0, 0.5, h + 5.0, 0.0, 0.0, -1.0)
        .expect("the top face");
    assert_eq!(top.object(), obj);
    let top = top.face();
    let bottom = scene
        .pick_face(w / 2.0, 0.5, -5.0, 0.0, 0.0, 1.0)
        .map(|p| p.face())
        .unwrap_or_else(|| {
            // A face looking down: the one that is not the top and is the
            // ground's face, found through its normal.
            panic!("the bottom face is not pickable from below")
        });
    assert_ne!(top, bottom);
    (scene, obj, top, bottom)
}

fn same_from(scene: &Scene, obj: u64, face: u64, d: f64) -> f64 {
    scene.push_pull_verdict(obj, face, d).unwrap().same_from()
}

#[test]
fn a_push_reaches_the_whole_thickness_from_either_face() {
    for h in [0.4, 1.0, 2.5] {
        let (scene, obj, top, bottom) = plate(2.0, h);
        for d in [-0.05, -h, -h - 1.0, -100.0] {
            for face in [top, bottom] {
                let r = same_from(&scene, obj, face, d);
                assert!((r - h).abs() < 1e-9, "h={h} d={d}: reach {r}");
            }
        }
    }
}

#[test]
fn a_pull_has_no_reach_and_it_is_not_the_push_reach() {
    let (scene, obj, top, bottom) = plate(2.0, 1.0);
    for d in [0.05, 1.0, 100.0] {
        for face in [top, bottom] {
            let r = same_from(&scene, obj, face, d);
            assert!(r.abs() < 1e-9, "d={d}: reach {r}");
        }
    }
}

#[test]
fn the_reach_is_finite_unsigned_and_the_same_at_every_depth_of_one_sign() {
    let (scene, obj, top, _) = plate(3.0, 0.7);
    let r = same_from(&scene, obj, top, -0.3);
    assert!(r.is_finite() && r > 0.0);
    for d in [-0.01, -0.7, -5.0, -1000.0] {
        assert_eq!(same_from(&scene, obj, top, d), r, "d={d}");
    }
}

#[test]
fn an_unknown_object_or_face_has_no_reach() {
    let (scene, obj, top, _) = plate(2.0, 1.0);
    assert!(same_from(&scene, obj ^ 0xffff_0000_0000, top, -1.0).is_nan());
    assert!(same_from(&scene, obj, top ^ 0xffff_0000_0000, -1.0).is_nan());
}
