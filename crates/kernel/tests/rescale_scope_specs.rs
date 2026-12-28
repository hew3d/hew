//! Resize model (`Document::rescale_document`, `Document::rescale_session`)
//! scales everything it reaches exactly once, as rendered in the world:
//!
//! - Definition-owned drawing stays at the definition's authored size.
//!   Every placement's pose absorbs the scale, so scaling the drawing too
//!   would show it at `factor²`, off the definition's own geometry.
//! - A nested (definition-owned) instance's pose is definition-local. The
//!   outer placement carries the whole-document scale; scaling the nested
//!   pose as well double-scales the nested content.
//! - A resize inside a component edit scales the definition's nested
//!   instances along with its member objects, exactly as the group-edit
//!   resize composes the scale into member instance poses.

use kernel::{
    Document, DocumentError, InstanceId, LinkPolicy, NodeId, ObjectId, Plane, Point3, SketchId,
    Transform, Vec3,
};

fn plane_z(z: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .expect("plane")
}

/// A closed unit square at `(x0, y0)` on the ground, drawn in one gesture.
fn drawn_square(d: &mut Document, x0: f64, y0: f64) -> SketchId {
    let s = d.add_sketch(plane_z(0.0));
    let p = [
        Point3::new(x0, y0, 0.0),
        Point3::new(x0 + 1.0, y0, 0.0),
        Point3::new(x0 + 1.0, y0 + 1.0, 0.0),
        Point3::new(x0, y0 + 1.0, 0.0),
    ];
    d.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        d.sketch_mut(s)
            .unwrap()
            .add_segment(p[i], p[(i + 1) % 4])
            .unwrap();
    }
    d.end_sketch_gesture(s).unwrap();
    s
}

/// A unit box with its base at `(x0, 0)..(x0 + 1, 1)`.
fn unit_box(d: &mut Document, x0: f64) -> ObjectId {
    let s = drawn_square(d, x0, 0.0);
    let r = d.extrudable_regions(s).unwrap()[0];
    d.extrude_region(s, r, 1.0).unwrap().0
}

fn approx(a: Point3, b: Point3) -> bool {
    a.approx_eq(b, 1e-9)
}

fn sorted(mut v: Vec<Point3>) -> Vec<Point3> {
    v.sort_by(|a, b| (a.x, a.y, a.z).partial_cmp(&(b.x, b.y, b.z)).unwrap());
    v
}

/// A definition sketch's vertices as rendered through `pose`.
fn placed_sketch(d: &Document, s: SketchId, pose: Transform) -> Vec<Point3> {
    sorted(
        d.sketch(s)
            .unwrap()
            .vertices()
            .values()
            .map(|v| pose.apply_point(v.position))
            .collect(),
    )
}

/// Every rendered vertex of every placement, in world space. During an
/// open component edit the members on loan are baked into the world, so
/// they are read at identity beside the placements.
fn world_points(d: &Document) -> Vec<Point3> {
    let mut out = Vec::new();
    for (o, pose, _) in d.expanded_placements() {
        for v in d.object(o).unwrap().vertices().values() {
            out.push(pose.apply_point(v.position));
        }
    }
    for o in d.explode_session_objects().unwrap_or_default() {
        for v in d.object(o).unwrap().vertices().values() {
            out.push(v.position);
        }
    }
    sorted(out)
}

fn assert_scaled(before: &[Point3], after: &[Point3], f: f64, what: &str) {
    assert_eq!(before.len(), after.len(), "{what}: vertex count changed");
    for (b, a) in before.iter().zip(after) {
        let want = Point3::new(f * b.x, f * b.y, f * b.z);
        assert!(
            approx(*a, want),
            "{what}: {b:?} should become {want:?}, got {a:?}"
        );
    }
}

/// Resize the open group edit 2x about the origin, then check the
/// definition sketch `s`, as placed by `i`, rendered exactly 2x — during
/// the session, and after the close and a save round trip.
fn rescale_group_session_and_check(d: &mut Document, s: SketchId, i: InstanceId) {
    let before = placed_sketch(d, s, d.instance_pose(i).unwrap());
    let def_local = placed_sketch(d, s, Transform::IDENTITY);
    d.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0)).unwrap();
    let during = placed_sketch(d, s, d.instance_pose(i).unwrap());
    assert_scaled(&before, &during, 2.0, "placed drawing during the session");
    assert_scaled(
        &def_local,
        &placed_sketch(d, s, Transform::IDENTITY),
        1.0,
        "definition-local drawing (the pose carries the resize)",
    );
    d.close_group_session().unwrap();
    let after = placed_sketch(d, s, d.instance_pose(i).unwrap());
    assert_scaled(&before, &after, 2.0, "placed drawing after the close");

    // Undo restores the drawing exactly.
    d.undo().unwrap(); // the close: the session reopens
    d.undo().unwrap(); // the resize
    assert_scaled(
        &before,
        &placed_sketch(d, s, d.instance_pose(i).unwrap()),
        1.0,
        "undo restores the placed drawing",
    );
}

