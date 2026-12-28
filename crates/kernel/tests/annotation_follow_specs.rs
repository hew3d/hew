//! Executable specs for dimensions and leader text across the two steps
//! that change what they are attached to without being a transform of a
//! selection: resizing (the whole model, or the contents of an open
//! session) and closing a component edit.
//!
//! The contract under test:
//! - a whole-model resize carries every live annotation, whatever it is
//!   attached to, and never changes whether it is `detached`;
//! - a scoped resize carries the annotations on what it resizes, including
//!   the other placements of the component being edited, and nothing else;
//! - undo and redo put back the recorded values exactly;
//! - an annotation attached to a part while its component is open is
//!   attached to the placement that was edited when the edit closes, and
//!   undo of the close puts it back on the part;
//! - a push that is cut as a boolean only because a wall beside the face is
//!   a little off square keeps what a push in place keeps: the annotations
//!   still on the solid, its place in a group, and the drawing on the pushed
//!   face, which moves with the face.

use kernel::import::{ImportNode, ImportScene, MeshRecipe};
use kernel::{
    Anchor, Annotation, AnnotationId, BlendProfile, BlendPush, BlendSpec, CapturedCurve,
    ComponentId, CornerStyle, Document, DocumentError, FaceId, InstanceId, KernelOp, NodeId,
    ObjectId, Plane, Point3, PushSite, RadialKind, Transform, Vec3,
};
use std::f64::consts::PI;

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

/// A box `[x0, x0 + 2] x [0, 2] x [0, 1]` as a fresh world object.
fn build_box(doc: &mut Document, x0: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let corners = [
        Point3::new(x0, 0.0, 0.0),
        Point3::new(x0 + 2.0, 0.0, 0.0),
        Point3::new(x0 + 2.0, 2.0, 0.0),
        Point3::new(x0, 2.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(corners[i], corners[(i + 1) % 4])
            .expect("rectangle segment");
    }
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, 1.0).expect("extrude box").0
}

fn component(doc: &mut Document) -> (ComponentId, InstanceId, ObjectId) {
    let part = build_box(doc, 0.0);
    let (component, instance, _) = doc
        .make_component(&[NodeId::Object(part)])
        .expect("make component");
    (component, instance, part)
}

/// A component with a detached leader on its part: the leader was on the
/// solid the component was made from, at (2, 2, 1).
fn component_with_a_detached_leader(
    doc: &mut Document,
) -> (ComponentId, InstanceId, ObjectId, AnnotationId) {
    let part = build_box(doc, 0.0);
    let id = note(doc, at(Some(NodeId::Object(part)), 2.0, 2.0, 1.0));
    let (component, instance, _) = doc
        .make_component(&[NodeId::Object(part)])
        .expect("make component");
    assert_eq!(doc.annotation_detached(id), Some(true));
    (component, instance, part, id)
}

fn at(node: Option<NodeId>, x: f64, y: f64, z: f64) -> Anchor {
    Anchor {
        node,
        point: Point3::new(x, y, z),
    }
}

/// A leader whose text sits one unit up from its anchor.
fn note(doc: &mut Document, anchor: Anchor) -> AnnotationId {
    doc.add_leader_text(anchor, Vec3::new(0.0, 0.0, 1.0), "note".to_string())
        .expect("leader text")
}

/// The dimension along a front edge, its line drawn one unit in front.
fn dimension(doc: &mut Document, a: Anchor, b: Anchor) -> AnnotationId {
    doc.add_linear_dimension(a, b, Vec3::new(0.0, -1.0, 0.0), ground(), None)
        .expect("linear dimension")
}

fn close_to(got: Point3, want: Point3) -> bool {
    (got - want).length() < 1e-12
}

