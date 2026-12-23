//! Sketches held by groups (`Document::set_sketch_group`): drawing that
//! belongs to a group the way a `.skp` group of edges does — shown with
//! the group, deleted with it, released by an ungroup, copied with a
//! definition made unique, and saved as the sketch's `owner_group`
//! (HEW_FILE_FORMAT.md §4.6, manifest v19).

use kernel::{Document, DocumentError, NodeId, Plane, Point3};

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap()
}

/// A unit box at `x`, from its own sketch (extruded, so the sketch is
/// consumed and the box stands alone).
fn box_at(doc: &mut Document, x: f64) -> kernel::ObjectId {
    let s = doc.add_sketch(ground());
    let p = |dx: f64, dy: f64| Point3::new(x + dx, dy, 0.0);
    let corners = [p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0)];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(corners[i], corners[(i + 1) % 4]).unwrap();
    }
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, 1.0).unwrap().0
}

/// A free line on the ground, well away from any box.
fn line(doc: &mut Document, y: f64) -> kernel::SketchId {
    let s = doc.add_sketch(ground());
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(10.0, y, 0.0), Point3::new(12.0, y, 0.0))
        .unwrap();
    s
}

#[test]
fn a_sketch_put_in_a_group_is_shown_with_the_group_and_goes_with_it() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let s = line(&mut doc, 0.0);
    assert_eq!(doc.sketch_owner_group(s), None);
    assert!(doc.sketch_shown(s));

    doc.set_sketch_group(s, Some(g)).unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    assert_eq!(doc.group_member_sketches(g), vec![s]);
    // Still a world sketch: drawn with the rest, picked with the rest.
    assert!(doc.sketch_ids().contains(&s));
    assert!(doc.visible_sketch_ids().contains(&s));

    // Hiding the group hides its drawing; showing it brings it back.
    doc.set_node_user_hidden(NodeId::Group(g), true);
    assert!(!doc.sketch_shown(s));
    assert!(!doc.visible_sketch_ids().contains(&s));
    assert!(doc.sketch_ids().contains(&s), "hidden, not gone");
    doc.set_node_user_hidden(NodeId::Group(g), false);
    assert!(doc.sketch_shown(s));

    // The membership is one undo step.
    doc.undo().unwrap();
    assert_eq!(doc.sketch_owner_group(s), None);
    doc.redo().unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(g));

    // Deleting the group takes its drawing with it, in the same step.
    doc.delete_node(NodeId::Group(g)).unwrap();
    assert!(
        !doc.sketch_ids().contains(&s),
        "the line went with its group"
    );
    doc.undo().unwrap();
    assert!(
        doc.sketch_ids().contains(&s),
        "undo brings group and line back"
    );
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    doc.redo().unwrap();
    assert!(!doc.sketch_ids().contains(&s));
}

#[test]
fn ungrouping_releases_the_groups_drawing() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();

    doc.ungroup(g).unwrap();
    assert_eq!(doc.sketch_owner_group(s), None, "free drawing again");
    assert!(doc.sketch_shown(s));
    doc.undo().unwrap();
    assert_eq!(
        doc.sketch_owner_group(s),
        Some(g),
        "undo re-groups the line"
    );
    doc.redo().unwrap();
    assert_eq!(doc.sketch_owner_group(s), None);
}

#[test]
fn a_sketch_cannot_join_a_group_in_another_frame() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    // Fold the group into a component: the group is now in that
    // definition's frame, the line is a world sketch.
    let (def, _, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    let s = line(&mut doc, 0.0);
    let members = doc.def_member_nodes(def).unwrap();
    let [NodeId::Group(inner)] = members.as_slice() else {
        panic!("the group is the definition's member");
    };
    assert!(matches!(
        doc.set_sketch_group(s, Some(*inner)),
        Err(DocumentError::SketchOwnerMismatch)
    ));
    assert!(matches!(
        doc.set_sketch_group(s, Some(g)),
        Err(DocumentError::UnknownGroup) | Err(DocumentError::SketchOwnerMismatch)
    ));
}

#[test]
fn a_groups_drawing_round_trips_through_save_and_load() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let s = line(&mut doc, 0.0);
    let free = line(&mut doc, 5.0);
    doc.set_sketch_group(s, Some(g)).unwrap();

    let bytes = doc.save();
    let loaded = Document::load(&bytes).unwrap();
    let groups = loaded.group_ids();
    assert_eq!(groups.len(), 1);
    let held = loaded.group_member_sketches(groups[0]);
    assert_eq!(held.len(), 1, "one sketch held by the group");
    let other: Vec<_> = loaded
        .sketch_ids()
        .into_iter()
        .filter(|&x| loaded.sketch_owner_group(x).is_none())
        .collect();
    assert_eq!(other.len(), 1, "the free line stays free");
    let _ = free;
    // Byte-identical on a second save (determinism).
    assert_eq!(loaded.save(), bytes);
}

#[test]
fn a_held_sketch_is_copied_with_its_group_when_a_definition_is_made_unique() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let (def, inst, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    // The line went into the definition with its group.
    assert_eq!(
        doc.sketch_owner_component(s),
        Some(def),
        "{:?}",
        doc.sketch_owner_component(s)
    );
    let (second, _) = doc
        .place_instance(
            def,
            kernel::Transform::translation(kernel::Vec3::new(0.0, 20.0, 0.0)),
        )
        .unwrap();
    let _ = inst;
    let (copy, _) = doc.make_unique(second).unwrap();
    let copied_group = match doc.def_member_nodes(copy).unwrap().as_slice() {
        [NodeId::Group(cg)] => *cg,
        other => panic!("the copy holds the copied group: {other:?}"),
    };
    let held = doc.group_member_sketches(copied_group);
    assert_eq!(
        held.len(),
        1,
        "the copy's group holds its own copy of the line"
    );
    assert_ne!(held[0], s);
    assert_eq!(doc.sketch_owner_component(held[0]), Some(copy));
}

#[test]
fn moving_a_group_takes_the_drawing_it_holds_along() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let ys = |doc: &Document| -> Vec<i64> {
        doc.sketch(s)
            .unwrap()
            .vertices()
            .values()
            .map(|v| (v.position.y * 1000.0).round() as i64)
            .collect()
    };
    let shift = kernel::Transform::translation(kernel::Vec3::new(0.0, 10.0, 0.0));
    doc.transform_group(g, &shift).unwrap();
    assert!(ys(&doc).iter().all(|&y| y == 10_000), "{:?}", ys(&doc));
    // As one node of a selection, too.
    doc.transform_selection(&[NodeId::Group(g)], &[], &shift)
        .unwrap();
    assert!(ys(&doc).iter().all(|&y| y == 20_000), "{:?}", ys(&doc));
    // Undo brings the drawing back with the group.
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert!(ys(&doc).iter().all(|&y| y == 0), "{:?}", ys(&doc));
}

#[test]
fn exploding_an_instance_keeps_a_held_sketch_with_the_groups_copy() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let (_def, inst, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    doc.explode_instance(inst).unwrap();
    let copy = match doc.top_level_nodes().as_slice() {
        [NodeId::Group(copy)] => *copy,
        other => panic!("the exploded group stands at the top: {other:?}"),
    };
    let held = doc.group_member_sketches(copy);
    assert_eq!(held.len(), 1, "the copy holds its own copy of the line");
    assert_ne!(held[0], s);
    assert!(doc.sketch_shown(held[0]));
    assert_eq!(doc.sketch_owner_component(held[0]), None);
}

#[test]
fn editing_a_group_keeps_its_drawing_and_lines_drawn_inside_join_it() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    doc.open_group_session(g).unwrap();
    // The held line is still there and on view while the group is open.
    assert!(
        doc.sketch_ids().contains(&s),
        "the drawing is not deleted by the open"
    );
    assert!(
        doc.sketch_shown(s),
        "the drawing stays on view while editing"
    );
    // An edit inside the session leaves it alone too.
    doc.transform_object(
        a,
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 1.0)),
    )
    .unwrap();
    assert!(doc.sketch_ids().contains(&s));
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    // A line drawn while the group is open (the app's way: a fresh sketch,
    // its first segment in a gesture) joins it at the close.
    let drawn = doc.add_sketch(ground());
    doc.begin_sketch_gesture(drawn).unwrap();
    doc.sketch_mut(drawn)
        .unwrap()
        .add_segment(Point3::new(10.0, 2.0, 0.0), Point3::new(10.0, 3.0, 0.0))
        .unwrap();
    doc.end_sketch_gesture(drawn).unwrap();
    assert_eq!(doc.sketch_owner_group(drawn), None, "free until the close");
    doc.close_group_session().unwrap();
    assert_eq!(doc.sketch_owner_group(drawn), Some(g));
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    assert_eq!(doc.group_member_sketches(g).len(), 2);
    assert!(doc.sketch_shown(drawn));
}

#[test]
fn duplicating_a_group_copies_the_drawing_it_holds() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let shift = kernel::Transform::translation(kernel::Vec3::new(0.0, 10.0, 0.0));
    let (root, _) = doc
        .duplicate_node(NodeId::Group(g), &shift, kernel::LinkPolicy::Independent)
        .unwrap();
    let NodeId::Group(copy) = root else {
        panic!("a group copies as a group: {root:?}");
    };
    let held = doc.group_member_sketches(copy);
    assert_eq!(held.len(), 1, "the copy holds a copy of the line");
    assert_ne!(held[0], s);
    let ys: Vec<i64> = doc
        .sketch(held[0])
        .unwrap()
        .vertices()
        .values()
        .map(|v| (v.position.y * 1000.0).round() as i64)
        .collect();
    assert!(ys.iter().all(|&y| y == 10_000), "{ys:?}");
    assert_eq!(
        doc.group_member_sketches(g),
        vec![s],
        "the original keeps its own"
    );
    // Undo takes the copy and its drawing away together.
    doc.undo().unwrap();
    assert!(!doc.sketch_ids().contains(&held[0]));
    assert!(doc.sketch_ids().contains(&s));
}

