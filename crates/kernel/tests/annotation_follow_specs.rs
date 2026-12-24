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
//! - an annotation attached to a part while its component is open detaches
//!   visibly when the edit closes, and undo of the close re-attaches it.

use kernel::{
    Anchor, Annotation, AnnotationId, CapturedCurve, ComponentId, Document, InstanceId, NodeId,
    ObjectId, Plane, Point3, RadialKind, Transform, Vec3,
};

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

#[test]
fn a_leader_on_a_part_of_an_open_component_detaches_when_the_edit_closes() {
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
    assert_eq!(doc.annotation_detached(on_part), Some(true));
    assert_eq!(doc.annotation_detached(on_made), Some(true));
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
fn a_leader_on_a_nested_placement_detaches_when_the_edit_closes() {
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
    assert_eq!(doc.annotation_detached(id), Some(true));

    doc.undo().expect("undo the close");
    assert_eq!(doc.annotation_detached(id), Some(false));
    doc.redo().expect("redo the close");
    assert_eq!(doc.annotation_detached(id), Some(true));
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

/// A leader on a part detaches when the edit closes. Reopened and resized,
/// the part takes the leader along, and it stays detached.
#[test]
fn a_component_resize_carries_a_leader_detached_by_an_earlier_close() {
    let mut doc = Document::new();
    let (_, instance, part) = component(&mut doc);
    doc.open_explode_session(instance).expect("open");
    let id = note(&mut doc, at(Some(NodeId::Object(part)), 2.0, 2.0, 1.0));
    doc.close_explode_session().expect("close");
    assert_eq!(doc.annotation_detached(id), Some(true));

    doc.open_explode_session(instance).expect("open again");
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
/// placements a leader detached by an earlier close cannot be told apart as
/// the entered one's: a resize from the other placement leaves it where it
/// is, and it stays detached.
#[test]
fn a_component_resize_leaves_a_detached_leader_when_the_part_has_two_placements() {
    let mut doc = Document::new();
    let (component, first, part) = component(&mut doc);
    let (second, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    doc.open_explode_session(first).expect("open the first");
    let id = note(&mut doc, at(Some(NodeId::Object(part)), 2.0, 2.0, 1.0));
    doc.close_explode_session().expect("close");
    assert_eq!(doc.annotation_detached(id), Some(true));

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
    let (component, first, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("component");
    let (second, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    doc.open_explode_session(first).expect("open the first");
    let on_part = note(&mut doc, at(Some(NodeId::Object(part)), 2.0, 2.0, 1.0));
    let on_group = note(&mut doc, at(Some(NodeId::Group(group)), 0.0, 2.0, 1.0));
    doc.close_explode_session().expect("close");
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
