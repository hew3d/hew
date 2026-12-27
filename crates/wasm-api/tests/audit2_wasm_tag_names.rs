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

/// Two tags that read the same when joined, and one with outer spaces, each
/// managed by its segments without touching the other.
#[test]
fn tags_are_managed_by_the_segments_they_are_stored_with() {
    let tag =
        |segments: &[&str]| -> Vec<String> { segments.iter().map(|s| s.to_string()).collect() };
    let mut scene = Scene::new();
    let o = cube(&mut scene);
    for t in [
        tag(&["Doors/Windows"]),
        tag(&["Doors", "Windows"]),
        tag(&[" Trim "]),
    ] {
        scene.add_node_tag(0, o, t).unwrap();
    }
    assert_eq!(
        scene.node_tag_segments(0, o).unwrap(),
        [
            r#"["Doors/Windows"]"#,
            r#"["Doors","Windows"]"#,
            r#"[" Trim "]"#
        ]
    );
    scene
        .set_tag_hidden_at(tag(&["Doors/Windows"]), true)
        .unwrap();
    scene.set_tag_hidden_at(tag(&[" Trim "]), true).unwrap();
    let shown: Vec<(String, u8)> = scene
        .tag_meta_segments()
        .into_iter()
        .zip(scene.tag_meta_hidden())
        .collect();
    // Only a tag with a visibility of its own is listed: Windows inside
    // Doors was not touched.
    assert_eq!(
        shown,
        [
            (r#"[" Trim "]"#.to_string(), 1),
            (r#"["Doors/Windows"]"#.to_string(), 1),
        ]
    );
    assert_eq!(
        scene.tag_meta_segments().len(),
        scene.tag_meta_paths().len()
    );

    scene
        .rename_tag_at(tag(&["Doors/Windows"]), tag(&["Glazing/Doors"]))
        .unwrap();
    scene.delete_tag_at(tag(&[" Trim "])).unwrap();
    assert_eq!(
        scene.node_tag_segments(0, o).unwrap(),
        [r#"["Glazing/Doors"]"#, r#"["Doors","Windows"]"#]
    );
}

/// The joined calls reach a tag inside a folder whose name holds a "/", and
/// a rename keeps that folder.
#[test]
fn a_joined_path_reaches_a_tag_under_a_folder_with_a_slash() {
    let mut scene = Scene::new();
    let o = cube(&mut scene);
    scene
        .add_node_tag(0, o, vec!["Doors/Windows".to_string(), "Oak".to_string()])
        .unwrap();
    scene
        .rename_tag(
            "Doors/Windows/Oak".to_string(),
            "Doors/Windows/Ash".to_string(),
        )
        .unwrap();
    assert_eq!(
        scene.node_tag_segments(0, o).unwrap(),
        [r#"["Doors/Windows","Ash"]"#]
    );
    scene.delete_tag("Doors/Windows".to_string()).unwrap();
    assert!(scene.node_tags(0, o).unwrap().is_empty());
}