#[test]
fn ungrouping_a_nested_group_releases_its_drawing_to_the_group_around_it() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(inner)).unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(b)])
        .unwrap();
    doc.ungroup(inner).unwrap();
    assert_eq!(
        doc.sketch_owner_group(s),
        Some(outer),
        "released one level up, not to the top"
    );
    assert!(doc.sketch_shown(s));
    doc.undo().unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(inner));
}

#[test]
fn a_group_of_lines_alone_survives_being_opened_and_closed() {
    // A `.skp` group of edges arrives as a group with no members holding
    // its drawing (import_specs); entering and leaving it must not delete it.
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    doc.delete_node(NodeId::Object(a)).unwrap();
    assert!(doc.group_members(g).unwrap().is_empty());
    assert!(
        doc.group_ids().contains(&g),
        "a group holding only drawing is live"
    );
    doc.open_group_session(g).unwrap();
    doc.close_group_session().unwrap();
    assert!(
        doc.group_ids().contains(&g),
        "entering and leaving keeps the group"
    );
    assert!(doc.sketch_ids().contains(&s));
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    assert!(doc.sketch_shown(s));
}

/// A free line on the ground drawn the app's way (a fresh sketch, its
/// segment in a recorded gesture), so it is history, not a fresh sketch.
fn drawn_line(doc: &mut Document, x: f64) -> kernel::SketchId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(x, 20.0, 0.0), Point3::new(x, 21.0, 0.0))
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    s
}

/// **A group frame's own drawing** (`session_frame_sketches`): while a
/// group session is innermost it is the drawing the group holds, the
/// drawing of a group nested in it, a member's owned sketch, a line drawn
/// since the open (recorded or still fresh), and a nested group's drawing
/// a mid-session ungroup released — exactly what the close keeps in or
/// folds into the group. Never a free line drawn before the open, nor
/// another group's drawing. Empty once closed.
#[test]
fn a_group_frames_own_drawing_is_what_the_group_holds_and_folds_in() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let c = box_at(&mut doc, 6.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
    let in_inner = drawn_line(&mut doc, 1.0);
    doc.set_sketch_group(in_inner, Some(inner)).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Group(inner)])
        .unwrap();
    let held = drawn_line(&mut doc, 2.0);
    doc.set_sketch_group(held, Some(g)).unwrap();
    let (other, _) = doc.group_nodes(&[NodeId::Object(c)]).unwrap();
    let in_other = drawn_line(&mut doc, 3.0);
    doc.set_sketch_group(in_other, Some(other)).unwrap();
    let outside = drawn_line(&mut doc, 4.0);
    // A sketch member A owns, on its top face (z = 1).
    let top = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ])
    .unwrap();
    let owned = doc.add_sketch(top);
    doc.set_sketch_object_owner(owned, Some(a)).unwrap();
    assert!(doc.session_frame_sketches().is_empty(), "no frame open");

    doc.open_group_session(g).unwrap();
    let drawn = drawn_line(&mut doc, 5.0);
    let fresh = doc.add_sketch(ground());
    let frame = doc.session_frame_sketches();
    for s in [held, in_inner, owned, drawn, fresh] {
        assert!(
            frame.contains(&s),
            "{s:?} is the frame's drawing: {frame:?}"
        );
    }
    for s in [outside, in_other] {
        assert!(!frame.contains(&s), "{s:?} is context: {frame:?}");
    }

    // A mid-session ungroup releases the nested group's drawing to the
    // top; it folds into the open group at the close, so it stays in.
    doc.ungroup(inner).unwrap();
    assert_eq!(doc.sketch_owner_group(in_inner), None, "released");
    assert!(doc.session_frame_sketches().contains(&in_inner));

    doc.close_group_session().unwrap();
    assert!(doc.session_frame_sketches().is_empty(), "closed");
    assert_eq!(doc.sketch_owner_group(drawn), Some(g), "folded in");
    assert_eq!(doc.sketch_owner_group(in_inner), Some(g), "folded in");
}

/// A group holding drawing and no solid (a `.skp` group of edges): its
/// frame's drawing is that drawing.
#[test]
fn a_group_of_lines_alone_has_its_lines_as_its_frames_drawing() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = drawn_line(&mut doc, 0.0);
    doc.set_sketch_group(s, Some(g)).unwrap();
    doc.delete_node(NodeId::Object(a)).unwrap();
    doc.open_group_session(g).unwrap();
    assert_eq!(doc.session_frame_sketches(), vec![s]);
}

/// A line drawn inside a group opened within a component session, kept by
/// the group at its close, then unwound to an empty document and replayed
/// (twice): the replayed line is held by the group in the session's world
/// frame at its first-pass place, not left in the definition's frame by
/// Make Component's redo while its creation was undone, and folds into
/// the definition at its first-pass local place.
#[test]
fn a_line_kept_by_a_group_inside_a_component_session_replays_in_the_session_frame() {
    let pts = |doc: &Document, s: kernel::SketchId| -> Vec<Point3> {
        doc.sketch(s)
            .unwrap()
            .vertices()
            .values()
            .map(|v| v.position)
            .collect()
    };
    let same = |a: &[Point3], b: &[Point3]| {
        a.len() == b.len()
            && a.iter()
                .all(|x| b.iter().any(|y| x.approx_eq(*y, kernel::tol::POINT_MERGE)))
    };
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let (comp, inst, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    let shift = kernel::Transform::translation(kernel::Vec3::new(2.0, 0.0, 0.0));
    doc.transform_instance(inst, &shift).unwrap();
    doc.open_explode_session(inst).unwrap();
    doc.open_group_session(g).unwrap();
    let s = drawn_line(&mut doc, 10.0);
    doc.close_group_session().unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    let world = pts(&doc, s);
    doc.close_explode_session().unwrap();
    let local = pts(&doc, s);
    let moved_back: Vec<Point3> = world
        .iter()
        .map(|&q| q - kernel::Vec3::new(2.0, 0.0, 0.0))
        .collect();
    assert!(same(&local, &moved_back), "folded in at its local place");

    let assert_closed = |doc: &Document| {
        assert!(doc.session_stack().is_empty());
        assert_eq!(doc.sketch_owner_group(s), Some(g));
        assert_eq!(doc.sketch_owner_component(s), Some(comp));
        assert!(same(&pts(doc, s), &local));
        let back = Document::load(&doc.save()).unwrap();
        let comps = back.component_ids();
        assert_eq!(comps.len(), 1);
        let held = back.def_member_sketches(comps[0]).unwrap();
        assert_eq!(held.len(), 1, "the reloaded definition holds the line");
        assert!(
            back.sketch_owner_group(held[0]).is_some(),
            "held by the reloaded group"
        );
        assert_eq!(back.sketch_owner_component(held[0]), Some(comps[0]));
        assert!(same(&pts(&back, held[0]), &local));
    };
    assert_closed(&doc);

    for _ in 0..2 {
        let mut saved = false;
        while doc.can_undo() {
            doc.undo().unwrap();
            if !saved && doc.session_stack().is_empty() {
                assert!(!doc.sketch_ids().contains(&s));
                let back = Document::load(&doc.save()).unwrap();
                assert!(back.sketch_ids().is_empty(), "no world drawing");
                for bg in back.group_ids() {
                    assert!(back.group_member_sketches(bg).is_empty());
                }
                for c in back.component_ids() {
                    assert!(back.def_member_sketches(c).unwrap().is_empty());
                }
                saved = true;
            }
        }
        assert!(saved, "the unwind passed the session's open");
        while doc.can_redo() {
            doc.redo().unwrap();
        }
        assert_closed(&doc);
        doc.undo().unwrap();
        assert_eq!(doc.session_stack(), vec![NodeId::Instance(inst)]);
        assert_eq!(doc.sketch_owner_group(s), Some(g));
        assert_eq!(
            doc.sketch_owner_component(s),
            None,
            "held by a surfaced group, the line is world drawing"
        );
        assert!(doc.sketch_ids().contains(&s));
        assert!(same(&pts(&doc, s), &world));
        doc.redo().unwrap();
        assert_closed(&doc);
    }
}

/// Two separate free lines on the ground in ONE sketch (two islands).
fn two_lines(doc: &mut Document) -> kernel::SketchId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        sk.add_segment(Point3::new(10.0, 0.0, 0.0), Point3::new(12.0, 0.0, 0.0))
            .unwrap();
        sk.add_segment(Point3::new(10.0, 3.0, 0.0), Point3::new(12.0, 3.0, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    assert_eq!(doc.sketch(s).unwrap().islands().len(), 2);
    s
}

fn up_one() -> kernel::Transform {
    kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 1.0))
}

/// A group's drawing is picked like any world drawing (it is a world
/// sketch), so Move with the copy modifier can lift part of it off its
/// plane. The copy lands on a sketch of its own; like the tags it carries,
/// it belongs where its source does: in the group, hidden and deleted
/// with it, as an in-plane copy (replayed into the source sketch) is.
#[test]
fn a_copy_of_a_groups_drawing_off_its_plane_stays_in_the_group() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = two_lines(&mut doc);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let island = doc.sketch(s).unwrap().islands().keys().next().unwrap();

    let (copy, _) = doc.copy_sketch_islands(s, &[island], &up_one()).unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(g), "the source stays");
    assert_eq!(
        doc.sketch_owner_group(copy),
        Some(g),
        "the copy belongs to the source's group"
    );
    doc.set_node_user_hidden(NodeId::Group(g), true);
    assert!(!doc.sketch_shown(copy), "hidden with the group");
    doc.set_node_user_hidden(NodeId::Group(g), false);
    doc.delete_node(NodeId::Group(g)).unwrap();
    assert!(!doc.sketch_ids().contains(&copy), "deleted with the group");
}

