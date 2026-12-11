//! Specs for the review fixes of the hew-file round: a non-unit annotation
//! plane keeps its position on reload, a camera with a bad field is held
//! field by field, and palette matching sees the clamped texture size.

use kernel::{
    Anchor, Annotation, CameraState, Document, ImageFormat, Material, Plane, Point3, Rgba8,
    Texture, Vec3,
};

fn patch_plane(bytes: &[u8], plane: [f64; 4]) -> Vec<u8> {
    use std::io::{Cursor, Read as _, Write as _};
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::<u8>::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        if name == "manifest.json" {
            let mut m: serde_json::Value = serde_json::from_slice(&buf).unwrap();
            m["annotations"][0]["plane"] = serde_json::json!(plane);
            buf = serde_json::to_vec_pretty(&m).unwrap();
        }
        out.start_file(&name, opts).unwrap();
        out.write_all(&buf).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn plane_after_reload(stored: [f64; 4]) -> Plane {
    let mut doc = Document::new();
    let a = Anchor {
        node: None,
        point: Point3::new(0.0, 0.0, 0.0),
    };
    let b = Anchor {
        node: None,
        point: Point3::new(1.0, 0.0, 0.0),
    };
    let plane = Plane::from_point_normal(a.point, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    doc.add_linear_dimension(a, b, Vec3::new(0.0, 1.0, 0.0), plane, None)
        .unwrap();
    let loaded = Document::load(&patch_plane(&doc.save(), stored)).expect("loads");
    let Annotation::LinearDimension { plane, .. } = loaded.annotations()[0].1 else {
        unreachable!()
    };
    plane
}

/// A plane stored with normal n*k and offset d*k is the plane with normal n
/// and offset d.
#[test]
fn a_scaled_annotation_plane_reloads_as_the_same_plane() {
    let plane = plane_after_reload([0.0, 0.0, 2.0, 6.0]);
    assert_eq!(plane.normal(), Vec3::new(0.0, 0.0, 1.0));
    assert!(
        (plane.offset() - 3.0).abs() < 1e-12,
        "offset {}",
        plane.offset()
    );
    let oblique = plane_after_reload([3.0, 0.0, 4.0, 10.0]);
    assert!(
        (oblique.offset() - 2.0).abs() < 1e-12,
        "offset {}",
        oblique.offset()
    );
}

/// A unit normal is kept bit for bit, with its offset.
#[test]
fn a_unit_annotation_plane_is_kept_verbatim() {
    let n = Vec3::new(0.6, 0.0, 0.8);
    let plane = plane_after_reload([n.x, n.y, n.z, 1.25]);
    assert_eq!(plane.normal(), n);
    assert_eq!(plane.offset(), 1.25);
}

#[test]
fn a_bad_camera_with_nothing_held_keeps_the_good_fields() {
    let mut doc = Document::new();
    assert!(doc.camera_state().is_none());
    let mut cam = CameraState::framed(
        kernel::CameraProjection::Perspective,
        50.0,
        Point3::new(7.0, 8.0, 9.0),
        Point3::new(1.0, 2.0, 3.0),
        Vec3::new(0.0, 0.0, 1.0),
    );
    cam.aspect_ratio = Some(f64::NAN);
    cam.image_width = Some(-1.0);
    doc.set_camera_state(cam);
    let held = doc.camera_state().expect("the view is recorded");
    assert_eq!(held.eye, Point3::new(7.0, 8.0, 9.0));
    assert_eq!(held.target, Point3::new(1.0, 2.0, 3.0));
    assert_eq!(held.fov_deg, 50.0);
    assert_eq!(held.aspect_ratio, None);
    assert_eq!(held.image_width, None);
    assert!(Document::load(&doc.save()).is_ok());

    // A bad coordinate with nothing held leaves the camera unset.
    let mut doc = Document::new();
    cam.eye = Point3::new(f64::NAN, 8.0, 9.0);
    doc.set_camera_state(cam);
    assert!(doc.camera_state().is_none());
}

fn tiled(name: &str, size: [f64; 2]) -> Material {
    Material::textured(
        name,
        Rgba8 {
            r: 1,
            g: 2,
            b: 3,
            a: 255,
        },
        Texture {
            image: vec![1, 2, 3],
            format: ImageFormat::Png,
            world_size: size,
        },
    )
}

#[test]
fn a_zero_size_material_duplicates_the_clamped_palette_entry() {
    for bad in [[0.0, 0.0], [f64::NAN, -2.0]] {
        let mut dst = Document::new();
        let existing = dst.add_material(tiled("t", [1.0, 1.0]));
        let mut item = Document::new();
        item.add_material(tiled("t", bad));
        assert_eq!(dst.palette_matches(&item), vec![Some(existing)]);
        let ids = dst.insert_palette(&item);
        assert_eq!(ids, vec![existing], "bad size {bad:?} must dedupe");
    }
}
