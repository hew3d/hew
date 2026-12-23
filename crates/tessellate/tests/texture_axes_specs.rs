//! What the render mesh draws on a face without a UV frame is the frame the
//! document names for it (`Document::face_default_uv_frame`), with
//! and without a Smooth level, wherever the solid went.

use kernel::{
    Document, ImageFormat, Material, ObjectId, Plane, Point3, Rgba8, Texture, Transform, Vec3,
};
use tessellate::{RenderMesh, tessellate, tessellate_smoothed_with};

const SIZE: [f64; 2] = [0.5, 0.25];

fn painted_box() -> (Document, ObjectId) {
    let p = Point3::new;
    let ring = [
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(1.0, 2.0, 0.0),
        p(0.0, 2.0, 0.0),
    ];
    let mut doc = Document::new();
    let s = doc.add_sketch(Plane::from_polygon(&ring).unwrap());
    for i in 0..4 {
        let sketch = doc.sketch_mut(s).unwrap();
        sketch.add_segment(ring[i], ring[(i + 1) % 4]).unwrap();
    }
    let region = doc.extrudable_regions(s).unwrap()[0];
    let (o, _) = doc.extrude_region(s, region, 3.0).unwrap();
    let m = doc.add_material(Material::textured(
        "brick",
        Rgba8::rgb(255, 255, 255),
        Texture {
            image: vec![1, 2, 3],
            format: ImageFormat::Png,
            world_size: SIZE,
        },
    ));
    doc.set_object_material(o, Some(m)).unwrap();
    (doc, o)
}

fn assert_mesh_shows_the_frames(doc: &Document, o: ObjectId, mesh: &RenderMesh) {
    let object = doc.object(o).unwrap();
    assert!(!mesh.face_ranges.is_empty());
    for &(face, base, count) in &mesh.face_ranges {
        let frame = doc.face_default_uv_frame(o, face, SIZE).unwrap();
        let plane = object.faces()[face].plane;
        for i in base as usize..(base + count) as usize {
            let at = |k: usize| f64::from(mesh.positions[i * 3 + k]);
            let p = Point3::new(at(0), at(1), at(2));
            let want = frame.apply(p - plane.normal() * plane.signed_distance(p));
            for k in 0..2 {
                let got = f64::from(mesh.uvs[i * 2 + k]);
                assert!((got - want[k]).abs() < 1e-4, "{got} is not {}", want[k]);
            }
        }
    }
}

#[test]
fn the_mesh_draws_the_frame_the_document_names() {
    let (mut doc, o) = painted_box();
    for t in [
        Transform::IDENTITY,
        Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7)
            .unwrap()
            .then(&Transform::translation(Vec3::new(0.1, 0.2, 0.3))),
        Transform::reflection(Point3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)).unwrap(),
    ] {
        doc.transform_object(o, &t).unwrap();
        let object = doc.object(o).unwrap();
        let flat = tessellate(object, doc.materials()).unwrap();
        assert_mesh_shows_the_frames(&doc, o, &flat);
        let smooth = tessellate_smoothed_with(object, doc.materials(), 1, None).unwrap();
        assert_mesh_shows_the_frames(&doc, o, &smooth);
    }
}