/// The move (detach) arm: moving one of a group's lines off its plane
/// puts it on a sketch of its own, which stays in the group.
#[test]
fn moving_part_of_a_groups_drawing_off_its_plane_keeps_it_in_the_group() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = two_lines(&mut doc);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let island = doc.sketch(s).unwrap().islands().keys().next().unwrap();

    let change = doc
        .transform_sketch_islands(s, &[island], &up_one())
        .unwrap();
    let moved: Vec<_> = change
        .sketches_touched
        .iter()
        .copied()
        .filter(|&t| t != s)
        .collect();
    assert_eq!(
        moved.len(),
        1,
        "one new sketch: {:?}",
        change.sketches_touched
    );
    assert_eq!(doc.sketch_owner_group(s), Some(g));
    assert_eq!(
        doc.sketch_owner_group(moved[0]),
        Some(g),
        "the moved line stays in its group"
    );
}

/// A definition's drawing copied off its plane (kernel and API callers
/// reach a definition sketch directly) lands in the same definition, in
/// its frame, as the move arm already keeps it.
#[test]
fn a_copy_of_a_definitions_drawing_stays_in_the_definition() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = two_lines(&mut doc);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let (def, _inst, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    let held = doc.def_member_sketches(def).unwrap();
    assert_eq!(held.len(), 1, "{held:?}");
    let ds = held[0];
    let island = doc.sketch(ds).unwrap().islands().keys().next().unwrap();

    let (copy, _) = doc.copy_sketch_islands(ds, &[island], &up_one()).unwrap();
    assert_eq!(
        doc.sketch_owner_component(copy),
        Some(def),
        "the copy belongs to the definition"
    );
    assert!(
        doc.def_member_sketches(def).unwrap().contains(&copy),
        "listed with the definition's drawing"
    );
}

/// The group holding two lines, made a component: the instance, the
/// definition, the group inside it and the group's sketch.
fn component_of_grouped_lines(
    doc: &mut Document,
) -> (
    kernel::InstanceId,
    kernel::ComponentId,
    kernel::GroupId,
    kernel::SketchId,
) {
    let a = box_at(doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = two_lines(doc);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let (def, inst, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    let ds = doc.def_member_sketches(def).unwrap()[0];
    let held = doc.sketch_owner_group(ds).expect("held by the group");
    (inst, def, held, ds)
}

fn first_island(doc: &Document, s: kernel::SketchId) -> kernel::SketchIslandId {
    doc.sketch(s).unwrap().islands().keys().next().unwrap()
}

/// Copies (`detach == false`) or moves one island of `s` off its plane and
/// returns the new sketch.
fn lift(doc: &mut Document, s: kernel::SketchId, detach: bool) -> kernel::SketchId {
    let island = first_island(doc, s);
    if detach {
        let change = doc
            .transform_sketch_islands(s, &[island], &up_one())
            .unwrap();
        change
            .sketches_touched
            .into_iter()
            .find(|&t| t != s)
            .unwrap()
    } else {
        doc.copy_sketch_islands(s, &[island], &up_one()).unwrap().0
    }
}

/// The (group, definition) owners of a live sketch.
fn owners(
    doc: &Document,
    s: kernel::SketchId,
) -> (Option<kernel::GroupId>, Option<kernel::ComponentId>) {
    (doc.sketch_owner_group(s), doc.sketch_owner_component(s))
}

fn reopens(doc: &Document) -> Document {
    Document::load(&doc.save_for_persistence()).expect("the saved bytes reopen")
}

/// How many live sketches a reopened document holds in a group, and how
/// many in none.
fn held_and_free(doc: &Document) -> (usize, usize) {
    let mut ids = doc.sketch_ids();
    for c in doc.component_ids() {
        ids.extend(doc.def_member_sketches(c).unwrap());
    }
    let held = ids
        .iter()
        .filter(|&&s| doc.sketch_owner_group(s).is_some())
        .count();
    (held, ids.len() - held)
}

#[test]
fn undo_and_redo_restore_the_owners_of_a_copy_and_a_detach() {
    for detach in [false, true] {
        for in_definition in [false, true] {
            let mut doc = Document::new();
            let (g, def, s) = if in_definition {
                let (_, def, g, s) = component_of_grouped_lines(&mut doc);
                (g, Some(def), s)
            } else {
                let a = box_at(&mut doc, 0.0);
                let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
                let s = two_lines(&mut doc);
                doc.set_sketch_group(s, Some(g)).unwrap();
                (g, None, s)
            };
            let before = doc.state_hash();
            let new = lift(&mut doc, s, detach);
            assert_eq!(owners(&doc, new), (Some(g), def));
            let after = doc.state_hash();
            assert_eq!(held_and_free(&reopens(&doc)), (2, 0));

            let undone = doc.undo().unwrap();
            assert_eq!(doc.state_hash(), before, "{detach} {in_definition}");
            assert!(doc.sketch(new).is_none());
            assert_eq!(doc.group_member_sketches(g), vec![s]);
            assert_eq!(undone.components_touched, Vec::from_iter(def));
            let redone = doc.redo().unwrap();
            assert_eq!(doc.state_hash(), after, "{detach} {in_definition}");
            assert_eq!(owners(&doc, new), (Some(g), def));
            assert_eq!(redone.components_touched, Vec::from_iter(def));
        }
    }
}

#[test]
fn a_copy_or_detach_inside_an_open_group_keeps_its_group_through_close() {
    for detach in [false, true] {
        let mut doc = Document::new();
        let a = box_at(&mut doc, 0.0);
        let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
        let s = two_lines(&mut doc);
        doc.set_sketch_group(s, Some(g)).unwrap();
        doc.open_group_session(g).unwrap();
        let new = lift(&mut doc, s, detach);
        assert_eq!(owners(&doc, new), (Some(g), None));
        let open = doc.state_hash();
        assert_eq!(held_and_free(&reopens(&doc)), (2, 0), "saved while open");
        doc.close_group_session().unwrap();
        assert_eq!(owners(&doc, new), (Some(g), None));
        let closed = doc.state_hash();
        assert_eq!(held_and_free(&reopens(&doc)), (2, 0));
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), open);
        doc.undo().unwrap();
        assert!(doc.sketch(new).is_none());
        assert_eq!(doc.group_member_sketches(g), vec![s]);
        doc.redo().unwrap();
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), closed);
    }
}

#[test]
fn a_copy_or_detach_inside_an_open_component_folds_into_the_same_group() {
    for detach in [false, true] {
        let mut doc = Document::new();
        let (inst, def, g, s) = component_of_grouped_lines(&mut doc);
        doc.open_explode_session(inst).unwrap();
        let new = lift(&mut doc, s, detach);
        assert_eq!(owners(&doc, new), (Some(g), None), "on loan to the world");
        let open = doc.state_hash();
        assert_eq!(held_and_free(&reopens(&doc)), (2, 0), "saved while open");
        doc.close_explode_session().unwrap();
        assert_eq!(owners(&doc, new), (Some(g), Some(def)));
        let closed = doc.state_hash();
        assert_eq!(held_and_free(&reopens(&doc)), (2, 0));
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), open);
        doc.undo().unwrap();
        assert!(doc.sketch(new).is_none());
        doc.redo().unwrap();
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), closed);
        assert_eq!(owners(&doc, new), (Some(g), Some(def)));
    }
}

/// Drawing of a group OUTSIDE the open component, copied or detached while
/// it is open, stays with its group out in the world: folding it into the
/// definition would leave a definition sketch held by a world group.
#[test]
fn an_outside_groups_drawing_lifted_during_a_component_session_stays_outside() {
    for detach in [false, true] {
        let mut doc = Document::new();
        let (inst, _, _, _) = component_of_grouped_lines(&mut doc);
        let b = box_at(&mut doc, 5.0);
        let (outer, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
        let s = two_lines(&mut doc);
        doc.set_sketch_group(s, Some(outer)).unwrap();
        doc.open_explode_session(inst).unwrap();
        let new = lift(&mut doc, s, detach);
        assert_eq!(owners(&doc, new), (Some(outer), None));
        reopens(&doc);
        doc.close_explode_session().unwrap();
        assert_eq!(owners(&doc, new), (Some(outer), None));
        reopens(&doc);
        doc.undo().unwrap();
        doc.undo().unwrap();
        doc.redo().unwrap();
        doc.redo().unwrap();
        assert_eq!(owners(&doc, new), (Some(outer), None));
        reopens(&doc);
    }
}

/// Copying is allowed on a locked group (OW-1), but the copy is not added
/// to it: that would edit the locked group. A locked shape's drawing has
/// nowhere else to be copied to, so that copy is refused.
#[test]
fn a_copy_of_locked_drawing_never_adds_to_the_locked_thing() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let s = two_lines(&mut doc);
    doc.set_sketch_group(s, Some(g)).unwrap();
    doc.set_nodes_locked(&[NodeId::Group(g)], true).unwrap();
    let copy = lift(&mut doc, s, false);
    assert_eq!(owners(&doc, copy), (None, None));
    assert_eq!(doc.group_member_sketches(g), vec![s]);

    let mut doc = Document::new();
    let (inst, _, _, ds) = component_of_grouped_lines(&mut doc);
    doc.set_nodes_locked(&[NodeId::Instance(inst)], true)
        .unwrap();
    let before = (doc.state_hash(), doc.undo_depth());
    let island = first_island(&doc, ds);
    assert!(matches!(
        doc.copy_sketch_islands(ds, &[island], &up_one()),
        Err(DocumentError::LockedNode { .. })
    ));
    assert_eq!((doc.state_hash(), doc.undo_depth()), before);
}

