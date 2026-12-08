//! `Scene::line_drawing` with a perspective camera frames the drawing by the
//! camera's lens: a vertex just past the near plane, which projects far off
//! the page, does not coarsen the tolerances for the detail in view.

use wasm_api::Scene;

fn block(scene: &mut Scene, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> u64 {
    let sketch = scene.begin_ground_sketch().unwrap();
    let c = [
        (x0, y0, x1, y0),
        (x1, y0, x1, y1),
        (x1, y1, x0, y1),
        (x0, y1, x0, y0),
    ];
    let mut region = None;
    for (ax, ay, bx, by) in c {
        let r = scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
        if let Some(&id) = r.regions_created().first() {
            region = Some(id);
        }
    }
    scene.extrude_region(sketch, region.unwrap(), h).unwrap()
}

fn sids(scene: &Scene, cam: &str) -> Vec<u64> {
    let d = scene
        .line_drawing(cam, "{}", vec![], vec![], vec![], vec![])
        .ok()
        .unwrap();
    d.sids()
}

#[test]
fn perspective_drawing_keeps_distant_detail_beside_a_near_vertex() {
    let mut alone = Scene::new();
    block(&mut alone, -0.1, 3.0, -0.08, 3.02, 0.02);
    let mut with = Scene::new();
    block(&mut with, -0.1, 3.0, -0.08, 3.02, 0.02);
    block(&mut with, 0.5, 0.01, 0.6, 3.0, 0.1);
    let cam = r#"{"eye":[0.0,0.0,0.05],"target":[0.0,3.0,0.05],"up":[0.0,0.0,1.0],"projection":"perspective","fov_deg":60.0}"#;
    let part_sids = sids(&alone, cam);
    assert!(!part_sids.is_empty());
    let part_sid = part_sids[0];
    let with_sids = sids(&with, cam);
    let kept = with_sids.iter().filter(|&&s| s == part_sid).count();
    assert_eq!(
        kept,
        part_sids.len(),
        "the part's lines vanished next to the rail (alone {}, with rail {kept})",
        part_sids.len()
    );
}
