//! Looking into a group or a component is not an edit: what an undo left to
//! redo stays there until something in the document really changes.
//!
//! The contract under test:
//! - opening and closing an edit keeps the redo steps, nested edits too;
//! - Redo steps back out of whatever was only looked into and lands exactly
//!   where a redo without the look would have;
//! - the first real change clears the redo steps, as anywhere else;
//! - undo and redo go on round-tripping, and the saved state stays
//!   reachable.

use kernel::{
    CompoundMeta, Document, GroupId, HistoryBudget, InstanceId, NodeId, ObjectId, Plane, Point3,
    SketchId, Transform, Vec3,
};

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

fn draw_square(doc: &mut Document, s: SketchId, x0: f64) {
    let corners = [
        Point3::new(x0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 1.0, 0.0),
        Point3::new(x0, 1.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(corners[i], corners[(i + 1) % 4])
            .expect("segment");
    }
}

fn build_box(doc: &mut Document, x0: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    draw_square(doc, s, x0);
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, 1.0).expect("extrude").0
}

fn along_x(d: f64) -> Transform {
    Transform::translation(Vec3::new(d, 0.0, 0.0))
}

/// Two groups of two boxes and a component of one.
struct Scene {
    doc: Document,
    group: GroupId,
    part: ObjectId,
    other: GroupId,
    instance: InstanceId,
    member: ObjectId,
}

fn scene() -> Scene {
    let mut doc = Document::new();
    let part = build_box(&mut doc, 0.0);
    let b = build_box(&mut doc, 3.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(part), NodeId::Object(b)])
        .expect("group");
    let c = build_box(&mut doc, 6.0);
    let d = build_box(&mut doc, 9.0);
    let (other, _) = doc
        .group_nodes(&[NodeId::Object(c), NodeId::Object(d)])
        .expect("other group");
    let member = build_box(&mut doc, 12.0);
    let (_, instance, _) = doc
        .make_component(&[NodeId::Object(member)])
        .expect("component");
    Scene {
        doc,
        group,
        part,
        other,
        instance,
        member,
    }
}

/// Undoes one move of the first group, runs `look`, and checks that Redo
/// then does what it would have done without it.
fn assert_look_keeps_redo(look: impl FnOnce(&mut Scene)) {
    let mut s = scene();
    let before = s.doc.state_hash();
    s.doc.transform_group(s.group, &along_x(1.0)).expect("move");
    let moved = s.doc.state_hash();
    let depth = s.doc.undo_depth();
    s.doc.undo().expect("undo the move");
    look(&mut s);
    assert!(s.doc.can_redo(), "looking is not an edit");
    let generation = s.doc.history_generation();
    s.doc.redo().expect("redo the move");
    assert!(s.doc.history_generation() > generation);
    assert_eq!(s.doc.state_hash(), moved);
    assert!(s.doc.session_stack().is_empty());
    assert_eq!(s.doc.undo_depth(), depth);
    assert!(!s.doc.can_redo());
    for _ in 0..2 {
        s.doc.undo().expect("undo");
        assert_eq!(s.doc.state_hash(), before);
        s.doc.redo().expect("redo");
        assert_eq!(s.doc.state_hash(), moved);
    }
}

#[test]
fn looking_into_a_group_and_leaving_keeps_redo() {
    assert_look_keeps_redo(|s| {
        s.doc.open_group_session(s.group).expect("open");
        assert!(s.doc.can_redo());
        s.doc.close_innermost_session().expect("close");
    });
}

#[test]
fn looking_into_a_component_and_leaving_keeps_redo() {
    assert_look_keeps_redo(|s| {
        s.doc.open_explode_session(s.instance).expect("open");
        s.doc.close_innermost_session().expect("close");
    });
}

/// Several looks in a row.
#[test]
fn looking_into_one_thing_after_another_keeps_redo() {
    assert_look_keeps_redo(|s| {
        s.doc.open_group_session(s.group).expect("open");
        s.doc.close_innermost_session().expect("close");
        s.doc.open_explode_session(s.instance).expect("open");
        s.doc.close_innermost_session().expect("close");
        s.doc.open_group_session(s.other).expect("open");
        s.doc.close_innermost_session().expect("close");
    });
}

