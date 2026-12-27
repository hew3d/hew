//! A document's active section plane is honored by headless snapshots: the
//! side the plane's normal points toward is cut away, so those pixels are
//! background (id 0), not merely "different". Without a section the render
//! is unchanged.

use api::{SnapshotParams, StandardView};
use kernel::{Document, Plane, Point3, SectionPlaneState, Vec3};

fn cube() -> Document {
    let mut doc = Document::new();
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    let sk = doc.sketch_mut(s).unwrap();
    let c = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ];
    for k in 0..4 {
        sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let regions = doc.extrudable_regions(s).unwrap();
    doc.extrude_region(s, regions[0], 1.0).unwrap();
    doc
}

/// Rows (first, last) that hold any non-background pixel.
fn rows(doc: &Document) -> (u32, u32, Vec<u8>) {
    let r = headless_render::snapshot(
        doc,
        &SnapshotParams {
            width: 100,
            height: 100,
            camera: None,
            view: Some(StandardView::Front),
            scene: None,
            include_ids: true,
            include_depth: false,
            depth_bits: 8,
            include_normals: false,
            path: None,
            selection: None,
            background: softrender::BACKGROUND_RGBA,
            transparency: false,
        },
    )
    .unwrap();
    let ids = r.id_buffer.unwrap();
    let (mut first, mut last) = (u32::MAX, 0);
    for y in 0..r.height {
        for x in 0..r.width {
            let i = ((y * r.width + x) * 2) as usize;
            if ids[i] != 0 || ids[i + 1] != 0 {
                first = first.min(y);
                last = last.max(y);
            }
        }
    }
    (first, last, r.png)
}

#[test]
fn an_active_section_removes_the_far_side_from_a_snapshot() {
    let mut doc = cube();
    let (f0, l0, png0) = rows(&doc);
    doc.set_section_plane(SectionPlaneState {
        origin: Point3::new(0.0, 0.0, 0.5),
        normal: Vec3::new(0.0, 0.0, 1.0),
        active: true,
    })
    .unwrap();
    let (f1, l1, png1) = rows(&doc);
    assert_ne!(png0, png1, "snapshot ignored the section plane");
    // The cube's upper half is removed: the drawn rows now stop at the
    // middle of the unsectioned extent and the rows above are background.
    let mid = (f0 + l0) / 2;
    assert!(f1 + 2 >= mid, "top still drawn: first row {f1}, mid {mid}");
    assert!(
        l1 + 2 >= l0 && l1 <= l0 + 1,
        "bottom must stay: {l1} vs {l0}"
    );
    assert!(
        f1 > f0 + (l0 - f0) / 3,
        "cut did not remove the top: {f1} vs {f0}"
    );
}

#[test]
fn an_inactive_section_changes_nothing() {
    let mut doc = cube();
    let (_, _, png0) = rows(&doc);
    doc.set_section_plane(SectionPlaneState {
        origin: Point3::new(0.0, 0.0, 0.5),
        normal: Vec3::new(0.0, 0.0, 1.0),
        active: false,
    })
    .unwrap();
    assert_eq!(png0, rows(&doc).2);
}

#[test]
fn the_shaded_on_plane_band_matches_the_line_drawing_band() {
    assert_eq!(softrender::SECTION_TOL_REL, hlr::SECTION_TOL_REL);
}
