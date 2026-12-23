//! Resize model (`Document::rescale_document`, `Document::rescale_session`)
//! carries the dimensions and leader text anchored to what it scales,
//! exactly as `Document::transform_object` does for the same scale, and
//! undo/redo restore the anchors with the geometry.

use kernel::{
    Anchor, Annotation, AnnotationId, Document, NodeId, ObjectId, Plane, Point3, Transform, Vec3,
};

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane")
}

/// A unit box with its base corners at (1,1)..(2,2).
fn unit_box(doc: &mut Document) -> ObjectId {
    let s = doc.add_sketch(ground());
    let c = [
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(2.0, 1.0, 0.0),
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(1.0, 2.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
    let r = doc.extrudable_regions(s).expect("regions")[0];
    doc.extrude_region(s, r, 1.0).expect("extrude").0
}

fn on(node: NodeId, x: f64, y: f64) -> Anchor {
    Anchor {
        node: Some(node),
        point: Point3::new(x, y, 0.0),
    }
}

/// A dimension along the box's front edge, (1,1)-(2,1), and a leader at
/// its corner (2,2).
fn annotate(doc: &mut Document, node: NodeId) -> (AnnotationId, AnnotationId) {
    let dim = doc
        .add_linear_dimension(
            on(node, 1.0, 1.0),
            on(node, 2.0, 1.0),
            Vec3::new(0.0, -0.5, 0.0),
            ground(),
            None,
        )
        .unwrap();
    let leader = doc
        .add_leader_text(on(node, 2.0, 2.0), Vec3::new(0.5, 0.5, 0.0), "Oak".into())
        .unwrap();
    (dim, leader)
}

fn dim_ends(doc: &Document, id: AnnotationId) -> (Point3, Point3) {
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension { a, b, .. } => (a.point, b.point),
        other => panic!("not a linear dimension: {other:?}"),
    }
}

fn leader_point(doc: &Document, id: AnnotationId) -> Point3 {
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => anchor.point,
        other => panic!("not leader text: {other:?}"),
    }
}

fn near(p: Point3, x: f64, y: f64) -> bool {
    p.approx_eq(Point3::new(x, y, 0.0), 1e-9)
}

fn has_vertex(doc: &Document, o: ObjectId, x: f64, y: f64) -> bool {
    doc.object(o)
        .unwrap()
        .vertices()
        .values()
        .any(|v| near(v.position, x, y) && v.position.z.abs() < 1e-9)
}

fn assert_carried(doc: &Document, dim: AnnotationId, leader: AnnotationId, s: f64, at: (f64, f64)) {
    // Points map as p -> at + s (p - at).
    let m = |x: f64, y: f64| (at.0 + s * (x - at.0), at.1 + s * (y - at.1));
    let (a, b) = dim_ends(doc, dim);
    let (ax, ay) = m(1.0, 1.0);
    let (bx, by) = m(2.0, 1.0);
    assert!(
        near(a, ax, ay) && near(b, bx, by),
        "dimension left at {a:?}-{b:?}, expected ({ax},{ay})-({bx},{by})"
    );
    let (lx, ly) = m(2.0, 2.0);
    let l = leader_point(doc, leader);
    assert!(
        near(l, lx, ly),
        "leader left at {l:?}, expected ({lx},{ly})"
    );
    assert_eq!(doc.annotation_detached(dim), Some(false));
    assert_eq!(doc.annotation_detached(leader), Some(false));
}

#[test]
fn control_transform_object_carries_the_annotations() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (dim, leader) = annotate(&mut doc, NodeId::Object(o));
    doc.transform_object(o, &Transform::uniform_scale(3.0))
        .unwrap();
    assert_carried(&doc, dim, leader, 3.0, (0.0, 0.0));
}

#[test]
fn rescale_document_carries_annotations_on_an_object_with_undo_and_redo() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (dim, leader) = annotate(&mut doc, NodeId::Object(o));
    doc.rescale_document(3.0).unwrap();
    assert!(has_vertex(&doc, o, 3.0, 3.0) && has_vertex(&doc, o, 6.0, 3.0));
    assert_carried(&doc, dim, leader, 3.0, (0.0, 0.0));

    doc.undo().unwrap();
    assert_carried(&doc, dim, leader, 1.0, (0.0, 0.0));
    doc.redo().unwrap();
    assert_carried(&doc, dim, leader, 3.0, (0.0, 0.0));

    // And the carried anchors are what a save keeps.
    let loaded = Document::load(&doc.save()).unwrap();
    let ids: Vec<AnnotationId> = loaded
        .annotations()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let dim2 = ids
        .iter()
        .copied()
        .find(|&id| {
            matches!(
                loaded.annotation(id),
                Some(Annotation::LinearDimension { .. })
            )
        })
        .unwrap();
    let (a, b) = dim_ends(&loaded, dim2);
    assert!(near(a, 3.0, 3.0) && near(b, 6.0, 3.0));
}

#[test]
fn rescale_document_carries_annotations_on_an_instance() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (_, i, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (dim, leader) = annotate(&mut doc, NodeId::Instance(i));
    doc.rescale_document(2.0).unwrap();
    assert_carried(&doc, dim, leader, 2.0, (0.0, 0.0));
    doc.undo().unwrap();
    assert_carried(&doc, dim, leader, 1.0, (0.0, 0.0));
}

