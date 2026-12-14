// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! A mesh far from the origin is rejected at ingest as "face N is not
//! planar" when a face is off its plane by a few millimeters, although
//! that is rounding at the size of its coordinates: the import planarity
//! tolerance is a fixed 1 mm whatever the coordinates are. Seen in the
//! corpus file `Quadcopter_pixhawk_setup_UPDATE.skp`: eight meshes, faces
//! off their planes by 2 to 14 mm at coordinates of 3e4 to 1.1e5 m, which
//! is 3e-8 to 1.3e-7 of the coordinate (single-precision rounding).

use kernel::{Document, ImportNode, ImportScene, MeshExtra, MeshRecipe, NO_MATERIAL, Point3};

fn scene(x0: f64, lift: f64) -> ImportScene {
    let p = Point3::new;
    // A quad 100 m on a side whose fourth corner is `lift` off the plane of
    // the other three.
    let recipe = MeshRecipe {
        name: "Union".to_string(),
        positions: vec![
            p(x0, 0.0, 0.0),
            p(x0 + 100.0, 0.0, 0.0),
            p(x0 + 100.0, 100.0, 0.0),
            p(x0, 100.0, lift),
        ],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: MeshExtra::default(),
    };
    ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(recipe)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

/// 5 mm off plane at x = 1e5 m: 5e-8 of the coordinate.
#[test]
fn a_face_off_its_plane_by_rounding_at_its_coordinate_size_is_accepted() {
    let mut d = Document::new();
    let (report, _) = d.ingest(scene(1.0e5, 0.005), Vec::new()).unwrap();
    assert!(
        report.skipped.is_empty(),
        "left out: {:?}",
        report
            .skipped
            .iter()
            .map(|s| format!("{}: {}", s.name, s.reason))
            .collect::<Vec<_>>()
    );
}

/// The part opens because the face is split along its own points into two
/// flat triangles (no point moved or added, the new seam soft), not because
/// the planarity gate was loosened: the report says so and the object is a
/// real, valid surface.
#[test]
fn a_warped_face_far_from_the_origin_opens_split_in_two() {
    check_opens_split(1.0e5);
}

/// The same 5 mm lift at the origin is a real tilt; it is no longer a
/// refusal either: the face is split into flat pieces and the person is
/// told through `faces_split`, not through `skipped`.
#[test]
fn the_same_lift_near_the_origin_opens_split_and_is_counted() {
    check_opens_split(0.0);
}

fn check_opens_split(x0: f64) {
    let input = scene(x0, 0.005);
    let ImportNode::Mesh(recipe) = &input.roots[0] else {
        unreachable!()
    };
    let positions = recipe.positions.clone();
    let mut d = Document::new();
    let (report, _) = d.ingest(input, Vec::new()).unwrap();
    assert!(
        report.skipped.is_empty(),
        "left out: {:?}",
        report
            .skipped
            .iter()
            .map(|s| format!("{}: {}", s.name, s.reason))
            .collect::<Vec<_>>()
    );
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.faces_split, 1);
    // One quad is an open surface, not a solid; it must not be reported
    // as watertight.
    assert_eq!(report.watertight, 0);
    let ids = d.visible_object_ids();
    assert_eq!(ids.len(), 1);
    let obj = d.object(ids[0]).unwrap();
    assert_eq!(obj.faces().len(), 2, "the quad became two triangles");
    assert_eq!(obj.vertices().len(), 4, "no point added");
    for (_, v) in obj.vertices().iter() {
        assert!(
            positions.contains(&v.position),
            "vertex {:?} moved",
            v.position
        );
    }
    assert!(obj.edges().values().any(|e| e.soft), "the new seam is soft");
}