/// Redo pressed while still inside leaves the edit first: the step it puts
/// back was made outside.
#[test]
fn redo_inside_an_unedited_group_leaves_it_and_redoes() {
    assert_look_keeps_redo(|s| {
        s.doc.open_group_session(s.group).expect("open");
    });
    assert_look_keeps_redo(|s| {
        s.doc.open_explode_session(s.instance).expect("open");
    });
}

/// Undo of a look is itself redone first; the older step is still there
/// after it.
#[test]
fn undo_of_a_look_redoes_the_look_and_then_the_older_step() {
    let mut s = scene();
    s.doc.transform_group(s.group, &along_x(1.0)).expect("move");
    let moved = s.doc.state_hash();
    s.doc.undo().expect("undo the move");
    s.doc.open_group_session(s.other).expect("open");
    s.doc.close_innermost_session().expect("close");
    s.doc.undo().expect("undo the close");
    s.doc.undo().expect("undo the open");
    assert!(s.doc.session_stack().is_empty());
    assert_eq!(s.doc.redo_depth(), 3);
    s.doc.redo().expect("redo the open");
    assert_eq!(s.doc.session_stack(), vec![NodeId::Group(s.other)]);
    s.doc.redo().expect("redo the close");
    s.doc.redo().expect("redo the move");
    assert_eq!(s.doc.state_hash(), moved);
    assert!(!s.doc.can_redo());
}

#[test]
fn the_first_real_edit_in_the_session_clears_redo() {
    let mut s = scene();
    s.doc.transform_group(s.group, &along_x(1.0)).expect("move");
    s.doc.undo().expect("undo the move");
    s.doc.open_group_session(s.group).expect("open");
    s.doc
        .transform_object(s.part, &along_x(0.25))
        .expect("a real edit");
    assert!(!s.doc.can_redo());
    s.doc.close_innermost_session().expect("close");
    assert!(!s.doc.can_redo());
}

/// An edit undone inside a group, and the group left: Redo goes back in and
/// puts it back, and so for a component.
#[test]
fn leaving_after_an_undo_inside_keeps_redo() {
    for in_group in [true, false] {
        let mut s = scene();
        let part = if in_group {
            s.doc.open_group_session(s.group).expect("open");
            s.part
        } else {
            s.doc.open_explode_session(s.instance).expect("open");
            s.member
        };
        s.doc
            .transform_object(part, &along_x(0.25))
            .expect("move the part");
        let inside = s.doc.session_stack();
        let edited = s.doc.state_hash();
        s.doc.undo().expect("undo the move");
        s.doc.close_innermost_session().expect("close");
        assert!(s.doc.can_redo());
        s.doc.redo().expect("redo the move");
        assert_eq!(s.doc.session_stack(), inside);
        assert_eq!(s.doc.state_hash(), edited);
        s.doc.close_innermost_session().expect("close");
    }
}

/// Steps that are whole edits themselves come back over a look, whichever
/// kind either is.
#[test]
fn whole_edits_come_back_after_a_look() {
    let mut s = scene();
    let mut states = vec![s.doc.state_hash()];
    s.doc.open_group_session(s.group).expect("open");
    s.doc
        .transform_object(s.part, &along_x(0.25))
        .expect("edit in the group");
    s.doc.close_innermost_session().expect("close");
    states.push(s.doc.state_hash());
    s.doc.open_explode_session(s.instance).expect("open");
    s.doc
        .transform_object(s.member, &along_x(0.25))
        .expect("edit in the component");
    s.doc
        .set_node_name(NodeId::Object(s.member), Some("part".to_string()))
        .expect("name the part");
    s.doc.close_innermost_session().expect("close");
    states.push(s.doc.state_hash());
    let depth = s.doc.undo_depth();
    let base = depth - 7;

    for round in 0..3 {
        while s.doc.undo_depth() > base {
            s.doc.undo().expect("undo");
        }
        assert_eq!(s.doc.state_hash(), states[0]);
        s.doc.open_explode_session(s.instance).expect("look");
        s.doc.close_innermost_session().expect("leave");
        for _ in 0..3 {
            s.doc.redo().expect("redo the group edit");
        }
        assert_eq!(s.doc.state_hash(), states[1], "round {round}");
        s.doc.open_group_session(s.other).expect("look");
        if round != 1 {
            s.doc.close_innermost_session().expect("leave");
        }
        while s.doc.can_redo() {
            s.doc.redo().expect("redo the component edit");
        }
        assert_eq!(s.doc.state_hash(), states[2], "round {round}");
        assert_eq!(s.doc.undo_depth(), depth);
    }
}

