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
        tags: vec![Vec::new()],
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

/// The same input as the test above, pinned to what happens today: the part
/// is left out as "is not planar" and listed in the report. Delete this test
/// together with the ignore on the test above when the part starts to open.
#[test]
fn a_face_off_its_plane_by_rounding_far_from_the_origin_is_left_out_today() {
    let mut d = Document::new();
    let (report, _) = d.ingest(scene(1.0e5, 0.005), Vec::new()).unwrap();
    assert!(
        !report.skipped.is_empty(),
        "this part now opens: remove the ignore on a_face_off_its_plane_by_rounding_at_its_coordinate_size_is_accepted and delete this test"
    );
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].name, "Union");
    assert!(
        report.skipped[0].reason.contains("is not planar"),
        "reason was: {}",
        report.skipped[0].reason
    );
}

/// 5 mm off plane at x = 1e5 m: 5e-8 of the coordinate.
#[test]
#[ignore = "not built yet: a face that misses flat only by rounding far from the origin should open, and today its part is left out"]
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

/// The same 5 mm at the origin is a real tilt and stays refused: the
/// person is told (the open report's `skipped` list names the part).
#[test]
fn the_same_lift_near_the_origin_is_left_out_and_reported() {
    let mut d = Document::new();
    let (report, _) = d.ingest(scene(0.0, 0.005), Vec::new()).unwrap();
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].name, "Union");
    assert_eq!(report.skipped[0].reason, "face 0 is not planar");
}
