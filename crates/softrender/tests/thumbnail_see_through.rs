//! A Library thumbnail shows see-through materials as the viewport does.

use kernel::{Document, Material, ObjectId, Plane, Point3, Rgba8};
use softrender::{Camera, DocumentItem, RenderItem, StandardView};

/// A box from `lo` with the given size, as its own object, painted one color.
fn add_box(doc: &mut Document, lo: [f64; 3], size: [f64; 3], color: Rgba8) -> ObjectId {
    let material = doc.add_material(Material {
        name: format!("{color:?}"),
        color,
        texture: None,
        pbr: None,
    });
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
    let object = doc.extrude_region(sketch, region, h).unwrap().0;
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
    object
}

fn pixels(png: &[u8]) -> Vec<[u8; 4]> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut bytes).unwrap();
    bytes.as_chunks::<4>().0.to_vec()
}

fn reddish(pixels: &[[u8; 4]]) -> usize {
    pixels
        .iter()
        .filter(|[r, g, b, _]| *r > g.saturating_add(40) && *r > b.saturating_add(40))
        .count()
}

/// A red block wholly inside a glass case: all the red there is to see is
/// seen through the glass.
#[test]
fn a_thumbnail_shows_what_is_behind_a_see_through_material() {
    let red = Rgba8::rgba(255, 0, 0, 255);
    let glass = Rgba8::rgba(255, 255, 255, 90);
    let mut doc = Document::new();
    add_box(&mut doc, [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], red);
    add_box(&mut doc, [-0.1, -0.1, -0.1], [1.2, 1.2, 1.2], glass);

    let thumbnail = softrender::render_document_thumbnail(&doc, 128).unwrap();
    let seen = reddish(&pixels(&thumbnail));
    assert!(seen > 1000, "{seen} red pixels through the glass");
}

/// Without a see-through material the thumbnail is the plain render, byte for
/// byte.
#[test]
fn a_thumbnail_of_an_opaque_model_is_the_plain_render() {
    let mut doc = Document::new();
    add_box(
        &mut doc,
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        Rgba8::rgba(255, 0, 0, 255),
    );
    add_box(
        &mut doc,
        [2.0, 0.0, 0.0],
        [1.0, 2.0, 0.5],
        Rgba8::rgba(0, 0, 255, 255),
    );
    let items = softrender::document_items(&doc);
    let render_items: Vec<RenderItem> = items.iter().map(DocumentItem::as_render_item).collect();
    let bbox = (Point3::new(0.0, 0.0, 0.0), Point3::new(3.0, 2.0, 1.0));
    let camera = Camera::standard_view(StandardView::Iso, bbox);
    let plain = softrender::render(&render_items, &camera, 128, 128).unwrap();

    let thumbnail = softrender::render_document_thumbnail(&doc, 128).unwrap();
    assert_eq!(
        thumbnail,
        softrender::png::encode(&plain.rgba, plain.width, plain.height)
    );
}
