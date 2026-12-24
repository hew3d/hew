//! Counting before tessellating, texture-free geometry, ids under edge
//! lines, and hidden groups inside a definition.

use kernel::{ComponentId, Document, NodeId, ObjectId, Plane, Point3, RenderRoot, Transform, Vec3};
use softrender::{Camera, DocumentItem, HiddenLeaves, RenderItem, StandardView};

fn add_box(doc: &mut Document, x0: f64) -> ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let sketch = doc.add_sketch(ground);
    let c = [
        Point3::new(x0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 1.0, 0.0),
        Point3::new(x0, 1.0, 0.0),
    ];
    for k in 0..4 {
        doc.sketch_mut(sketch)
            .unwrap()
            .add_segment(c[k], c[(k + 1) % 4])
            .unwrap();
    }
    let region = doc.extrudable_regions(sketch).unwrap()[0];
    doc.extrude_region(sketch, region, 1.0).unwrap().0
}

fn component(doc: &mut Document, members: &[NodeId]) -> (ComponentId, NodeId) {
    let (def, instance, _) = doc.make_component(members).unwrap();
    (def, NodeId::Instance(instance))
}

#[test]
fn an_edge_pixel_outside_every_face_reports_its_item() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0);
    let items = softrender::document_items(&doc);
    let render_items: Vec<RenderItem> = items.iter().map(DocumentItem::as_render_item).collect();
    for view in [StandardView::Iso, StandardView::Front, StandardView::Top] {
        let camera = Camera::standard_view(view, softrender::document_bbox(&doc));
        let r = softrender::render(&render_items, &camera, 512, 512).unwrap();
        let unowned = r
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&r.ids)
            .filter(|(px, id)| **px != softrender::BACKGROUND_RGBA && **id == 0)
            .count();
        assert_eq!(unowned, 0, "{view:?}");
    }
}

#[test]
fn counting_agrees_with_the_items_built() {
    let mut doc = Document::new();
    let a = add_box(&mut doc, 0.0);
    let b = add_box(&mut doc, 2.0);
    add_box(&mut doc, 4.0);
    let (def, _) = component(&mut doc, &[NodeId::Object(a), NodeId::Object(b)]);
    doc.place_instance(def, Transform::translation(Vec3::new(0.0, 5.0, 0.0)))
        .unwrap();
    let hidden = HiddenLeaves::of_document(&doc);
    let n = softrender::document_items_hiding(&doc, &hidden).len();
    assert_eq!(n, 5);
    assert!(softrender::document_items_exceed(&doc, &hidden, n - 1));
    assert!(!softrender::document_items_exceed(&doc, &hidden, n));

    let roots = [RenderRoot::Definition(def)];
    let n = softrender::selection_items_hiding(&doc, &roots, &hidden)
        .unwrap()
        .len();
    assert_eq!(n, 2);
    assert!(softrender::selection_items_exceed(&doc, &roots, &hidden, n - 1).unwrap());
    assert!(!softrender::selection_items_exceed(&doc, &roots, &hidden, n).unwrap());
}

#[test]
fn a_hidden_group_in_a_definition_hides_the_instance_it_holds() {
    let mut doc = Document::new();
    let inner = add_box(&mut doc, 0.0);
    let outer = add_box(&mut doc, 3.0);
    let (_, nested) = component(&mut doc, &[NodeId::Object(inner)]);
    let other = add_box(&mut doc, 6.0);
    let group = doc.group_nodes(&[nested]).unwrap().0;
    // The hidden group is two levels above the instance's geometry.
    let above = doc
        .group_nodes(&[NodeId::Group(group), NodeId::Object(other)])
        .unwrap()
        .0;
    let (def, _) = component(&mut doc, &[NodeId::Group(above), NodeId::Object(outer)]);
    doc.set_node_user_hidden(NodeId::Group(above), true);
    let items = softrender::selection_items_hiding(
        &doc,
        &[RenderRoot::Definition(def)],
        &HiddenLeaves::of_document(&doc),
    )
    .unwrap();
    assert_eq!(items.len(), 1);
}

#[test]
fn a_camera_one_millimeter_away_still_sees_the_face_it_looks_at() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0);
    let items = softrender::document_items(&doc);
    let render_items: Vec<RenderItem> = items.iter().map(DocumentItem::as_render_item).collect();
    let camera = Camera {
        eye: Point3::new(0.5, -0.001, 0.5),
        target: Point3::new(0.5, 0.0, 0.5),
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: softrender::Projection::Perspective { fov_y_deg: 35.0 },
    };
    let r = softrender::render(&render_items, &camera, 32, 32).unwrap();
    assert!(r.ids.iter().all(|id| *id == 1));
}

#[test]
fn an_edge_over_another_items_face_reports_the_edges_item_in_either_order() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0);
    add_box(&mut doc, 0.0);
    // The same box twice, the second smaller on screen and in front.
    let items = softrender::document_items(&doc);
    let mut front = items[1].as_render_item();
    front.sid = 2;
    let mut back = items[0].as_render_item();
    back.sid = 1;
    let camera = Camera {
        eye: Point3::new(0.5, -10.0, 0.5),
        target: Point3::new(0.5, 0.0, 0.5),
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: softrender::Projection::Parallel { half_height: 1.0 },
    };
    // 64 pixels to the metre. The front box's left edge falls at x = 64.7,
    // in pixel 64, whose center the box's own face does not cover: under the
    // line there is only the back box's face.
    front.pose = Transform::translation(Vec3::new(0.5 + 0.7 / 64.0, -3.0, 0.0));
    let sids = |items: &[RenderItem]| -> Vec<u64> {
        let r = softrender::render(items, &camera, 128, 128).unwrap();
        r.ids
            .iter()
            .map(|&id| match id {
                0 => 0,
                id => r.id_palette_sids[usize::from(id) - 1],
            })
            .collect()
    };
    fn copy<'a>(i: &RenderItem<'a>) -> RenderItem<'a> {
        RenderItem {
            mesh: i.mesh,
            pose: i.pose,
            sid: i.sid,
            textures: i.textures,
        }
    }
    let back_first = sids(&[copy(&back), copy(&front)]);
    let front_first = sids(&[copy(&front), copy(&back)]);
    // The middle row, around the line.
    for sids in [&back_first, &front_first] {
        assert_eq!(sids[64 * 128 + 63..=64 * 128 + 65], [1, 2, 2]);
    }
}

#[test]
// The negation is deliberate: a NaN depth must not pass as "nearer than".
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn a_large_scene_keeps_the_one_centimeter_near_plane_however_close_the_target() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0);
    add_box(&mut doc, 20.0);
    let items = softrender::document_items(&doc);
    let render_items: Vec<RenderItem> = items.iter().map(DocumentItem::as_render_item).collect();
    let shoot = |distance: f64| {
        let camera = Camera {
            eye: Point3::new(0.5, -distance, 0.5),
            target: Point3::new(0.5, 0.0, 0.5),
            up: Vec3::new(0.0, 0.0, 1.0),
            projection: softrender::Projection::Perspective { fov_y_deg: 35.0 },
        };
        softrender::render(&render_items, &camera, 32, 32).unwrap()
    };
    // A face 5 mm from the eye is nearer than the near plane.
    assert!(shoot(0.005).depth.iter().all(|&z| !(z < 0.01)));
    // One 20 mm away is drawn, at every pixel of the view.
    assert!(shoot(0.02).ids.iter().all(|&id| id == 1));
}