fn assert_note(doc: &Document, id: AnnotationId, point: Point3, up: f64) {
    match doc.annotation(id).expect("live annotation") {
        Annotation::LeaderText { anchor, offset, .. } => {
            assert!(close_to(anchor.point, point), "{:?}", anchor.point);
            assert!(
                (*offset - Vec3::new(0.0, 0.0, up)).length() < 1e-12,
                "{offset:?}"
            );
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

fn assert_dimension(doc: &Document, id: AnnotationId, a: Point3, b: Point3, out: f64) {
    match doc.annotation(id).expect("live annotation") {
        Annotation::LinearDimension {
            a: got_a,
            b: got_b,
            offset,
            ..
        } => {
            assert!(close_to(got_a.point, a), "{:?}", got_a.point);
            assert!(close_to(got_b.point, b), "{:?}", got_b.point);
            assert!(
                (*offset - Vec3::new(0.0, -out, 0.0)).length() < 1e-12,
                "{offset:?}"
            );
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
}

/// Undo restores `before` and redo restores `after`, exactly, over and over.
fn assert_undo_redo_exact(
    doc: &mut Document,
    before: &[(AnnotationId, Annotation, bool)],
    after: &[(AnnotationId, Annotation, bool)],
) {
    for _ in 0..3 {
        doc.undo().expect("undo");
        assert_eq!(doc.annotations(), before, "undo is exact");
        doc.redo().expect("redo");
        assert_eq!(doc.annotations(), after, "redo is exact");
    }
}

// ------------------------------------------------------ whole-model resize

#[test]
fn a_model_resize_carries_every_kind_of_annotation() {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let on = Some(NodeId::Object(part));
    let linear = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(on, 2.0, 0.0, 0.0));
    let half_free = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(None, 4.0, 0.0, 0.0));
    let free = note(&mut doc, at(None, 5.0, 6.0, 7.0));
    let radial = doc
        .add_radial_dimension(
            at(on, 1.5, 1.0, 1.0),
            RadialKind::Radius,
            CapturedCurve {
                center: Point3::new(1.0, 1.0, 1.0),
                radius: 0.5,
                plane: Plane::from_point_normal(
                    Point3::new(1.0, 1.0, 1.0),
                    Vec3::new(0.0, 0.0, 1.0),
                )
                .expect("plane"),
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("radial dimension");
    let before = doc.annotations();

    doc.rescale_document(10.0).expect("resize the model");

    assert_dimension(
        &doc,
        linear,
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        10.0,
    );
    assert_dimension(
        &doc,
        half_free,
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(40.0, 0.0, 0.0),
        10.0,
    );
    assert_note(&doc, free, Point3::new(50.0, 60.0, 70.0), 10.0);
    match doc.annotation(radial).expect("live") {
        Annotation::RadialDimension { anchor, curve, .. } => {
            assert!(close_to(anchor.point, Point3::new(15.0, 10.0, 10.0)));
            assert!(close_to(curve.center, Point3::new(10.0, 10.0, 10.0)));
            assert!((curve.radius - 5.0).abs() < 1e-12);
            assert!(curve.plane.signed_distance(curve.center).abs() < 1e-9);
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }
    assert!(doc.annotations().iter().all(|(.., detached)| !detached));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A detached annotation is still drawn in the model, so it keeps its place
/// in it, and stays detached: a resize is not a re-pick.
#[test]
fn a_model_resize_carries_a_detached_annotation_and_leaves_it_detached() {
    let mut doc = Document::new();
    let gone = build_box(&mut doc, 0.0);
    build_box(&mut doc, 4.0);
    let id = note(&mut doc, at(Some(NodeId::Object(gone)), 2.0, 2.0, 1.0));
    doc.delete_node(NodeId::Object(gone)).expect("delete");
    assert_eq!(doc.annotation_detached(id), Some(true));
    let before = doc.annotations();

    doc.rescale_document(2.0).expect("resize the model");
    assert_note(&doc, id, Point3::new(4.0, 4.0, 2.0), 2.0);
    assert_eq!(doc.annotation_detached(id), Some(true));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A dimension the resize would shrink to nothing cannot be stored: it
/// keeps its old value and detaches, and the saved file still opens.
#[test]
fn a_dimension_too_short_to_shrink_detaches_and_the_file_reopens() {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let on = Some(NodeId::Object(part));
    let a = at(on, 0.0, 0.0, 0.0);
    let b = at(on, 5e-7, 0.0, 0.0);
    let id = dimension(&mut doc, a, b);
    let before = doc.annotations();

    doc.rescale_document(1e-3).expect("resize the model");
    assert_dimension(&doc, id, a.point, b.point, 1.0);
    assert_eq!(doc.annotation_detached(id), Some(true));
    Document::load(&doc.save()).expect("the saved document reopens");

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// Placements carry a shrink in their pose, so a model of placements shrinks
/// further than a loose solid can. What is attached to them, or to nothing,
/// goes along at any factor.
#[test]
fn a_very_strong_shrink_carries_dimensions_on_placements() {
    for factor in [1e-4, 1e-5, 1e-6, 1e-7] {
        let mut doc = Document::new();
        let (_, instance, _) = component(&mut doc);
        let on = Some(NodeId::Instance(instance));
        let linear = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(on, 2.0, 0.0, 0.0));
        let free = dimension(&mut doc, at(None, 5.0, 3.0, 0.0), at(None, 9.0, 3.0, 0.0));
        let radial = doc
            .add_radial_dimension(
                at(on, 1.5, 1.0, 1.0),
                RadialKind::Radius,
                CapturedCurve {
                    center: Point3::new(1.0, 1.0, 1.0),
                    radius: 0.5,
                    plane: Plane::from_point_normal(
                        Point3::new(1.0, 1.0, 1.0),
                        Vec3::new(0.0, 0.0, 1.0),
                    )
                    .expect("plane"),
                },
                Vec3::new(1.0, 0.0, 0.0),
                None,
            )
            .expect("radial dimension");
        let before = doc.annotations();

        doc.rescale_document(factor).expect("resize the model");

        let near = |got: f64, want: f64| (got - want).abs() <= 1e-12 * factor.max(want.abs());
        for (id, x0, x1) in [(linear, 0.0, 2.0), (free, 5.0, 9.0)] {
            match doc.annotation(id).expect("live annotation") {
                Annotation::LinearDimension {
                    a,
                    b,
                    offset,
                    plane,
                    ..
                } => {
                    assert!(near(a.point.x, x0 * factor), "{factor}: {:?}", a.point);
                    assert!(near(b.point.x, x1 * factor), "{factor}: {:?}", b.point);
                    assert!(near(offset.y, -factor), "{factor}: {offset:?}");
                    assert!((plane.normal() - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12);
                    assert!(plane.signed_distance(a.point).abs() < 1e-12);
                }
                other => panic!("expected LinearDimension, got {other:?}"),
            }
        }
        match doc.annotation(radial).expect("live annotation") {
            Annotation::RadialDimension { curve, .. } => {
                assert!(near(curve.radius, 0.5 * factor), "{factor}: {curve:?}");
                assert!((curve.plane.normal() - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12);
                assert!(curve.plane.signed_distance(curve.center).abs() < 1e-12);
            }
            other => panic!("expected RadialDimension, got {other:?}"),
        }
        assert!(doc.annotations().iter().all(|(.., detached)| !detached));

        let after = doc.annotations();
        assert_undo_redo_exact(&mut doc, &before, &after);
    }
}

/// Carrying an annotation has no factor it cannot answer: past what a
/// record can hold, it keeps its old value and detaches.
#[test]
fn no_resize_factor_is_too_extreme_for_an_annotation() {
    for factor in [f64::MIN_POSITIVE, 1e-200, 1e-30, 1e-13, 1e30, 1e200, 1e308] {
        let mut doc = Document::new();
        dimension(&mut doc, at(None, 0.0, 0.0, 0.0), at(None, 20.0, 0.0, 0.0));
        note(&mut doc, at(None, 20.0, 20.0, 20.0));
        doc.add_radial_dimension(
            at(None, 1.5, 1.0, 1.0),
            RadialKind::Diameter,
            CapturedCurve {
                center: Point3::new(1.0, 1.0, 1.0),
                radius: 0.5,
                plane: ground(),
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("radial dimension");
        let before = doc.annotations();
        doc.rescale_document(factor).expect("resize the model");
        let after = doc.annotations();
        assert_undo_redo_exact(&mut doc, &before, &after);
    }
}

// ----------------------------------------------------------- scoped resize

#[test]
fn a_group_resize_carries_the_annotations_on_its_contents_only() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0);
    let b = build_box(&mut doc, 4.0);
    let outside = build_box(&mut doc, 20.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let across = dimension(
        &mut doc,
        at(Some(NodeId::Object(a)), 0.0, 0.0, 0.0),
        at(Some(NodeId::Object(b)), 6.0, 0.0, 0.0),
    );
    let on_group = note(&mut doc, at(Some(NodeId::Group(group)), 6.0, 2.0, 1.0));
    let elsewhere = note(&mut doc, at(Some(NodeId::Object(outside)), 20.0, 0.0, 0.0));

    doc.open_group_session(group).expect("open");
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(2.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_dimension(
        &doc,
        across,
        Point3::new(-2.0, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
        2.0,
    );
    assert_note(&doc, elsewhere, Point3::new(20.0, 0.0, 0.0), 1.0);
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);

    // An annotation on the group itself is set aside while the group is
    // open and comes back with it, in its resized place.
    doc.close_group_session().expect("close");
    assert_eq!(doc.annotation_detached(on_group), Some(false));
    assert_note(&doc, on_group, Point3::new(10.0, 4.0, 2.0), 2.0);
}

/// Every placement of the open component resizes about its own image of the
/// anchor, so what is attached to a placement goes with it.
#[test]
fn a_component_resize_carries_the_annotations_on_every_placement() {
    let mut doc = Document::new();
    let (component, entered, part) = component(&mut doc);
    let (sibling, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("sibling");
    let on_entered = note(&mut doc, at(Some(NodeId::Instance(entered)), 2.0, 2.0, 1.0));
    let on_sibling = note(
        &mut doc,
        at(Some(NodeId::Instance(sibling)), 12.0, 2.0, 1.0),
    );
    let between = dimension(
        &mut doc,
        at(Some(NodeId::Instance(entered)), 2.0, 0.0, 0.0),
        at(Some(NodeId::Instance(sibling)), 12.0, 0.0, 0.0),
    );

    doc.open_explode_session(entered).expect("open");
    let on_part = note(&mut doc, at(Some(NodeId::Object(part)), 2.0, 0.0, 0.0));
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, on_part, Point3::new(4.0, 0.0, 0.0), 2.0);
    assert_note(&doc, on_entered, Point3::new(4.0, 4.0, 2.0), 2.0);
    assert_note(&doc, on_sibling, Point3::new(14.0, 4.0, 2.0), 2.0);
    // Two ends resized about two different points: the length follows, and
    // the line keeps its distance, as when one end alone moves.
    assert_dimension(
        &doc,
        between,
        Point3::new(4.0, 0.0, 0.0),
        Point3::new(14.0, 0.0, 0.0),
        1.0,
    );

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// Only the end on the open group is the group's: the other end stays on
/// what it was picked on, or where it was put.
#[test]
fn a_group_resize_leaves_the_far_end_of_a_dimension_alone() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0);
    let b = build_box(&mut doc, 4.0);
    let outside = build_box(&mut doc, 20.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let on_group = Some(NodeId::Group(group));
    let to_outside = dimension(
        &mut doc,
        at(on_group, 2.0, 0.0, 0.0),
        at(Some(NodeId::Object(outside)), 20.0, 0.0, 0.0),
    );
    let to_free = dimension(
        &mut doc,
        at(None, 30.0, 0.0, 0.0),
        at(on_group, 2.0, 0.0, 0.0),
    );
    // Both ends resize here: one on the group, one on a part of it.
    let to_part = dimension(
        &mut doc,
        at(on_group, 2.0, 0.0, 0.0),
        at(Some(NodeId::Object(b)), 6.0, 0.0, 0.0),
    );

    doc.open_group_session(group).expect("open");
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
    doc.close_group_session().expect("close");

    let x = |x: f64| Point3::new(x, 0.0, 0.0);
    assert_dimension(&doc, to_outside, x(4.0), x(20.0), 1.0);
    assert_dimension(&doc, to_free, x(30.0), x(4.0), 1.0);
    assert_dimension(&doc, to_part, x(4.0), x(12.0), 2.0);
    assert!(doc.annotations().iter().all(|(.., detached)| !detached));
}

/// Both ends of a dimension between two placements move in one step: an end
/// that lands where the other one used to be is not a zero length.
#[test]
fn a_dimension_between_adjoining_placements_survives_a_component_resize() {
    let mut doc = Document::new();
    let (component, first, _) = component(&mut doc);
    let (second, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(2.0, 0.0, 0.0)))
        .expect("second placement");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Instance(first)), 2.0, 0.0, 0.0),
        at(Some(NodeId::Instance(second)), 4.0, 0.0, 0.0),
    );

    doc.open_explode_session(first).expect("open");
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_dimension(
        &doc,
        id,
        Point3::new(4.0, 0.0, 0.0),
        Point3::new(6.0, 0.0, 0.0),
        1.0,
    );
    assert_eq!(doc.annotation_detached(id), Some(false));
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A group among the parts of an open component resizes with them,
/// so what is attached to the group goes along.
#[test]
fn a_component_resize_carries_the_annotations_on_its_groups() {
    let mut doc = Document::new();
    let loose = build_box(&mut doc, 0.0);
    let grouped = build_box(&mut doc, 4.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(grouped)]).expect("group");
    let (_, instance, _) = doc
        .make_component(&[NodeId::Object(loose), NodeId::Group(group)])
        .expect("component");

    doc.open_explode_session(instance).expect("open");
    let on_group = note(&mut doc, at(Some(NodeId::Group(group)), 6.0, 2.0, 1.0));
    let on_loose = note(&mut doc, at(Some(NodeId::Object(loose)), 2.0, 2.0, 1.0));
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, on_group, Point3::new(12.0, 4.0, 2.0), 2.0);
    assert_note(&doc, on_loose, Point3::new(4.0, 4.0, 2.0), 2.0);
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A dimension the resize could not carry stands where the group no longer
/// is, so closing the group does not call it healthy, and neither does
/// opening and closing it again.
#[test]
fn a_dimension_too_short_to_shrink_stays_detached_when_the_group_closes() {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(part)]).expect("group");
    let on = Some(NodeId::Group(group));
    let short = dimension(
        &mut doc,
        at(on, 2.0, 0.0, 0.0),
        at(on, 2.0 + 5e-7, 0.0, 0.0),
    );
    let long = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(on, 2.0, 0.0, 0.0));

    doc.open_group_session(group).expect("open");
    let open = doc.annotations();
    doc.rescale_session(1e-3, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    doc.close_group_session().expect("close");
    assert_eq!(doc.annotation_detached(short), Some(true));
    assert_eq!(doc.annotation_detached(long), Some(false));
    let closed = doc.annotations();
    for _ in 0..2 {
        doc.undo().expect("undo the close");
        doc.undo().expect("undo the resize");
        assert_eq!(doc.annotations(), open);
        doc.redo().expect("redo the resize");
        doc.redo().expect("redo the close");
        assert_eq!(doc.annotations(), closed);
    }

    doc.open_group_session(group).expect("open again");
    doc.close_group_session().expect("close again");
    assert_eq!(doc.annotation_detached(short), Some(true));
    assert_eq!(doc.annotation_detached(long), Some(false));
}

// ------------------------------------------------- closing a component edit

/// What each end of an annotation is attached to.
fn ends_on(doc: &Document, id: AnnotationId) -> Vec<Option<NodeId>> {
    let annotation = doc.annotation(id).expect("live annotation");
    (0..2)
        .filter_map(|which| annotation.anchor(which))
        .map(|end| end.node)
        .collect()
}

#[test]
fn a_leader_on_a_part_of_an_open_component_goes_to_the_placement_at_the_close() {
    let mut doc = Document::new();
    let (_, instance, part) = component(&mut doc);
    let on_instance = note(
        &mut doc,
        at(Some(NodeId::Instance(instance)), 0.0, 0.0, 1.0),
    );

    doc.open_explode_session(instance).expect("open");
    let made = build_box(&mut doc, 4.0);
    let on_part = note(&mut doc, at(Some(NodeId::Object(part)), 2.0, 2.0, 1.0));
    let on_made = note(&mut doc, at(Some(NodeId::Object(made)), 6.0, 2.0, 1.0));
    let open = doc.annotations();
    assert!(open.iter().all(|(.., detached)| !detached));

    doc.close_explode_session().expect("close");
    for id in [on_part, on_made] {
        assert_eq!(doc.annotation_detached(id), Some(false));
        assert_eq!(ends_on(&doc, id), vec![Some(NodeId::Instance(instance))]);
    }
    assert_eq!(
        doc.annotation_detached(on_instance),
        Some(false),
        "the placement itself is live again"
    );
    assert_note(&doc, on_part, Point3::new(2.0, 2.0, 1.0), 1.0);

    let closed = doc.annotations();
    assert_undo_redo_exact(&mut doc, &open, &closed);

    // What the screen shows is what the file holds.
    let flags = |d: &Document| -> Vec<bool> {
        d.annotations()
            .into_iter()
            .map(|(.., detached)| detached)
            .collect()
    };
    let reopened = Document::load(&doc.save()).expect("the saved document reopens");
    assert_eq!(flags(&reopened), flags(&doc));
}

/// A part of a group or a placed copy made during the edit folds in too.
#[test]
fn a_leader_on_a_nested_placement_goes_to_the_outer_one_at_the_close() {
    let mut doc = Document::new();
    let (inner, _, _) = component(&mut doc);
    let base = build_box(&mut doc, 20.0);
    let (_, outer, _) = doc
        .make_component(&[NodeId::Object(base)])
        .expect("outer component");

    doc.open_explode_session(outer).expect("open");
    let (nested, _) = doc
        .place_instance(inner, Transform::translation(Vec3::new(30.0, 0.0, 0.0)))
        .expect("nested placement");
    let id = note(&mut doc, at(Some(NodeId::Instance(nested)), 30.0, 0.0, 0.0));
    doc.close_explode_session().expect("close");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_eq!(ends_on(&doc, id), vec![Some(NodeId::Instance(outer))]);

    doc.undo().expect("undo the close");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_eq!(ends_on(&doc, id), vec![Some(NodeId::Instance(nested))]);
    doc.redo().expect("redo the close");
    assert_eq!(ends_on(&doc, id), vec![Some(NodeId::Instance(outer))]);
}

// ----------------------------------- detached annotations in a scoped resize

/// The two end points of a linear dimension.
fn dimension_ends(doc: &Document, id: AnnotationId) -> (Point3, Point3) {
    match doc.annotation(id).expect("live annotation") {
        Annotation::LinearDimension { a, b, .. } => (a.point, b.point),
        other => panic!("expected LinearDimension, got {other:?}"),
    }
}

/// A dimension that lost one end in a component edit is still drawn there:
/// its live end resizes with its part, and it stays detached, as in a
/// whole-model resize.
#[test]
fn a_component_resize_carries_the_live_end_of_a_detached_dimension() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (_, instance, _) = doc
        .make_component(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("component");
    doc.open_explode_session(instance).expect("open");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Object(p)), 1.0, 0.0, 0.0),
        at(Some(NodeId::Object(q)), 6.0, 0.0, 0.0),
    );
    doc.delete_node(NodeId::Object(q)).expect("delete q");
    assert_eq!(doc.annotation_detached(id), Some(true));
    let before = doc.annotations();

    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    let (a, b) = dimension_ends(&doc, id);
    assert!(close_to(a, Point3::new(2.0, 0.0, 0.0)), "live end: {a:?}");
    assert!(close_to(b, Point3::new(6.0, 0.0, 0.0)), "dead end: {b:?}");
    assert_eq!(doc.annotation_detached(id), Some(true));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A leader on a solid detaches when the solid becomes a component. Opened
/// and resized, the part takes the leader along, and it stays detached.
#[test]
fn a_component_resize_carries_a_leader_detached_before_the_edit() {
    let mut doc = Document::new();
    let (_, instance, _, id) = component_with_a_detached_leader(&mut doc);

    doc.open_explode_session(instance).expect("open");
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, id, Point3::new(4.0, 4.0, 2.0), 2.0);
    assert_eq!(doc.annotation_detached(id), Some(true));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// As in a component edit: the live end of a dimension that lost its other
/// end in a group edit resizes with its part, and it stays detached.
#[test]
fn a_group_resize_carries_the_live_end_of_a_detached_dimension() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("group");
    doc.open_group_session(group).expect("open");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Object(p)), 1.0, 0.0, 0.0),
        at(Some(NodeId::Object(q)), 6.0, 0.0, 0.0),
    );
    doc.delete_node(NodeId::Object(q)).expect("delete q");
    assert_eq!(doc.annotation_detached(id), Some(true));
    let before = doc.annotations();

    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    let (a, b) = dimension_ends(&doc, id);
    assert!(close_to(a, Point3::new(2.0, 0.0, 0.0)), "live end: {a:?}");
    assert!(close_to(b, Point3::new(6.0, 0.0, 0.0)), "dead end: {b:?}");
    assert_eq!(doc.annotation_detached(id), Some(true));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A part is shared by every placement of its definition, so with two
/// placements a leader detached before the edit cannot be told apart as
/// the entered one's: a resize from the other placement leaves it where it
/// is, and it stays detached.
#[test]
fn a_component_resize_leaves_a_detached_leader_when_the_part_has_two_placements() {
    let mut doc = Document::new();
    let (component, _, _, id) = component_with_a_detached_leader(&mut doc);
    let (second, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");

    doc.open_explode_session(second).expect("open the second");
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(10.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, id, Point3::new(2.0, 2.0, 1.0), 1.0);
    assert_eq!(doc.annotation_detached(id), Some(true));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// The same holds in a group edit inside the component edit: the open
/// group and what it holds are parts of the definition too, so a leader on
/// them detached at the other placement stays where it is.
#[test]
fn a_group_resize_inside_a_component_edit_leaves_a_detached_leader_of_a_shared_part() {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(part)]).expect("group");
    let on_part = note(&mut doc, at(Some(NodeId::Object(part)), 2.0, 2.0, 1.0));
    let on_group = note(&mut doc, at(Some(NodeId::Group(group)), 0.0, 2.0, 1.0));
    let (component, _, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("component");
    let (second, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    assert_eq!(doc.annotation_detached(on_part), Some(true));
    assert_eq!(doc.annotation_detached(on_group), Some(true));

    doc.open_explode_session(second).expect("open the second");
    doc.open_group_session(group)
        .expect("open the member group");
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(10.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, on_part, Point3::new(2.0, 2.0, 1.0), 1.0);
    assert_note(&doc, on_group, Point3::new(0.0, 2.0, 1.0), 1.0);
    assert_eq!(doc.annotation_detached(on_part), Some(true));
    assert_eq!(doc.annotation_detached(on_group), Some(true));

    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// The leader was left at the first placement. With that placement deleted,
/// the part has one placement again, and the leader is still not on it: a
/// resize from the second placement leaves it where it is.
#[test]
fn a_leader_left_at_a_deleted_placement_stays_when_the_other_one_is_resized() {
    let mut doc = Document::new();
    let (component, first, _, _) = component_with_a_detached_leader(&mut doc);
    doc.place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    doc.delete_node(NodeId::Instance(first)).expect("delete");
    // What the file holds is all a later session knows.
    let mut doc = Document::load(&doc.save()).expect("reopen");
    let left = doc.annotations()[0].0;
    let second = doc.instance_ids()[0];

    doc.open_explode_session(second).expect("open the second");
    let here_part = part_of(&doc);
    let here = note(
        &mut doc,
        at(Some(NodeId::Object(here_part)), 12.0, 2.0, 1.0),
    );
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(10.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, left, Point3::new(2.0, 2.0, 1.0), 1.0);
    assert_note(&doc, here, Point3::new(14.0, 4.0, 2.0), 2.0);
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// The one part of the open component.
fn part_of(doc: &Document) -> ObjectId {
    doc.explode_session_objects().expect("open")[0]
}

/// The same, with the second placement made unique instead: the leader
/// belongs to neither what is left of it.
#[test]
fn a_leader_left_elsewhere_stays_after_the_first_placement_is_made_unique() {
    let mut doc = Document::new();
    let (component, first, _, id) = component_with_a_detached_leader(&mut doc);
    let (second, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    doc.make_unique(first).expect("make unique");

    doc.open_explode_session(second).expect("open the second");
    doc.rescale_session(2.0, Point3::new(10.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, id, Point3::new(2.0, 2.0, 1.0), 1.0);
}

/// Every kind of end that is on the entered placement goes with it: a
/// dimension across two parts, and a leader on a member group, whose points
/// are on an edge and inside a face.
#[test]
fn detached_ends_on_the_only_placement_go_with_a_resize() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(q)]).expect("group");
    let across = dimension(
        &mut doc,
        at(Some(NodeId::Object(p)), 1.0, 5.0, 0.0),
        at(Some(NodeId::Group(group)), 6.0, 5.0, 0.0),
    );
    let on_face = note(&mut doc, at(Some(NodeId::Group(group)), 5.0, 6.0, 1.0));
    let (_, instance, _) = doc
        .make_component(&[NodeId::Object(p), NodeId::Group(group)])
        .expect("component");
    doc.transform_instance(instance, &Transform::translation(Vec3::new(0.0, 5.0, 0.0)))
        .expect("move");

    doc.open_explode_session(instance).expect("open");
    doc.rescale_session(2.0, Point3::new(0.0, 5.0, 0.0))
        .expect("scoped resize");
    let (a, b) = dimension_ends(&doc, across);
    assert!(close_to(a, Point3::new(2.0, 5.0, 0.0)), "{a:?}");
    assert!(close_to(b, Point3::new(12.0, 5.0, 0.0)), "{b:?}");
    assert_note(&doc, on_face, Point3::new(10.0, 7.0, 2.0), 2.0);
}

/// A definition nothing in the world places draws nothing, so an instance
/// it holds is not a second placement of the part.
#[test]
fn an_unplaced_definition_does_not_count_as_a_second_placement() {
    let mut doc = Document::new();
    let (inner, first, _, id) = component_with_a_detached_leader(&mut doc);
    let (nested, _) = doc
        .place_instance(inner, Transform::translation(Vec3::new(20.0, 0.0, 0.0)))
        .expect("place");
    let (_, wrapper, _) = doc
        .make_component(&[NodeId::Instance(nested)])
        .expect("outer component");
    doc.delete_node(NodeId::Instance(wrapper)).expect("delete");

    doc.open_explode_session(first).expect("open");
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, id, Point3::new(4.0, 4.0, 2.0), 2.0);
}

/// A part reached by opening an outer component is drawn at every other
/// placement of the outer one, though its own instance is open.
#[test]
fn another_placement_of_the_outer_component_is_a_second_placement() {
    let mut doc = Document::new();
    let (_, nested, _, id) = component_with_a_detached_leader(&mut doc);
    let (outer, _, _) = doc
        .make_component(&[NodeId::Instance(nested)])
        .expect("outer component");
    // Turned over in place: the leader's point is on the part here too.
    let turned = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::PI)
        .expect("a rotation")
        .then(&Transform::translation(Vec3::new(2.0, 2.0, 0.0)));
    let (second, _) = doc.place_instance(outer, turned).expect("place");

    doc.open_explode_session(second).expect("open the outer");
    doc.open_explode_session(nested).expect("open the inner");
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, id, Point3::new(2.0, 2.0, 1.0), 1.0);
}

// ------------------------------- a dimension on a group that is being edited

/// The state of every annotation with both sides of every step: walks the
/// last `steps` entries back and forward twice, exactly.
fn assert_steps_round_trip(doc: &mut Document, steps: usize) {
    let mut states = vec![doc.annotations()];
    for _ in 0..steps {
        doc.undo().expect("undo");
        states.push(doc.annotations());
    }
    for _ in 0..2 {
        for want in states[..steps].iter().rev() {
            doc.redo().expect("redo");
            assert_eq!(&doc.annotations(), want, "redo is exact");
        }
        for want in &states[1..] {
            doc.undo().expect("undo");
            assert_eq!(&doc.annotations(), want, "undo is exact");
        }
    }
    for _ in 0..steps {
        doc.redo().expect("redo to the end");
    }
}

fn assert_ends(doc: &Document, id: AnnotationId, a: f64, b: f64) {
    let (got_a, got_b) = dimension_ends(doc, id);
    assert!(close_to(got_a, Point3::new(a, 0.0, 0.0)), "a: {got_a:?}");
    assert!(close_to(got_b, Point3::new(b, 0.0, 0.0)), "b: {got_b:?}");
}

/// A part moved in its open group takes its end of a dimension along, so
/// the close can call the dimension healthy.
#[test]
fn a_dimension_from_a_group_to_its_part_follows_the_part_moved_in_the_group() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("group");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Group(group)), 0.0, 0.0, 0.0),
        at(Some(NodeId::Object(q)), 6.0, 0.0, 0.0),
    );
    doc.open_group_session(group).expect("open");
    doc.transform_object(q, &Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .expect("move the part");
    assert_eq!(doc.annotation_detached(id), Some(true));
    doc.close_group_session().expect("close");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_ends(&doc, id, 0.0, 9.0);
    assert_steps_round_trip(&mut doc, 3);
    assert_eq!(doc.annotation_detached(id), Some(false));
}

