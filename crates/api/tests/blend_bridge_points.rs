//! A bridge of the faceted plinth's rounded top rim ends where the ball
//! resting in the corner says: at its seam point on the wall seam, and at its
//! contact on each of the two walls.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::Point3;
use kernel::topo::Object;
use serde_json::json;

mod common;
use common::edge_reading::corner_ball;
use common::*;

/// How far off the solve a bridge's point may lie, in meters.
const TOLERANCE: f64 = 1e-6;
/// The height of the plinth's top, in meters.
const TOP: f64 = 0.0054;
/// How many wall seams of the top rim a bridge spans.
const BRIDGES: usize = 48;

/// The plinth before its top rim is rounded at `radius`, and after.
fn rim(radius: f64) -> (Object, Object) {
    let text = std::fs::read_to_string(corpus_dir().join("faceted-plinth-seam.json")).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let mut s = Session::build(&model, "faceted-plinth-seam");
    let id = s
        .object(s.labels["joined"]["result"].as_str().unwrap())
        .expect("the plinth on its plate");
    let before = s.doc.object(id).unwrap().clone();
    let entity = kernel::EntityRef::Object(id);
    let public = api::ids::public_id(&entity, s.doc.sid_of(&entity).expect("a stable id"));
    let params = json!({
        "edges": [{
            "object": public,
            "from": [-0.0189957, 0.0, TOP],
            "to": [-0.0188493, 0.0024816, TOP],
        }],
        "radius": radius,
    });
    match s.call("hew.solid.fillet", params) {
        Called::Ok(_) => {}
        Called::Refused(code, detail) => panic!("refused {code} {detail}"),
        Called::Broken(why) => panic!("{why}"),
    }
    let after = s.doc.object(id).expect("the rounded object").clone();
    (before, after)
}

/// Asserts that every bridge of the top rim rounded at `radius` (meters) has
/// its seam point and both contacts within [`TOLERANCE`] of the solve.
fn bridges_end_where_the_ball_says(radius: f64) {
    let (before, after) = rim(radius);
    let top = |p: Point3| (p.z - TOP).abs() < 1e-9;
    let top_plane = before
        .faces()
        .values()
        .map(|f| f.plane)
        .find(|p| {
            p.normal().z > 0.999 && p.signed_distance(Point3::new(0.0, 0.0, TOP)).abs() < 1e-9
        })
        .expect("the top face");
    let (mut bridges, mut off) = (0, Vec::new());
    for seam in before.edges().keys() {
        let (p, q) = before.edge_endpoints(seam).expect("a live edge");
        if top(p) == top(q) {
            continue;
        }
        let (t, foot) = if top(p) { (p, q) } else { (q, p) };
        let (f, g) = before.edge_faces_for_test(seam).expect("two faces");
        let walls = [before.faces()[f].plane, before.faces()[g].plane];
        let far = before
            .loop_positions(before.faces()[g].outer_loop)
            .map(|x| walls[0].signed_distance(x))
            .fold(0.0_f64, |m, d| if d.abs() > m.abs() { d } else { m });
        if far >= -1e-9 {
            continue;
        }
        let Some(ball) = corner_ball([walls[0], walls[1], top_plane], radius) else {
            continue;
        };
        // A bridge only where the fill is more than a flat seam's, and the
        // seam point lies on the seam.
        let u = foot - t;
        let k = (ball.seam_point - t).dot(u) / u.dot(u);
        if !(0.0..=1.0).contains(&k) || ball.fill < 1e-3 {
            continue;
        }
        bridges += 1;
        let at = format!("the seam from ({:.4}, {:.4}) mm", t.x * 1e3, t.y * 1e3);
        let (seam_vertex, seam_end) = after
            .vertices()
            .iter()
            .map(|(id, v)| (id, v.position))
            .min_by(|a, b| {
                (a.1 - ball.seam_point)
                    .length()
                    .total_cmp(&(b.1 - ball.seam_point).length())
            })
            .expect("a vertex");
        let d = (seam_end - ball.seam_point).length();
        if d > TOLERANCE {
            off.push(format!("{at}: seam point {d:.3e} m off"));
        }
        for (wall, contact) in walls.iter().zip(ball.contacts) {
            // The rail end joined to the seam point in this wall's plane.
            let nearest = after
                .edges()
                .keys()
                .filter_map(|e| {
                    let h = &after.half_edges()[after.edges()[e].half_edge];
                    let (a, b) = (h.origin, after.half_edges()[h.next].origin);
                    let other = match (a == seam_vertex, b == seam_vertex) {
                        (true, _) => b,
                        (_, true) => a,
                        _ => return None,
                    };
                    let x = after.vertices()[other].position;
                    (wall.signed_distance(x).abs() < 1e-8).then_some((x - contact).length())
                })
                .min_by(f64::total_cmp);
            match nearest {
                Some(d) if d <= TOLERANCE => {}
                Some(d) => off.push(format!("{at}: contact {d:.3e} m off")),
                None => off.push(format!("{at}: no rail to the contact")),
            }
        }
    }
    assert_eq!(bridges, BRIDGES, "bridged seams");
    assert!(off.is_empty(), "{off:#?}");
}

#[test]
fn the_bridges_of_the_rim_rounded_at_0_12mm_end_where_the_ball_says() {
    bridges_end_where_the_ball_says(0.00012);
}

#[test]
fn the_bridges_of_the_rim_rounded_at_0_17mm_end_where_the_ball_says() {
    bridges_end_where_the_ball_says(0.00017);
}

#[test]
fn the_bridges_of_the_rim_rounded_at_0_2mm_end_where_the_ball_says() {
    bridges_end_where_the_ball_says(0.0002);
}

#[test]
fn the_bridges_of_the_rim_rounded_at_0_5mm_end_where_the_ball_says() {
    bridges_end_where_the_ball_says(0.0005);
}

#[test]
fn the_bridges_of_the_rim_rounded_at_1mm_end_where_the_ball_says() {
    bridges_end_where_the_ball_says(0.001);
}