/// A group duplicated while its component is open, through any of the
/// three duplicate calls, copies its drawing, nested groups' included; the
/// copies fold into the definition with their groups at the close.
#[test]
fn a_group_duplicated_inside_an_open_component_takes_its_drawing_into_the_definition() {
    for (entry, nested) in (0..3).flat_map(|e| [(e, false), (e, true)]) {
        let mut doc = Document::new();
        let a = box_at(&mut doc, 0.0);
        let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
        let s = two_lines(&mut doc);
        doc.set_sketch_group(s, Some(g)).unwrap();
        let root = if nested {
            let b = box_at(&mut doc, 3.0);
            doc.group_nodes(&[NodeId::Group(g), NodeId::Object(b)])
                .unwrap()
                .0
        } else {
            g
        };
        let b = box_at(&mut doc, 6.0);
        let (def, inst, _) = doc
            .make_component(&[NodeId::Group(root), NodeId::Object(b)])
            .unwrap();
        doc.open_explode_session(inst).unwrap();
        let node = NodeId::Group(root);
        let policy = kernel::LinkPolicy::Independent;
        let up_two = kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 2.0));
        let copies = match entry {
            0 => {
                doc.duplicate_node(node, &up_one(), policy).unwrap();
                1
            }
            1 => {
                doc.duplicate_nodes_placements(&[node], &[up_one(), up_two], policy)
                    .unwrap();
                2
            }
            _ => {
                let two = std::num::NonZeroU32::new(2).unwrap();
                doc.duplicate_nodes_array(&[node], &up_one(), two, policy)
                    .unwrap();
                2
            }
        };
        let all = 1 + copies;
        assert_eq!(held_and_free(&reopens(&doc)), (all, 0), "saved while open");
        let open = doc.state_hash();
        doc.close_explode_session().unwrap();
        let held = doc.def_member_sketches(def).unwrap();
        assert_eq!(held.len(), all, "{entry} {nested}: {held:?}");
        assert!(held.iter().all(|&s| doc.sketch_owner_group(s).is_some()));
        let closed = doc.state_hash();
        assert_eq!(held_and_free(&reopens(&doc)), (all, 0));
        doc.undo().unwrap();
        assert_eq!(doc.state_hash(), open);
        doc.redo().unwrap();
        assert_eq!(doc.state_hash(), closed);
    }
}

// ------------------------------------ outside drawing made during a session

/// Where every vertex of `s` is, in a stable order.
fn positions(doc: &Document, s: kernel::SketchId) -> Vec<(f64, f64, f64)> {
    let mut v: Vec<_> = doc
        .sketch(s)
        .unwrap()
        .vertices()
        .values()
        .map(|v| (v.position.x, v.position.y, v.position.z))
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

/// A box at x = 5 whose top is split in two, with a loose line on each
/// half held by the box: the box and the sketch holding the lines.
fn box_with_owned_lines(doc: &mut Document) -> (kernel::ObjectId, kernel::SketchId) {
    let o = box_at(doc, 5.0);
    let top =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap();
    let line = |doc: &mut Document, a: (f64, f64), b: (f64, f64)| {
        doc.draft(top, None, &[o], "Line", |w| {
            w.add_segment(Point3::new(a.0, a.1, 1.0), Point3::new(b.0, b.1, 1.0))
                .map(|_| ())
        })
        .unwrap();
    };
    line(doc, (5.5, 0.0), (5.5, 1.0));
    line(doc, (5.1, 0.5), (5.3, 0.5));
    line(doc, (5.7, 0.5), (5.9, 0.5));
    let owned = doc.object_owned_sketches(o);
    assert_eq!(owned.len(), 1, "{owned:?}");
    (o, owned[0])
}

/// Pushes the half of the split top nearer x = 5, which takes its line
/// along on a new sketch the box owns. Returns that sketch.
fn ride_one_line(doc: &mut Document, o: kernel::ObjectId) -> kernel::SketchId {
    let before = doc.object_owned_sketches(o);
    let object = doc.object(o).unwrap();
    let face = object
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().z > 0.5 && object.loop_positions(f.outer_loop).all(|p| p.x < 5.51)
        })
        .map(|(id, _)| id)
        .expect("the half nearer x = 5");
    doc.apply_object_op(
        o,
        kernel::KernelOp::PushPull {
            face,
            distance: 0.5,
        },
    )
    .unwrap();
    let new: Vec<_> = doc
        .object_owned_sketches(o)
        .into_iter()
        .filter(|s| !before.contains(s))
        .collect();
    assert_eq!(new.len(), 1, "{new:?}");
    new[0]
}

#[derive(Clone, Copy, Debug)]
enum Outside {
    GroupCopy,
    GroupDetach,
    ObjectRide,
}

