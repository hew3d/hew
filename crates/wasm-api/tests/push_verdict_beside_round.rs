//! The Push/Pull preview verdict beside a rounded edge, over depths: blocked
//! exactly where the click refuses.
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
fn part() -> (Scene, u64, u64) {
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
    scene.push_pull(obj, a_face, -1.0).unwrap();
    let (obj, b_face) = face_at(&scene, 0.9, 0.5);
    (scene, obj, b_face)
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

/// The verdict at `distance` on the rounded part, and what the click did:
/// for B's face, or for the x = 1 side below the round.
fn verdict_and_click(side: bool, distance: f64) -> (Option<String>, Result<(), String>) {
    let (mut scene, obj, face) = part();
    round_side_edge(&mut scene, obj, face);
    let (obj, face) = if side {
        let hit = scene
            .pick_face(5.0, 0.5, 0.5, -1.0, 0.0, 0.0)
            .expect("the side");
        (hit.object(), hit.face())
    } else {
        face_at(&scene, 0.8, 0.5)
    };
    let verdict = scene.push_pull_verdict(obj, face, distance).unwrap();
    let blocked = verdict
        .blocked()
        .then(|| verdict.code().unwrap_or_default());
    let click = scene
        .push_pull(obj, face, distance)
        .map(|_| ())
        .map_err(|e| e.to_string());
    (blocked, click)
}

#[test]
fn beside_a_round_the_sliver_is_blocked_at_every_depth_the_click_refuses() {
    for d in [-0.01, -0.03, -0.1, -0.5, -0.9, -1.0, -1.2] {
        let (blocked, click) = verdict_and_click(false, d);
        assert!(click.is_err(), "d={d}: the click went through");
        let want = if d > -1.0 {
            "NonManifoldResult"
        } else {
            "TouchingHolesThrough"
        };
        assert_eq!(blocked.as_deref(), Some(want), "d={d}: {click:?}");
    }
}

#[test]
fn beside_a_round_a_push_that_commits_is_not_blocked() {
    for (side, d) in [(false, 0.1), (false, 0.5), (true, -0.1), (true, 0.1)] {
        let (blocked, click) = verdict_and_click(side, d);
        assert_eq!(click, Ok(()), "side={side} d={d}");
        assert_eq!(blocked, None, "side={side} d={d}");
    }
}