#[test]
fn rescale_session_carries_annotations_on_a_member_of_the_open_group() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let (dim, leader) = annotate(&mut doc, NodeId::Object(o));
    doc.open_group_session(g).unwrap();
    doc.rescale_session(3.0, Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    assert!(has_vertex(&doc, o, 4.0, 1.0));
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));
    doc.undo().unwrap();
    assert_carried(&doc, dim, leader, 1.0, (1.0, 1.0));
    doc.redo().unwrap();
    doc.close_group_session().unwrap();
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));
}

#[test]
fn rescale_document_carries_annotations_on_a_group() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let (dim, leader) = annotate(&mut doc, NodeId::Group(g));
    doc.rescale_document(2.0).unwrap();
    assert_carried(&doc, dim, leader, 2.0, (0.0, 0.0));
    doc.undo().unwrap();
    assert_carried(&doc, dim, leader, 1.0, (0.0, 0.0));
    doc.redo().unwrap();
    assert_carried(&doc, dim, leader, 2.0, (0.0, 0.0));
}

/// A member group of the open component edit is surfaced into the world,
/// and an annotation may name it. A resize in the edit scales the group's
/// leaves, so the anchor rides along, exactly as in a group edit.
#[test]
fn rescale_session_carries_annotations_on_a_surfaced_member_group_of_a_component() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let (_, i, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    doc.open_explode_session(i).unwrap();
    let (dim, leader) = annotate(&mut doc, NodeId::Group(g));
    let ch = doc
        .rescale_session(3.0, Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    assert!(has_vertex(&doc, o, 4.0, 4.0), "the group's box scaled");
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));
    assert!(ch.groups_touched.contains(&g));
    doc.undo().unwrap();
    assert_carried(&doc, dim, leader, 1.0, (1.0, 1.0));
    doc.redo().unwrap();
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));
}

/// A nested instance of the open component edit is surfaced into the
/// world, and an annotation may name it. A resize in the edit scales it,
/// so the anchor rides along.
#[test]
fn rescale_session_carries_annotations_on_a_surfaced_member_instance_of_a_component() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (_, inner, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (_, outer, _) = doc.make_component(&[NodeId::Instance(inner)]).unwrap();
    doc.open_explode_session(outer).unwrap();
    let si = doc
        .session_direct_members()
        .unwrap()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .expect("a surfaced member instance");
    let (dim, leader) = annotate(&mut doc, NodeId::Instance(si));
    doc.rescale_session(3.0, Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));
    doc.undo().unwrap();
    assert_carried(&doc, dim, leader, 1.0, (1.0, 1.0));
}

/// An annotation anchored to the group a group edit has open is detached
/// while the group is hidden for the edit. A resize in the edit scales
/// everything the group holds, so the anchor rides along all the same, as
/// it does when the whole group is scaled from outside
/// (`rescale_document_carries_annotations_on_a_group`): the close
/// reattaches it at its scaled point, not at the point it had before the
/// resize. Undo and redo of the whole edit restore both, and a save keeps
/// the carried anchor.
#[test]
fn rescale_session_carries_annotations_on_the_open_group_itself() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let (dim, leader) = annotate(&mut doc, NodeId::Group(g));
    doc.open_group_session(g).unwrap();
    doc.rescale_session(3.0, Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    doc.close_group_session().unwrap();
    assert!(has_vertex(&doc, o, 4.0, 4.0), "the group's box scaled");
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));

    for _ in 0..3 {
        doc.undo().unwrap();
    }
    assert!(has_vertex(&doc, o, 2.0, 2.0), "undo restored the box");
    assert_carried(&doc, dim, leader, 1.0, (1.0, 1.0));
    for _ in 0..3 {
        doc.redo().unwrap();
    }
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));

    let loaded = Document::load(&doc.save()).unwrap();
    let (id, _, detached) = loaded
        .annotations()
        .into_iter()
        .find(|(id, _, _)| matches!(loaded.annotation(*id), Some(Annotation::LeaderText { .. })))
        .unwrap();
    assert!(!detached);
    let l = leader_point(&loaded, id);
    assert!(near(l, 4.0, 4.0), "saved leader at {l:?}");
}

/// An annotation anchored to the instance a component edit has open names
/// content the edit's resize scales. It rides along, as it does when the
/// whole instance's content is scaled from outside: after the close it is
/// at its scaled point, not where the content used to be. Undo and redo of
/// the whole edit restore both, and a save keeps the carried anchor.
#[test]
fn rescale_session_carries_annotations_on_the_entered_instance() {
    let mut doc = Document::new();
    let o = unit_box(&mut doc);
    let (_, i, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (dim, leader) = annotate(&mut doc, NodeId::Instance(i));
    doc.open_explode_session(i).unwrap();
    doc.rescale_session(3.0, Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    doc.close_explode_session().unwrap();
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));

    for _ in 0..3 {
        doc.undo().unwrap();
    }
    assert_carried(&doc, dim, leader, 1.0, (1.0, 1.0));
    for _ in 0..3 {
        doc.redo().unwrap();
    }
    assert_carried(&doc, dim, leader, 3.0, (1.0, 1.0));

    let loaded = Document::load(&doc.save()).unwrap();
    let (id, _, detached) = loaded
        .annotations()
        .into_iter()
        .find(|(id, _, _)| matches!(loaded.annotation(*id), Some(Annotation::LeaderText { .. })))
        .unwrap();
    assert!(!detached);
    let l = leader_point(&loaded, id);
    assert!(near(l, 4.0, 4.0), "saved leader at {l:?}");
}