/// The same for a placement in the group, moved with the selection,
/// and for a part of an inner group open inside the outer one.
#[test]
fn a_dimension_on_an_open_group_follows_a_placement_and_a_part_of_an_inner_group() {
    let mut doc = Document::new();
    let (_, instance, _) = component(&mut doc);
    let p = build_box(&mut doc, 4.0);
    let q = build_box(&mut doc, 8.0);
    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("inner group");
    let (outer, _) = doc
        .group_nodes(&[NodeId::Instance(instance), NodeId::Group(inner)])
        .expect("outer group");
    let on_outer = at(Some(NodeId::Group(outer)), 20.0, 0.0, 0.0);
    let to_placement = dimension(
        &mut doc,
        on_outer,
        at(Some(NodeId::Instance(instance)), 2.0, 0.0, 0.0),
    );
    let to_part = dimension(
        &mut doc,
        on_outer,
        at(Some(NodeId::Object(q)), 10.0, 0.0, 0.0),
    );
    doc.open_group_session(outer).expect("open the outer group");
    let step = Transform::translation(Vec3::new(1.0, 0.0, 0.0));
    doc.transform_selection(&[NodeId::Instance(instance)], &[], &step)
        .expect("move the placement");
    doc.open_group_session(inner).expect("open the inner group");
    doc.transform_object(q, &step).expect("move the part");
    doc.close_group_session().expect("close the inner group");
    doc.close_group_session().expect("close the outer group");
    assert_eq!(doc.annotation_detached(to_placement), Some(false));
    assert_eq!(doc.annotation_detached(to_part), Some(false));
    assert_ends(&doc, to_placement, 20.0, 3.0);
    assert_ends(&doc, to_part, 20.0, 11.0);
    assert_steps_round_trip(&mut doc, 6);
}

