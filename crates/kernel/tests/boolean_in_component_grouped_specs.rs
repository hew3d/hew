//! Executable specs for `boolean_in_component` and `boolean_in_component_many`
//! with operands that sit inside a group. An operand inside a group is
//! hidden from the component's direct member list while the group still
//! lists it, so combining it through the component's own filter left a
//! stale member behind and made the document unsavable. The operation
//! refuses such an operand with `GroupedOperand` before any mutation.
//! Direct members of the component still combine.

use kernel::{BooleanOp, Document, DocumentError, NodeId, ObjectId, Plane, Point3, SketchId};

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A solid slab over the rectangle `(x0, y0)`-`(x1, y1)` on the ground,
/// `h` tall.
fn slab(doc: &mut Document, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> ObjectId {
    let ground = Plane::from_polygon(&[p3(0., 0., 0.), p3(1., 0., 0.), p3(0., 1., 0.)]).unwrap();
    let s: SketchId = doc.add_sketch(ground);
    let c = [
        p3(x0, y0, 0.),
        p3(x1, y0, 0.),
        p3(x1, y1, 0.),
        p3(x0, y1, 0.),
    ];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, h).unwrap().0
}

/// A component whose definition holds a group `g = {b1, o2}` and a direct
/// member `o3`. `b1` is a grouped member; `o3` is a direct member.
fn component_with_grouped_member(doc: &mut Document) -> (kernel::ComponentId, ObjectId, ObjectId) {
    let b1 = slab(doc, 0., 0., 4., 2., 1.);
    let o2 = slab(doc, 6., 0., 10., 2., 1.);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b1), NodeId::Object(o2)])
        .unwrap();
    let o3 = slab(doc, 2., 0.5, 8., 1.5, 2.);
    let (c, _, _) = doc
        .make_component(&[NodeId::Group(g), NodeId::Object(o3)])
        .unwrap();
    (c, b1, o3)
}

#[test]
fn two_operand_boolean_refuses_a_grouped_operand_and_leaves_the_document_unchanged() {
    let mut doc = Document::new();
    let (c, b1, o3) = component_with_grouped_member(&mut doc);
    let before = doc.save();

    let r = doc.boolean_in_component(c, b1, o3, BooleanOp::Union);

    assert!(
        matches!(r, Err(DocumentError::GroupedOperand)),
        "a grouped operand must be refused typed, got {r:?}"
    );
    assert_eq!(doc.save(), before, "a refused boolean changes nothing");
    Document::load(&doc.save()).expect("the document saves and reloads after the refusal");
}

#[test]
fn many_form_refuses_a_grouped_operand_and_leaves_the_document_unchanged() {
    let mut doc = Document::new();
    let (c, b1, o3) = component_with_grouped_member(&mut doc);
    let before = doc.save();

    let r = doc.boolean_in_component_many(c, &[b1, o3], BooleanOp::Union);

    assert!(
        matches!(r, Err(DocumentError::GroupedOperand)),
        "a grouped operand must be refused typed, got {r:?}"
    );
    assert_eq!(doc.save(), before, "a refused boolean changes nothing");
    Document::load(&doc.save()).expect("the document saves and reloads after the refusal");
}

#[test]
fn direct_member_operands_still_combine_in_the_component() {
    let mut doc = Document::new();
    let a = slab(&mut doc, 0., 0., 4., 2., 1.);
    let b = slab(&mut doc, 2., 0.5, 8., 1.5, 2.);
    let (c, _, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();

    doc.boolean_in_component_many(c, &[a, b], BooleanOp::Union)
        .expect("direct members combine");
    Document::load(&doc.save()).expect("the combined document saves and reloads");
}
