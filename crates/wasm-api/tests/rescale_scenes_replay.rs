//! A recorded Resize Model replays to the same Scenes and section plane:
//! the call holds the factor alone, and the kernel scales the views from
//! it, on undo and redo too.

use wasm_api::Scene;

fn unit_box(scene: &mut Scene) {
    let sketch = scene
        .begin_sketch_on_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0)
        .unwrap();
    let c = [[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 2.0]];
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        scene
            .sketch_add_segment(sketch, a[0], a[1], 0.0, b[0], b[1], 0.0)
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    scene.extrude_region(sketch, region, 1.0).unwrap();
}

#[test]
fn a_recorded_resize_replays_to_the_same_scenes() {
    let camera = r#"{"projection":"perspective","fovDeg":35.0,"parallelHeight":2.9,
        "eye":[5.3,-4.7,3.1],"target":[0.13,0.7,-0.3],"up":[0.0,0.0,1.0]}"#;
    let mut scene = Scene::new();
    scene.start_recording();
    unit_box(&mut scene);
    scene
        .set_section_plane(1.3, 1.1, 0.7, 0.6, 0.0, 0.8, true)
        .unwrap();
    scene
        .add_scene(None, 0b11111, Some(camera.into()), None, None)
        .unwrap();
    let before = scene.scenes_json();
    scene.rescale_document(3.7).unwrap();
    let resized = scene.scenes_json();
    assert_ne!(resized, before);
    scene.scene_undo().unwrap();
    assert_eq!(scene.scenes_json(), before);
    scene.scene_redo().unwrap();
    assert_eq!(scene.scenes_json(), resized);
    scene.stop_recording();
    let golden = scene.state_hash();
    let recording = scene.take_recording();

    let mut replayed = Scene::new();
    assert_eq!(replayed.replay(&recording).unwrap(), golden);
    assert_eq!(replayed.scenes_json(), resized);
    assert_eq!(replayed.section_plane_json(), scene.section_plane_json());
    assert_eq!(replayed.save(), scene.save());
}