/// A resize in an inner group carries the inner end of a dimension that
/// hangs on the outer group.
#[test]
fn a_dimension_from_an_outer_group_follows_a_resize_in_the_inner_group() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("inner group");
    let far = build_box(&mut doc, -20.0);
    let (outer, _) = doc
        .group_nodes(&[NodeId::Object(far), NodeId::Group(inner)])
        .expect("outer group");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Group(outer)), 0.0, 0.0, 0.0),
        at(Some(NodeId::Object(q)), 6.0, 0.0, 0.0),
    );
    doc.open_group_session(outer).expect("open the outer group");
    doc.open_group_session(inner).expect("open the inner group");
    doc.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    doc.close_group_session().expect("close the inner group");
    doc.close_group_session().expect("close the outer group");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_ends(&doc, id, 0.0, 12.0);
    assert_steps_round_trip(&mut doc, 5);
}

/// So does a resize in a component edit entered from the group.
#[test]
fn a_dimension_from_a_group_follows_a_resize_of_a_component_in_it() {
    let mut doc = Document::new();
    let (_, instance, _) = component(&mut doc);
    let far = build_box(&mut doc, 4.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(instance), NodeId::Object(far)])
        .expect("group");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Group(group)), 6.0, 0.0, 0.0),
        at(Some(NodeId::Instance(instance)), 2.0, 0.0, 0.0),
    );
    doc.open_group_session(group).expect("open the group");
    doc.open_explode_session(instance)
        .expect("open the component");
    doc.rescale_session(0.5, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    doc.close_explode_session().expect("close the component");
    doc.close_group_session().expect("close the group");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_ends(&doc, id, 6.0, 1.0);
    assert_steps_round_trip(&mut doc, 5);
}

/// A move that brings the two ends together cannot carry the dimension: it
/// keeps its old value, so the close does not call it healthy.
#[test]
fn a_dimension_a_move_in_the_group_could_not_carry_stays_detached() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("group");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Group(group)), 0.0, 0.0, 0.0),
        at(Some(NodeId::Object(q)), 6.0, 0.0, 0.0),
    );
    doc.open_group_session(group).expect("open");
    doc.transform_object(q, &Transform::translation(Vec3::new(-6.0, 0.0, 0.0)))
        .expect("move the part");
    doc.close_group_session().expect("close");
    assert_eq!(doc.annotation_detached(id), Some(true));
    assert_ends(&doc, id, 0.0, 6.0);
    assert_steps_round_trip(&mut doc, 3);
}

