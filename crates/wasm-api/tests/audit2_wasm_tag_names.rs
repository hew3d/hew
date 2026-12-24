//! Tags whose names hold the character the boundary joins paths with. A
//! SketchUp layer such as "Doors/Windows" arrives as ONE tag segment.

use wasm_api::Scene;

fn cube(scene: &mut Scene) -> u64 {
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
    scene.extrude_region(sketch, region.unwrap(), 1.0).unwrap()
}

/// Finding D-01: a tag named with a "/" must be the tag that Rename, Delete
/// and Show act on, addressed by the path the boundary itself reports.
#[test]
#[ignore = "finding D-01: held, see the audit findings"]
fn a_tag_with_a_slash_in_its_name_can_be_renamed_deleted_and_shown() {
    let mut failures = Vec::new();
    let tagged = || {
        let mut scene = Scene::new();
        let o = cube(&mut scene);
        scene
            .add_node_tag(0, o, vec!["Doors/Windows".to_string()])
            .unwrap();
        let path = scene.node_tags(0, o).unwrap().remove(0);
        (scene, o, path)
    };

    let (mut scene, o, path) = tagged();
    scene.rename_tag(path, "Openings".to_string()).unwrap();
    let got = scene.node_tags(0, o).unwrap();
    if got != ["Openings"] {
        failures.push(format!("rename left the object tagged {got:?}"));
    }

    let (mut scene, o, path) = tagged();
    scene.delete_tag(path).unwrap();
    let got = scene.node_tags(0, o).unwrap();
    if !got.is_empty() {
        failures.push(format!("delete left the object tagged {got:?}"));
    }

    // A hidden layer as an import registers it, shown again by its path.
    let mut doc = kernel::Document::new();
    doc.set_tag_hidden(vec!["Doors/Windows".to_string()], true);
    let mut scene = Scene::new();
    assert!(scene.load(&doc.save()).is_ok());
    let path = scene.tag_meta_paths().remove(0);
    scene.set_tag_hidden(path, false).unwrap();
    let (paths, hidden) = (scene.tag_meta_paths(), scene.tag_meta_hidden());
    if hidden != [0] {
        failures.push(format!(
            "show left the registry {paths:?} with hidden flags {hidden:?}"
        ));
    }

    assert!(failures.is_empty(), "{failures:#?}");
}