/// Drawing made while a component or a group is open, from the drawing of
/// a group or Object outside it, is outside drawing: not the frame's, not
/// drawn by sibling placements, and not resized with the frame.
#[test]
fn drawing_made_from_outside_drawing_is_not_the_open_frames() {
    use Outside::*;
    for in_component in [true, false] {
        for kind in [GroupCopy, GroupDetach, ObjectRide] {
            let case = format!("component {in_component}, {kind:?}");
            let mut doc = Document::new();
            let (inst, def, _, _) = component_of_grouped_lines(&mut doc);
            doc.place_instance(def, up_one()).unwrap();
            let c = box_at(&mut doc, 20.0);
            let (edited, _) = doc.group_nodes(&[NodeId::Object(c)]).unwrap();
            let (outer_group, outer_lines, outer_box) = match kind {
                ObjectRide => {
                    let (o, s) = box_with_owned_lines(&mut doc);
                    (None, s, Some(o))
                }
                _ => {
                    let b = box_at(&mut doc, 5.0);
                    let (g, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
                    let s = two_lines(&mut doc);
                    doc.set_sketch_group(s, Some(g)).unwrap();
                    (Some(g), s, None)
                }
            };
            if in_component {
                doc.open_explode_session(inst).unwrap();
            } else {
                doc.open_group_session(edited).unwrap();
            }
            let new = match kind {
                GroupCopy => lift(&mut doc, outer_lines, false),
                GroupDetach => lift(&mut doc, outer_lines, true),
                ObjectRide => ride_one_line(&mut doc, outer_box.unwrap()),
            };
            assert_eq!(doc.sketch_owner_group(new), outer_group, "{case}");

            assert!(!doc.session_frame_sketches().contains(&new), "{case}");
            assert!(!doc.draft_scope_holds_sketch(new), "{case}");
            if in_component {
                let drawn = doc.def_rendered_sketches(def).unwrap().0;
                assert!(!drawn.contains(&new), "{case}: sibling placements");
                let listed = doc.explode_session_sketches().unwrap();
                assert!(!listed.contains(&new), "{case}");
            }
            let before = (positions(&doc, new), positions(&doc, outer_lines));
            doc.rescale_session(3.0, Point3::new(0.0, 0.0, 0.0))
                .unwrap();
            assert_eq!(
                (positions(&doc, new), positions(&doc, outer_lines)),
                before,
                "{case}: resizing the frame leaves outside drawing alone"
            );
            doc.close_innermost_session().unwrap();
            assert_eq!(positions(&doc, new), before.0, "{case}");
            assert_eq!(doc.sketch_owner_group(new), outer_group, "{case}");
            assert_eq!(doc.sketch_owner_component(new), None, "{case}");
            reopens(&doc);
        }
    }
}

/// The drawing that comes with a group duplicated while a frame is open is
/// the frame's from the start: listed, drawn by sibling placements and
/// resized with it.
#[test]
fn a_duplicated_groups_drawing_is_the_open_frames_before_the_close() {
    for in_component in [true, false] {
        let mut doc = Document::new();
        let a = box_at(&mut doc, 0.0);
        let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
        let s = two_lines(&mut doc);
        doc.set_sketch_group(s, Some(g)).unwrap();
        let b = box_at(&mut doc, 3.0);
        let (root, _) = doc
            .group_nodes(&[NodeId::Group(g), NodeId::Object(b)])
            .unwrap();
        let mut component = None;
        if in_component {
            let (def, inst, _) = doc.make_component(&[NodeId::Group(root)]).unwrap();
            doc.place_instance(def, up_one()).unwrap();
            doc.open_explode_session(inst).unwrap();
            component = Some(def);
        } else {
            doc.open_group_session(root).unwrap();
        }
        let frame_before = doc.session_frame_sketches();
        let (copy, _) = doc
            .duplicate_node(NodeId::Group(g), &up_one(), kernel::LinkPolicy::Independent)
            .unwrap();
        let NodeId::Group(copy) = copy else {
            panic!("a group copy")
        };
        let new = doc.group_member_sketches(copy)[0];
        assert!(!frame_before.contains(&new));
        assert!(
            doc.session_frame_sketches().contains(&new),
            "{in_component}"
        );
        assert!(doc.draft_scope_holds_sketch(new), "{in_component}");
        if let Some(def) = component {
            assert!(doc.def_rendered_sketches(def).unwrap().0.contains(&new));
            assert!(doc.explode_session_sketches().unwrap().contains(&new));
        }
        let before = positions(&doc, new);
        doc.rescale_session(3.0, Point3::new(0.0, 0.0, 0.0))
            .unwrap();
        let scaled: Vec<_> = before
            .iter()
            .map(|p| (3.0 * p.0, 3.0 * p.1, 3.0 * p.2))
            .collect();
        assert_eq!(positions(&doc, new), scaled, "{in_component}");
        doc.close_innermost_session().unwrap();
        reopens(&doc);
    }
}

/// Live drawing in a reopened document that belongs to nothing: no group
/// and no definition.
fn loose(doc: &Document) -> usize {
    doc.sketch_ids()
        .into_iter()
        .filter(|&s| doc.sketch_owner_group(s).is_none() && doc.sketch_owner_component(s).is_none())
        .count()
}

/// Every drawing a component's definition holds, across the definitions
/// of a reopened document.
fn def_drawing(doc: &Document) -> usize {
    doc.component_ids()
        .into_iter()
        .map(|c| doc.def_member_sketches(c).unwrap().len())
        .sum()
}

/// A group duplicated while a frame is open and then ungrouped (directly,
/// after a nested copy, or after it was wrapped in a group and that group
/// was ungrouped) leaves its copied drawing the frame's: listed, drawn by
/// sibling placements, resized with the frame, kept by a save and folded
/// in at the close, through undo and redo.
#[test]
fn a_duplicated_groups_drawing_stays_the_open_frames_after_an_ungroup() {
    for in_component in [true, false] {
        for shape in ["flat", "nested", "wrapped"] {
            if in_component && shape == "wrapped" {
                // A component session refuses grouping.
                continue;
            }
            let ctx = format!("{in_component} {shape}");
            let mut doc = Document::new();
            let a = box_at(&mut doc, 0.0);
            let mut g_members = vec![NodeId::Object(a)];
            if shape == "nested" {
                let c = box_at(&mut doc, 20.0);
                let (h, _) = doc.group_nodes(&[NodeId::Object(c)]).unwrap();
                let t = line(&mut doc, 7.0);
                doc.set_sketch_group(t, Some(h)).unwrap();
                g_members.push(NodeId::Group(h));
            }
            let (g, _) = doc.group_nodes(&g_members).unwrap();
            let s = two_lines(&mut doc);
            doc.set_sketch_group(s, Some(g)).unwrap();
            let b = box_at(&mut doc, 3.0);
            let mut component = None;
            let mut frame_group = None;
            if in_component {
                // G is a top-level member, so its ungroup releases its
                // drawing to no group.
                let (def, inst, _) = doc
                    .make_component(&[NodeId::Group(g), NodeId::Object(b)])
                    .unwrap();
                doc.place_instance(def, up_one()).unwrap();
                doc.open_explode_session(inst).unwrap();
                component = Some(def);
            } else {
                let (p, _) = doc
                    .group_nodes(&[NodeId::Group(g), NodeId::Object(b)])
                    .unwrap();
                doc.open_group_session(p).unwrap();
                frame_group = Some(p);
            }
            let originals = if shape == "nested" { 2 } else { 1 };

            let (copy, _) = doc
                .duplicate_node(NodeId::Group(g), &up_one(), kernel::LinkPolicy::Independent)
                .unwrap();
            let NodeId::Group(copy) = copy else {
                panic!("a group copy")
            };
            let mut copies = doc.group_member_sketches(copy);
            let nested_copy = doc
                .group_members(copy)
                .unwrap()
                .into_iter()
                .find_map(|n| match n {
                    NodeId::Group(h) => Some(h),
                    _ => None,
                });
            if let Some(h) = nested_copy {
                copies.extend(doc.group_member_sketches(h));
            }
            assert_eq!(copies.len(), originals, "{ctx}");
            if shape == "wrapped" {
                let (w, _) = doc.group_nodes(&[NodeId::Group(copy)]).unwrap();
                doc.ungroup(w).unwrap();
            }
            doc.ungroup(copy).unwrap();
            if let Some(h) = nested_copy {
                doc.ungroup(h).unwrap();
            }
            assert_eq!(doc.sketch_owner_group(copies[0]), None, "{ctx}: released");

            let listed = |doc: &Document, why: &str| {
                for &c in &copies {
                    assert!(
                        doc.session_frame_sketches().contains(&c),
                        "{ctx} {why}: frame lists {c:?}"
                    );
                    assert!(doc.draft_scope_holds_sketch(c), "{ctx} {why}: draft scope");
                    if let Some(def) = component {
                        assert!(
                            doc.def_rendered_sketches(def).unwrap().0.contains(&c),
                            "{ctx} {why}: sibling placements draw it"
                        );
                        assert!(
                            doc.explode_session_sketches().unwrap().contains(&c),
                            "{ctx} {why}: session sketches"
                        );
                    }
                }
            };
            listed(&doc, "after the ungroup");
            doc.undo().unwrap();
            listed(&doc, "after undoing the ungroup");
            doc.redo().unwrap();
            listed(&doc, "after redoing the ungroup");

            // A save while the frame is open keeps the copies with it.
            let saved = reopens(&doc);
            assert_eq!(loose(&saved), 0, "{ctx}: saved while open");
            if in_component {
                assert_eq!(
                    def_drawing(&saved),
                    2 * originals,
                    "{ctx}: saved while open"
                );
            }

            let before: Vec<_> = copies.iter().map(|&c| positions(&doc, c)).collect();
            doc.rescale_session(3.0, Point3::new(0.0, 0.0, 0.0))
                .unwrap();
            for (&c, before) in copies.iter().zip(&before) {
                let scaled: Vec<_> = before
                    .iter()
                    .map(|p| (3.0 * p.0, 3.0 * p.1, 3.0 * p.2))
                    .collect();
                assert_eq!(positions(&doc, c), scaled, "{ctx}: resized with the frame");
            }
            listed(&doc, "after the rescale");

            let open = doc.state_hash();
            doc.close_innermost_session().unwrap();
            for &c in &copies {
                assert_eq!(doc.sketch_owner_component(c), component, "{ctx}: folded");
                if let Some(p) = frame_group {
                    assert_eq!(doc.sketch_owner_group(c), Some(p), "{ctx}: folded");
                }
            }
            let closed = doc.state_hash();
            let saved = reopens(&doc);
            assert_eq!(loose(&saved), 0, "{ctx}: saved after the close");
            if in_component {
                assert_eq!(
                    def_drawing(&saved),
                    2 * originals,
                    "{ctx}: saved after the close"
                );
            }
            doc.undo().unwrap();
            assert_eq!(doc.state_hash(), open, "{ctx}");
            listed(&doc, "after undoing the close");
            doc.redo().unwrap();
            assert_eq!(doc.state_hash(), closed, "{ctx}");
        }
    }
}

// ----------------------------------- a group frame resizes all its drawing

const FACTOR: f64 = 2.0;

/// An anchor off the origin, so "about the anchor" is observable.
fn anchor() -> Point3 {
    Point3::new(1.0, -2.0, 0.5)
}

fn about_anchor(p: (f64, f64, f64)) -> (f64, f64, f64) {
    let a = anchor();
    let f = |a: f64, p: f64| a + FACTOR * (p - a);
    (f(a.x, p.0), f(a.y, p.1), f(a.z, p.2))
}

fn corners(doc: &Document, o: kernel::ObjectId) -> Vec<(f64, f64, f64)> {
    let mut v: Vec<_> = doc
        .object(o)
        .unwrap()
        .vertices()
        .values()
        .map(|v| (v.position.x, v.position.y, v.position.z))
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

fn same_places(a: &[(f64, f64, f64)], b: &[(f64, f64, f64)]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9 && (a.2 - b.2).abs() < 1e-9
        })
}

/// Whether `after` is `before` resized by `FACTOR` about `anchor()`.
fn resized(before: &[(f64, f64, f64)], after: &[(f64, f64, f64)]) -> bool {
    let want: Vec<_> = before.iter().map(|&p| about_anchor(p)).collect();
    same_places(&want, after)
}

fn rescale(doc: &mut Document) {
    doc.rescale_session(FACTOR, anchor()).expect("rescale");
}

/// Rescales the innermost frame and returns one line for every sketch the
/// frame lists that did not resize with it (or stopped being listed).
fn rescale_disagreements(doc: &mut Document, ctx: &str) -> Vec<String> {
    let listed = doc.session_frame_sketches();
    assert!(!listed.is_empty(), "{ctx}: the frame has drawing");
    let before: Vec<_> = listed.iter().map(|&s| positions(doc, s)).collect();
    rescale(doc);
    let now = doc.session_frame_sketches();
    let mut wrong = Vec::new();
    for (&s, before) in listed.iter().zip(&before) {
        if !now.contains(&s) {
            wrong.push(format!("{ctx}: {s:?} is no longer listed"));
        }
        let after = positions(doc, s);
        if !resized(before, &after) {
            wrong.push(format!(
                "{ctx}: {s:?} did not resize: {before:?} -> {after:?}"
            ));
        }
    }
    wrong
}

/// A group session on a one-box group, into which an item holding one group
/// (a box and a line) has been inserted: the inserted group, box and line.
fn open_group_with_an_inserted_group(
    doc: &mut Document,
) -> (kernel::GroupId, kernel::ObjectId, kernel::SketchId) {
    let mut item = Document::new();
    let b = box_at(&mut item, 0.0);
    let (ig, _) = item.group_nodes(&[NodeId::Object(b)]).unwrap();
    let l = drawn_line(&mut item, 0.5);
    item.set_sketch_group(l, Some(ig)).unwrap();

    let a = box_at(doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    doc.open_group_session(g).unwrap();
    let (report, _) = doc
        .insert_document(
            &item,
            &kernel::InsertOptions {
                pose: kernel::Transform::translation(kernel::Vec3::new(5.0, 0.0, 0.0)),
                provenance: None,
                origin: None,
                drawing: kernel::DrawingInsert::Skip,
                hidden_objects: Default::default(),
            },
        )
        .unwrap();
    let [NodeId::Group(inserted)] = report.roots.as_slice() else {
        panic!("the item's group arrives as a group: {:?}", report.roots);
    };
    let held = doc.group_member_sketches(*inserted);
    assert_eq!(held.len(), 1, "{held:?}");
    let members = doc.group_members(*inserted).unwrap();
    let [NodeId::Object(o)] = members.as_slice() else {
        panic!("the inserted group holds its box: {members:?}");
    };
    (*inserted, *o, held[0])
}

/// A group holding a line, a box and a nested group that holds a line (and
/// a box of its own): the group and the two lines.
fn group_with_own_and_nested_drawing(
    doc: &mut Document,
) -> (kernel::GroupId, [kernel::SketchId; 2]) {
    let c = box_at(doc, 3.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(c)]).unwrap();
    let nested = drawn_line(doc, 3.5);
    doc.set_sketch_group(nested, Some(inner)).unwrap();
    let a = box_at(doc, 0.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Group(inner)])
        .unwrap();
    let own = drawn_line(doc, 0.5);
    doc.set_sketch_group(own, Some(g)).unwrap();
    (g, [own, nested])
}