/// One placed again after a resize could not carry it stands where its
/// group is, and the close re-attaches it.
#[test]
fn a_dimension_placed_again_after_a_resize_broke_it_is_attached_at_the_close() {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(part)]).expect("inner");
    let far = build_box(&mut doc, 4.0);
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(far)])
        .expect("outer");
    let (on_outer, on_inner) = (Some(NodeId::Group(outer)), Some(NodeId::Group(inner)));
    let id = dimension(
        &mut doc,
        at(on_outer, 2.0, 0.0, 0.0),
        at(on_inner, 2.0 + 5e-7, 0.0, 0.0),
    );
    doc.open_group_session(outer).expect("open the outer group");
    doc.rescale_session(1e-3, Point3::new(0.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_eq!(doc.annotation_detached(id), Some(true));
    let Some(Annotation::LinearDimension { offset, plane, .. }) = doc.annotation(id).cloned()
    else {
        panic!("a linear dimension");
    };
    doc.update_annotation(
        id,
        Annotation::LinearDimension {
            a: at(on_outer, 6e-3, 0.0, 0.0),
            b: at(on_inner, 0.0, 0.0, 0.0),
            offset,
            plane,
            text_override: None,
        },
    )
    .expect("place it again");
    doc.open_group_session(inner).expect("open the inner group");
    doc.close_group_session().expect("close the inner group");
    doc.close_group_session().expect("close the outer group");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_ends(&doc, id, 6e-3, 0.0);
    assert_steps_round_trip(&mut doc, 6);
}

// ------------------------------------ free text placed inside an open edit

/// Text placed in open space while a group is open belongs to that edit, as
/// a guide does, and resizes with it; text placed before the open does not.
#[test]
fn free_text_placed_in_an_open_group_resizes_with_it() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("group");
    let earlier = note(&mut doc, at(None, 3.0, 3.0, 0.0));
    doc.open_group_session(group).expect("open");
    let here = note(&mut doc, at(None, 3.0, 4.0, 5.0));
    let length = dimension(&mut doc, at(None, 0.0, 0.0, 0.0), at(None, 2.0, 0.0, 0.0));
    let before = doc.annotations();
    doc.rescale_session(2.0, Point3::new(1.0, 0.0, 0.0))
        .expect("scoped resize");
    assert_note(&doc, earlier, Point3::new(3.0, 3.0, 0.0), 1.0);
    assert_note(&doc, here, Point3::new(5.0, 8.0, 10.0), 2.0);
    let (a, b) = (Point3::new(-1.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0));
    assert_dimension(&doc, length, a, b, 2.0);
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);

    doc.close_group_session().expect("close");
    assert_note(&doc, here, Point3::new(5.0, 8.0, 10.0), 2.0);
    assert_eq!(doc.annotation_detached(here), Some(false));
    assert_steps_round_trip(&mut doc, 5);
}

/// The same in a component edit, and for text placed in an outer edit when
/// only the inner one is resized.
#[test]
fn free_text_placed_in_an_open_component_resizes_with_it() {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(part)]).expect("group");
    let (_, instance, _) = doc
        .make_component(&[NodeId::Group(inner)])
        .expect("component");
    doc.open_explode_session(instance).expect("open");
    let outer_text = note(&mut doc, at(None, 3.0, 4.0, 5.0));
    doc.open_group_session(inner).expect("open the inner group");
    let inner_text = note(&mut doc, at(None, 1.0, 1.0, 1.0));
    let origin = Point3::new(0.0, 0.0, 0.0);
    doc.rescale_session(2.0, origin).expect("resize the group");
    assert_note(&doc, outer_text, Point3::new(3.0, 4.0, 5.0), 1.0);
    assert_note(&doc, inner_text, Point3::new(2.0, 2.0, 2.0), 2.0);
    doc.close_group_session().expect("close the inner group");

    doc.rescale_session(0.5, origin)
        .expect("resize the component");
    assert_note(&doc, outer_text, Point3::new(1.5, 2.0, 2.5), 0.5);
    assert_note(&doc, inner_text, Point3::new(1.0, 1.0, 1.0), 1.0);
    doc.close_explode_session().expect("close the component");
    assert_steps_round_trip(&mut doc, 8);
}

// ------------------- annotations made in a component edit, after the close

fn along_x(d: f64) -> Transform {
    Transform::translation(Vec3::new(d, 0.0, 0.0))
}

/// A leader on a part follows the placement it was made at, and not another
/// placement of the same component.
#[test]
fn a_leader_made_in_a_component_edit_follows_the_placement_it_was_made_at() {
    let mut doc = Document::new();
    let (component, first, part) = component(&mut doc);
    let (second, _) = doc
        .place_instance(component, along_x(10.0))
        .expect("second placement");
    doc.open_explode_session(second).expect("open the second");
    let id = note(&mut doc, at(Some(NodeId::Object(part)), 12.0, 2.0, 1.0));
    doc.close_explode_session().expect("close");
    assert_eq!(ends_on(&doc, id), vec![Some(NodeId::Instance(second))]);

    doc.transform_instance(first, &along_x(-3.0))
        .expect("move the first");
    assert_note(&doc, id, Point3::new(12.0, 2.0, 1.0), 1.0);
    doc.transform_instance(second, &along_x(5.0))
        .expect("move the second");
    assert_note(&doc, id, Point3::new(17.0, 2.0, 1.0), 1.0);
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_steps_round_trip(&mut doc, 5);

    doc.delete_node(NodeId::Instance(second)).expect("delete");
    assert_eq!(doc.annotation_detached(id), Some(true));
}

/// A dimension along an edge of a part keeps to the part when the closed
/// component is moved, and so does a circle's.
#[test]
fn a_dimension_made_in_a_component_edit_follows_the_component() {
    let mut doc = Document::new();
    let (_, instance, part) = component(&mut doc);
    doc.open_explode_session(instance).expect("open");
    let on = Some(NodeId::Object(part));
    let length = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(on, 2.0, 0.0, 0.0));
    let radius = doc
        .add_radial_dimension(
            at(on, 1.5, 1.0, 0.0),
            RadialKind::Radius,
            CapturedCurve {
                center: Point3::new(1.0, 1.0, 0.0),
                radius: 0.5,
                plane: ground(),
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("radial dimension");
    doc.close_explode_session().expect("close");
    let placed = Some(NodeId::Instance(instance));
    assert_eq!(ends_on(&doc, length), vec![placed, placed]);
    assert_eq!(ends_on(&doc, radius), vec![placed]);

    doc.transform_instance(instance, &along_x(7.0))
        .expect("move the component");
    for id in [length, radius] {
        assert_eq!(doc.annotation_detached(id), Some(false));
    }
    let (a, b) = (Point3::new(7.0, 0.0, 0.0), Point3::new(9.0, 0.0, 0.0));
    assert_dimension(&doc, length, a, b, 1.0);
    match doc.annotation(radius).expect("live") {
        Annotation::RadialDimension { anchor, curve, .. } => {
            assert!(close_to(anchor.point, Point3::new(8.5, 1.0, 0.0)));
            assert!(close_to(curve.center, Point3::new(8.0, 1.0, 0.0)));
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }
    assert_steps_round_trip(&mut doc, 5);
    let reopened = Document::load(&doc.save()).expect("reopen");
    assert!(
        reopened
            .annotations()
            .iter()
            .all(|(.., detached)| !detached)
    );
}

/// Of two placements of a component, a dimension made with the second one
/// open belongs to the second: it stays when the first is moved. Undo of the
/// close puts its ends back on the part, and Redo on the second placement.
#[test]
fn a_dimension_made_in_the_second_of_two_placements_follows_the_second() {
    let mut doc = Document::new();
    let (component, first, part) = component(&mut doc);
    let (second, _) = doc
        .place_instance(component, along_x(10.0))
        .expect("place again");
    doc.open_explode_session(second).expect("open the second");
    let on = Some(NodeId::Object(part));
    let id = dimension(&mut doc, at(on, 10.0, 0.0, 0.0), at(on, 12.0, 0.0, 0.0));
    doc.close_explode_session().expect("close");

    let placed = Some(NodeId::Instance(second));
    let assert_on = |doc: &Document, node: Option<NodeId>, x: f64| {
        assert_eq!(ends_on(doc, id), vec![node, node]);
        assert_eq!(doc.annotation_detached(id), Some(false));
        assert_ends(doc, id, x, x + 2.0);
    };
    assert_on(&doc, placed, 10.0);

    doc.undo().expect("undo the close");
    assert_on(&doc, on, 10.0);
    doc.redo().expect("redo the close");
    assert_on(&doc, placed, 10.0);

    doc.transform_instance(first, &along_x(-5.0))
        .expect("move the first");
    assert_on(&doc, placed, 10.0);
    doc.transform_instance(second, &along_x(7.0))
        .expect("move the second");
    assert_on(&doc, placed, 17.0);

    for _ in 0..3 {
        doc.undo().expect("undo back into the edit");
    }
    assert_on(&doc, on, 10.0);
    doc.redo().expect("redo the close");
    assert_on(&doc, placed, 10.0);
}

/// Each end goes to the placement of the part it is on: a dimension from a
/// part to a solid outside keeps the outside end where it is.
#[test]
fn a_dimension_from_a_part_to_a_solid_outside_keeps_both_ends() {
    let mut doc = Document::new();
    let (_, instance, part) = component(&mut doc);
    let outside = build_box(&mut doc, 20.0);
    doc.open_explode_session(instance).expect("open");
    let id = dimension(
        &mut doc,
        at(Some(NodeId::Object(part)), 2.0, 0.0, 0.0),
        at(Some(NodeId::Object(outside)), 20.0, 0.0, 0.0),
    );
    doc.close_explode_session().expect("close");
    doc.transform_instance(instance, &along_x(3.0))
        .expect("move the component");
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_ends(&doc, id, 5.0, 20.0);
    assert_steps_round_trip(&mut doc, 4);
}

/// A nested edit hands an annotation outward one placement at a time.
#[test]
fn an_annotation_made_in_a_nested_edit_ends_on_the_outer_placement() {
    let mut doc = Document::new();
    let (_, nested, part) = component(&mut doc);
    let (_, outer, _) = doc
        .make_component(&[NodeId::Instance(nested)])
        .expect("outer component");
    doc.open_explode_session(outer).expect("open the outer");
    doc.open_explode_session(nested).expect("open the inner");
    let on = Some(NodeId::Object(part));
    let id = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(on, 2.0, 0.0, 0.0));
    doc.close_explode_session().expect("close the inner");
    let inner = Some(NodeId::Instance(nested));
    assert_eq!(ends_on(&doc, id), vec![inner, inner]);
    doc.transform_selection(&[NodeId::Instance(nested)], &[], &along_x(1.0))
        .expect("move the inner placement");
    assert_ends(&doc, id, 1.0, 3.0);
    doc.close_explode_session().expect("close the outer");
    let placed = Some(NodeId::Instance(outer));
    assert_eq!(ends_on(&doc, id), vec![placed, placed]);
    doc.transform_instance(outer, &along_x(4.0))
        .expect("move the outer placement");
    assert_ends(&doc, id, 5.0, 7.0);
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_steps_round_trip(&mut doc, 7);
}

/// One whose part was deleted in the edit has nothing left to follow: it
/// stays detached, other end and all.
#[test]
fn an_annotation_on_a_part_deleted_in_the_edit_stays_detached() {
    let mut doc = Document::new();
    let p = build_box(&mut doc, 0.0);
    let q = build_box(&mut doc, 4.0);
    let (_, instance, _) = doc
        .make_component(&[NodeId::Object(p), NodeId::Object(q)])
        .expect("component");
    doc.open_explode_session(instance).expect("open");
    let across = dimension(
        &mut doc,
        at(Some(NodeId::Object(p)), 0.0, 0.0, 0.0),
        at(Some(NodeId::Object(q)), 6.0, 0.0, 0.0),
    );
    let on_q = note(&mut doc, at(Some(NodeId::Object(q)), 6.0, 2.0, 1.0));
    doc.delete_node(NodeId::Object(q)).expect("delete");
    let before = doc.annotations();
    doc.close_explode_session().expect("close");
    assert_eq!(doc.annotations(), before);
    for id in [across, on_q] {
        assert_eq!(doc.annotation_detached(id), Some(true));
    }
    assert_steps_round_trip(&mut doc, 4);
}

/// A component entered from an open group stays in the group, and moving
/// the group moves what is attached to the component.
#[test]
fn an_annotation_made_in_a_component_of_a_group_follows_the_group() {
    let mut doc = Document::new();
    let (_, instance, part) = component(&mut doc);
    let beside = build_box(&mut doc, 4.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(instance), NodeId::Object(beside)])
        .expect("group");
    doc.open_group_session(group).expect("open the group");
    doc.open_explode_session(instance)
        .expect("open the component");
    let on = Some(NodeId::Object(part));
    let id = dimension(&mut doc, at(on, 0.0, 0.0, 0.0), at(on, 2.0, 0.0, 0.0));
    doc.close_explode_session().expect("close the component");
    doc.close_group_session().expect("close the group");
    doc.transform_group(group, &along_x(2.0))
        .expect("move the group");
    assert_ends(&doc, id, 2.0, 4.0);
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_steps_round_trip(&mut doc, 6);
}