/// A group holding drawing is copied inside an open group edit, and the
/// copy made into a component in the same edit: the copied drawing is now
/// definition-owned and must not scale on top of its placement.
#[test]
fn group_edit_resize_leaves_copied_group_drawing_made_component_at_definition_size() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let b = unit_box(&mut d, 3.0);
    let h = d.group_nodes(&[NodeId::Object(a)]).unwrap().0;
    d.open_group_session(h).unwrap();
    let s = drawn_square(&mut d, 6.0, 0.0);
    d.close_group_session().unwrap();
    assert_eq!(d.sketch_owner_group(s), Some(h));
    let g = d
        .group_nodes(&[NodeId::Group(h), NodeId::Object(b)])
        .unwrap()
        .0;
    d.open_group_session(g).unwrap();
    let (n, _) = d
        .duplicate_node(
            NodeId::Group(h),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Independent,
        )
        .unwrap();
    let NodeId::Group(copy) = n else {
        panic!("a group copy")
    };
    let held = d.group_member_sketches(copy)[0];
    let (c, i, _) = d.make_component(&[NodeId::Group(copy)]).unwrap();
    assert_eq!(d.sketch_owner_component(held), Some(c));
    rescale_group_session_and_check(&mut d, held, i);
}

/// The same through an object's own face drawing: the copy's line must
/// stay on the copy's face in the definition.
#[test]
fn group_edit_resize_leaves_copied_face_line_made_component_at_definition_size() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let top = plane_z(1.0);
    let parts = d.draft_participants(top, None);
    d.draft(top, None, &parts, "Line", |w| {
        w.add_segment(Point3::new(0.2, 0.2, 1.0), Point3::new(0.8, 0.6, 1.0))
            .map(|_| ())
    })
    .unwrap();
    assert_eq!(d.object_owned_sketches(a).len(), 1);
    let g = d.group_nodes(&[NodeId::Object(a)]).unwrap().0;
    d.open_group_session(g).unwrap();
    let (n, _) = d
        .duplicate_node(
            NodeId::Object(a),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            LinkPolicy::Independent,
        )
        .unwrap();
    let NodeId::Object(copy) = n else {
        panic!("an object copy")
    };
    let held = d.object_owned_sketches(copy)[0];
    let (c, i, _) = d.make_component(&[NodeId::Object(copy)]).unwrap();
    assert_eq!(d.sketch_owner_component(held), Some(c));
    rescale_group_session_and_check(&mut d, held, i);
}

/// Sibling path: drawing made (not copied) in the open group edit, given
/// to a member group, and that group made into a component.
#[test]
fn group_edit_resize_leaves_session_drawing_made_component_at_definition_size() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let b = unit_box(&mut d, 3.0);
    let h = d.group_nodes(&[NodeId::Object(a)]).unwrap().0;
    let g = d
        .group_nodes(&[NodeId::Group(h), NodeId::Object(b)])
        .unwrap()
        .0;
    d.open_group_session(g).unwrap();
    let s = drawn_square(&mut d, 6.0, 0.0);
    d.set_sketch_group(s, Some(h)).unwrap();
    let (c, i, _) = d.make_component(&[NodeId::Group(h)]).unwrap();
    assert_eq!(d.sketch_owner_component(s), Some(c));
    rescale_group_session_and_check(&mut d, s, i);
}

/// Control: a flat component rescales once.
#[test]
fn rescale_document_scales_a_flat_component_once() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 1.0);
    d.make_component(&[NodeId::Object(a)]).unwrap();
    let before = world_points(&d);
    d.rescale_document(2.0).unwrap();
    assert_scaled(&before, &world_points(&d), 2.0, "flat component");
}

