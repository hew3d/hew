//! Drawing that a copy brings into a component edit, and drawing copied
//! out of geometry outside it.
//!
//! A component edit (`open_explode_session`) folds everything created while
//! it is open into the definition at the close, and its scope (what the
//! session's sketch operations accept) is the same set. A copy made inside
//! the edit — of a member that owns face drawing, or of a group that holds
//! drawing — creates sketches along with the nodes, so those sketches
//! belong to the edit: in scope while it is open, and in the definition,
//! in the definition's frame, after it closes, however they were moved in
//! between. Drawing copied or split off a sketch OUTSIDE the edit is an
//! outside-fed creation, refused like extruding or duplicating outside
//! geometry (`DocumentError::ExplodeSessionScope`).

use kernel::{
    ComponentId, Document, DocumentError, GroupId, InstanceId, LinkPolicy, NodeId, ObjectId, Plane,
    Point3, SketchId, Transform, Vec3,
};

fn plane_z(z: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .unwrap()
}

/// A closed loop on the ground drawn the app's way (one recorded gesture),
/// so the sketch's creation is history, not a fresh sketch.
fn drawn_loop(doc: &mut Document, s: SketchId, pts: &[Point3]) {
    doc.begin_sketch_gesture(s).unwrap();
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..pts.len() {
        sk.add_segment(pts[i], pts[(i + 1) % pts.len()]).unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
}

fn square(x0: f64, y0: f64) -> [Point3; 4] {
    [
        Point3::new(x0, y0, 0.0),
        Point3::new(x0 + 1.0, y0, 0.0),
        Point3::new(x0 + 1.0, y0 + 1.0, 0.0),
        Point3::new(x0, y0 + 1.0, 0.0),
    ]
}

fn drawn_square(doc: &mut Document, x0: f64, y0: f64) -> SketchId {
    let s = doc.add_sketch(plane_z(0.0));
    drawn_loop(doc, s, &square(x0, y0));
    s
}

fn unit_box(doc: &mut Document, x0: f64) -> ObjectId {
    let s = drawn_square(doc, x0, 0.0);
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap().0
}

/// Moves the placement away from the definition's frame, so drawing that
/// is folded without being taken back through the session's inverse pose
/// lands visibly in the wrong place.
fn moved_away(doc: &mut Document, instance: InstanceId) {
    doc.transform_instance(
        instance,
        &Transform::translation(Vec3::new(100.0, 0.0, 0.0)),
    )
    .unwrap();
}

/// Sorted vertex positions of a sketch, as raw coordinates (def-local for
/// a definition's sketch), offset by `by`.
fn vertices(doc: &Document, s: SketchId, by: Vec3) -> Vec<[f64; 3]> {
    let mut v: Vec<[f64; 3]> = doc
        .sketch(s)
        .expect("live sketch")
        .vertices()
        .values()
        .map(|v| {
            let p = v.position + by;
            [p.x, p.y, p.z]
        })
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

fn assert_same_points(a: &[[f64; 3]], b: &[[f64; 3]], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: {a:?} vs {b:?}");
    for (p, q) in a.iter().zip(b) {
        for k in 0..3 {
            assert!((p[k] - q[k]).abs() < 1e-9, "{what}: {a:?} vs {b:?}");
        }
    }
}

// ------------------------------------------------- a copied group's drawing

/// Two boxes grouped, a square the group holds (drawn while editing the
/// group), the group made into a component, its placement moved, and the
/// component opened for editing. Returns the component, the group, and
/// the square.
fn group_with_drawing_in_component() -> (Document, ComponentId, GroupId, SketchId) {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let b = unit_box(&mut d, 3.0);
    let g = d
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap()
        .0;
    d.open_group_session(g).unwrap();
    let s = drawn_square(&mut d, 6.0, 0.0);
    d.close_group_session().unwrap();
    assert_eq!(d.sketch_owner_group(s), Some(g));
    let (c, i, _) = d.make_component(&[NodeId::Group(g)]).unwrap();
    assert_eq!(d.sketch_owner_component(s), Some(c));
    moved_away(&mut d, i);
    Document::load(&d.save()).expect("the setup reopens");
    d.open_explode_session(i).unwrap();
    (d, c, g, s)
}

fn copy_group(d: &mut Document, g: GroupId) -> (GroupId, SketchId) {
    let (n, _) = d
        .duplicate_node(
            NodeId::Group(g),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Independent,
        )
        .unwrap();
    let NodeId::Group(copy) = n else {
        panic!("a group's copy is a group");
    };
    let held = d.group_member_sketches(copy);
    assert_eq!(held.len(), 1, "the copy holds a copy of the square");
    (copy, held[0])
}

/// The copied group's drawing was created in the edit, so it is in the
/// edit's scope, and a save made while the edit is open (Save, autosave)
/// reopens.
#[test]
fn a_group_copied_in_a_component_edit_brings_its_drawing_into_the_edit() {
    let (mut d, _, g, _) = group_with_drawing_in_component();
    let (_, held) = copy_group(&mut d, g);
    let scope = d.explode_session_sketches().unwrap();
    assert!(
        scope.contains(&held),
        "the copied group's drawing {held:?} is outside the edit's scope {scope:?}"
    );
    Document::load(&d.save_for_persistence()).expect("a mid-edit save reopens");
}

/// At the close the copied group's drawing joins the definition with the
/// copied group, in the definition's frame (where the original square is,
/// plus the copy's offset), and the saved file reopens.
#[test]
fn a_group_copied_in_a_component_edit_keeps_its_drawing_in_the_definition() {
    let (mut d, c, g, s) = group_with_drawing_in_component();
    let (copy, held) = copy_group(&mut d, g);
    d.close_explode_session().unwrap();
    assert_eq!(d.sketch_owner_group(held), Some(copy));
    assert_eq!(
        d.sketch_owner_component(held),
        Some(c),
        "the copied group's drawing was left outside the definition"
    );
    assert_same_points(
        &vertices(&d, held, Vec3::new(0.0, 0.0, 0.0)),
        &vertices(&d, s, Vec3::new(0.0, 5.0, 0.0)),
        "the copied drawing sits in the definition's frame",
    );
    Document::load(&d.save()).expect("the saved file reopens");
}

// ----------------------------------------------- a copied member's drawing

/// A one-box component, its placement moved, opened for editing; a line
/// drawn on the member's top face (the member owns it); the member copied
/// 5 m along +Y. Returns the component, the original line, the copy and
/// the copy's line.
fn member_drawing_copied() -> (Document, ComponentId, SketchId, ObjectId, SketchId) {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let (c, i, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    moved_away(&mut d, i);
    d.open_explode_session(i).unwrap();
    let top = plane_z(1.0);
    let parts = d.draft_participants(top, None);
    d.draft(top, None, &parts, "Line", |w| {
        w.add_segment(Point3::new(100.2, 0.2, 1.0), Point3::new(100.8, 0.6, 1.0))
            .map(|_| ())
    })
    .unwrap();
    let owned = d.object_owned_sketches(a);
    assert_eq!(owned.len(), 1, "the member owns the line");
    let original = owned[0];
    let (n, _) = d
        .duplicate_node(
            NodeId::Object(a),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Independent,
        )
        .unwrap();
    let NodeId::Object(copy) = n else {
        panic!("an object's copy is an object");
    };
    let copied = d.object_owned_sketches(copy);
    assert_eq!(copied.len(), 1, "the line was copied with the member");
    (d, c, original, copy, copied[0])
}

/// The copy's line was created in the edit, so the edit's sketch
/// operations accept it, as they accept the original's.
#[test]
fn a_member_copied_in_a_component_edit_brings_its_drawing_into_the_edit() {
    let (d, _, original, _, copied) = member_drawing_copied();
    let scope = d.explode_session_sketches().unwrap();
    assert!(scope.contains(&original));
    assert!(
        scope.contains(&copied),
        "the copied member's line {copied:?} is outside the edit's scope {scope:?}"
    );
}

/// The copy's line, moved off the copy's face (which frees it from the
/// copy) before the close, still joins the definition at the close, in
/// the definition's frame — as a line drawn in the edit and moved off its
/// face does.
#[test]
fn a_copied_members_drawing_freed_in_the_edit_still_joins_the_definition() {
    let (mut d, c, original, _, copied) = member_drawing_copied();
    d.transform_sketch(copied, &Transform::translation(Vec3::new(0.0, 0.0, 2.0)))
        .unwrap();
    assert_eq!(d.sketch_owner_object(copied), None, "freed by the move");
    d.close_explode_session().unwrap();
    assert_eq!(
        d.sketch_owner_component(copied),
        Some(c),
        "a line created in the component edit was left in the world"
    );
    assert_same_points(
        &vertices(&d, copied, Vec3::new(0.0, 0.0, 0.0)),
        &vertices(&d, original, Vec3::new(0.0, 5.0, 2.0)),
        "the freed copy sits in the definition's frame",
    );
    Document::load(&d.save()).expect("the saved file reopens");
}

// --------------------------------------------- drawing outside the edit

fn up() -> Transform {
    Transform::translation(Vec3::new(0.0, 0.0, 3.0))
}

/// A component made from a group of two boxes, an outside sketch of two
/// separate squares, the component opened for editing and its member
/// group entered. Returns the component and the outside sketch.
fn outside_drawing_in_member_group_edit() -> (Document, ComponentId, SketchId) {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let b = unit_box(&mut d, 3.0);
    let two = drawn_square(&mut d, 10.0, 0.0);
    drawn_loop(&mut d, two, &square(20.0, 0.0));
    assert_eq!(d.sketch(two).unwrap().islands().len(), 2);
    let g = d
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap()
        .0;
    let (c, i, _) = d.make_component(&[NodeId::Group(g)]).unwrap();
    d.open_explode_session(i).unwrap();
    d.open_group_session(g).unwrap();
    (d, c, two)
}

/// The sibling refusal under the stacked frames: extruding outside
/// drawing inside a member group of a component edit would put a solid
/// made from outside geometry into the definition.
#[test]
fn extruding_drawing_outside_a_component_edit_refuses_inside_its_member_group() {
    let (mut d, _c, two) = outside_drawing_in_member_group_edit();
    let r = d.extrudable_regions(two).unwrap()[0];
    assert_eq!(
        d.extrude_region(two, r, 1.0).map(|_| ()),
        Err(DocumentError::ExplodeSessionScope),
        "extruding outside drawing in a member group of a component edit"
    );
}

// ---------------------------------- drawing a boolean carries in the edit

/// A component of two overlapping boxes, open for editing, with face
/// drawing on the first box's top (two separate lines, drawn inside the
/// edit or before the component was made), and the boxes then unioned
/// inside the edit. The union carries the drawing onto its result as a
/// new sketch the result owns. Returns the document, the component, and
/// that carried sketch.
fn carried_drawing(drawn_inside: bool) -> (Document, ComponentId, SketchId) {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let b = unit_box(&mut d, 0.5);
    let draw = |d: &mut Document| {
        let top = plane_z(1.0);
        let parts = d.draft_participants(top, None);
        d.draft(top, None, &parts, "Line", |w| {
            w.add_segment(Point3::new(0.1, 0.2, 1.0), Point3::new(0.3, 0.6, 1.0))?;
            w.add_segment(Point3::new(0.15, 0.8, 1.0), Point3::new(0.35, 0.9, 1.0))
                .map(|_| ())
        })
        .unwrap();
    };
    if !drawn_inside {
        draw(&mut d);
    }
    let (c, i, _) = d
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    d.open_explode_session(i).unwrap();
    if drawn_inside {
        draw(&mut d);
    }
    let m = d.explode_session_objects().unwrap();
    assert_eq!(m.len(), 2);
    let (u, _) = d.boolean(kernel::BooleanOp::Union, m[0], m[1]).unwrap();
    let owned = d.object_owned_sketches(u);
    assert_eq!(owned.len(), 1, "the union carries the drawing");
    let s = owned[0];
    assert_eq!(d.sketch(s).unwrap().islands().len(), 2);
    (d, c, s)
}

/// Drawing a boolean in the edit carried onto its result is the edit's
/// own drawing: the session's sketch scope lists it, as the drawing
/// scope already does.
#[test]
fn drawing_a_boolean_carries_in_a_component_edit_is_in_the_edits_scope() {
    for drawn_inside in [true, false] {
        let (d, _c, s) = carried_drawing(drawn_inside);
        assert!(
            d.draft_scope_holds_sketch(s),
            "drawn_inside={drawn_inside}: the drawing scope holds it"
        );
        assert!(
            d.explode_session_sketches().unwrap().contains(&s),
            "drawn_inside={drawn_inside}: the session's sketch scope lists the carried drawing"
        );
    }
}

/// The carried drawing can be copied in the edit, and the copy joins the
/// definition at the close.
#[test]
fn drawing_a_boolean_carries_in_a_component_edit_can_be_copied() {
    for drawn_inside in [true, false] {
        let (mut d, c, s) = carried_drawing(drawn_inside);
        let islands: Vec<_> = d.sketch(s).unwrap().islands().keys().collect();
        let (copy, _) = d
            .copy_sketch_islands(s, &islands, &up())
            .unwrap_or_else(|e| panic!("drawn_inside={drawn_inside}: copy refused: {e:?}"));
        d.close_explode_session().unwrap();
        assert_eq!(d.sketch_owner_component(copy), Some(c));
        Document::load(&d.save()).expect("the document reloads");
    }
}

/// Part of the carried drawing can be moved off its plane in the edit
/// (the split arm of `transform_sketch_islands`).
#[test]
fn drawing_a_boolean_carries_in_a_component_edit_can_be_split() {
    for drawn_inside in [true, false] {
        let (mut d, c, s) = carried_drawing(drawn_inside);
        let before = d.sketch_ids();
        let first: Vec<_> = d.sketch(s).unwrap().islands().keys().take(1).collect();
        d.transform_sketch_islands(s, &first, &up())
            .unwrap_or_else(|e| panic!("drawn_inside={drawn_inside}: split refused: {e:?}"));
        let created: Vec<SketchId> = d
            .sketch_ids()
            .into_iter()
            .filter(|x| !before.contains(x))
            .collect();
        assert_eq!(created.len(), 1, "the moved island is a new sketch");
        d.close_explode_session().unwrap();
        assert_eq!(d.sketch_owner_component(created[0]), Some(c));
        Document::load(&d.save()).expect("the document reloads");
    }
}

/// The carried drawing, moved off the face it rode (it is freed from the
/// union), is still the edit's drawing: in the session's scope while the
/// edit is open, and in the definition after the close, in the
/// definition's frame, never left in the world.
#[test]
fn drawing_a_boolean_carries_stays_in_the_component_when_freed_from_its_face() {
    for drawn_inside in [true, false] {
        let (mut d, c, s) = carried_drawing(drawn_inside);
        let before = vertices(&d, s, Vec3::new(0.0, 0.0, 0.0));
        d.transform_sketch(s, &up()).unwrap();
        assert_eq!(d.sketch_owner_object(s), None, "freed by the move");
        assert!(
            d.explode_session_sketches().unwrap().contains(&s),
            "drawn_inside={drawn_inside}: the freed drawing left the session's scope"
        );
        assert!(
            d.session_frame_sketches().contains(&s),
            "drawn_inside={drawn_inside}: the sibling placements' drawing lost it"
        );
        d.close_explode_session().unwrap();
        assert_eq!(
            d.sketch_owner_component(s),
            Some(c),
            "drawn_inside={drawn_inside}: the freed drawing was left in the world"
        );
        assert!(d.def_member_sketches(c).unwrap().contains(&s));
        let after = vertices(&d, s, Vec3::new(0.0, 0.0, 0.0));
        assert_same_points(
            &after,
            &before
                .iter()
                .map(|p| [p[0], p[1], p[2] + 3.0])
                .collect::<Vec<_>>(),
            "the freed drawing keeps its place in the definition's frame",
        );
        Document::load(&d.save()).expect("the saved file reopens");
    }
}