// ------------------------- a push beside a wall that is a little off square

/// The prism over `ring` (in the plane of its first three points), as a
/// fresh world object.
fn build_prism(doc: &mut Document, ring: &[Point3], depth: f64) -> ObjectId {
    let s = doc.add_sketch(Plane::from_polygon(&ring[..3]).expect("a plane"));
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..ring.len() {
        sk.add_segment(ring[i], ring[(i + 1) % ring.len()])
            .expect("outline segment");
    }
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, depth).expect("extrude").0
}

/// A 2 x 2 x 1 box whose right wall is turned out by `off` over its 2 m.
fn turned(doc: &mut Document, off: f64) -> ObjectId {
    let ring = [(0.0, 0.0), (2.0, 0.0), (2.0 + off, 2.0), (0.0, 2.0)];
    build_prism(doc, &ring.map(|(x, y)| Point3::new(x, y, 0.0)), 1.0)
}

/// A 2 x 2 x 1 box whose right wall leans in by `off` at the top.
fn leaning(doc: &mut Document, off: f64) -> ObjectId {
    let ring = [(0.0, 0.0), (2.0 + off, 0.0), (2.0, 1.0), (0.0, 1.0)];
    build_prism(doc, &ring.map(|(x, z)| Point3::new(x, 0.0, z)), -2.0)
}

fn face_to(doc: &Document, object: ObjectId, n: Vec3) -> FaceId {
    let faces = doc.object(object).expect("live object").faces();
    let mut faces = faces.iter().filter(|(_, f)| f.plane.normal().dot(n) > 0.99);
    faces.next().expect("a face that way").0
}

const FRONT: Vec3 = Vec3 {
    x: 0.0,
    y: -1.0,
    z: 0.0,
};
const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: 1.0,
};

/// Every annotation whose points the push leaves on the solid is on the one
/// result; one with a point on what was cut away is detached; undo and redo
/// restore all of them exactly.
#[test]
fn a_shallow_push_beside_a_wall_off_square_keeps_the_annotations_on_the_solid() {
    type Build = fn(&mut Document, f64) -> ObjectId;
    let rows: [(Build, Vec3, f64); 5] = [
        (turned, FRONT, 1e-4),
        (turned, FRONT, 1e-3),
        (leaning, UP, 5e-5),
        (leaning, UP, 1e-4),
        (leaning, UP, 1e-3),
    ];
    for (build, way, off) in rows {
        let mut doc = Document::new();
        let part = build(&mut doc, off);
        let other = build_box(&mut doc, 10.0);
        let on = Some(NodeId::Object(part));
        let far = note(&mut doc, at(on, 0.0, 2.0, 0.0));
        // Half way along the bottom of the wall beside the push.
        let wall_x = if way == UP {
            2.0 + off
        } else {
            2.0 + off / 2.0
        };
        let wall = note(&mut doc, at(on, wall_x, 1.0, 0.0));
        let back = dimension(
            &mut doc,
            at(on, 0.0, 2.0, 0.0),
            at(Some(NodeId::Object(other)), 10.0, 2.0, 0.0),
        );
        // The corner the push takes away.
        let cut = note(&mut doc, at(on, 0.0, 0.0, 1.0));
        let half_cut = dimension(&mut doc, at(on, 0.0, 0.0, 1.0), at(on, 0.0, 2.0, 0.0));
        let before = doc.annotations();

        let face = face_to(&doc, part, way);
        let object = doc.object(part).expect("live");
        assert!(object.push_pull_overshoots(face, -0.01), "{off}: a cut");
        let (made, _) = doc.push_pull_through(part, face, -0.01).expect("push");
        let [made] = made[..] else {
            panic!("one solid, got {made:?}")
        };
        let now = Some(NodeId::Object(made));
        for id in [far, wall] {
            assert_eq!(doc.annotation_detached(id), Some(false), "{off}");
            assert_eq!(ends_on(&doc, id), vec![now], "{off}");
        }
        assert_note(&doc, far, Point3::new(0.0, 2.0, 0.0), 1.0);
        assert_eq!(doc.annotation_detached(back), Some(false), "{off}");
        assert_eq!(
            ends_on(&doc, back),
            vec![now, Some(NodeId::Object(other))],
            "{off}"
        );
        for id in [cut, half_cut] {
            assert_eq!(doc.annotation_detached(id), Some(true), "{off}");
        }
        let after = doc.annotations();
        assert_undo_redo_exact(&mut doc, &before, &after);
    }
}

