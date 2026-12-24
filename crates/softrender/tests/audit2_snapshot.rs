//! What a software render shows: hidden edges stay hidden, and a see-through
//! material lets what is behind it show.
//!
//! The trig here only places a test camera and never reaches a document.
#![allow(clippy::disallowed_methods)]

use kernel::{Document, Material, ObjectId, Plane, Point3, Rgba8, Vec3};
use softrender::{Camera, DocumentItem, Projection, RenderItem, Rendered};

/// A box from `lo` with the given size, as its own object.
fn add_box(doc: &mut Document, lo: [f64; 3], size: [f64; 3]) -> ObjectId {
    let [x, y, z] = lo;
    let [w, d, h] = size;
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .unwrap();
    let sketch = doc.add_sketch(plane);
    let c = [
        Point3::new(x, y, z),
        Point3::new(x + w, y, z),
        Point3::new(x + w, y + d, z),
        Point3::new(x, y + d, z),
    ];
    for k in 0..4 {
        doc.sketch_mut(sketch)
            .unwrap()
            .add_segment(c[k], c[(k + 1) % 4])
            .unwrap();
    }
    let region = doc.extrudable_regions(sketch).unwrap()[0];
    doc.extrude_region(sketch, region, h).unwrap().0
}

fn shoot(doc: &Document, camera: &Camera, size: u32) -> Rendered {
    let items = softrender::document_items(doc);
    let render_items: Vec<RenderItem> = items.iter().map(DocumentItem::as_render_item).collect();
    softrender::render(&render_items, camera, size, size).unwrap()
}

fn rgb(r: &Rendered, x: i64, y: i64) -> [u8; 3] {
    let i = (y as usize * r.width as usize + x as usize) * 4;
    [r.rgba[i], r.rgba[i + 1], r.rgba[i + 2]]
}

// RND-3: waits, the fix changes golden pictures.
#[test]
#[ignore]
fn the_back_edge_of_a_thin_plate_does_not_show_through_it() {
    // A 12 mm plate seen from 10 m, 30 degrees off its face.
    let thickness = 0.012;
    let mut doc = Document::new();
    add_box(&mut doc, [0.0, 0.0, 0.0], [1.0, thickness, 1.0]);

    let angle = 30f64.to_radians();
    let target = Point3::new(0.5, 0.0, 0.5);
    let camera = Camera {
        eye: target + Vec3::new(angle.sin(), -angle.cos(), 0.0) * 10.0,
        target,
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::Perspective { fov_y_deg: 8.0 },
    };
    let size = 1024;
    let r = shoot(&doc, &camera, size);

    let forward = (camera.target - camera.eye).normalized().unwrap();
    let right = forward.cross(camera.up).normalized().unwrap();
    let up = right.cross(forward);
    let focal = f64::from(size) * 0.5 / 4f64.to_radians().tan();
    let pixel = |p: Point3| {
        let d = p - camera.eye;
        let z = d.dot(forward);
        let half = f64::from(size) * 0.5;
        (
            (half + d.dot(right) * focal / z) as i64,
            (half - d.dot(up) * focal / z) as i64,
        )
    };
    // Samples along a vertical edge at x = 0 that have edge color within one
    // pixel.
    let drawn = |y: f64| {
        (2..=18)
            .filter(|k| {
                let (px, py) = pixel(Point3::new(0.0, y, f64::from(*k) / 20.0));
                (-1..=1).any(|dx| (-1..=1).any(|dy| rgb(&r, px + dx, py + dy) == [40, 44, 52]))
            })
            .count()
    };
    assert_eq!(drawn(0.0), 17, "the front edge is drawn");
    assert_eq!(
        drawn(thickness),
        0,
        "the back edge lies behind the front face and must not be drawn"
    );
}

// RND-6: waits for a ruling, blending changes what renders report.
#[test]
#[ignore]
fn a_see_through_pane_shows_the_red_box_behind_it() {
    let mut doc = Document::new();
    let red = doc.add_material(Material {
        name: "red".into(),
        color: Rgba8::rgba(255, 0, 0, 255),
        texture: None,
        pbr: None,
    });
    let glass = doc.add_material(Material {
        name: "glass".into(),
        color: Rgba8::rgba(255, 255, 255, 40),
        texture: None,
        pbr: None,
    });
    let pane = add_box(&mut doc, [-0.5, -1.0, -0.0], [2.0, 0.01, 2.0]);
    let block = add_box(&mut doc, [0.0, 0.0, 0.0], [1.0, 1.0, 2.0]);
    for (object, material) in [(pane, glass), (block, red)] {
        let faces: Vec<_> = doc
            .object(object)
            .unwrap()
            .faces()
            .iter()
            .map(|(id, _)| id)
            .collect();
        for face in faces {
            doc.paint_face(object, face, Some(material)).unwrap();
        }
    }

    let camera = Camera {
        eye: Point3::new(0.5, -10.0, 1.0),
        target: Point3::new(0.5, 0.0, 1.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::Parallel { half_height: 1.5 },
    };
    let r = shoot(&doc, &camera, 64);
    let [red_channel, green, blue] = rgb(&r, 32, 32);
    assert!(
        red_channel > green.saturating_add(50) && red_channel > blue.saturating_add(50),
        "the red box must show through the pane, got {:?}",
        [red_channel, green, blue]
    );
}