/// A component holding a moved nested instance: the nested content scales
/// once, through the outer placement, and the nested pose is untouched.
#[test]
fn rescale_document_scales_a_nested_component_once() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 1.0);
    let (_, inner, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    d.transform_instance(inner, &Transform::translation(Vec3::new(2.0, 0.0, 0.0)))
        .unwrap();
    d.make_component(&[NodeId::Instance(inner)]).unwrap();
    let nested_pose = d.instance_pose(inner).unwrap();
    let before = world_points(&d);

    let ch = d.rescale_document(2.0).unwrap();
    assert_scaled(&before, &world_points(&d), 2.0, "nested component");
    assert_eq!(
        d.instance_pose(inner).unwrap(),
        nested_pose,
        "a definition-local pose stays at the definition's authored placement"
    );
    assert!(!ch.instances_touched.contains(&inner));

    let loaded = Document::load(&d.save()).expect("reload");
    assert_scaled(
        &before,
        &world_points(&loaded),
        2.0,
        "nested component, reloaded",
    );

    d.undo().unwrap();
    assert_scaled(
        &before,
        &world_points(&d),
        1.0,
        "undo restores the nested component",
    );
}

/// The surfaced member instances of the open component edit.
fn surfaced_instances(d: &Document) -> Vec<InstanceId> {
    d.session_direct_members()
        .unwrap()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .collect()
}

/// A component holding a nested unit-box instance and a loose box at x=3:
/// a 2x resize about the origin in its edit doubles both, and the close
/// writes the doubled nested placement into the definition.
#[test]
fn component_edit_resize_scales_nested_member_instances() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let (_, inner, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    let b = unit_box(&mut d, 3.0);
    let (_, outer, _) = d
        .make_component(&[NodeId::Instance(inner), NodeId::Object(b)])
        .unwrap();
    let before = world_points(&d);

    d.open_explode_session(outer).unwrap();
    let si = surfaced_instances(&d);
    assert_eq!(si.len(), 1);
    let si = si[0];
    let ch = d.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0)).unwrap();
    assert!(
        d.object(b)
            .unwrap()
            .vertices()
            .values()
            .any(|v| approx(v.position, Point3::new(8.0, 2.0, 2.0))),
        "the loose member box scaled"
    );
    let far = d
        .instance_pose(si)
        .unwrap()
        .apply_point(Point3::new(1.0, 1.0, 1.0));
    assert!(
        approx(far, Point3::new(2.0, 2.0, 2.0)),
        "the nested member instance scaled in the session: far corner {far:?}"
    );
    assert!(ch.instances_touched.contains(&si));
    assert_scaled(
        &before,
        &world_points(&d),
        2.0,
        "component edit during the session",
    );

    d.close_explode_session().unwrap();
    assert_scaled(&before, &world_points(&d), 2.0, "component after the close");
    let loaded = Document::load(&d.save()).expect("reload");
    assert_scaled(&before, &world_points(&loaded), 2.0, "component, reloaded");

    d.undo().unwrap(); // the close: the session reopens
    d.undo().unwrap(); // the resize
    assert_scaled(
        &before,
        &world_points(&d),
        1.0,
        "undo restores the component",
    );
}

/// A component holding only nested instances: the resize must not be a
/// silent no-op.
#[test]
fn component_edit_resize_of_only_nested_instances_scales_them() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let b = unit_box(&mut d, 3.0);
    let (_, i1, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    let (_, i2, _) = d.make_component(&[NodeId::Object(b)]).unwrap();
    let (_, outer, _) = d
        .make_component(&[NodeId::Instance(i1), NodeId::Instance(i2)])
        .unwrap();
    let before = world_points(&d);
    d.open_explode_session(outer).unwrap();
    d.rescale_session(2.0, Point3::new(0.0, 0.0, 0.0)).unwrap();
    assert_scaled(
        &before,
        &world_points(&d),
        2.0,
        "instances-only component edit",
    );
    d.close_explode_session().unwrap();
    assert_scaled(
        &before,
        &world_points(&d),
        2.0,
        "instances-only component after the close",
    );
}

// ------------------------------------- a shrink that leaves nothing to open

const ORIGIN: Point3 = Point3 {
    x: 0.0,
    y: 0.0,
    z: 0.0,
};