/// A 2 x 2 x 1 box from an imported mesh, corner `at` of its right wall
/// `off` out of that wall's plane.
fn bent(at: usize, off: f64) -> (Document, ObjectId) {
    let corner = |i: u8| {
        let bit = |b: bool| f64::from(u8::from(b));
        let (right, back) = (matches!(i % 4, 1 | 2), i % 4 > 1);
        Point3::new(2.0 * bit(right), 2.0 * bit(back), bit(i > 3))
    };
    let mut positions: Vec<Point3> = (0..8).map(corner).collect();
    positions[at].x += off;
    let none = kernel::serialize::NO_MATERIAL;
    let mesh = MeshRecipe {
        name: "box".into(),
        positions,
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![none; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![vec![]; 6],
        base_material: none,
        tags: vec![],
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: vec![],
        tags: vec![],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).expect("the box is taken in");
    let id = doc.visible_object_ids()[0];
    (doc, id)
}

/// The same beside a wall with one corner a few nanometers off, whichever
/// corner it is: a file's rounding.
#[test]
fn a_push_beside_a_wall_with_one_corner_off_keeps_the_annotations_on_the_solid() {
    for (off, distance) in [(5e-9, -0.3), (2e-8, -1.0)] {
        let mut cuts = 0;
        for (at_corner, off) in [1, 2, 5, 6].into_iter().flat_map(|c| [(c, off), (c, -off)]) {
            let (mut doc, part) = bent(at_corner, off);
            let far = note(&mut doc, at(Some(NodeId::Object(part)), 0.0, 2.0, 0.0));
            let face = face_to(&doc, part, FRONT);
            let object = doc.object(part).expect("live");
            if !object.push_pull_overshoots(face, distance) {
                continue;
            }
            cuts += 1;
            let before = doc.annotations();
            let (made, _) = doc.push_pull_through(part, face, distance).expect("push");
            let tag = format!("corner {at_corner} off {off:e}");
            assert_eq!(made.len(), 1, "{tag}");
            assert_eq!(doc.annotation_detached(far), Some(false), "{tag}");
            assert_eq!(ends_on(&doc, far), vec![Some(NodeId::Object(made[0]))]);
            let after = doc.annotations();
            assert_undo_redo_exact(&mut doc, &before, &after);
        }
        assert!(cuts > 0, "{off:e}: no push here is a cut");
    }
}

/// A radius dimension stands on a rim of facets when their corners are on
/// its circle, wherever between two of them its point is.
#[test]
fn a_shallow_push_beside_a_wall_off_square_keeps_a_radius_on_a_rim() {
    let mut doc = Document::new();
    let part = turned(&mut doc, 1e-3);
    let center = Point3::new(1.0, 1.0, 1.0);
    let rim = |a: f64| {
        let (sin, cos) = (kernel::trig::sin(a), kernel::trig::cos(a));
        center + Vec3::new(0.3 * cos, 0.3 * sin, 0.0)
    };
    let corners: Vec<Point3> = (0..12).map(|i| rim(f64::from(i) * PI / 6.0)).collect();
    let top = Plane::from_point_normal(center, UP).unwrap();
    doc.draft(top, None, &[part], "Circle", |s| {
        for i in 0..12 {
            s.add_segment(corners[i], corners[(i + 1) % 12])?;
        }
        Ok(())
    })
    .expect("a circle on the top");
    let radius = doc
        .add_radial_dimension(
            Anchor {
                node: Some(NodeId::Object(part)),
                point: rim(PI / 12.0),
            },
            RadialKind::Radius,
            CapturedCurve {
                center,
                radius: 0.3,
                plane: top,
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("radius");
    let before = doc.annotations();
    let face = face_to(&doc, part, FRONT);
    let (made, _) = doc.push_pull_through(part, face, -0.01).expect("push");
    assert_eq!(doc.annotation_detached(radius), Some(false));
    assert_eq!(ends_on(&doc, radius), vec![Some(NodeId::Object(made[0]))]);
    let after = doc.annotations();
    assert_undo_redo_exact(&mut doc, &before, &after);
}

/// A push past the far wall makes other solids of the source, and what was
/// attached to it is detached.
#[test]
fn a_push_through_the_far_wall_still_detaches_annotations() {
    let mut doc = Document::new();
    let part = turned(&mut doc, 1e-3);
    // A slot across the middle of the top, pushed out through the bottom.
    let ring = [(0.5, 0.5), (1.5, 0.5), (1.5, 1.5), (0.5, 1.5)];
    let ring = ring.map(|(x, y)| Point3::new(x, y, 1.0));
    let top = Plane::from_point_normal(ring[0], UP).unwrap();
    doc.draft(top, None, &[part], "Rectangle", |s| {
        for i in 0..4 {
            s.add_segment(ring[i], ring[(i + 1) % 4])?;
        }
        Ok(())
    })
    .expect("a square on the top");
    let id = note(&mut doc, at(Some(NodeId::Object(part)), 0.0, 2.0, 0.0));
    let object = doc.object(part).expect("live");
    let square = object
        .faces()
        .iter()
        .find(|(f, _)| object.is_flat_sub_face(*f))
        .expect("the square")
        .0;
    doc.push_pull_through(part, square, -1.5).expect("a hole");
    assert_eq!(doc.annotation_detached(id), Some(true));
}

/// In a group, the push beside the off wall commits, as the push in place
/// did, and what it makes stands where the source stood in the group. A push
/// that reaches the far wall is refused there, as ever.
#[test]
fn a_shallow_push_beside_a_wall_off_square_stays_in_its_group() {
    let mut doc = Document::new();
    let part = turned(&mut doc, 1e-3);
    let other = build_box(&mut doc, 10.0);
    let members = [NodeId::Object(part), NodeId::Object(other)];
    let (group, _) = doc.group_nodes(&members).expect("group");
    let id = note(&mut doc, at(Some(members[0]), 0.0, 2.0, 0.0));
    let before = (doc.annotations(), doc.state_hash());

    let front = face_to(&doc, part, FRONT);
    assert_eq!(
        doc.push_pull_through(part, front, -5.0).unwrap_err(),
        DocumentError::GroupedOperand
    );
    let (made, change) = doc.push_pull_through(part, front, -0.01).expect("push");
    assert_eq!(made.len(), 1);
    assert!(change.groups_touched.contains(&group));
    let now = vec![NodeId::Object(made[0]), NodeId::Object(other)];
    assert_eq!(doc.group_members(group), Some(now.clone()));
    assert_eq!(doc.node_parent(now[0]), Some(group));
    assert_eq!(ends_on(&doc, id), vec![Some(now[0])]);
    assert_eq!(doc.annotation_detached(id), Some(false));
    let after = (doc.annotations(), doc.state_hash());
    for _ in 0..2 {
        doc.undo().expect("undo");
        assert_eq!(doc.group_members(group), Some(members.to_vec()));
        assert_eq!((doc.annotations(), doc.state_hash()), before);
        doc.redo().expect("redo");
        assert_eq!(doc.group_members(group), Some(now.clone()));
        assert_eq!((doc.annotations(), doc.state_hash()), after);
    }
    Document::load(&doc.save()).expect("the saved document reopens");
}

/// The same for a part in a group inside a component.
#[test]
fn a_shallow_push_of_a_grouped_part_of_a_component_stays_in_its_group() {
    let mut doc = Document::new();
    let part = turned(&mut doc, 1e-3);
    let other = build_box(&mut doc, 10.0);
    let members = [NodeId::Object(part), NodeId::Object(other)];
    let (group, _) = doc.group_nodes(&members).expect("group");
    let (component, instance, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("component");
    let id = note(
        &mut doc,
        at(Some(NodeId::Instance(instance)), 0.0, 2.0, 0.0),
    );
    let nodes = doc.def_member_nodes(component);
    let before = doc.state_hash();

    let front = face_to(&doc, part, FRONT);
    let (made, _) = doc
        .push_pull_through_in_component(component, part, front, -0.01)
        .expect("push");
    let now = vec![NodeId::Object(made[0]), NodeId::Object(other)];
    assert_eq!(doc.group_members(group), Some(now.clone()));
    assert_eq!(doc.node_parent(now[0]), Some(group));
    assert_eq!(doc.def_member_nodes(component), nodes);
    assert_eq!(doc.annotation_detached(id), Some(false));
    let after = doc.state_hash();
    for _ in 0..2 {
        doc.undo().expect("undo");
        assert_eq!(doc.group_members(group), Some(members.to_vec()));
        assert_eq!(doc.state_hash(), before);
        doc.redo().expect("redo");
        assert_eq!(doc.group_members(group), Some(now.clone()));
        assert_eq!(doc.state_hash(), after);
    }
    Document::load(&doc.save()).expect("the saved document reopens");
}

/// Made while a group or a component is open, at its top or in a group
/// inside it, the result is there when the edit closes, and so is what was
/// attached to it.
#[test]
fn a_shallow_push_in_an_open_edit_is_there_after_the_close() {
    for nested in [false, true] {
        for in_component in [false, true] {
            let mut doc = Document::new();
            let part = turned(&mut doc, 1e-3);
            let beside = build_box(&mut doc, 10.0);
            let mut top = NodeId::Object(part);
            if nested {
                let more = build_box(&mut doc, 20.0);
                let (g, _) = doc
                    .group_nodes(&[top, NodeId::Object(more)])
                    .expect("group");
                top = NodeId::Group(g);
            }
            let (group, _) = doc
                .group_nodes(&[top, NodeId::Object(beside)])
                .expect("group");
            let mut instance = None;
            if in_component {
                doc.ungroup(group).expect("ungroup");
                let made = doc
                    .make_component(&[top, NodeId::Object(beside)])
                    .expect("component");
                instance = Some(made.1);
                doc.open_explode_session(made.1).expect("open");
            } else {
                doc.open_group_session(group).expect("open");
            }
            let id = note(&mut doc, at(Some(NodeId::Object(part)), 0.0, 2.0, 0.0));
            let front = face_to(&doc, part, FRONT);
            let (made, _) = doc.push_pull_through(part, front, -0.01).expect("push");
            assert_eq!(doc.annotation_detached(id), Some(false));
            let now = NodeId::Object(made[0]);
            if in_component {
                doc.close_explode_session().expect("close");
            } else {
                doc.close_group_session().expect("close");
            }
            assert_eq!(doc.annotation_detached(id), Some(false));
            match (nested, instance) {
                (true, _) => {
                    let NodeId::Group(g) = top else {
                        unreachable!()
                    };
                    assert_eq!(doc.node_parent(now), Some(g));
                    let held = doc.group_members(g).expect("live group");
                    assert!(held.contains(&now) && held.len() == 2, "{held:?}");
                }
                (false, None) => {
                    let held = doc.group_members(group).expect("live group");
                    assert!(held.contains(&now) && held.len() == 2, "{held:?}");
                }
                (false, Some(_)) => {}
            }
            let on = instance.map_or(now, NodeId::Instance);
            assert_eq!(ends_on(&doc, id), vec![Some(on)]);
            let closed = (doc.annotations(), doc.state_hash());
            doc.undo().expect("undo the close");
            doc.undo().expect("undo the push");
            assert_eq!(ends_on(&doc, id), vec![Some(NodeId::Object(part))]);
            assert_eq!(doc.annotation_detached(id), Some(false));
            doc.redo().expect("redo the push");
            doc.redo().expect("redo the close");
            assert_eq!((doc.annotations(), doc.state_hash()), closed);
            Document::load(&doc.save()).expect("the saved document reopens");
        }
    }
}

// ------------------- drawing on a face pushed beside a wall off square

/// The two ends of a drawn line, in nanometers.
type Line = [[i64; 3]; 2];

const NO_LINES: Vec<Line> = Vec::new();

/// The lines of the live sketches `object` owns, or that nothing owns when
/// it is `None`, each end to the nanometer, in order.
fn lines_of(doc: &Document, object: Option<ObjectId>) -> Vec<Line> {
    let sketches = match object {
        Some(o) => doc.object_owned_sketches(o),
        None => {
            let held: Vec<_> = doc
                .visible_object_ids()
                .into_iter()
                .flat_map(|o| doc.object_owned_sketches(o))
                .collect();
            let all = doc.visible_sketch_ids().into_iter();
            all.filter(|s| !held.contains(s)).collect()
        }
    };
    let nano = |v: f64| (v * 1e9).round() as i64;
    let mut lines: Vec<Line> = Vec::new();
    for s in sketches {
        let sk = doc.sketch(s).expect("live sketch");
        for e in sk.edges().values() {
            let mut ends = [e.from, e.to].map(|v| {
                let p = sk.vertices()[v].position;
                [nano(p.x), nano(p.y), nano(p.z)]
            });
            ends.sort_unstable();
            lines.push(ends);
        }
    }
    lines.sort_unstable();
    lines
}

/// Draws `lines` on the front (y = 0) of `part`, in one go.
fn draw_on_front(doc: &mut Document, part: ObjectId, lines: &[[(f64, f64); 2]]) {
    let front = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), FRONT).unwrap();
    doc.draft(front, None, &[part], "Line", |s| {
        for line in lines {
            let [a, b] = line.map(|(x, z)| Point3::new(x, 0.0, z));
            s.add_segment(a, b)?;
        }
        Ok(())
    })
    .expect("lines on the front");
}

/// The front face whose outline holds a corner at `x`.
fn front_at(doc: &Document, part: ObjectId, x: f64) -> FaceId {
    let object = doc.object(part).expect("live");
    let holds = |f: &kernel::topo::Face| {
        f.plane.normal().dot(FRONT) > 0.99
            && f.plane.signed_distance(Point3::new(x, 0.0, 0.0)).abs() < 1e-6
            && object
                .loop_positions(f.outer_loop)
                .any(|p| (p.x - x).abs() < 1e-6)
    };
    let mut faces = object.faces().iter().filter(|(_, f)| holds(f));
    faces.next().expect("a front face there").0
}

/// Drawing on the pushed face ends where the push in place puts it, on the
/// solid the push leaves; the drawing on any other face stays. Undo and redo
/// restore both exactly.
#[test]
fn drawing_moves_with_a_face_pushed_beside_a_wall_off_square() {
    let whole: &[[(f64, f64); 2]] = &[[(0.5, 0.3), (1.2, 0.6)], [(1.2, 0.6), (1.6, 0.2)]];
    // On both prongs of a fork, in one drawing: only one prong is pushed.
    let split: &[[(f64, f64); 2]] = &[[(0.2, 0.3), (0.7, 0.6)], [(2.2, 0.3), (2.7, 0.6)]];
    for off in [1e-4, 1e-3] {
        for fork in [false, true] {
            let mut doc = Document::new();
            let (part, right) = if fork {
                let ring = [
                    (0.0, 0.0),
                    (1.0, 0.0),
                    (1.0, 1.0),
                    (2.0, 1.0),
                    (2.0, 0.0),
                    (3.0, 0.0),
                    (3.0 + off, 2.0),
                    (0.0, 2.0),
                ];
                let ring = ring.map(|(x, y)| Point3::new(x, y, 0.0));
                (build_prism(&mut doc, &ring, 1.0), 3.0)
            } else {
                (turned(&mut doc, off), 2.0)
            };
            draw_on_front(&mut doc, part, if fork { split } else { whole });
            let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), UP).unwrap();
            doc.draft(top, None, &[part], "Line", |s| {
                s.add_segment(Point3::new(0.3, 1.2, 1.0), Point3::new(0.8, 1.7, 1.0))?;
                Ok(())
            })
            .expect("a line on the top");
            let drawn = lines_of(&doc, Some(part));
            assert_eq!(drawn.len(), 3);
            assert_eq!(lines_of(&doc, None), NO_LINES);
            let before = doc.state_hash();

            let face = front_at(&doc, part, right);
            let distance = -0.01;
            let mut in_place = doc.clone();
            in_place
                .apply_object_op(part, KernelOp::PushPull { face, distance })
                .expect("the push in place");
            let want = lines_of(&in_place, Some(part));
            assert_ne!(want, drawn, "the drawing on the face moves");

            let object = doc.object(part).expect("live");
            assert!(object.push_pull_overshoots(face, distance), "a cut");
            let (made, _) = doc.push_pull_through(part, face, distance).expect("push");
            assert_eq!(made.len(), 1);
            assert_eq!(lines_of(&doc, Some(made[0])), want, "off {off} fork {fork}");
            assert_eq!(lines_of(&doc, None), NO_LINES, "nothing is left behind");
            let after = doc.state_hash();
            for _ in 0..2 {
                doc.undo().expect("undo");
                assert_eq!(lines_of(&doc, Some(part)), drawn);
                assert_eq!(lines_of(&doc, None), NO_LINES);
                assert_eq!(doc.state_hash(), before);
                doc.redo().expect("redo");
                assert_eq!(lines_of(&doc, Some(made[0])), want);
                assert_eq!(lines_of(&doc, None), NO_LINES);
                assert_eq!(doc.state_hash(), after);
            }
            Document::load(&doc.save()).expect("the saved document reopens");
        }
    }
}