/// Drawing held by a group inserted while a group is open resizes with that
/// group's box, and still does once the inserted group is ungrouped.
#[test]
fn a_group_inserted_into_an_open_group_resizes_with_its_drawing() {
    let mut doc = Document::new();
    let (inserted, o, l) = open_group_with_an_inserted_group(&mut doc);
    let before = (corners(&doc, o), positions(&doc, l));
    rescale(&mut doc);
    assert!(resized(&before.0, &corners(&doc, o)), "the box resizes");
    assert!(
        resized(&before.1, &positions(&doc, l)),
        "the line the inserted group holds resizes: {:?} -> {:?}",
        before.1,
        positions(&doc, l)
    );

    doc.ungroup(inserted).unwrap();
    let before = (corners(&doc, o), positions(&doc, l));
    rescale(&mut doc);
    assert!(resized(&before.0, &corners(&doc, o)), "ungrouped: the box");
    assert!(
        resized(&before.1, &positions(&doc, l)),
        "ungrouped: the released line resizes: {:?} -> {:?}",
        before.1,
        positions(&doc, l)
    );
}

/// The drawing an inserted group releases when it is ungrouped before any
/// resize is still the open group's, and resizes with it.
#[test]
fn drawing_released_by_ungrouping_an_inserted_group_resizes_with_the_frame() {
    let mut doc = Document::new();
    let (inserted, o, l) = open_group_with_an_inserted_group(&mut doc);
    doc.ungroup(inserted).unwrap();
    assert_eq!(doc.sketch_owner_group(l), None, "released");
    assert!(doc.session_frame_sketches().contains(&l));
    let before = (corners(&doc, o), positions(&doc, l));
    rescale(&mut doc);
    assert!(resized(&before.0, &corners(&doc, o)), "the box resizes");
    assert!(
        resized(&before.1, &positions(&doc, l)),
        "the released line resizes: {:?} -> {:?}",
        before.1,
        positions(&doc, l)
    );
}

/// The drawing the open group already held, and the drawing a group nested
/// in it holds, resize with the group's solids.
#[test]
fn a_group_frames_held_and_nested_drawing_resizes_with_it() {
    let mut doc = Document::new();
    let (g, lines) = group_with_own_and_nested_drawing(&mut doc);
    doc.open_group_session(g).unwrap();
    let before = lines.map(|s| positions(&doc, s));
    rescale(&mut doc);
    let wrong: Vec<_> = ["the group's own", "the nested group's"]
        .iter()
        .zip(lines.iter().zip(&before))
        .filter(|&(_, (&s, before))| !resized(before, &positions(&doc, s)))
        .map(|(name, _)| *name)
        .collect();
    assert!(wrong.is_empty(), "lines left at their old size: {wrong:?}");
}

/// A frame holding a group `G` (with drawing) that was duplicated and the
/// copy ungrouped since the open: the cases of
/// `a_duplicated_groups_drawing_stays_the_open_frames_after_an_ungroup`.
fn open_frame_with_a_duplicate_ungrouped(in_component: bool, shape: &str) -> Document {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let mut g_members = vec![NodeId::Object(a)];
    if shape == "nested" {
        let c = box_at(&mut doc, 20.0);
        let (h, _) = doc.group_nodes(&[NodeId::Object(c)]).unwrap();
        let t = line(&mut doc, 7.0);
        doc.set_sketch_group(t, Some(h)).unwrap();
        g_members.push(NodeId::Group(h));
    }
    let (g, _) = doc.group_nodes(&g_members).unwrap();
    let s = two_lines(&mut doc);
    doc.set_sketch_group(s, Some(g)).unwrap();
    let b = box_at(&mut doc, 3.0);
    if in_component {
        let (def, inst, _) = doc
            .make_component(&[NodeId::Group(g), NodeId::Object(b)])
            .unwrap();
        doc.place_instance(def, up_one()).unwrap();
        doc.open_explode_session(inst).unwrap();
    } else {
        let (p, _) = doc
            .group_nodes(&[NodeId::Group(g), NodeId::Object(b)])
            .unwrap();
        doc.open_group_session(p).unwrap();
    }
    let (copy, _) = doc
        .duplicate_node(NodeId::Group(g), &up_one(), kernel::LinkPolicy::Independent)
        .unwrap();
    let NodeId::Group(copy) = copy else {
        panic!("a group copy")
    };
    let nested_copy = doc
        .group_members(copy)
        .unwrap()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(h) => Some(h),
            _ => None,
        });
    if shape == "wrapped" {
        let (w, _) = doc.group_nodes(&[NodeId::Group(copy)]).unwrap();
        doc.ungroup(w).unwrap();
    }
    doc.ungroup(copy).unwrap();
    if let Some(h) = nested_copy {
        doc.ungroup(h).unwrap();
    }
    doc
}