/// A unit box in a component nested in another.
fn nested_box() -> (Document, InstanceId, InstanceId) {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let (_, inner, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    let (_, outer, _) = d.make_component(&[NodeId::Instance(inner)]).unwrap();
    (d, outer, inner)
}

/// Opens the outer component, then the one in it.
fn opens(d: &Document, outer: InstanceId, inner: InstanceId) -> bool {
    let mut d = d.clone();
    d.open_explode_session(outer).is_ok() && d.open_explode_session(inner).is_ok()
}

/// The check, the resize and what can be opened afterwards agree, on both
/// sides of the smallest size a component can be opened at.
#[test]
fn a_model_shrink_is_blocked_exactly_where_a_component_stops_opening() {
    let mut blocked = 0;
    for f in [2.0, 1.0, 0.5, 1e-2, 1e-3, 1.1e-4, 9e-5, 1e-5, 1e-6, 1e-9] {
        let (mut d, outer, inner) = nested_box();
        assert!(opens(&d, outer, inner));
        let check = d.rescale_document_check(f);
        let before = d.save();
        match d.rescale_document(f) {
            Ok(_) => {
                assert_eq!(check, Ok(()), "{f}");
                assert!(opens(&d, outer, inner), "{f}: resized and cannot be opened");
                Document::load(&d.save()).expect("reopens");
            }
            Err(e) => {
                blocked += 1;
                assert_eq!(e, DocumentError::RescaleLeavesComponentUnopenable, "{f}");
                assert_eq!(check, Err(e), "{f}");
                assert_eq!(d.save(), before, "{f}: a refused resize changes nothing");
            }
        }
    }
    assert_eq!(blocked, 4, "9e-5 and below");
}

/// The same inside an open component and an open group.
#[test]
fn a_scoped_shrink_is_blocked_where_the_nested_component_stops_opening() {
    for (f, fits) in [(1e-3, true), (1e-5, false)] {
        let (mut d, outer, inner) = nested_box();
        d.open_explode_session(outer).unwrap();
        assert_eq!(d.rescale_session_check(f).is_ok(), fits, "component {f}");
        let got = d.rescale_session(f, ORIGIN).map(|_| ());
        assert_eq!(got.is_ok(), fits, "component {f}: {got:?}");
        d.close_explode_session().unwrap();
        assert!(opens(&d, outer, inner), "component {f}");

        let (mut d, outer, inner) = nested_box();
        let (g, _) = d.group_nodes(&[NodeId::Instance(outer)]).unwrap();
        d.open_group_session(g).unwrap();
        assert_eq!(d.rescale_session_check(f).is_ok(), fits, "group {f}");
        let got = d.rescale_session(f, ORIGIN).map(|_| ());
        assert_eq!(got.is_ok(), fits, "group {f}: {got:?}");
        assert!(opens(&d, outer, inner), "group {f}");
    }
}

/// A small part stops opening long before its placement is too small, and
/// the check sees that too.
#[test]
fn a_shrink_that_makes_a_nested_part_too_small_is_blocked() {
    let (mut d, outer, inner) = nested_box();
    d.transform_instance(outer, &Transform::uniform_scale(2e-3))
        .unwrap();
    assert!(opens(&d, outer, inner));
    for f in [0.9, 0.5, 0.2, 0.1, 0.06, 0.04, 0.01] {
        let mut e = d.clone();
        let check = e.rescale_document_check(f);
        assert_eq!(e.rescale_document(f).map(|_| ()), check, "{f}");
        assert!(opens(&e, outer, inner), "{f}");
    }
    assert!(d.rescale_document_check(0.04).is_err());
}

/// One placement that stays large enough keeps the component editable, and
/// one that could not be opened to begin with stops nothing.
#[test]
fn a_shrink_goes_through_while_the_component_can_still_be_opened() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    let (def, big, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    d.place_instance(def, Transform::uniform_scale(2e-4))
        .unwrap();
    assert_eq!(d.rescale_document_check(1e-2), Ok(()));
    d.rescale_document(1e-2).unwrap();
    assert!(d.clone().open_explode_session(big).is_ok());

    // A resize that grows is never blocked, whatever is in the model.
    assert_eq!(d.rescale_document_check(10.0), Ok(()));
    d.rescale_document(10.0).unwrap();
}

/// A component open for editing is still drawn at its other placement, and
/// what is nested in it can be opened from there.
#[test]
fn a_scoped_shrink_counts_the_other_placement_of_the_open_component() {
    let (mut d, outer, inner) = nested_box();
    let def = d.instance_def(outer).unwrap();
    d.place_instance(def, Transform::uniform_scale(100.0))
        .unwrap();
    d.open_explode_session(outer).unwrap();
    // 3e-5 here, 3e-3 there.
    d.rescale_session(3e-5, ORIGIN).unwrap();
    d.close_explode_session().unwrap();
    let there = d
        .instance_ids()
        .into_iter()
        .find(|&i| i != outer && d.instance_is_world(i))
        .unwrap();
    assert!(opens(&d, there, inner));
}

/// The block is for a component nested in another. A model of plain
/// placements shrinks at any factor.
#[test]
fn a_shrink_of_a_component_nested_in_nothing_is_not_blocked() {
    let mut d = Document::new();
    let a = unit_box(&mut d, 0.0);
    d.make_component(&[NodeId::Object(a)]).unwrap();
    assert_eq!(d.rescale_document_check(1e-6), Ok(()));
    d.rescale_document(1e-6).unwrap();
    Document::load(&d.save()).expect("reopens");
}