/// The same for a part inside a component.
#[test]
fn drawing_on_a_part_of_a_component_moves_with_its_pushed_face() {
    let mut doc = Document::new();
    let part = turned(&mut doc, 1e-3);
    draw_on_front(&mut doc, part, &[[(0.5, 0.3), (1.2, 0.6)]]);
    let (component, _, _) = doc
        .make_component(&[NodeId::Object(part)])
        .expect("component");
    let drawn = lines_of(&doc, Some(part));
    let front = face_to(&doc, part, FRONT);
    let (made, _) = doc
        .push_pull_through_in_component(component, part, front, -0.01)
        .expect("push");
    let moved = vec![[
        [500_000_000, 10_000_000, 300_000_000],
        [1_200_000_000, 10_000_000, 600_000_000],
    ]];
    assert_eq!(lines_of(&doc, Some(made[0])), moved);
    doc.undo().expect("undo");
    assert_eq!(lines_of(&doc, Some(part)), drawn);
    doc.redo().expect("redo");
    assert_eq!(lines_of(&doc, Some(made[0])), moved);
}

/// A push past other material cuts the face away, and drawing on it is left
/// where it was.
#[test]
fn drawing_on_a_face_pushed_through_the_far_wall_stays() {
    let mut doc = Document::new();
    let ring = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (2.0, 1.0),
        (2.001, 2.0),
        (0.0, 2.0),
    ];
    let ring = ring.map(|(x, y)| Point3::new(x, y, 0.0));
    let part = build_prism(&mut doc, &ring, 1.0);
    draw_on_front(&mut doc, part, &[[(0.2, 0.3), (0.7, 0.6)]]);
    let drawn = lines_of(&doc, Some(part));
    let face = front_at(&doc, part, 1.0);
    let (made, _) = doc.push_pull_through(part, face, -2.5).expect("a cut");
    for o in made {
        assert_eq!(lines_of(&doc, Some(o)), NO_LINES);
    }
    assert_eq!(lines_of(&doc, None), drawn);
}

/// Beside a rounded edge the push is made on the solid without the round, and
/// keeps the same: the group, the annotations and the drawing.
#[test]
fn a_push_beside_a_round_and_a_slanted_wall_keeps_what_a_push_in_place_keeps() {
    let mut doc = Document::new();
    // The right wall falls well inside the push: only the boolean makes it.
    let part = turned(&mut doc, -0.6);
    let other = build_box(&mut doc, 10.0);
    let object = doc.object(part).expect("live");
    let edge = object.edges().keys().find(|&e| {
        let (a, b) = object.edge_endpoints(e).expect("ends");
        a.y.abs() + b.y.abs() < 1e-9 && a.z > 0.5 && b.z > 0.5
    });
    let round = BlendSpec {
        pick: None,
        edges: vec![edge.expect("the front top edge")],
        profile: BlendProfile::Round {
            radius: 0.1,
            segments: 6,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(part, &round).expect("a round");
    draw_on_front(&mut doc, part, &[[(0.5, 0.3), (1.2, 0.6)]]);
    let members = [NodeId::Object(part), NodeId::Object(other)];
    let (group, _) = doc.group_nodes(&members).expect("group");
    let id = note(&mut doc, at(Some(members[0]), 0.0, 2.0, 0.0));
    let before = (doc.annotations(), lines_of(&doc, Some(part)));

    let front = face_to(&doc, part, FRONT);
    let made = match doc.push_pull_near_blend(PushSite::World, part, front, -0.3) {
        Ok(BlendPush::Through(made, _)) => made,
        other => panic!("expected a cut, got {other:?}"),
    };
    assert_eq!(made.len(), 1);
    let now = NodeId::Object(made[0]);
    assert_eq!(doc.node_parent(now), Some(group));
    assert_eq!(doc.annotation_detached(id), Some(false));
    assert_eq!(ends_on(&doc, id), vec![Some(now)]);
    let moved = vec![[
        [500_000_000, 300_000_000, 300_000_000],
        [1_200_000_000, 300_000_000, 600_000_000],
    ]];
    assert_eq!(lines_of(&doc, Some(made[0])), moved);
    assert_eq!(lines_of(&doc, None), NO_LINES);
    let after = doc.annotations();
    for _ in 0..2 {
        doc.undo().expect("undo");
        assert_eq!(doc.group_members(group), Some(members.to_vec()));
        assert_eq!((doc.annotations(), lines_of(&doc, Some(part))), before);
        doc.redo().expect("redo");
        assert_eq!(doc.node_parent(now), Some(group));
        assert_eq!(doc.annotations(), after);
        assert_eq!(lines_of(&doc, Some(made[0])), moved);
    }
}
