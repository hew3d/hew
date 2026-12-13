//! Specs for `extended_blends()` on the blend report, the Remove effects and
//! the blend preview: the blends a command grows past an exact pick.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! meters.

use wasm_api::Scene;

const ROUND_2: &str = r#"{"kind":"round","radius":0.002,"segments":6}"#;

fn a_box(scene: &mut Scene) -> u64 {
    let sketch = scene.begin_ground_sketch().unwrap();
    let c = [(0.0, 0.0), (0.1, 0.0), (0.1, 0.06), (0.0, 0.06)];
    for i in 0..4 {
        let ((ax, ay), (bx, by)) = (c[i], c[(i + 1) % 4]);
        scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    scene.extrude_region(sketch, region, 0.04).unwrap()
}

fn back_top_edge(scene: &Scene) -> u64 {
    scene
        .pick_solid_edge(0.05, 0.06, 1.0, 0.0, 0.0, -1.0, 0.002)
        .unwrap()
        .expect("the back top edge is in range")
        .edge()
}

fn back_left_upright(scene: &Scene) -> u64 {
    let d = std::f64::consts::FRAC_1_SQRT_2;
    scene
        .pick_solid_edge(-1.0, 1.06, 0.02, d, -d, 0.0, 0.002)
        .unwrap()
        .expect("the back-left upright is in range")
        .edge()
}

fn top_face(scene: &Scene) -> u64 {
    scene
        .pick_face(0.05, 0.03, 1.0, 0.0, 0.0, -1.0)
        .expect("the top face is under the ray")
        .face()
}

/// A spec on one edge, picked exactly.
fn exact_spec(edge: u64, profile: &str, primary: Option<u64>) -> String {
    let primary = primary.map_or(String::new(), |f| format!(r#","primary":"{f}""#));
    format!(r#"{{"edges":["{edge}"],"profile":{profile},"pick":{{"exact":["{edge}"]}}{primary}}}"#)
}

/// A box with a chamfer on its back top edge, 1 mm on the top face and 2 mm
/// on the back wall, picked exactly. Returns the object and the chamfer.
fn chamfered(scene: &mut Scene) -> (u64, u32) {
    let o = a_box(scene);
    let spec = exact_spec(
        back_top_edge(scene),
        r#"{"kind":"chamfer","setback_a":0.001,"setback_b":0.002}"#,
        Some(top_face(scene)),
    );
    let report = scene.blend_edges(o, &spec).unwrap();
    assert_eq!(report.extended_blends(), Vec::<u32>::new());
    (o, report.blend_ids()[0])
}

/// Blends `spec` and returns the id of the new blend. The report also names
/// the blends solved again beside it, here the chamfer.
fn new_blend(scene: &mut Scene, o: u64, spec: &str, chamfer: u32) -> u32 {
    let ids = scene.blend_edges(o, spec).unwrap().blend_ids();
    let new: Vec<u32> = ids.iter().copied().filter(|&id| id != chamfer).collect();
    assert_eq!(new.len(), 1, "one new blend: {ids:?}");
    new[0]
}

#[test]
fn an_added_round_names_the_chamfer_it_extends_in_preview_and_report() {
    let mut scene = Scene::new();
    let (o, chamfer) = chamfered(&mut scene);
    let spec = exact_spec(back_left_upright(&scene), ROUND_2, None);
    let preview = scene.blend_preview(o, &spec).unwrap();
    assert!(!preview.clamped());
    assert_eq!(preview.extended_blends(), vec![chamfer]);
    let report = scene.blend_edges(o, &spec).unwrap();
    assert_eq!(report.extended_blends(), vec![chamfer]);
}

#[test]
fn a_resize_names_the_chamfer_it_extends_in_preview_and_report() {
    let mut scene = Scene::new();
    let (o, chamfer) = chamfered(&mut scene);
    let spec = exact_spec(
        back_left_upright(&scene),
        r#"{"kind":"round","radius":0.0005,"segments":6}"#,
        None,
    );
    let round = new_blend(&mut scene, o, &spec, chamfer);
    let preview = scene.resize_blend_preview(o, round, ROUND_2).unwrap();
    assert!(!preview.clamped());
    assert_eq!(preview.extended_blends(), vec![chamfer]);
    let report = scene.resize_blend(o, round, ROUND_2).unwrap();
    assert_eq!(report.extended_blends(), vec![chamfer]);
}

#[test]
fn a_removal_that_releases_lists_nothing() {
    let mut scene = Scene::new();
    let (o, chamfer) = chamfered(&mut scene);
    let spec = exact_spec(back_left_upright(&scene), ROUND_2, None);
    let round = new_blend(&mut scene, o, &spec, chamfer);
    let effects = scene.remove_blend(o, round).unwrap();
    assert_eq!(effects.extended_blends(), Vec::<u32>::new());
}
