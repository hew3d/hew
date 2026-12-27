//! `Document::insert_generated_object`: a solid built outside the document
//! becomes a world Object in one undoable step, with no sketch behind it
//! and nothing else changed, and a group session takes it in at close.

use kernel::{Document, NodeId, Object, Plane, Point3, Profile, Vec3, WatertightState};

fn cube_at(x: f64) -> Object {
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let ring = vec![
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 1.0, 0.0, 0.0),
        Point3::new(x + 1.0, 1.0, 0.0),
        Point3::new(x, 1.0, 0.0),
    ];
    let profile = Profile::new(plane, ring, vec![]).unwrap();
    Object::from_extrusion(&profile, 1.0).unwrap()
}

#[test]
fn inserting_is_one_undo_step_that_leaves_nothing_behind() {
    let mut doc = Document::new();
    let empty = doc.save();
    let depth = doc.undo_depth();

    let (id, change) = doc.insert_generated_object(cube_at(0.0), "Extrude");

    assert_eq!(change.objects_touched, vec![id]);
    assert_eq!(doc.undo_depth(), depth + 1);
    assert_eq!(doc.visible_object_ids(), vec![id]);
    assert!(doc.sketch_ids().is_empty());
    assert_eq!(
        doc.object(id).unwrap().watertight(),
        WatertightState::Watertight
    );
    let made = doc.save();

    doc.undo().expect("undo");
    assert_eq!(doc.save(), empty, "undo is byte-identical");
    doc.redo().expect("redo");
    assert_eq!(doc.save(), made, "redo is byte-identical");
}

#[test]
fn a_solid_touching_another_stays_separate() {
    let mut doc = Document::new();
    let (a, _) = doc.insert_generated_object(cube_at(0.0), "Extrude");
    let (b, _) = doc.insert_generated_object(cube_at(1.0), "Extrude");
    assert_ne!(a, b);
    assert_eq!(doc.visible_object_ids().len(), 2);
    assert_eq!(doc.object(a).unwrap().faces().len(), 6);
}

#[test]
fn a_group_session_takes_the_inserted_solid_in_at_close() {
    let mut doc = Document::new();
    let (a, _) = doc.insert_generated_object(cube_at(0.0), "Extrude");
    let (b, _) = doc.insert_generated_object(cube_at(2.0), "Extrude");
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    doc.open_group_session(group).expect("open");

    let (c, _) = doc.insert_generated_object(cube_at(4.0), "Extrude");
    doc.close_group_session().expect("close");

    let members = doc.group_members(group).expect("group");
    assert!(members.contains(&NodeId::Object(c)), "{members:?}");
    assert_eq!(members.len(), 3);
}