/// The saved state is one of the steps to redo: a look keeps it reachable.
#[test]
fn a_look_keeps_the_saved_state_reachable() {
    let mut s = scene();
    s.doc.transform_group(s.group, &along_x(1.0)).expect("move");
    s.doc.mark_saved();
    s.doc.undo().expect("undo the move");
    s.doc.open_group_session(s.group).expect("open");
    s.doc.close_innermost_session().expect("close");
    assert!(!s.doc.at_saved_mark());
    s.doc.redo().expect("redo the move");
    assert!(s.doc.at_saved_mark());
}

/// A recorded bracket is one step of its own, so it clears the redo steps
/// even when all it did was look.
#[test]
fn a_transaction_that_only_looks_is_a_step_of_its_own() {
    let mut s = scene();
    s.doc.transform_group(s.group, &along_x(1.0)).expect("move");
    s.doc.undo().expect("undo the move");
    let txn = s.doc.begin_transaction();
    s.doc.open_group_session(s.group).expect("open");
    s.doc.close_innermost_session().expect("close");
    s.doc
        .commit_transaction(
            txn,
            CompoundMeta {
                label: "Look".to_string(),
                origin: kernel::HistoryOrigin::User,
                coalesce: None,
            },
        )
        .expect("commit");
    assert!(!s.doc.can_redo());
}

/// Trimming old steps never takes the ones Redo steps back over.
#[test]
fn a_history_trim_keeps_redo_working_over_a_look() {
    let mut s = scene();
    s.doc.transform_group(s.group, &along_x(1.0)).expect("move");
    let moved = s.doc.state_hash();
    s.doc.undo().expect("undo the move");
    s.doc.open_group_session(s.group).expect("open");
    s.doc.close_innermost_session().expect("close");
    s.doc.set_history_budget(HistoryBudget {
        max_bytes: 0,
        min_steps: 1,
    });
    s.doc
        .enforce_history_budget()
        .expect("something is dropped");
    s.doc.redo().expect("redo the move");
    assert_eq!(s.doc.state_hash(), moved);
}

/// A sketch started in a component edit that was undone belongs to that
/// edit when it is redone, whatever was looked into in between, and one
/// started during the look does not.
#[test]
fn an_unrecorded_sketch_stays_with_the_edit_it_was_started_in() {
    let mut s = scene();
    let (_, second, _) = {
        let o = build_box(&mut s.doc, 30.0);
        s.doc.make_component(&[NodeId::Object(o)]).expect("second")
    };
    let definition = s.doc.instance_def(s.instance).expect("definition");
    s.doc.open_explode_session(s.instance).expect("open");
    let own = s.doc.add_sketch(ground());
    draw_square(&mut s.doc, own, 40.0);
    s.doc.close_innermost_session().expect("close");
    assert_eq!(s.doc.sketch_owner_component(own), Some(definition));
    s.doc.undo().expect("undo the close");
    s.doc.undo().expect("undo the open");

    s.doc.open_explode_session(second).expect("look");
    assert!(!s.doc.session_frame_sketches().contains(&own));
    let other = s.doc.add_sketch(ground());
    s.doc.close_innermost_session().expect("leave");
    s.doc.redo().expect("redo the open");
    assert_eq!(s.doc.session_frame_sketches(), vec![own]);
    s.doc.redo().expect("redo the close");
    assert_eq!(s.doc.sketch_owner_component(own), Some(definition));
    assert_eq!(s.doc.sketch_owner_component(other), None);
}
