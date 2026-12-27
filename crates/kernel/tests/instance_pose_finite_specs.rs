//! A placement never stores a pose with an entry that is not finite.
//!
//! Two finite transforms can compose past the largest float. A pose holding
//! an infinity saves as `null`, and that file never opens again, so every
//! operation that composes a pose refuses `TransformError::Singular` and
//! leaves the document as it was. Covered: moving a placement alone, in a
//! selection, in a group and inside a definition, copying it, rescaling the
//! document, exploding the placement around it, and changing its
//! definition's axes.

use kernel::{
    ComponentId, Document, DocumentError, InstanceId, LinkPolicy, NodeId, Plane, Point3, Transform,
    TransformError, Vec3,
};

/// Finite, and infinite once doubled.
const FAR: f64 = 1e308;

fn far() -> Transform {
    Transform::translation(Vec3::new(FAR, 0.0, 0.0))
}

/// One box, folded into a component whose placement stands at `FAR`.
fn far_placement() -> (Document, ComponentId, InstanceId) {
    let mut doc = Document::new();
    let p = |x, y| Point3::new(x, y, 0.0);
    let s = doc.add_sketch(Plane::from_polygon(&[p(0., 0.), p(1., 0.), p(0., 1.)]).unwrap());
    let c = [p(0., 0.), p(1., 0.), p(1., 1.), p(0., 1.)];
    for i in 0..4 {
        let sk = doc.sketch_mut(s).unwrap();
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    let region = doc.extrudable_regions(s).unwrap()[0];
    let (object, _) = doc.extrude_region(s, region, 1.0).unwrap();
    let (component, instance, _) = doc.make_component(&[NodeId::Object(object)]).unwrap();
    doc.transform_instance(instance, &far()).unwrap();
    Document::load(&doc.save()).expect("a finite pose reopens, however far");
    (doc, component, instance)
}

/// `op` refuses `Singular` and changes nothing, history included.
fn refuses<T>(
    doc: &mut Document,
    what: &str,
    op: impl FnOnce(&mut Document) -> Result<T, DocumentError>,
) {
    let before = (doc.save(), doc.history_generation());
    match op(doc) {
        Err(DocumentError::Transform(TransformError::Singular)) => {}
        Err(e) => panic!("{what}: refused {e:?}"),
        Ok(_) => panic!("{what}: went through"),
    }
    assert_eq!(
        (doc.save(), doc.history_generation()),
        before,
        "{what}: a refusal changes nothing"
    );
    Document::load(&doc.save()).expect("still reopens");
}

#[test]
fn moving_a_placement_past_the_largest_float_is_refused() {
    let (mut doc, _, i) = far_placement();
    refuses(&mut doc, "alone", |d| d.transform_instance(i, &far()));
    refuses(&mut doc, "in a selection", |d| {
        d.transform_selection(&[NodeId::Instance(i)], &[], &far())
    });
    let (g, _) = doc.group_nodes(&[NodeId::Instance(i)]).unwrap();
    refuses(&mut doc, "in a group", |d| d.transform_group(g, &far()));
    // The way back is open.
    doc.transform_instance(i, &Transform::translation(Vec3::new(-FAR, 0.0, 0.0)))
        .unwrap();
}

#[test]
fn copying_a_placement_past_the_largest_float_is_refused() {
    let (mut doc, _, i) = far_placement();
    let n = NodeId::Instance(i);
    refuses(&mut doc, "one copy", |d| {
        d.duplicate_node(n, &far(), LinkPolicy::Linked)
    });
    // The first copy is fine, the second is not: neither is kept.
    let back = Transform::translation(Vec3::new(-FAR, 0.0, 0.0));
    refuses(&mut doc, "several copies", |d| {
        d.duplicate_nodes_placements(&[n], &[back, far()], LinkPolicy::Linked)
    });
}

#[test]
fn rescaling_a_document_past_the_largest_float_is_refused() {
    let (mut doc, _, _) = far_placement();
    refuses(&mut doc, "rescale", |d| d.rescale_document(10.0));
}

#[test]
fn a_nested_placement_is_held_to_the_same_rule() {
    let (mut doc, _, inner) = far_placement();
    let (outer_def, outer, _) = doc.make_component(&[NodeId::Instance(inner)]).unwrap();
    refuses(&mut doc, "a member", |d| {
        d.transform_def_members(outer_def, &[NodeId::Instance(inner)], &far())
    });
    // Both poses are finite; exploding the outer one composes them.
    doc.transform_instance(outer, &far()).unwrap();
    refuses(&mut doc, "explode", |d| d.explode_instance(outer));
}

#[test]
fn changing_a_definitions_axes_past_the_largest_float_is_refused() {
    let (mut doc, component, _) = far_placement();
    refuses(&mut doc, "axes", |d| {
        d.rebase_definition(
            component,
            Point3::new(FAR, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
    });
}
