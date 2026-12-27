//! The Push/Pull preview verdict for a face that borders a rounded edge.
// Test geometry only: nothing here feeds the kernel's deterministic math.
#![allow(clippy::disallowed_methods)]

use wasm_api::Scene;

fn face_at(scene: &Scene, x: f64, y: f64) -> (u64, u64) {
    let hit = scene
        .pick_face(x, y, 5.0, 0.0, 0.0, -1.0)
        .expect("a face under the point");
    (hit.object(), hit.face())
}

fn draw_on_top(scene: &mut Scene, x: f64, y: f64, path: &[(f64, f64)], closed: bool) {
    let (obj, face) = face_at(scene, x, y);
    let d = scene.draft_begin_face(obj, face, "Draw").unwrap();
    let segments = if closed { path.len() } else { path.len() - 1 };
    for i in 0..segments {
        let (a, b) = (path[i], path[(i + 1) % path.len()]);
        scene
            .draft_add_segment(d, a.0, a.1, 1.0, b.0, b.1, 1.0)
            .unwrap();
    }
    scene.draft_end(d).unwrap();
}

/// The overlap-sliver part: a unit cube, a circle A tunneled through its
/// top, and a second outline B that touches A, running out to the x = 1
/// side. Returns the scene, the holed object and B's face.
fn sliver_part() -> (Scene, u64, u64) {
    let mut scene = Scene::new();
    let sketch = scene.begin_ground_sketch().unwrap();
    let mut region = None;
    for (ax, ay, bx, by) in [
        (0.0, 0.0, 1.0, 0.0),
        (1.0, 0.0, 1.0, 1.0),
        (1.0, 1.0, 0.0, 1.0),
        (0.0, 1.0, 0.0, 0.0),
    ] {
        let r = scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
        if let Some(&id) = r.regions_created().first() {
            region = Some(id);
        }
    }
    scene.extrude_region(sketch, region.unwrap(), 1.0).unwrap();

    let (r, n) = (0.15, 24usize);
    let step = std::f64::consts::TAU / n as f64;
    let a: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let t = step * k as f64;
            (0.3 + r * t.cos(), 1.0 - (0.5 + r * t.sin()))
        })
        .collect();
    let m = ((a[0].0 + a[1].0) / 2.0, (a[0].1 + a[1].1) / 2.0);
    let d = (m.0 - 0.3, m.1 - 0.5);
    let len = d.0.hypot(d.1);
    let (cx, cy) = (m.0 + r * d.0 / len, m.1 + r * d.1 / len);
    let phase = (m.1 - cy).atan2(m.0 - cx);
    // B's left half, walked in ring order about its vertex 0, which is
    // moved onto A's edge at `m` (the overlap that leaves the sliver).
    let half = n as i32 / 2;
    let mut left: Vec<(f64, f64)> = (-half..half)
        .filter_map(|k| {
            if k == 0 {
                return Some(m);
            }
            let t = phase + step * f64::from(k);
            let p = (cx + r * t.cos(), 1.0 - (cy + r * t.sin()));
            (p.0 <= cx).then_some(p)
        })
        .collect();
    if left[0].1 > left[left.len() - 1].1 {
        left.reverse();
    }
    let mut b = vec![(1.0, 0.0)];
    b.extend(left);
    b.push((1.0, 1.0));

    draw_on_top(&mut scene, 0.95, 0.95, &a, true);
    draw_on_top(&mut scene, 0.05, 0.05, &b, false);
    let (obj, a_face) = face_at(&scene, 0.3, 0.5);
    let holed = scene.push_pull(obj, a_face, -1.0).unwrap().result_objects()[0];
    let (obj, b_face) = face_at(&scene, 0.9, 0.5);
    assert_eq!(obj, holed);
    (scene, holed, b_face)
}

/// Rounds the top edge of the x = 1 side, which B's face borders.
fn round_side_edge(scene: &mut Scene, obj: u64, face: u64) {
    let edge = scene
        .face_loop_edges(obj, face, 1.0, 0.5, 1.0)
        .unwrap()
        .edges()[0];
    let p = scene.edge_endpoints(obj, edge).expect("an edge");
    for end in p.chunks(3) {
        assert!((end[0] - 1.0).abs() < 1e-9 && (end[2] - 1.0).abs() < 1e-9);
    }
    let spec = format!(
        r#"{{"edges":["{edge}"],"profile":{{"kind":"round","radius":0.05,"segments":4}}}}"#
    );
    scene.blend_edges(obj, &spec).unwrap();
}

/// Finding D-04: a push the click refuses must be shown blocked before the
/// click, also when the pushed face borders a rounded edge.
#[test]
fn a_push_beside_a_round_that_the_click_refuses_is_blocked_in_the_preview() {
    let d = -0.5;
    // The control: without the round the preview blocks this depth.
    let (scene, obj, face) = sliver_part();
    assert!(scene.push_pull_verdict(obj, face, d).unwrap().blocked());

    let (mut scene, obj, _) = sliver_part();
    let (_, face) = face_at(&scene, 0.9, 0.5);
    round_side_edge(&mut scene, obj, face);
    let (now, face) = face_at(&scene, 0.8, 0.5);
    assert_eq!(now, obj);
    let blocked = scene.push_pull_verdict(obj, face, d).unwrap().blocked();
    if let Err(e) = scene.push_pull(obj, face, d) {
        assert!(blocked, "not blocked in the preview, then refused: {e}");
    }
}