/// **The list and the resize agree**: every sketch the open frame lists as
/// its own is, after a frame resize, its old self resized about the anchor.
#[test]
fn every_sketch_a_frame_lists_resizes_with_the_frame() {
    let mut wrong = Vec::new();
    for in_component in [true, false] {
        for shape in ["flat", "nested", "wrapped"] {
            if in_component && shape == "wrapped" {
                // A component session refuses grouping.
                continue;
            }
            let mut doc = open_frame_with_a_duplicate_ungrouped(in_component, shape);
            let ctx = format!("duplicate, component {in_component}, {shape}");
            wrong.extend(rescale_disagreements(&mut doc, &ctx));
        }
    }

    let mut doc = Document::new();
    let (inserted, _, _) = open_group_with_an_inserted_group(&mut doc);
    wrong.extend(rescale_disagreements(&mut doc, "inserted group"));
    doc.ungroup(inserted).unwrap();
    wrong.extend(rescale_disagreements(&mut doc, "inserted group, ungrouped"));

    let mut doc = Document::new();
    let (g, _) = group_with_own_and_nested_drawing(&mut doc);
    doc.open_group_session(g).unwrap();
    wrong.extend(rescale_disagreements(&mut doc, "own and nested drawing"));

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A group resize leaves outside drawing bit-identical: a loose line from
/// before the open, a line an outside group holds, a line an outside Object
/// owns, and drawing made from an outside group's or Object's lines while
/// the group is open.
#[test]
fn a_group_resize_leaves_outside_drawing_bit_identical() {
    for kind in [
        Outside::GroupCopy,
        Outside::GroupDetach,
        Outside::ObjectRide,
    ] {
        let mut doc = Document::new();
        let (edited, _) = group_with_own_and_nested_drawing(&mut doc);
        let loose = drawn_line(&mut doc, 30.0);
        let b = box_at(&mut doc, 40.0);
        let (outer, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
        let held = two_lines(&mut doc);
        doc.set_sketch_group(held, Some(outer)).unwrap();
        let (o, owned) = box_with_owned_lines(&mut doc);

        doc.open_group_session(edited).unwrap();
        let new = match kind {
            Outside::GroupCopy => lift(&mut doc, held, false),
            Outside::GroupDetach => lift(&mut doc, held, true),
            Outside::ObjectRide => ride_one_line(&mut doc, o),
        };
        let outside = [loose, held, owned, new];
        let before = outside.map(|s| positions(&doc, s));
        let solids = [corners(&doc, b), corners(&doc, o)];
        rescale(&mut doc);
        assert_eq!(outside.map(|s| positions(&doc, s)), before, "{kind:?}");
        assert_eq!([corners(&doc, b), corners(&doc, o)], solids, "{kind:?}");
        doc.close_group_session().unwrap();
        assert_eq!(outside.map(|s| positions(&doc, s)), before, "{kind:?}");
        reopens(&doc);
    }
}

/// How a definition comes to own a line.
#[derive(Clone, Copy, Debug)]
enum DefLine {
    HeldByAGroup,
    OwnedByAMember,
    Free,
}

/// A group resize scales a member instance's pose and leaves definition
/// drawing at its authored size, the private copy a mid-session make
/// unique creates included.
#[test]
fn a_group_resize_leaves_definition_drawing_at_its_authored_size() {
    let mut wrong = Vec::new();
    for kind in [
        DefLine::HeldByAGroup,
        DefLine::OwnedByAMember,
        DefLine::Free,
    ] {
        let mut doc = Document::new();
        let (def, inst) = match kind {
            DefLine::HeldByAGroup => {
                let (inst, def, _, _) = component_of_grouped_lines(&mut doc);
                (def, inst)
            }
            DefLine::OwnedByAMember => {
                let (o, _) = box_with_owned_lines(&mut doc);
                let (def, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
                (def, inst)
            }
            DefLine::Free => {
                let a = box_at(&mut doc, 0.0);
                let (def, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
                doc.open_explode_session(inst).unwrap();
                drawn_line(&mut doc, 0.5);
                doc.close_explode_session().unwrap();
                (def, inst)
            }
        };
        doc.place_instance(def, up_one()).unwrap();
        let (g, _) = doc.group_nodes(&[NodeId::Instance(inst)]).unwrap();
        let original = doc.def_member_sketches(def).unwrap();
        assert_eq!(original.len(), 1, "{kind:?}: {original:?}");

        doc.open_group_session(g).unwrap();
        let (unique, _) = doc.make_unique(inst).unwrap();
        let copy = doc.def_member_sketches(unique).unwrap();
        assert_eq!(copy.len(), 1, "{kind:?}: {copy:?}");
        assert_ne!(copy, original, "{kind:?}");
        let before = (positions(&doc, original[0]), positions(&doc, copy[0]));
        let pose = doc.instance_pose(inst).unwrap();
        rescale(&mut doc);

        let probe = Point3::new(0.25, 0.5, 0.75);
        let was = pose.apply_point(probe);
        let is = doc.instance_pose(inst).unwrap().apply_point(probe);
        assert!(
            resized(&[(was.x, was.y, was.z)], &[(is.x, is.y, is.z)]),
            "{kind:?}: the instance pose resizes"
        );
        if positions(&doc, original[0]) != before.0 {
            wrong.push(format!("{kind:?}: the shared definition's line moved"));
        }
        if positions(&doc, copy[0]) != before.1 {
            wrong.push(format!(
                "{kind:?}: the unique definition's line moved: {:?} -> {:?}",
                before.1,
                positions(&doc, copy[0])
            ));
        }
        doc.close_group_session().unwrap();
        reopens(&doc);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every live world sketch's vertices, in an order independent of ids.
fn all_drawing(doc: &Document) -> Vec<(f64, f64, f64)> {
    let mut v: Vec<_> = doc
        .sketch_ids()
        .into_iter()
        .flat_map(|s| positions(doc, s))
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

/// Undo and redo of the resize just made restore the exact states on either
/// side of it, and the document saves and reopens with its drawing where it
/// is, while the group is open and after the close.
fn assert_resize_history(doc: &mut Document, before: u64, ctx: &str) {
    let after = doc.state_hash();
    assert_ne!(after, before, "{ctx}: the resize changed the document");
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "{ctx}: undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "{ctx}: redo");
    assert!(
        same_places(&all_drawing(&reopens(doc)), &all_drawing(doc)),
        "{ctx}: saved while open"
    );
    doc.close_group_session().unwrap();
    let closed = doc.state_hash();
    assert!(
        same_places(&all_drawing(&reopens(doc)), &all_drawing(doc)),
        "{ctx}: saved after the close"
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), after, "{ctx}: undo of the close");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), closed, "{ctx}: redo of the close");
}

#[test]
fn a_group_resize_of_inserted_and_nested_drawing_survives_undo_redo_and_save() {
    for ungrouped in [false, true] {
        let mut doc = Document::new();
        let (inserted, _, _) = open_group_with_an_inserted_group(&mut doc);
        if ungrouped {
            doc.ungroup(inserted).unwrap();
        }
        let before = doc.state_hash();
        rescale(&mut doc);
        assert_resize_history(
            &mut doc,
            before,
            &format!("inserted, ungrouped {ungrouped}"),
        );
    }

    let mut doc = Document::new();
    let (g, _) = group_with_own_and_nested_drawing(&mut doc);
    doc.open_group_session(g).unwrap();
    let before = doc.state_hash();
    rescale(&mut doc);
    assert_resize_history(&mut doc, before, "own and nested drawing");
}

// ------------------------- drawing made since the open, and drawing imported

/// A group session on a one-box group with one line drawn inside it since
/// the open: recorded as a gesture when `recorded`, else a fresh sketch
/// (minted, a segment added, no gesture yet). The line.
fn open_group_with_a_line_drawn_inside(doc: &mut Document, recorded: bool) -> kernel::SketchId {
    let a = box_at(doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    doc.open_group_session(g).unwrap();
    let s = if recorded {
        drawn_line(doc, 2.5)
    } else {
        line(doc, 3.0)
    };
    assert!(
        doc.session_frame_sketches().contains(&s),
        "recorded {recorded}: the line drawn inside is the frame's"
    );
    s
}

/// A line drawn inside an open group, recorded or still fresh, resizes with
/// the group about the anchor, agrees with the frame's list, and the resize
/// undoes and redoes exactly and survives save, while open and after the
/// close.
#[test]
fn a_line_drawn_since_the_open_resizes_with_the_group() {
    for recorded in [true, false] {
        let ctx = format!("drawn since the open, recorded {recorded}");
        let mut doc = Document::new();
        let s = open_group_with_a_line_drawn_inside(&mut doc, recorded);
        let was = positions(&doc, s);
        let wrong = rescale_disagreements(&mut doc, &ctx);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert!(
            resized(&was, &positions(&doc, s)),
            "{ctx}: the line resizes: {was:?} -> {:?}",
            positions(&doc, s)
        );

        let mut doc = Document::new();
        open_group_with_a_line_drawn_inside(&mut doc, recorded);
        let before = doc.state_hash();
        rescale(&mut doc);
        assert_resize_history(&mut doc, before, &ctx);
    }
}

/// A closed unit cube at `x` as an import mesh.
fn import_cube(x: f64) -> kernel::MeshRecipe {
    let positions: Vec<Point3> = [
        (0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        (1.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (1.0, 0.0, 1.0),
        (1.0, 1.0, 1.0),
        (0.0, 1.0, 1.0),
    ]
    .iter()
    .map(|&(dx, y, z)| Point3::new(x + dx, y, z))
    .collect();
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let n = faces.len();
    kernel::MeshRecipe {
        name: "Cube".into(),
        positions,
        faces,
        face_materials: vec![kernel::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// A group session on a one-box group into which a file has been imported
/// (`ingest`, the `.skp` path, not a Library insert): a group holding a
/// cube and a line, and one loose drafting line in no group. The imported
/// group's cube, its held line, and the loose line.
fn open_group_with_an_import(
    doc: &mut Document,
) -> (kernel::ObjectId, kernel::SketchId, kernel::SketchId) {
    const KEY: u64 = 7;
    let sketch = |group: Option<u64>, from: Point3, to: Point3| kernel::ImportSketch {
        plane: ground(),
        def: None,
        group,
        segments: vec![[from, to]],
        curves: Vec::new(),
        filled: Vec::new(),
        tags: Vec::new(),
        imported: false,
    };
    let scene = kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![kernel::ImportNode::Group {
            name: "Imported".into(),
            children: vec![kernel::ImportNode::Mesh(import_cube(8.0))],
            tags: Vec::new(),
            hidden: false,
            locked: false,
            key: Some(KEY),
        }],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: kernel::ImportSceneExtra {
            sketches: vec![
                sketch(
                    Some(KEY),
                    Point3::new(8.5, 2.0, 0.0),
                    Point3::new(8.5, 3.0, 0.0),
                ),
                sketch(
                    None,
                    Point3::new(15.0, 30.0, 0.0),
                    Point3::new(16.0, 30.0, 0.0),
                ),
            ],
            ..Default::default()
        },
        geo: None,
    };

    let a = box_at(doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    doc.open_group_session(g).unwrap();
    let (report, _) = doc.ingest(scene, Vec::new()).unwrap();
    let [Some(held), Some(loose)] = report.sketches.as_slice() else {
        panic!("both import sketches are built: {:?}", report.sketches);
    };
    let [NodeId::Group(imported)] = report.keys[&KEY].as_slice() else {
        panic!("the keyed group is built: {:?}", report.keys);
    };
    assert_eq!(doc.sketch_owner_group(*held), Some(*imported));
    assert_eq!(doc.sketch_owner_group(*loose), None);
    let members = doc.group_members(*imported).unwrap();
    let [NodeId::Object(cube)] = members.as_slice() else {
        panic!("the imported group holds its cube: {members:?}");
    };
    (*cube, *held, *loose)
}

/// An import into an open group: the drawing an imported group holds is
/// the frame's and resizes with that group's cube; the import's loose
/// drafting drawing is not the frame's, stays bit-identical through the
/// resize and the close, and is not folded into the group. The resize
/// undoes and redoes exactly and survives save.
#[test]
fn an_imported_groups_drawing_resizes_and_an_imports_loose_drawing_stays() {
    let mut doc = Document::new();
    let (cube, held, loose) = open_group_with_an_import(&mut doc);
    let frame = doc.session_frame_sketches();
    assert!(frame.contains(&held), "held is the frame's: {frame:?}");
    assert!(
        !frame.contains(&loose),
        "loose is not the frame's: {frame:?}"
    );

    let before = (corners(&doc, cube), positions(&doc, held));
    let loose_before = positions(&doc, loose);
    let wrong = rescale_disagreements(&mut doc, "import");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(resized(&before.0, &corners(&doc, cube)), "the cube resizes");
    assert!(
        resized(&before.1, &positions(&doc, held)),
        "the line the imported group holds resizes: {:?} -> {:?}",
        before.1,
        positions(&doc, held)
    );
    assert_eq!(positions(&doc, loose), loose_before, "loose drawing stays");

    doc.close_group_session().unwrap();
    assert_eq!(positions(&doc, loose), loose_before, "closed: loose stays");
    assert_eq!(
        doc.sketch_owner_group(loose),
        None,
        "the import's loose drawing is not folded into the group"
    );

    let mut doc = Document::new();
    let (_, _, loose) = open_group_with_an_import(&mut doc);
    let before = doc.state_hash();
    rescale(&mut doc);
    assert_resize_history(&mut doc, before, "import");
    assert_eq!(doc.sketch_owner_group(loose), None, "after history");
}

/// **Undoing a group close is exact for the drawing it folded in**: the
/// close gives the group every free line drawn while it was open (and any
/// a mid-session ungroup released), and undoing the close must give them
/// back their free state — they were not the group's before the close.
/// Redo folds them in again.
#[test]
fn undoing_a_group_close_returns_the_drawing_it_folded_in() {
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(b)]).unwrap();
    let in_inner = drawn_line(&mut doc, 1.0);
    doc.set_sketch_group(in_inner, Some(inner)).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Group(inner)])
        .unwrap();

    doc.open_group_session(g).unwrap();
    let drawn = drawn_line(&mut doc, 5.0);
    doc.ungroup(inner).unwrap();
    assert_eq!(doc.sketch_owner_group(drawn), None);
    assert_eq!(doc.sketch_owner_group(in_inner), None, "released");

    doc.close_group_session().unwrap();
    assert_eq!(doc.sketch_owner_group(drawn), Some(g), "folded in");
    assert_eq!(doc.sketch_owner_group(in_inner), Some(g), "folded in");

    doc.undo().unwrap();
    assert_eq!(doc.session_stack(), vec![NodeId::Group(g)], "reopened");
    assert_eq!(
        doc.sketch_owner_group(drawn),
        None,
        "undoing the close must undo its fold of the line drawn inside"
    );
    assert_eq!(
        doc.sketch_owner_group(in_inner),
        None,
        "undoing the close must undo its fold of the released line"
    );

    doc.redo().unwrap();
    assert_eq!(doc.sketch_owner_group(drawn), Some(g), "redo folds again");
    assert_eq!(doc.sketch_owner_group(in_inner), Some(g));
}

/// The user-visible consequence of an inexact close undo: a line drawn on a
/// member's face, moved off it (freed), the group closed (the line folds
/// in), then both steps undone. The line is the box's again and must not
/// also be held by the group; Ungroup must then keep it, and it must save.
#[test]
fn a_line_returned_to_its_box_by_undo_survives_ungroup_and_save() {
    let mut doc = Document::new();
    let o = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    doc.open_group_session(g).unwrap();
    let top = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ])
    .unwrap();
    doc.draft(top, None, &[o], "Line", |w| {
        w.add_segment(Point3::new(0.2, 0.2, 1.0), Point3::new(0.5, 0.5, 1.0))
            .map(|_| ())
    })
    .unwrap();
    let s = doc.object_owned_sketches(o)[0];
    assert_eq!(doc.sketch_owner_object(s), Some(o));

    // Lift the line off the face: it is released to free drawing.
    let islands: Vec<_> = doc.sketch(s).unwrap().islands().keys().collect();
    doc.transform_sketch_islands(
        s,
        &islands,
        &kernel::Transform::translation(kernel::Vec3::new(0.0, 0.0, 0.5)),
    )
    .unwrap();
    assert_eq!(doc.sketch_owner_object(s), None, "freed by the move");

    doc.close_group_session().unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(g), "folded in");

    doc.undo().unwrap(); // the close
    doc.undo().unwrap(); // the move
    assert_eq!(doc.sketch_owner_object(s), Some(o), "the box's again");
    assert_eq!(
        doc.sketch_owner_group(s),
        None,
        "a line the box owns is not also held by the group"
    );

    doc.close_group_session().unwrap();
    doc.ungroup(g).unwrap();
    assert!(doc.object(o).is_some());
    assert!(doc.sketch(s).is_some(), "Ungroup erased the box's line");
    let reloaded = Document::load(&doc.save()).expect("reopens");
    assert_eq!(reloaded.sketch_ids().len(), 1, "the line is in the file");
}

/// **A drawing a group holds resizes with the group's edit, whichever way
/// the edit is entered**: every vertex of it, about the anchor, and undo
/// and redo restore it exactly. Covered: the group's own edit (a line it
/// holds), an outer group's edit where a member group holds the line (drawn
/// inside it, and put there before the edit opened), and a component edit
/// whose member group holds it.
#[test]
fn a_held_drawing_resizes_exactly_with_every_edit_that_entered_its_group() {
    // The group's own edit.
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let held = drawn_line(&mut doc, 6.0);
    doc.set_sketch_group(held, Some(g)).unwrap();
    doc.open_group_session(g).unwrap();
    resized_with_history(&mut doc, held, "own edit");

    // An outer group's edit, the member group's line drawn in its edit.
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (h, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    doc.open_group_session(h).unwrap();
    let drawn = drawn_line(&mut doc, 6.0);
    doc.close_group_session().unwrap();
    assert_eq!(doc.sketch_owner_group(drawn), Some(h));
    let (g, _) = doc
        .group_nodes(&[NodeId::Group(h), NodeId::Object(b)])
        .unwrap();
    doc.open_group_session(g).unwrap();
    resized_with_history(&mut doc, drawn, "member group, drawn in its edit");

    // An outer group's edit, the member group's line put there beforehand.
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let b = box_at(&mut doc, 3.0);
    let (h, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let put = drawn_line(&mut doc, 6.0);
    doc.set_sketch_group(put, Some(h)).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Group(h), NodeId::Object(b)])
        .unwrap();
    doc.open_group_session(g).unwrap();
    resized_with_history(&mut doc, put, "member group, put there beforehand");

    // A component edit whose member group holds the line.
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let (h, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let held = drawn_line(&mut doc, 6.0);
    doc.set_sketch_group(held, Some(h)).unwrap();
    let (_, i, _) = doc.make_component(&[NodeId::Group(h)]).unwrap();
    doc.open_explode_session(i).unwrap();
    resized_with_history(&mut doc, held, "component edit");
}

/// Resizes the innermost frame and checks that `s` went exactly to its
/// resized place, was reported, and that undo and redo restore it.
fn resized_with_history(doc: &mut Document, s: kernel::SketchId, ctx: &str) {
    let before = positions(doc, s);
    let change = doc.rescale_session(FACTOR, anchor()).expect("rescale");
    let after = positions(doc, s);
    assert!(
        resized(&before, &after),
        "{ctx}: the held line did not resize: {before:?} -> {after:?}"
    );
    assert!(change.sketches_touched.contains(&s), "{ctx}: not reported");
    doc.undo().unwrap();
    assert_eq!(positions(doc, s), before, "{ctx}: undo");
    doc.redo().unwrap();
    assert_eq!(positions(doc, s), after, "{ctx}: redo");
}

/// Whether some live, shown sketch holds the segment `line(y)` draws.
fn line_is_drawn(doc: &Document, y: f64) -> bool {
    let (a, b) = (Point3::new(10.0, y, 0.0), Point3::new(12.0, y, 0.0));
    let near = |u: Point3, v: Point3| (u.to_vec() - v.to_vec()).length() < 1e-9;
    doc.sketch_ids().into_iter().any(|s| {
        let sk = doc.sketch(s).unwrap();
        doc.sketch_shown(s)
            && sk.edges().values().any(|e| {
                let (p, q) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                (near(p, a) && near(q, b)) || (near(p, b) && near(q, a))
            })
    })
}

#[test]
fn a_boolean_that_consumes_a_group_keeps_the_drawing_it_held() {
    // A Boolean consumes its operands, but drawing a consumed group held
    // is not part of any solid: like an Object's drawing, which a Boolean
    // carries (`carry_owned_sketches`), and like an ungroup's release, it
    // stays in the model. Deleting the group is the only thing that takes
    // its drawing with it. Group as the first operand of a Union, as the
    // cutter of a Subtract, and nested inside a consumed group.
    for case in ["union", "cutter", "nested"] {
        let mut doc = Document::new();
        let a = box_at(&mut doc, 0.0);
        let b = box_at(&mut doc, 3.0);
        let c = box_at(&mut doc, 0.5);
        let s = line(&mut doc, 0.0);
        let (holder, consumed) = if case == "nested" {
            let (inner, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
            let (outer, _) = doc
                .group_nodes(&[NodeId::Group(inner), NodeId::Object(b)])
                .unwrap();
            (inner, outer)
        } else {
            let (g, _) = doc
                .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
                .unwrap();
            (g, g)
        };
        doc.set_sketch_group(s, Some(holder)).unwrap();
        assert!(line_is_drawn(&doc, 0.0));
        let ids_before = doc.sketch_ids();

        let (x, y) = match case {
            "cutter" => (NodeId::Object(c), NodeId::Group(consumed)),
            _ => (NodeId::Group(consumed), NodeId::Object(c)),
        };
        let op = match case {
            "cutter" => kernel::BooleanOp::Subtract,
            _ => kernel::BooleanOp::Union,
        };
        doc.boolean_nodes(op, x, y)
            .unwrap_or_else(|e| panic!("{case}: {e}"));
        assert!(
            line_is_drawn(&doc, 0.0),
            "{case}: the line the group held vanished with the Boolean"
        );
        for sid in doc.sketch_ids() {
            if let Some(g) = doc.sketch_owner_group(sid) {
                assert!(
                    doc.group_ids().contains(&g),
                    "{case}: a live sketch is held by a consumed group"
                );
            }
        }

        // One undo puts the group and its drawing back exactly.
        doc.undo().unwrap();
        assert_eq!(doc.sketch_ids(), ids_before, "{case}");
        assert_eq!(doc.sketch_owner_group(s), Some(holder), "{case}");
        doc.redo().unwrap();
        assert!(line_is_drawn(&doc, 0.0), "{case}: after redo");
    }
}

#[test]
fn drawing_of_a_group_consumed_mid_session_stays_with_the_open_group() {
    // Inside a group, a Boolean that consumes a nested group releases that
    // group's drawing into the open frame, as an ungroup there does, so the
    // close keeps it with the group being edited.
    let mut doc = Document::new();
    let a = box_at(&mut doc, 0.0);
    let c = box_at(&mut doc, 0.5);
    let s = line(&mut doc, 0.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .unwrap();
    doc.set_sketch_group(s, Some(inner)).unwrap();

    doc.open_group_session(outer).unwrap();
    doc.boolean_nodes(
        kernel::BooleanOp::Union,
        NodeId::Group(inner),
        NodeId::Object(c),
    )
    .unwrap();
    assert!(line_is_drawn(&doc, 0.0));
    assert_eq!(doc.sketch_owner_group(s), None);
    doc.close_group_session().unwrap();
    assert!(line_is_drawn(&doc, 0.0));
    assert_eq!(doc.sketch_owner_group(s), Some(outer));

    doc.undo().unwrap();
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.sketch_owner_group(s), Some(inner));
}
