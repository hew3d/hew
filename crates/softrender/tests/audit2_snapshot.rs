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

// RND-3.
#[test]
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

// RND-4: the named "iso" view is the app's, seen from +X, -Y, above.
#[test]
fn the_iso_view_looks_from_the_apps_corner() {
    let bbox = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 2.0, 3.0));
    let camera = Camera::standard_view(softrender::StandardView::Iso, bbox);
    let toward_eye = (camera.eye - camera.target).normalized().unwrap();
    let want = Vec3::new(1.0, -1.0, 1.0).normalized().unwrap();
    assert!((toward_eye - want).length() < 1e-12, "{toward_eye:?}");
}

/// Where the pixel of a world point lies in a perspective render.
fn pixel(camera: &Camera, size: u32, p: Point3) -> (i64, i64) {
    let Projection::Perspective { fov_y_deg } = camera.projection else {
        panic!("perspective only");
    };
    let forward = (camera.target - camera.eye).normalized().unwrap();
    let right = forward.cross(camera.up).normalized().unwrap();
    let up = right.cross(forward);
    let half = f64::from(size) * 0.5;
    let focal = half / (fov_y_deg.to_radians() * 0.5).tan();
    let d = p - camera.eye;
    let z = d.dot(forward);
    (
        (half + d.dot(right) * focal / z).floor() as i64,
        (half - d.dot(up) * focal / z).floor() as i64,
    )
}

/// How many of 19 points inside the segment `a`-`b` show edge color within
/// one pixel.
fn samples_drawn(r: &Rendered, camera: &Camera, a: [f64; 3], b: [f64; 3]) -> usize {
    (1..20)
        .filter(|k| {
            let t = f64::from(*k) / 20.0;
            let at = |i: usize| a[i] + (b[i] - a[i]) * t;
            let (px, py) = pixel(camera, r.width, Point3::new(at(0), at(1), at(2)));
            (-1..=1).any(|dx| (-1..=1).any(|dy| rgb(r, px + dx, py + dy) == [40, 44, 52]))
        })
        .count()
}

/// Every edge a view can see is drawn whole: at the rim of a solid, between
/// two seen faces, in a concave corner, and on faces seen nearly edge-on.
#[test]
fn edges_on_seen_faces_are_drawn_whole() {
    // A step: a low slab with a block on its far half.
    let mut doc = Document::new();
    add_box(&mut doc, [0.0, 0.0, 0.0], [2.0, 2.0, 0.5]);
    add_box(&mut doc, [0.0, 1.0, 0.5], [2.0, 1.0, 1.0]);
    for eye in [
        [6.0, -5.0, 4.0],
        // Nearly level with the slab's top.
        [5.0, -7.0, 0.62],
        // Nearly in the plane of the slab's +X end.
        [2.15, -8.0, 3.0],
    ] {
        let camera = Camera {
            eye: Point3::new(eye[0], eye[1], eye[2]),
            target: Point3::new(1.0, 1.0, 0.6),
            up: Vec3::new(0.0, 0.0, 1.0),
            projection: Projection::Perspective { fov_y_deg: 30.0 },
        };
        let r = shoot(&doc, &camera, 800);
        for (a, b) in [
            // Front face of the slab.
            ([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]),
            ([0.0, 0.0, 0.5], [2.0, 0.0, 0.5]),
            ([2.0, 0.0, 0.0], [2.0, 0.0, 0.5]),
            // The concave corner where the block stands on the slab.
            ([0.0, 1.0, 0.5], [2.0, 1.0, 0.5]),
            // The block's rim.
            ([0.0, 1.0, 1.5], [2.0, 1.0, 1.5]),
            ([2.0, 1.0, 0.5], [2.0, 1.0, 1.5]),
            ([2.0, 2.0, 1.5], [2.0, 1.0, 1.5]),
        ] {
            assert_eq!(
                samples_drawn(&r, &camera, a, b),
                19,
                "edge {a:?}-{b:?} from {eye:?}"
            );
        }
    }
}
