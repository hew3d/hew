//! Specs for the secondary provenance of a promoted detached sketch edge:
//! when the post-pass in `InferenceScene::resolve` moves a detached sketch
//! candidate ahead of an Object-edge candidate at an exact tie, the winning
//! `Snap` carries that Object edge in `yielded_object_edge`
//! (`Option<SnapSource>`), and only then. Draw tools read it to still find
//! the face a point on a box edge belongs to; picks keep reading the
//! primary provenance (the twin).
//!
//! These fail to compile until `Snap::yielded_object_edge` exists. The pins
//! for the audited tie rule are in `twin_tie_pins.rs`.

#[path = "twin_tie_pins.rs"]
#[allow(dead_code)]
mod pins;

use inference::{ElementRef, SnapKind};
use kernel::Point3;
use pins::*;

fn top_front() -> (Point3, Point3) {
    (Point3::new(0.0, 0.0, 1.0), Point3::new(1.0, 0.0, 1.0))
}

#[test]
fn the_promoted_candidate_carries_the_object_edge_it_yielded_to() {
    let (a, b) = top_front();
    let scene = scene_with_twins(&[(1, a, b)]);
    let snap = ray_on_top_front_edge(&scene);
    assert_eq!(snap.sketch_source.map(|s| s.0), Some(sid(1)), "{snap:?}");
    let yielded = snap
        .yielded_object_edge
        .unwrap_or_else(|| panic!("the promoted snap must carry the Object edge: {snap:?}"));
    assert!(
        matches!(yielded.element, ElementRef::Edge(_)),
        "{yielded:?}"
    );
    assert_eq!(yielded.object, kernel::ObjectId::default());
}

#[test]
fn an_untied_sketch_edge_snap_carries_nothing() {
    // A detached edge on the ground well away from the cube: no Object edge
    // to yield to.
    let scene = scene_with_twins(&[(1, Point3::new(3.0, 3.0, 0.0), Point3::new(5.0, 3.0, 0.0))]);
    let snap = snap_toward(
        &scene,
        Point3::new(4.0, -1.0, 5.0),
        Point3::new(4.0, 3.0, 0.0),
    );
    assert_eq!(snap.sketch_source.map(|s| s.0), Some(sid(1)), "{snap:?}");
    assert!(snap.yielded_object_edge.is_none(), "{snap:?}");
    // And a plain Object-edge snap (no twin there) carries nothing either.
    let plain = snap_toward(
        &scene,
        Point3::new(0.3, -4.0, 5.0),
        Point3::new(0.3, 0.0, 1.0),
    );
    assert!(plain.sketch_source.is_none(), "{plain:?}");
    assert!(plain.yielded_object_edge.is_none(), "{plain:?}");
}

#[test]
fn two_twins_on_one_edge_give_a_stable_winner_that_carries_the_object_edge() {
    let (a, b) = top_front();
    let scene = scene_with_twins(&[(1, a, b), (2, a, b)]);
    let first = ray_on_top_front_edge(&scene);
    let winner = first.sketch_source.map(|s| s.0);
    assert!(
        winner == Some(sid(1)) || winner == Some(sid(2)),
        "{first:?}"
    );
    let yielded = first.yielded_object_edge.unwrap_or_else(|| {
        panic!("the winner must carry the Object edge, not the other twin: {first:?}")
    });
    assert!(
        matches!(yielded.element, ElementRef::Edge(_)),
        "{yielded:?}"
    );
    for _ in 0..5 {
        let again = ray_on_top_front_edge(&scene);
        assert_eq!(again.sketch_source.map(|s| s.0), winner, "winner is stable");
        assert_eq!(again.kind, SnapKind::OnEdge);
        assert_eq!(again.yielded_object_edge, first.yielded_object_edge);
    }
}