/// A unit cube hollowed 0.7 deep from below by a pocket with one corner
/// jutting into it: a wedge of the solid, 120 degrees wide, whose edge
/// stands at (0.5, 0.5). On the top a narrower wedge is drawn with its tip
/// over that edge, running out to the x = 1 side. Pushed in deeper than 0.3
/// it leaves a flake of the lower wedge on either side, the two touching
/// only along the edge. Returns the scene, the solid and the drawn wedge.
fn wedge_over_pocket() -> (Scene, u64, u64) {
    let mut scene = Scene::new();
    let sketch = scene.begin_ground_sketch().unwrap();
    let mut region = None;
    for (ax, ay, bx, by) in [
        (0.0, 0.0, 1.0, 0.0),
        (1.0, 0.0, 1.0, 1.0),
        (1.0, 1.0, 0.0, 1.0),
        (0.0, 1.0, 0.0, 0.0),
    ] {
        let r = scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
        if let Some(&id) = r.regions_created().first() {
            region = Some(id);
        }
    }
    scene.extrude_region(sketch, region.unwrap(), 1.0).unwrap();

    let below = |scene: &Scene, x: f64, y: f64| {
        let hit = scene.pick_face(x, y, -5.0, 0.0, 0.0, 1.0).unwrap();
        (hit.object(), hit.face())
    };
    let rise = 0.1 * 3f64.sqrt();
    let pocket = [
        (0.5, 0.5),
        (0.6, 0.5 + rise),
        (0.1, 0.8),
        (0.1, 0.2),
        (0.6, 0.5 - rise),
    ];
    let (obj, face) = below(&scene, 0.95, 0.95);
    let d = scene.draft_begin_face(obj, face, "Draw").unwrap();
    for i in 0..pocket.len() {
        let (a, b) = (pocket[i], pocket[(i + 1) % pocket.len()]);
        scene
            .draft_add_segment(d, a.0, a.1, 0.0, b.0, b.1, 0.0)
            .unwrap();
    }
    scene.draft_end(d).unwrap();
    let (obj, face) = below(&scene, 0.3, 0.5);
    scene.push_pull(obj, face, -0.7).unwrap();

    let half = 0.5 / 3f64.sqrt();
    let wedge = [(1.0, 0.5 - half), (0.5, 0.5), (1.0, 0.5 + half)];
    draw_on_top(&mut scene, 0.95, 0.95, &wedge, false);
    let (obj, face) = face_at(&scene, 0.9, 0.5);
    (scene, obj, face)
}

/// Chamfers the standing edge at (0.5, 0.5), which the drawn wedge's push
/// only reaches 0.3 down.
fn chamfer_wedge_edge(scene: &mut Scene, obj: u64) {
    let mut standing = None;
    for y in [0.52, 0.48] {
        // A wall beside the edge, seen from inside the pocket.
        let hit = scene.pick_face(0.3, y, 0.35, 1.0, 0.0, 0.0).unwrap();
        for e in scene
            .face_loop_edges(obj, hit.face(), 0.5, 0.5, 0.35)
            .unwrap()
            .edges()
        {
            let p = scene.edge_endpoints(obj, e).unwrap();
            if p.chunks(3)
                .all(|q| (q[0] - 0.5).abs() < 1e-9 && (q[1] - 0.5).abs() < 1e-9)
            {
                standing = Some(e);
            }
        }
    }
    let edge = standing.expect("the standing edge");
    let spec = format!(
        r#"{{"edges":["{edge}"],"profile":{{"kind":"chamfer","setback_a":0.03,"setback_b":0.03}}}}"#
    );
    scene.blend_edges(obj, &spec).unwrap();
}

/// Finding D-04, the rest of it: the chamfer touches nothing of the pushed
/// face and comes into the push's way only 0.3 down. Every depth the click
/// refuses must be blocked in the preview, and no other.
#[test]
fn a_push_that_meets_a_chamfer_only_deeper_in_is_blocked_where_the_click_refuses() {
    // The last goes out through the bottom.
    let depths = [-0.1, -0.29, -0.31, -0.4, -0.5, -0.65, -1.0];
    let (mut scene, obj, _) = wedge_over_pocket();
    chamfer_wedge_edge(&mut scene, obj);
    let (_, face) = face_at(&scene, 0.9, 0.5);
    let blocked: Vec<bool> = depths
        .iter()
        .map(|&d| scene.push_pull_verdict(obj, face, d).unwrap().blocked())
        .collect();
    let refused: Vec<bool> = depths
        .iter()
        .map(|&d| {
            let (mut scene, obj, _) = wedge_over_pocket();
            chamfer_wedge_edge(&mut scene, obj);
            let (_, face) = face_at(&scene, 0.9, 0.5);
            scene.push_pull(obj, face, d).is_err()
        })
        .collect();
    assert_eq!(refused, [false, false, true, true, true, true, true]);
    assert_eq!(blocked, refused, "at {depths:?}");
}
