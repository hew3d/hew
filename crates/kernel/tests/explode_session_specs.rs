//! Executable specs for the **explode session** prototype
//! (docs/design/explode-session-prototype.md, branch `proto/explode-session`).
//! PROTOTYPE — nothing here implies these surfaces are staying; the design
//! doc explains the experiment and what it is trying to answer.
//!
//! The contract under test:
//! - `open_explode_session` bakes a component instance's live members and
//!   definition-owned sketches into WORLD-owned geometry at the instance's
//!   pose (SAME `ObjectId`/`SketchId`s — a move, not `explode_instance`'s
//!   copy), and hides every live instance of that definition; refuses typed
//!   on a non-similarity pose (mirrors are fine), or a second session.
//! - the user edits the (now plain world) members with the ordinary tool
//!   set; `close_explode_session` folds them back — unbaking a touched
//!   member, restoring an untouched one from its pristine snapshot
//!   verbatim, folding in anything created mid-session, dropping anything
//!   deleted mid-session from membership, and unhiding the instances.
//! - session open/close are themselves ordinary, granular history actions.
//! - saving for persistence mid-session transparently serializes AS IF the
//!   session were closed, without touching the live document.
//! - ops that would restructure the tree, mutate instance poses, or derive
//!   new geometry from OUTSIDE the session refuse typed
//!   (`ExplodeSessionScope`) — the kernel backstop behind the app's own
//!   session modality.
//! - a close that finds the definition emptied deletes definition and
//!   instances outright (SketchUp's posture), fully undoable — unless a
//!   live definition still nests it, which stays, empty.
//! - the cycle and depth gates on placing a definition mid-session read the
//!   whole frame stack, not just the innermost frame.

use kernel::trig;
use kernel::{
    ComponentId, Document, DocumentError, InstanceId, KernelOp, NodeId, ObjectId, Plane, Point3,
    Transform, Vec3,
};

// ----------------------------------------------------------------- helpers

/// The ground (z = 0) plane.
fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

/// Draws an axis-aligned rectangle directly into `s` (bypassing gestures —
/// undo grouping is not what these specs are about), returning its sole
/// region.
fn draw_rect(
    doc: &mut Document,
    s: kernel::SketchId,
    corners: [Point3; 4],
) -> kernel::SketchRegionId {
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(corners[i], corners[(i + 1) % 4])
            .expect("rectangle segment");
    }
    doc.extrudable_regions(s).expect("sketch is live")[0]
}

/// Builds an axis-aligned box `[x0,x1] x [y0,y1] x [z0,z1]` as a fresh world
/// object via a ground sketch + extrusion, returning its `ObjectId`.
fn build_box(doc: &mut Document, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let region = draw_rect(
        doc,
        s,
        [
            Point3::new(x0, y0, z0),
            Point3::new(x1, y0, z0),
            Point3::new(x1, y1, z0),
            Point3::new(x0, y1, z0),
        ],
    );
    let (id, _) = doc.extrude_region(s, region, z1 - z0).expect("extrude box");
    id
}

/// Two non-overlapping boxes folded into one component via an
/// identity-posed instance — the common fixture for every spec that does
/// not itself need a non-identity pose. Returns `(component, instance,
/// member_a, member_b)`.
fn two_member_component(doc: &mut Document) -> (ComponentId, InstanceId, ObjectId, ObjectId) {
    let a = build_box(doc, 0.0, 0.0, 0.0, 2.0, 2.0, 1.0);
    let b = build_box(doc, 4.0, 0.0, 0.0, 6.0, 2.0, 1.0);
    let (component, instance, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("make_component");
    (component, instance, a, b)
}

/// The face of a live object whose outward normal most nearly matches
/// `dir` — `component_edit_k2_specs.rs`'s `face_matching`, duplicated
/// (integration test binaries share no code).
fn face_matching(doc: &Document, object: ObjectId, dir: Vec3) -> kernel::FaceId {
    let obj = doc.object(object).expect("object is live");
    obj.faces()
        .iter()
        .max_by(|(_, a), (_, b)| {
            a.plane
                .normal()
                .dot(dir)
                .partial_cmp(&b.plane.normal().dot(dir))
                .expect("finite dot products")
        })
        .map(|(id, _)| id)
        .expect("object has faces")
}

/// Max Euclidean deviation between `orig`'s vertex positions and
/// `current`'s, matched by `VertexId` (stable as long as topology — vertex
/// count — never changed, true for a plain translate-only push/pull).
fn max_vertex_deviation(orig: &kernel::Object, current: &kernel::Object) -> f64 {
    orig.vertices()
        .iter()
        .map(|(vid, v)| {
            let cur = current
                .vertices()
                .get(vid)
                .expect("vertex id stable across a translate-only push/pull");
            (cur.position - v.position).length()
        })
        .fold(0.0, f64::max)
}

// --------------------------------------------------------------- spec 1

/// **Id durability**: opening a session retargets ownership to World and
/// closing folds it back to Definition — same `ObjectId`s, same
/// `ComponentId`, identical membership, throughout.
#[test]
fn ids_and_ownership_survive_a_full_open_close_round_trip() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);

    let members_before = doc.def_members(component).expect("live component");
    assert_eq!(members_before, vec![member_a, member_b]);
    assert!(!doc.visible_object_ids().contains(&member_a));
    assert!(doc.instance_ids().contains(&instance));

    doc.open_explode_session(instance).expect("open session");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    // Members are now WORLD objects: visible directly, no longer listed as
    // this (or any) definition's members.
    assert!(doc.visible_object_ids().contains(&member_a));
    assert!(doc.visible_object_ids().contains(&member_b));
    // `ComponentDef.members` still lists them (the validator's narrowly
    // scoped session exemption — see `debug_validate_tree`), but neither
    // resolves to a `Definition`-owned object while the session is open.
    assert_eq!(
        doc.def_members(component).expect("still live"),
        vec![member_a, member_b]
    );
    // The entered instance (and every sibling of `component`) is hidden.
    assert!(!doc.instance_ids().contains(&instance));

    doc.close_explode_session().expect("close session");
    assert_eq!(doc.explode_session_instance(), None);

    let members_after = doc.def_members(component).expect("live component");
    assert_eq!(
        members_after,
        vec![member_a, member_b],
        "same ids, same order, back on the definition"
    );
    assert!(!doc.visible_object_ids().contains(&member_a));
    assert!(!doc.visible_object_ids().contains(&member_b));
    assert!(doc.instance_ids().contains(&instance));
}

// --------------------------------------------------------------- spec 2

/// **Undo granularity**: with session open/close recorded as ordinary
/// history actions, undo after a closed session steps back through the
/// close boundary, through each intra-session op, through the open — with
/// correct geometry/ownership at every step — and redo replays forward to
/// the same final state.
#[test]
fn undo_steps_granularly_through_the_session_boundary() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);
    // Identity pose (fresh `make_component` instance): bake/unbake are exact
    // no-ops, so this spec can assert bit-exact geometry at every step —
    // drift under a non-trivial pose is spec 3's concern, not this one's.

    doc.open_explode_session(instance).expect("open");
    assert_eq!(doc.explode_session_instance(), Some(instance));

    // Touch member_a: push one of its faces out by 0.25.
    let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    let pushed_object = doc
        .apply_object_op(
            member_a,
            KernelOp::PushPull {
                face: top,
                distance: 0.25,
            },
        )
        .expect("push/pull member_a")
        .0;
    let _ = pushed_object;
    let member_a_pushed = doc.object(member_a).expect("live").clone();

    // Draw + extrude a brand-new solid mid-session — must fold in at close.
    let new_obj = build_box(&mut doc, 10.0, 10.0, 0.0, 11.0, 11.0, 1.0);

    doc.close_explode_session().expect("close");
    assert_eq!(doc.explode_session_instance(), None);

    let members_after_close = doc.def_members(component).expect("live");
    assert_eq!(members_after_close.len(), 3, "the new solid folded in");
    assert!(members_after_close.contains(&new_obj));
    assert!(!doc.visible_object_ids().contains(&member_a));
    assert!(!doc.visible_object_ids().contains(&new_obj));

    // undo #1: undo the close — re-opens the session.
    doc.undo().expect("undo close");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    assert!(
        doc.visible_object_ids().contains(&new_obj),
        "the folded-in solid is back to being a plain world object"
    );
    assert!(doc.visible_object_ids().contains(&member_a));
    assert_eq!(
        doc.object(member_a).expect("live").faces().len(),
        member_a_pushed.faces().len()
    );

    // undo #2: undo the extrude — the new solid disappears again.
    doc.undo().expect("undo extrude");
    assert!(!doc.visible_object_ids().contains(&new_obj));
    assert!(
        doc.visible_object_ids().contains(&member_a),
        "still mid-session"
    );

    // undo #3: undo the push/pull — member_a's geometry returns to its
    // freshly-baked (pre-edit) state, still a world object mid-session.
    doc.undo().expect("undo push/pull");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    let top_after_undo = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    let z = doc.object(member_a).expect("live").faces()[top_after_undo]
        .plane
        .signed_distance(Point3::new(0.0, 0.0, 0.0));
    assert!(
        (z.abs() - 1.0).abs() < 1e-9,
        "top face back at its pre-push height, z-offset was {z}"
    );

    // undo #4: undo the open — the session is gone, everything back to the
    // definition, the instance visible again.
    doc.undo().expect("undo open");
    assert_eq!(doc.explode_session_instance(), None);
    assert!(doc.instance_ids().contains(&instance));
    let members_final = doc.def_members(component).expect("live");
    assert_eq!(members_final, vec![member_a, member_b]);
    assert!(!doc.visible_object_ids().contains(&member_a));

    // redo x4: forward to the exact same final state the forward pass built.
    doc.redo().expect("redo open");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    doc.redo().expect("redo push/pull");
    doc.redo().expect("redo extrude");
    doc.redo().expect("redo close");
    assert_eq!(doc.explode_session_instance(), None);
    let members_redone = doc.def_members(component).expect("live");
    assert_eq!(members_redone.len(), 3);
    assert!(members_redone.contains(&new_obj));
    assert!(members_redone.contains(&member_a));
    assert!(members_redone.contains(&member_b));
}

// --------------------------------------------------------------- spec 3

/// **Drift measurement**: 100 open/close cycles under an oblique
/// rotation + uniform-scale + translation pose, touching ONE member each
/// cycle (forcing the pose/pose⁻¹ round trip) and never touching the
/// other (the pristine-snapshot path). Prints the measured max vertex
/// deviation of each — these numbers go verbatim into the findings — and
/// asserts the untouched member is bit-exact while the touched member
/// stays under a generous bound.
#[test]
fn drift_measurement_over_100_open_close_cycles() {
    let mut doc = Document::new();
    let (_component, instance, member_a, member_b) = two_member_component(&mut doc);

    let pose = Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.9)
        .expect("well-defined rotation axis")
        .then(&Transform::uniform_scale(2.37))
        .then(&Transform::translation(Vec3::new(5.0, -3.0, 2.0)));
    assert!(pose.similarity_scale().is_some());
    assert!(pose.determinant() > 0.0);
    doc.transform_instance(instance, &pose)
        .expect("compose the oblique pose onto the identity instance");

    let orig_a = doc.object(member_a).expect("live").clone();
    let orig_b = doc.object(member_b).expect("live").clone();

    for _ in 0..100 {
        doc.open_explode_session(instance).expect("open");
        let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
        doc.apply_object_op(
            member_a,
            KernelOp::PushPull {
                face: top,
                distance: 0.05,
            },
        )
        .expect("push member_a out");
        let top2 = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
        doc.apply_object_op(
            member_a,
            KernelOp::PushPull {
                face: top2,
                distance: -0.05,
            },
        )
        .expect("pull member_a back");
        // member_b is never touched this cycle — the pristine-snapshot path.
        doc.close_explode_session().expect("close");
    }

    let final_a = doc.object(member_a).expect("live");
    let final_b = doc.object(member_b).expect("live");
    let drift_a = max_vertex_deviation(&orig_a, final_a);
    let drift_b = max_vertex_deviation(&orig_b, final_b);
    eprintln!(
        "explode-session drift over 100 cycles — touched member: {drift_a:e} m, \
         untouched member: {drift_b:e} m"
    );

    assert_eq!(
        drift_b, 0.0,
        "the untouched member is restored from its pristine snapshot verbatim every close — must be bit-exact"
    );
    assert!(
        drift_a < 1e-6,
        "touched member's pose round-trip drift {drift_a:e} exceeded the generous 1e-6 bound"
    );
}

// --------------------------------------------------------------- spec 4

/// **Pose gate**: a non-uniformly-scaled pose refuses typed; a mirrored
/// pose opens (a reflection is a similarity with a free sign) and a member
/// edit folds back at the mirror of the edit; a uniform-scaled + rotated pose
/// opens.
/// Opens a session on a mirrored instance, shifts `member_a` by +3 in y and
/// closes.
fn mirrored_session_edit(doc: &mut Document, instance: kernel::InstanceId, member_a: ObjectId) {
    doc.transform_instance(instance, &Transform::scale(Vec3::new(-1.0, 1.0, 1.0)))
        .expect("mirror the instance");
    doc.open_explode_session(instance).expect("open mirrored");
    doc.transform_object(member_a, &Transform::translation(Vec3::new(0.0, 3.0, 0.0)))
        .expect("edit a member");
    doc.close_explode_session().expect("close");
}

#[test]
fn mirrored_session_edit_lands_in_the_shared_definition() {
    let mut doc = Document::new();
    let (component, instance, member_a, _member_b) = two_member_component(&mut doc);
    let before: Vec<Point3> = doc
        .object(member_a)
        .unwrap()
        .vertices()
        .values()
        .map(|v| v.position)
        .collect();
    let (plain, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("a plain second placement");
    mirrored_session_edit(&mut doc, instance, member_a);
    // The definition itself moved by +3 in y (the mirror leaves y alone).
    // Every placement shares that geometry, so the plain placement shows the
    // same edit un-mirrored: its pose is untouched and its world geometry is
    // the definition's own.
    let after = doc.object(member_a).unwrap();
    let mut want: Vec<Point3> = before
        .iter()
        .map(|p| *p + Vec3::new(0.0, 3.0, 0.0))
        .collect();
    let mut got: Vec<Point3> = after.vertices().values().map(|v| v.position).collect();
    let key = |p: &Point3| (p.x, p.y, p.z);
    want.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap());
    got.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap());
    for (g, w) in got.iter().zip(&want) {
        assert!(g.approx_eq(*w, 1e-9), "{g:?} vs {w:?}");
    }
    let plain_pose = doc
        .instance_pose(plain)
        .expect("plain placement still live");
    assert!(
        plain_pose.determinant() > 0.0,
        "the plain placement stays unmirrored"
    );
    let plain_world: Vec<Point3> = got.iter().map(|p| plain_pose.apply_point(*p)).collect();
    let min = |f: fn(&Point3) -> f64| plain_world.iter().map(f).fold(f64::MAX, f64::min);
    let max = |f: fn(&Point3) -> f64| plain_world.iter().map(f).fold(f64::MIN, f64::max);
    // Member A started at x 0..2, y 0..2; the edit moved it to y 3..5, and
    // the plain placement (shifted +10 in x) shows it there, unmirrored.
    assert!((min(|p| p.y) - 3.0).abs() < 1e-9 && (max(|p| p.y) - 5.0).abs() < 1e-9);
    assert!((min(|p| p.x) - 10.0).abs() < 1e-9 && (max(|p| p.x) - 12.0).abs() < 1e-9);
    assert!(after.signed_volume() > 0.0);
}

#[test]
fn mirrored_session_survives_undo_redo_and_reopen() {
    let mut doc = Document::new();
    let (_component, instance, member_a, _member_b) = two_member_component(&mut doc);
    let start = doc.save();
    let depth0 = doc.undo_depth();
    mirrored_session_edit(&mut doc, instance, member_a);
    let end = doc.save();
    let steps = doc.undo_depth() - depth0;
    assert!(steps >= 3, "mirror, open+edit, close are separate steps");
    for _ in 0..steps {
        doc.undo().expect("undo");
    }
    assert_eq!(doc.save(), start, "undo restores the exact bytes");
    for _ in 0..steps {
        doc.redo().expect("redo");
    }
    assert_eq!(doc.save(), end, "redo re-applies the exact bytes");
    let back = Document::load(&end).expect("reopen");
    assert_eq!(back.save(), end);
    for oid in back.visible_object_ids() {
        let o = back.object(oid).unwrap();
        o.validate().expect("valid after reopen");
        assert!(o.signed_volume() > 0.0);
    }
}

#[test]
fn pose_gate_refuses_non_similarity_and_opens_mirrors() {
    let mut doc = Document::new();
    let (_component, instance, member_a, member_b) = two_member_component(&mut doc);

    // Non-uniform scale: refused typed.
    doc.transform_instance(instance, &Transform::scale(Vec3::new(1.0, 2.0, 1.0)))
        .expect("compose a non-uniform scale");
    assert_eq!(
        doc.open_explode_session(instance).unwrap_err(),
        DocumentError::ExplodeSessionPoseUnsupported
    );
    // Undo the non-uniform scale back to identity (its own exact inverse).
    doc.transform_instance(instance, &Transform::scale(Vec3::new(1.0, 0.5, 1.0)))
        .expect("undo the non-uniform scale");

    // Mirror: opens. Members become plain world objects at their mirrored
    // positions; an edit then folds back so the posed instance shows the
    // mirror of the edit.
    let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0));
    doc.transform_instance(instance, &mirror)
        .expect("compose a mirror");
    doc.open_explode_session(instance)
        .expect("a mirrored pose opens a session");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    for m in [member_a, member_b] {
        let o = doc.object(m).expect("member live in the session");
        assert!(o.validate().is_ok());
        assert_eq!(o.watertight(), kernel::WatertightState::Watertight);
        assert!(o.signed_volume() > 0.0, "session member is outward-facing");
    }
    let local_before = {
        // Definition-frame positions are the mirror of the session's world ones.
        let w = doc.object(member_a).unwrap();
        w.vertices()
            .values()
            .map(|v| mirror.apply_point(v.position))
            .collect::<Vec<_>>()
    };
    let shift = Vec3::new(0.0, 3.0, 0.0);
    doc.transform_object(member_a, &Transform::translation(shift))
        .expect("edit a member inside the session");
    let world_after = doc.object(member_a).unwrap().clone();
    doc.close_explode_session().expect("close mirrored session");
    assert_eq!(doc.explode_session_instance(), None);
    // The instance shows the mirror of the edit: pose * folded-back local
    // position equals the edited world position, to 1e-9.
    let pose = doc.instance_pose(instance).expect("instance is back");
    let folded = doc
        .object(member_a)
        .expect("member is a definition member again");
    assert!(folded.validate().is_ok());
    assert_eq!(folded.watertight(), kernel::WatertightState::Watertight);
    assert!(folded.signed_volume() > 0.0);
    for (vid, v) in world_after.vertices().iter() {
        let local = folded
            .vertices()
            .get(vid)
            .expect("vertex id survives")
            .position;
        let shown = pose.apply_point(local);
        assert!(
            shown.approx_eq(v.position, 1e-9),
            "shown {shown:?} vs edited world {:?}",
            v.position
        );
    }
    // And the definition-frame geometry moved by the mirror of the edit
    // (mirror leaves y alone, so +3 in y).
    let mut want: Vec<_> = local_before.iter().map(|p| *p + shift).collect();
    let mut got: Vec<_> = folded.vertices().values().map(|v| v.position).collect();
    let key = |p: &Point3| (p.x, p.y, p.z);
    want.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap());
    got.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap());
    for (g, w) in got.iter().zip(&want) {
        assert!(g.approx_eq(*w, 1e-9), "{g:?} vs {w:?}");
    }
    // A pure axis mirror is its own inverse.
    doc.transform_instance(instance, &Transform::scale(Vec3::new(-1.0, 1.0, 1.0)))
        .expect("undo the mirror");

    // Uniform scale + rotation: a similarity with positive determinant — opens.
    doc.transform_instance(
        instance,
        &Transform::rotation(Vec3::new(1.0, 1.0, 1.0), 0.4).unwrap(),
    )
    .expect("compose a rotation");
    doc.transform_instance(instance, &Transform::uniform_scale(1.7))
        .expect("compose a uniform scale");
    doc.open_explode_session(instance)
        .expect("a similarity pose with positive determinant opens");
    doc.close_explode_session().expect("close");
}

// --------------------------------------------------------------- spec 5

/// **Metadata survival**: a member carrying analytic circle/cylinder
/// metadata round-trips a session (bake at open scales the radius by the
/// pose's uniform factor; the fold at close restores it) with the
/// metadata intact and the radius correctly restored.
#[test]
fn analytic_cylinder_metadata_survives_a_session_round_trip() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let center = Point3::new(1.0, 1.0, 0.0);
    let radius = 0.5;
    {
        let sk = doc.sketch_mut(s).expect("live");
        sk.begin_curve_with(kernel::CurveGeom { center, radius })
            .expect("analytic circle");
        let n = 16;
        let pt = |i: usize| {
            let a = (i % n) as f64 / n as f64 * std::f64::consts::TAU;
            Point3::new(
                center.x + radius * trig::cos(a),
                center.y + radius * trig::sin(a),
                0.0,
            )
        };
        for i in 0..n {
            sk.add_segment(pt(i), pt(i + 1)).expect("chord");
        }
        sk.end_curve();
    }
    let region = doc.extrudable_regions(s).expect("live")[0];
    let (member, _) = doc
        .extrude_region(s, region, 1.0)
        .expect("extrude cylinder");

    let wall_radius = |doc: &Document, obj: ObjectId| -> f64 {
        doc.object(obj)
            .expect("live")
            .faces()
            .values()
            .find_map(|f| match f.surface {
                Some(kernel::SurfaceRef::Cylinder { radius, .. }) => Some(radius),
                _ => None,
            })
            .expect("a wall face carries the cylinder")
    };
    assert!((wall_radius(&doc, member) - radius).abs() < 1e-12);

    let (component, instance, _) = doc
        .make_component(&[NodeId::Object(member)])
        .expect("make_component");

    let scale = 1.6;
    let pose = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.3)
        .expect("well-defined")
        .then(&Transform::uniform_scale(scale));
    doc.transform_instance(instance, &pose)
        .expect("compose a similarity pose");

    doc.open_explode_session(instance).expect("open");
    // Mid-session: the member is a baked world object; its cylinder radius
    // is scaled by the pose's uniform factor — the bake's own metadata
    // math, not merely a snapshot restore.
    let baked_radius = wall_radius(&doc, member);
    assert!(
        (baked_radius - radius * scale).abs() < 1e-9,
        "baked radius {baked_radius}, expected {}",
        radius * scale
    );

    doc.close_explode_session().expect("close");
    let restored_radius = wall_radius(&doc, member);
    assert!(
        (restored_radius - radius).abs() < 1e-9,
        "restored radius {restored_radius}, expected {radius}"
    );
    let members = doc.def_members(component).expect("live");
    assert_eq!(members, vec![member]);
}

// --------------------------------------------------------------- spec 6

/// **Deletion during session**: deleting one member mid-session drops it
/// from the definition's membership at close; undo of the whole chain
/// restores it.
#[test]
fn deleting_a_member_mid_session_drops_it_from_membership_at_close() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);

    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(member_b))
        .expect("delete member_b as a plain world object");
    doc.close_explode_session().expect("close");

    let members = doc.def_members(component).expect("live");
    assert_eq!(members, vec![member_a], "member_b dropped from membership");

    // Undo the whole chain: close, delete, open.
    doc.undo().expect("undo close");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    doc.undo().expect("undo delete");
    assert!(
        doc.visible_object_ids().contains(&member_b),
        "member_b restored as a world object mid-session"
    );
    doc.undo().expect("undo open");
    assert_eq!(doc.explode_session_instance(), None);
    let members_restored = doc.def_members(component).expect("live");
    assert_eq!(members_restored, vec![member_a, member_b]);
}

// --------------------------------------------------------------- spec 7

/// Maps a point through a placement's transform and returns `(x, y, z)`.
fn map(t: &Transform, x: f64, y: f64, z: f64) -> (f64, f64, f64) {
    let p = t.apply_point(Point3::new(x, y, z));
    (p.x, p.y, p.z)
}

/// Max corner z of `object` seen through `t`.
fn top_z_through(doc: &Document, object: ObjectId, t: &Transform) -> f64 {
    doc.object(object)
        .expect("object is live")
        .vertices()
        .iter()
        .map(|(_, v)| t.apply_point(v.position).z)
        .fold(f64::MIN, f64::max)
}

/// **Live sibling placements** (ARCHITECTURE.md 2.11): two instances of
/// one definition — opening a session through one hides ONLY the entered
/// instance; the sibling stays live and its expanded placements are the
/// session's world objects seen through the session's inverse pose and
/// then the sibling's own pose, so an edit inside the session shows on the
/// sibling as it happens. Undoing the edit reverts the sibling; undoing
/// the open restores the plain definition render; closing folds the edit
/// into the definition every placement shares.
#[test]
fn opening_through_one_instance_keeps_every_sibling_live_and_showing_the_edit() {
    let mut doc = Document::new();
    let (component, instance_a, member_a, member_b) = two_member_component(&mut doc);
    let shift = Vec3::new(20.0, 0.0, 0.0);
    let (instance_b, _) = doc
        .place_instance(component, Transform::translation(shift))
        .expect("place a sibling instance");

    assert!(doc.instance_ids().contains(&instance_a));
    assert!(doc.instance_ids().contains(&instance_b));

    // Enter the SHIFTED placement, so the session's pose is not identity
    // and the sibling's inverse mapping is actually exercised.
    doc.open_explode_session(instance_b).expect("open");
    assert!(
        !doc.instance_ids().contains(&instance_b),
        "the entered instance hides"
    );
    assert!(
        doc.instance_ids().contains(&instance_a),
        "the sibling stays live"
    );
    assert_eq!(doc.instances_of(component), vec![instance_a]);
    assert_eq!(doc.session_placements(), vec![instance_a]);

    // The members are world objects at the entered pose (x in [20, 22]).
    let baked = doc.object(member_a).expect("live");
    let min_x = baked
        .vertices()
        .iter()
        .map(|(_, v)| v.position.x)
        .fold(f64::MAX, f64::min);
    assert!(
        (min_x - 20.0).abs() < 1e-9,
        "member baked to the entered pose"
    );

    // The sibling's expanded placements are exactly the session's world
    // objects, each through the inverse session pose (identity sibling
    // pose composes to just that inverse).
    let placements = doc.expanded_def_placements(component);
    assert_eq!(
        placements.iter().map(|(o, _)| *o).collect::<Vec<_>>(),
        vec![member_a, member_b]
    );
    for (_, local) in &placements {
        let (x, y, z) = map(local, 20.0, 0.0, 0.0);
        assert!(x.abs() < 1e-9 && y.abs() < 1e-9 && z.abs() < 1e-9);
    }
    assert_eq!(
        doc.expanded_def_placements_shown(component),
        vec![true, true]
    );
    // Through the sibling's own pose the member sits where the sibling is.
    let world = doc.expanded_placements();
    assert_eq!(world.len(), 2);
    for (o, t, i) in &world {
        assert_eq!(*i, instance_a);
        assert!(*o == member_a || *o == member_b);
        assert!((top_z_through(&doc, *o, t) - 1.0).abs() < 1e-9);
    }

    // Edit inside the session: the sibling shows the raised top at once.
    let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    let (_, change) = doc
        .apply_object_op(
            member_a,
            KernelOp::PushPull {
                face: top,
                distance: 0.4,
            },
        )
        .expect("edit the shared member");
    let mut completed = change;
    doc.complete_change(&mut completed);
    assert!(
        completed.instances_touched.contains(&instance_a),
        "the sibling is reported touched by a session edit"
    );
    let (_, t, _) = doc
        .expanded_placements()
        .into_iter()
        .find(|(o, _, _)| *o == member_a)
        .expect("the sibling places member a");
    assert!((top_z_through(&doc, member_a, &t) - 1.4).abs() < 1e-9);

    // Abort the edit: the sibling reverts with it.
    doc.undo().expect("undo the push/pull");
    let (_, t, _) = doc
        .expanded_placements()
        .into_iter()
        .find(|(o, _, _)| *o == member_a)
        .expect("the sibling places member a");
    assert!((top_z_through(&doc, member_a, &t) - 1.0).abs() < 1e-9);

    // Abort the session: both instances live, the plain definition back.
    // The sibling rendered the session's world geometry a moment ago, so
    // the undo reports it touched (the render/inference layers re-pull it).
    let change = doc.undo().expect("undo the open");
    assert!(change.instances_touched.contains(&instance_a));
    assert_eq!(doc.explode_session_instance(), None);
    assert!(doc.instance_ids().contains(&instance_a));
    assert!(doc.instance_ids().contains(&instance_b));
    assert!(doc.session_placements().is_empty());
    let world = doc.expanded_placements();
    assert_eq!(world.len(), 4);
    for (o, t, _) in &world {
        assert!((top_z_through(&doc, *o, t) - 1.0).abs() < 1e-9);
    }

    // Redo the open and the edit, close: every placement shares the edit.
    doc.redo().expect("redo the open");
    doc.redo().expect("redo the push/pull");
    doc.close_explode_session().expect("close");
    assert!(doc.instance_ids().contains(&instance_a));
    assert!(doc.instance_ids().contains(&instance_b));
    let members = doc.def_members(component).expect("live");
    let edited_top = face_matching(&doc, members[0], Vec3::new(0.0, 0.0, 1.0));
    let z = doc.object(members[0]).expect("live").faces()[edited_top]
        .plane
        .signed_distance(Point3::new(0.0, 0.0, 0.0));
    assert!(
        (z.abs() - 1.4).abs() < 1e-9,
        "the push/pull is visible on the shared definition"
    );
}

/// **An emptied close with a GROUPED sibling** (adversarial-review
/// finding): the siblings tombstoned with the emptied definition leave
/// their groups' member lists (a group never lists a hidden member), an
/// annotation anchored to one detaches, and undo restores the list, the
/// anchor's liveness, and the siblings exactly; redo re-empties; the saved
/// document reopens at every step.
#[test]
fn an_emptied_close_splices_a_grouped_sibling_out_of_its_group_and_undo_restores_it() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);
    let (sibling, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("sibling");
    let other = build_box(&mut doc, 30.0, 0.0, 0.0, 31.0, 1.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(sibling), NodeId::Object(other)])
        .expect("group the sibling with a plain box");
    let note = doc
        .add_leader_text(
            kernel::Anchor {
                node: Some(NodeId::Instance(sibling)),
                point: Point3::new(10.0, 0.0, 1.0),
            },
            Vec3::new(0.2, 0.2, 0.0),
            "sibling note".to_string(),
        )
        .expect("a note anchored to the sibling");
    assert_eq!(doc.annotation_detached(note), Some(false));
    let members_before = doc.group_members(group).expect("group is live");

    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(member_a)).expect("delete a");
    doc.delete_node(NodeId::Object(member_b)).expect("delete b");
    doc.close_explode_session()
        .expect("close empties the definition");

    assert!(doc.def_members(component).is_none(), "definition gone");
    assert!(
        !doc.instance_ids().contains(&sibling),
        "sibling gone with it"
    );
    assert_eq!(
        doc.group_members(group),
        Some(vec![NodeId::Object(other)]),
        "the group no longer lists the tombstoned sibling"
    );
    assert_eq!(
        doc.annotation_detached(note),
        Some(true),
        "the note detached"
    );
    Document::load(&doc.save()).expect("the saved document reopens");

    doc.undo().expect("undo the close");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    assert!(doc.instance_ids().contains(&sibling));
    assert_eq!(doc.group_members(group), Some(members_before.clone()));
    assert_eq!(doc.annotation_detached(note), Some(false));
    Document::load(&doc.save_for_persistence()).expect("the autosave bytes reopen");

    doc.redo().expect("redo the close");
    assert!(!doc.instance_ids().contains(&sibling));
    assert_eq!(doc.group_members(group), Some(vec![NodeId::Object(other)]));
    assert_eq!(doc.annotation_detached(note), Some(true));
    Document::load(&doc.save()).expect("reopens after redo");

    doc.undo().expect("undo close");
    doc.undo().expect("undo delete b");
    doc.undo().expect("undo delete a");
    doc.undo().expect("undo open");
    assert_eq!(doc.group_members(group), Some(members_before));
    assert_eq!(
        doc.def_members(component).expect("live"),
        vec![member_a, member_b]
    );
    Document::load(&doc.save()).expect("reopens fully undone");
}

/// **Sibling placements carry the session's drawing** (ARCHITECTURE.md
/// 2.11): the definition's own sketch, baked to the world at open, and a
/// free sketch drawn mid-session both render on a sibling through the
/// inverse session pose (`def_rendered_sketches`); after close the
/// definition's sketches are its own again, at identity.
#[test]
fn a_sibling_renders_the_definition_sketch_and_mid_session_drawing() {
    let mut doc = Document::new();
    let (component, instance_a, _a, _b) = two_member_component(&mut doc);
    let (instance_b, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(20.0, 0.0, 0.0)))
        .expect("sibling");
    // A def-owned sketch: a square drawn on the ground inside instance A.
    let (def_sketch, _) = doc
        .begin_sketch_on_plane_in_instance(instance_a, ground())
        .expect("def sketch");
    draw_rect(
        &mut doc,
        def_sketch,
        [
            Point3::new(8.0, 0.0, 0.0),
            Point3::new(9.0, 0.0, 0.0),
            Point3::new(9.0, 1.0, 0.0),
            Point3::new(8.0, 1.0, 0.0),
        ],
    );
    let (closed, frame) = doc.def_rendered_sketches(component).expect("live");
    assert_eq!(closed, vec![def_sketch]);
    assert_eq!(frame, Transform::IDENTITY);

    // Enter the SHIFTED placement: the def sketch bakes to x in [28, 29].
    doc.open_explode_session(instance_b).expect("open");
    let (rendered, frame) = doc.def_rendered_sketches(component).expect("live");
    assert_eq!(
        rendered,
        vec![def_sketch],
        "the baked def sketch still renders"
    );
    let p = frame.apply_point(Point3::new(28.0, 0.0, 0.0));
    assert!(
        (p.x - 8.0).abs() < 1e-9 && p.y.abs() < 1e-9,
        "the frame is the inverse session pose"
    );
    let baked_min_x = doc
        .sketch(def_sketch)
        .expect("live")
        .vertices()
        .iter()
        .map(|(_, v)| v.position.x)
        .fold(f64::MAX, f64::min);
    assert!(
        (baked_min_x - 28.0).abs() < 1e-9,
        "baked to the entered pose"
    );

    // Draw a free sketch mid-session, as a recorded gesture (the app's
    // path): a sibling renders it too — while it is still a fresh,
    // unrecorded sketch, and once its gesture is on the history.
    let drawn = doc.add_sketch(ground());
    doc.begin_sketch_gesture(drawn).expect("gesture");
    draw_rect(
        &mut doc,
        drawn,
        [
            Point3::new(25.0, 3.0, 0.0),
            Point3::new(26.0, 3.0, 0.0),
            Point3::new(26.0, 4.0, 0.0),
            Point3::new(25.0, 4.0, 0.0),
        ],
    );
    let (rendered, _) = doc.def_rendered_sketches(component).expect("live");
    assert!(
        rendered.contains(&def_sketch) && rendered.contains(&drawn),
        "a fresh mid-session sketch renders on the sibling"
    );
    doc.end_sketch_gesture(drawn).expect("gesture recorded");
    let (rendered, _) = doc.def_rendered_sketches(component).expect("live");
    assert!(rendered.contains(&def_sketch) && rendered.contains(&drawn));
    assert!(doc.session_placements().contains(&instance_a));

    doc.close_explode_session().expect("close");
    let (after, frame) = doc.def_rendered_sketches(component).expect("live");
    assert_eq!(frame, Transform::IDENTITY);
    let mut after_sorted = after.clone();
    after_sorted.sort();
    let mut expected = vec![def_sketch, drawn];
    expected.sort();
    assert_eq!(
        after_sorted, expected,
        "both are the definition's own sketches now"
    );
    let _ = instance_a;
}

/// **The frame's own drawing, as one query** (`session_frame_sketches`):
/// while a component frame is innermost it is exactly the set a sibling
/// renders (`def_rendered_sketches`) — the baked definition sketch, a
/// free sketch drawn mid-session, an owned sketch of a member — and never
/// a free sketch drawn before the open. Empty with no frame open; a group
/// frame's own drawing is specified in `group_sketch_specs.rs`.
#[test]
fn the_session_frame_sketches_are_the_sibling_rendered_set() {
    let mut doc = Document::new();
    // Drawn as a recorded gesture (the app's path), so it is history
    // before the open, not a fresh sketch.
    let outside = doc.add_sketch(ground());
    doc.begin_sketch_gesture(outside).expect("gesture");
    draw_rect(
        &mut doc,
        outside,
        [
            Point3::new(-5.0, 0.0, 0.0),
            Point3::new(-4.0, 0.0, 0.0),
            Point3::new(-4.0, 1.0, 0.0),
            Point3::new(-5.0, 1.0, 0.0),
        ],
    );
    doc.end_sketch_gesture(outside).expect("gesture recorded");
    let (component, instance, member_a, _b) = two_member_component(&mut doc);
    let (def_sketch, _) = doc
        .begin_sketch_on_plane_in_instance(instance, ground())
        .expect("def sketch");
    draw_rect(
        &mut doc,
        def_sketch,
        [
            Point3::new(8.0, 0.0, 0.0),
            Point3::new(9.0, 0.0, 0.0),
            Point3::new(9.0, 1.0, 0.0),
            Point3::new(8.0, 1.0, 0.0),
        ],
    );
    assert!(doc.session_frame_sketches().is_empty(), "no frame open");

    doc.open_explode_session(instance).expect("open");
    // An owned sketch on member A's top face (z = 1).
    let top = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ])
    .expect("top plane");
    let owned = doc.add_sketch(top);
    doc.set_sketch_object_owner(owned, Some(member_a))
        .expect("owned by member A");
    let drawn = doc.add_sketch(ground());
    let frame = doc.session_frame_sketches();
    let (rendered, _) = doc.def_rendered_sketches(component).expect("live");
    assert_eq!(frame, rendered, "one set, shared with the sibling render");
    for s in [def_sketch, owned, drawn] {
        assert!(frame.contains(&s), "{s:?} is the frame's drawing");
    }
    assert!(!frame.contains(&outside), "pre-session drawing is context");

    doc.close_explode_session().expect("close");
    assert!(doc.session_frame_sketches().is_empty(), "closed");

    // A group frame's own drawing is its own (group_sketch_specs.rs): the
    // component frame's drawing and the pre-session line stay out of it.
    let c = build_box(&mut doc, 10.0, 0.0, 0.0, 11.0, 1.0, 1.0);
    let d = build_box(&mut doc, 12.0, 0.0, 0.0, 13.0, 1.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(c), NodeId::Object(d)])
        .expect("group");
    doc.open_group_session(group).expect("open group");
    let in_group = doc.add_sketch(ground());
    let frame = doc.session_frame_sketches();
    // (A fresh sketch minted before the open and never drawn into, like
    // `drawn` above, rides along by the fresh-sketch rule; it is empty,
    // so there is nothing in it to pick.)
    assert!(frame.contains(&in_group), "group frame: its own drawing");
    for s in [outside, def_sketch, owned] {
        assert!(!frame.contains(&s), "{s:?} is not the group frame's");
    }
}

/// **Make Unique honors the session scope** (KB-36): with a session open, an
/// instance of an unrelated definition is outside it and refuses
/// `ExplodeSessionScope`, document untouched; with no session it still
/// works.
#[test]
fn make_unique_refuses_an_out_of_scope_instance_mid_session() {
    let mut doc = Document::new();
    let (_component, instance_a, _a, _b) = two_member_component(&mut doc);
    let lone = build_box(&mut doc, 40.0, 0.0, 0.0, 41.0, 1.0, 1.0);
    let (_other_def, outside, _) = doc
        .make_component(&[NodeId::Object(lone)])
        .expect("make_component");

    doc.open_explode_session(instance_a).expect("open");
    let before = doc.save_for_persistence();
    assert_eq!(
        doc.make_unique(outside).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(
        doc.save_for_persistence(),
        before,
        "the document is untouched"
    );

    doc.close_explode_session().expect("close");
    doc.make_unique(outside)
        .expect("with no session open it is fine");
}

/// **A sibling is not an operand while its definition is on loan**: the
/// definition-level surfaces addressed through a live sibling (or by
/// component id) refuse typed with `ExplodeSessionOpen`, document
/// untouched — its members are world objects right now, and editing them
/// as def-local content would corrupt them. Painting a face the sibling
/// shows is fine: it reaches the one shared object.
#[test]
fn a_live_sibling_refuses_definition_level_ops_mid_session() {
    let mut doc = Document::new();
    let (component, instance_a, member_a, _b) = two_member_component(&mut doc);
    let (instance_b, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(20.0, 0.0, 0.0)))
        .expect("place a sibling instance");
    doc.open_explode_session(instance_a).expect("open");
    let before = doc.save_for_persistence();

    assert_eq!(
        doc.transform_instance(
            instance_b,
            &Transform::translation(Vec3::new(0.0, 1.0, 0.0))
        )
        .unwrap_err(),
        DocumentError::ExplodeSessionOpen
    );
    assert_eq!(
        doc.make_unique(instance_b).unwrap_err(),
        DocumentError::ExplodeSessionOpen
    );
    assert_eq!(
        doc.transform_def_member(
            instance_b,
            member_a,
            &Transform::translation(Vec3::new(0.0, 1.0, 0.0))
        )
        .unwrap_err(),
        DocumentError::ExplodeSessionOpen
    );
    let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(
        doc.apply_def_op(
            component,
            member_a,
            KernelOp::PushPull {
                face: top,
                distance: 0.4
            }
        )
        .unwrap_err(),
        DocumentError::ExplodeSessionOpen
    );
    assert_eq!(
        doc.delete_def_member(component, member_a).unwrap_err(),
        DocumentError::ExplodeSessionOpen
    );
    assert_eq!(
        doc.begin_sketch_on_plane_in_instance(instance_b, ground())
            .unwrap_err(),
        DocumentError::ExplodeSessionOpen
    );
    assert_eq!(doc.save_for_persistence(), before, "nothing moved");

    doc.close_explode_session().expect("close");
    doc.transform_instance(
        instance_b,
        &Transform::translation(Vec3::new(0.0, 1.0, 0.0)),
    )
    .expect("a sibling is an ordinary instance again after close");
}

/// **Nested frames**: a definition B placed inside definition A, with two
/// world placements of A. Entering A's first placement and then drilling
/// into B's surfaced instance stacks two frames. A's live sibling renders
/// B's content THROUGH both frames — the inner frame's world geometry
/// through the inner inverse pose, then the outer inverse, then its own
/// pose — so an edit on a B member shows on the sibling of A at once.
#[test]
fn a_sibling_of_the_outer_frame_shows_an_edit_made_two_frames_deep() {
    let mut doc = Document::new();
    let inner = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let (def_b, inst_b, _) = doc
        .make_component(&[NodeId::Object(inner)])
        .expect("inner component");
    let outer = build_box(&mut doc, 3.0, 0.0, 0.0, 4.0, 1.0, 1.0);
    let (def_a, inst_a1, _) = doc
        .make_component(&[NodeId::Instance(inst_b), NodeId::Object(outer)])
        .expect("outer component nesting the inner one");
    let shift = Vec3::new(0.0, 10.0, 0.0);
    let (inst_a2, _) = doc
        .place_instance(def_a, Transform::translation(shift))
        .expect("second placement of A");
    let _ = def_b;

    doc.open_explode_session(inst_a1).expect("enter A");
    // B's member instance is a world instance now; drill into it.
    let surfaced = doc
        .session_direct_members()
        .expect("session open")
        .into_iter()
        .find_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .expect("the surfaced B placement");
    doc.open_explode_session(surfaced).expect("enter B");
    assert_eq!(doc.session_stack().len(), 2);

    // The sibling of A renders both A's own member and B's member.
    let placements = doc.expanded_placements();
    let for_a2: Vec<_> = placements
        .iter()
        .filter(|(_, _, i)| *i == inst_a2)
        .collect();
    assert_eq!(for_a2.len(), 2, "outer member plus the inner one");
    let inner_t = for_a2
        .iter()
        .find(|(o, _, _)| *o == inner)
        .map(|(_, t, _)| *t)
        .expect("the inner member renders on A's sibling");
    assert!((top_z_through(&doc, inner, &inner_t) - 1.0).abs() < 1e-9);
    // And where the sibling is: the inner box's origin lands at the shift.
    let (x, y, z) = map(&inner_t, 0.0, 0.0, 0.0);
    assert!(x.abs() < 1e-9 && (y - 10.0).abs() < 1e-9 && z.abs() < 1e-9);

    // Edit the inner member two frames deep; the sibling of A shows it.
    let top = face_matching(&doc, inner, Vec3::new(0.0, 0.0, 1.0));
    doc.apply_object_op(
        inner,
        KernelOp::PushPull {
            face: top,
            distance: 0.5,
        },
    )
    .expect("edit the inner member");
    let inner_t = doc
        .expanded_placements()
        .into_iter()
        .find(|(o, _, i)| *o == inner && *i == inst_a2)
        .map(|(_, t, _)| t)
        .expect("still rendered");
    assert!((top_z_through(&doc, inner, &inner_t) - 1.5).abs() < 1e-9);
    assert!(doc.session_placements().contains(&inst_a2));

    doc.close_innermost_session().expect("close B");
    let inner_t = doc
        .expanded_placements()
        .into_iter()
        .find(|(o, _, i)| *o == inner && *i == inst_a2)
        .map(|(_, t, _)| t)
        .expect("still rendered after the inner close");
    assert!((top_z_through(&doc, inner, &inner_t) - 1.5).abs() < 1e-9);
    doc.close_innermost_session().expect("close A");
    assert_eq!(doc.session_stack().len(), 0);
    Document::load(&doc.save()).expect("the saved document reopens");
}

/// **Mid-session creations show on siblings**: a solid extruded from a
/// ground sketch while the session is open is session content (it folds
/// into the definition at close), so a sibling renders it as soon as it
/// exists, and stops when it is deleted.
#[test]
fn a_solid_created_mid_session_renders_on_every_sibling() {
    let mut doc = Document::new();
    let (component, instance_a, _a, _b) = two_member_component(&mut doc);
    let (instance_b, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(20.0, 0.0, 0.0)))
        .expect("sibling");
    doc.open_explode_session(instance_a).expect("open");

    let created = build_box(&mut doc, 8.0, 0.0, 0.0, 9.0, 1.0, 1.0);
    let on_sibling = doc
        .expanded_placements()
        .into_iter()
        .find(|(o, _, i)| *o == created && *i == instance_b)
        .map(|(_, t, _)| t)
        .expect("the new solid renders on the sibling");
    let (x, _, _) = map(&on_sibling, 8.0, 0.0, 0.0);
    assert!((x - 28.0).abs() < 1e-9, "through the sibling's pose");

    doc.delete_node(NodeId::Object(created)).expect("delete it");
    assert!(
        !doc.expanded_placements()
            .iter()
            .any(|(o, _, _)| *o == created),
        "a deleted creation leaves the sibling"
    );
    doc.undo().expect("undo the delete");
    assert!(
        doc.expanded_placements()
            .iter()
            .any(|(o, _, _)| *o == created)
    );
    doc.close_explode_session().expect("close");
    assert!(
        doc.def_members(component).expect("live").contains(&created),
        "and it folded into the definition"
    );
}

// --------------------------------------------------------------- spec 8

/// **Save for persistence**: saving mid-session yields exactly the bytes a
/// closed document would, WITHOUT closing the user's live session or
/// recording anything — the app never has to yank the user out of an edit
/// to save (autosave included).
#[test]
fn save_for_persistence_mid_session_matches_a_closed_save() {
    let mut doc = Document::new();
    let (component, instance, member_a, _b) = two_member_component(&mut doc);

    doc.open_explode_session(instance).expect("open");
    // Touch a member so the close being simulated is not a trivial one.
    let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    doc.apply_object_op(
        member_a,
        KernelOp::PushPull {
            face: top,
            distance: 0.25,
        },
    )
    .expect("push/pull member_a");

    let bytes_mid_session = doc.save_for_persistence();

    // The live document is untouched: session still open, members still
    // world-owned, the edit still in place.
    assert_eq!(doc.explode_session_instance(), Some(instance));
    assert!(doc.visible_object_ids().contains(&member_a));

    // Reference: a clone actually closed the ordinary way.
    let mut closed = doc.clone();
    closed.close_explode_session().expect("close the clone");
    assert_eq!(
        bytes_mid_session,
        closed.save(),
        "persistence bytes are exactly the closed document's bytes"
    );

    // And the real close still works afterwards.
    doc.close_explode_session().expect("close");
    assert_eq!(doc.explode_session_instance(), None);
    assert!(
        doc.def_members(component)
            .expect("live")
            .contains(&member_a)
    );
}

// --------------------------------------------------------------- spec 9

/// **Un-delete across a reopened boundary**: a member deleted mid-session,
/// closed over, then revived by undoing PAST the close and THEN past the
/// deletion, still belongs to the definition when the session is closed
/// again. (Guards the `SessionClosed` recorded-lists reconstruction: a
/// re-derivation by live-filtering would lose the member and leave it as
/// loose world geometry.)
#[test]
fn undeleting_across_a_reopened_boundary_keeps_membership() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);

    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(member_b)).expect("delete b");
    doc.close_explode_session().expect("close");
    assert_eq!(
        doc.def_members(component).expect("live"),
        vec![member_a],
        "the deleted member left the definition at close"
    );

    // Walk back INTO the session, then past the deletion.
    doc.undo().expect("undo close — reopens the session");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    doc.undo().expect("undo the deletion — revives member_b");
    assert!(doc.visible_object_ids().contains(&member_b));

    // Close again: the revived member must fold back in.
    doc.close_explode_session().expect("close again");
    let members = doc.def_members(component).expect("live");
    assert_eq!(
        members,
        vec![member_a, member_b],
        "the revived member is back in the definition, in order"
    );
    assert!(
        !doc.visible_object_ids().contains(&member_b),
        "member_b renders through instances again, not as loose world geometry"
    );
}

// -------------------------------------------------------------- spec 10

/// **Pre-existing tombstones survive**: a member deleted via
/// `delete_def_member` BEFORE a session opens keeps its membership-list
/// tombstone through an open/close round trip, so that older deletion's
/// undo still restores it.
#[test]
fn a_pre_session_tombstone_survives_the_round_trip() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);

    doc.delete_def_member(component, member_b)
        .expect("tombstone member_b before any session");

    doc.open_explode_session(instance).expect("open");
    doc.close_explode_session().expect("close");

    // The old deletion is still undoable: member_b comes back.
    // (Two undos first: the close and the open.)
    doc.undo().expect("undo close");
    doc.undo().expect("undo open");
    doc.undo().expect("undo the pre-session delete_def_member");
    let members = doc.def_members(component).expect("live");
    assert_eq!(
        members,
        vec![member_a, member_b],
        "the pre-session tombstone entry survived the session"
    );
}

// -------------------------------------------------------------- spec 11

/// **Scope and structure guards**: mid-session, ops that would restructure
/// the tree, mutate instance poses, or derive new geometry from outside
/// the session refuse `ExplodeSessionScope` typed — while the same ops on
/// session geometry keep working (a mid-session duplicate folds in).
#[test]
fn structural_and_outside_scope_ops_refuse_mid_session() {
    let mut doc = Document::new();
    let outside = build_box(&mut doc, 20.0, 20.0, 0.0, 21.0, 21.0, 1.0);
    // A genuine pre-session world sketch: drawn through the RECORDED
    // gesture path (as every real tool draws), so its creation is recorded
    // BEFORE the session opens — a bare `add_sketch` + direct `sketch_mut`
    // drawing would leave it "fresh" (never gestured), a state no app flow
    // produces and one the session scope deliberately treats as its own.
    let outside_sketch = doc.add_sketch(ground());
    doc.begin_sketch_gesture(outside_sketch)
        .expect("open the drawing gesture");
    let outside_region = draw_rect(
        &mut doc,
        outside_sketch,
        [
            Point3::new(30.0, 30.0, 0.0),
            Point3::new(31.0, 30.0, 0.0),
            Point3::new(31.0, 31.0, 0.0),
            Point3::new(30.0, 31.0, 0.0),
        ],
    );
    doc.end_sketch_gesture(outside_sketch)
        .expect("record the drawing gesture");
    let (component, instance, member_a, _b) = two_member_component(&mut doc);

    doc.open_explode_session(instance).expect("open");

    // Structure and pose mutations refuse outright.
    assert_eq!(
        doc.rescale_document(2.0).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(
        doc.group_nodes(&[NodeId::Object(member_a)]).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(
        doc.make_component(&[NodeId::Object(member_a)]).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    // Placing the definition BEING EDITED refuses as the cycle it is —
    // the close would fold the new placement into its own definition.
    // (Placing an UNRELATED definition mid-session is now allowed and
    // folds in at close: nested_session_specs.)
    assert_eq!(
        doc.place_instance(component, Transform::IDENTITY)
            .unwrap_err(),
        DocumentError::ComponentCycle
    );

    // Outside-fed creations refuse; the outside geometry is untouchable.
    assert_eq!(
        doc.boolean(kernel::BooleanOp::Union, member_a, outside)
            .unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(
        doc.extrude_region(outside_sketch, outside_region, 1.0)
            .unwrap_err(),
        DocumentError::ExplodeSessionScope
    );
    assert_eq!(
        doc.duplicate_node(
            NodeId::Object(outside),
            &Transform::translation(Vec3::new(1.0, 0.0, 0.0)),
            kernel::LinkPolicy::Independent,
        )
        .unwrap_err(),
        DocumentError::ExplodeSessionScope
    );

    // The same shape of op on SESSION geometry works — and folds in.
    let (dup, _) = doc
        .duplicate_node(
            NodeId::Object(member_a),
            &Transform::translation(Vec3::new(0.0, 8.0, 0.0)),
            kernel::LinkPolicy::Independent,
        )
        .expect("duplicating a session member is allowed");
    let NodeId::Object(dup) = dup else {
        panic!("an object duplicate is an object");
    };
    doc.close_explode_session().expect("close");
    assert!(
        doc.def_members(component).expect("live").contains(&dup),
        "the mid-session duplicate folded into the definition"
    );
    assert!(
        doc.visible_object_ids().contains(&outside),
        "outside geometry untouched throughout"
    );
}

// -------------------------------------------------------------- spec 12

/// **Emptied definition**: deleting every member mid-session and closing
/// deletes the definition and its instances outright (SketchUp's posture
/// for a now-empty component) — and the whole chain is undoable back to
/// the intact original.
#[test]
fn closing_an_emptied_definition_deletes_it_and_its_instances() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);
    let (sibling, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");

    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(member_a)).expect("delete a");
    doc.delete_node(NodeId::Object(member_b)).expect("delete b");
    doc.close_explode_session().expect("close");

    assert!(
        doc.def_members(component).is_none(),
        "the emptied definition is gone"
    );
    assert!(
        !doc.instance_ids().contains(&instance) && !doc.instance_ids().contains(&sibling),
        "both instances are gone with it"
    );

    // Undo the whole chain: close, delete b, delete a, open.
    doc.undo().expect("undo close");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    doc.undo().expect("undo delete b");
    doc.undo().expect("undo delete a");
    doc.undo().expect("undo open");
    assert_eq!(doc.explode_session_instance(), None);
    assert_eq!(
        doc.def_members(component).expect("live"),
        vec![member_a, member_b],
        "definition intact again"
    );
    assert!(doc.instance_ids().contains(&instance));
    assert!(doc.instance_ids().contains(&sibling));

    // Redo the chain forward to the deleted end state.
    doc.redo().expect("redo open");
    doc.redo().expect("redo delete a");
    doc.redo().expect("redo delete b");
    doc.redo().expect("redo close");
    assert!(doc.def_members(component).is_none());
    assert!(!doc.instance_ids().contains(&sibling));
}

// -------------------------------------------------------------- spec 13

/// **Redo pushes exactly one close**: redoing a session close leaves ONE
/// `SessionClosed` on the undo stack, so the subsequent undos walk
/// close -> edit -> open with no phantom step. (Guards the
/// exit_explode_session caller-owns-the-push contract: when the core
/// pushed internally, redo's shared tail pushed the original action again
/// — a duplicate whose second undo re-entered the session from a corrupt
/// base.)
#[test]
fn redo_of_a_close_leaves_exactly_one_undo_step() {
    let mut doc = Document::new();
    let (component, instance, member_a, _b) = two_member_component(&mut doc);

    doc.open_explode_session(instance).expect("open");
    let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    doc.apply_object_op(
        member_a,
        KernelOp::PushPull {
            face: top,
            distance: 0.25,
        },
    )
    .expect("push/pull member_a");
    doc.close_explode_session().expect("close");

    // Walk back, then fully forward again via redo.
    doc.undo().expect("undo close");
    doc.undo().expect("undo push/pull");
    doc.redo().expect("redo push/pull");
    doc.redo().expect("redo close");
    assert_eq!(doc.explode_session_instance(), None);

    // Undo #1 after the redo must RE-OPEN the session (retract the close)...
    doc.undo().expect("undo the redone close");
    assert_eq!(
        doc.explode_session_instance(),
        Some(instance),
        "one undo retracts the close"
    );
    // ...and undo #2 must retract the EDIT — not a phantom second close.
    doc.undo().expect("undo the push/pull");
    assert_eq!(
        doc.explode_session_instance(),
        Some(instance),
        "still in the session: the second undo retracted the edit, not a phantom close"
    );
    let top_now = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    let z = doc.object(member_a).expect("live").faces()[top_now]
        .plane
        .signed_distance(Point3::new(0.0, 0.0, 0.0));
    assert!(
        (z.abs() - 1.0).abs() < 1e-9,
        "push/pull retracted, top back at z=1 (offset {z})"
    );
    // And undo #3 retracts the open itself.
    doc.undo().expect("undo the open");
    assert_eq!(doc.explode_session_instance(), None);
    assert_eq!(
        doc.def_members(component).expect("live").len(),
        2,
        "definition intact"
    );
}

// -------------------------------------------------------------- spec 14

/// **Grouped instances refuse**: an instance nested inside a Group cannot
/// open an explode session (the bake would orphan members from the
/// containing group; the app falls back to in-context editing) — refused
/// typed, document untouched. A top-level SIBLING of the same definition
/// opens normally: siblings stay live (ARCHITECTURE.md 2.11), so the
/// grouped one keeps its place in its group, renders the session's
/// geometry there, and the tree stays valid through the round trip.
#[test]
fn a_group_nested_instance_refuses_a_session() {
    let mut doc = Document::new();
    let (component, instance, member_a, _b) = two_member_component(&mut doc);
    let (sibling, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(instance)])
        .expect("group the first instance");

    assert_eq!(
        doc.open_explode_session(instance).unwrap_err(),
        DocumentError::ExplodeSessionGroupedInstance
    );
    assert_eq!(doc.explode_session_instance(), None);

    // The ungrouped sibling opens; the grouped placement stays a live
    // member of its group and shows the session's geometry.
    doc.open_explode_session(sibling)
        .expect("the sibling opens");
    assert!(doc.instance_ids().contains(&instance));
    assert_eq!(
        doc.group_members(group),
        Some(vec![NodeId::Instance(instance)])
    );
    let top = face_matching(&doc, member_a, Vec3::new(0.0, 0.0, 1.0));
    doc.apply_object_op(
        member_a,
        KernelOp::PushPull {
            face: top,
            distance: 0.4,
        },
    )
    .expect("edit");
    let t = doc
        .expanded_placements()
        .into_iter()
        .find(|(o, _, i)| *o == member_a && *i == instance)
        .map(|(_, t, _)| t)
        .expect("the grouped placement renders the member");
    assert!((top_z_through(&doc, member_a, &t) - 1.4).abs() < 1e-9);
    doc.close_explode_session().expect("and closes");
    assert_eq!(
        doc.group_members(group),
        Some(vec![NodeId::Instance(instance)])
    );
    Document::load(&doc.save()).expect("the saved document reopens");
}

// -------------------------------------------------------------- spec 15

/// **An undone edit stays undone across a re-close** (playtest finding):
/// open, rotate a member, close (both instances rotated), undo back INTO
/// the session, undo the rotate, close again — the definition must be
/// back at its ORIGINAL geometry. The reconstructed session must inherit
/// the ORIGINAL open's pristine snapshots (still recorded on the
/// SessionOpened action below the boundary): re-snapshotting the current,
/// already-edited geometry made the second close "restore" the edit the
/// user had just undone.
#[test]
fn an_undone_edit_stays_undone_across_a_reclose() {
    let mut doc = Document::new();
    let (component, instance, member_a, _b) = two_member_component(&mut doc);
    let original = doc.object(member_a).expect("live").clone();

    doc.open_explode_session(instance).expect("open");
    // Rotate the member -45 degrees about Z through its own corner.
    let rot = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), -45.0_f64.to_radians())
        .expect("z rotation is well-formed");
    doc.transform_object(member_a, &rot).expect("rotate member");
    doc.close_explode_session().expect("close");

    doc.undo().expect("undo close — back into the session");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    doc.undo().expect("undo the rotate");

    // Fresh close (NOT a redo): the definition must be back to original.
    doc.close_explode_session().expect("close again");
    assert_eq!(doc.explode_session_instance(), None);
    let after = doc.object(member_a).expect("live");
    let dev = max_vertex_deviation(&original, after);
    assert!(
        dev < 1e-9,
        "undone rotate leaked into the definition (max vertex deviation {dev})"
    );
    let _ = component;
}

// -------------------------------------------------------------- spec 14

/// **A definition a live definition still nests survives being emptied**:
/// deleting every member mid-session and closing would otherwise hide the
/// definition while the nested placement inside the outer definition kept
/// referencing it — a document that panics under the debug invariants and
/// saves a file that cannot be reopened. (`delete_definition` refuses the
/// same case with `DefinitionNestedInDefinition`; a close cannot refuse, so
/// the definition stays, empty.) The whole chain stays undoable.
#[test]
fn closing_an_emptied_definition_that_is_nested_elsewhere_keeps_it() {
    let mut doc = Document::new();
    let (inner, nested, member_a, member_b) = two_member_component(&mut doc);
    // Wrap the placement in an outer definition: `nested` is now a member
    // of it, and a second, world placement of the inner definition is the
    // one the session opens.
    let (_outer, _outer_instance, _) = doc
        .make_component(&[NodeId::Instance(nested)])
        .expect("wrap the placement");
    let (world, _) = doc
        .place_instance(inner, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("world placement");

    doc.open_explode_session(world).expect("open");
    doc.delete_node(NodeId::Object(member_a)).expect("delete a");
    doc.delete_node(NodeId::Object(member_b)).expect("delete b");
    doc.close_explode_session().expect("close");

    assert!(
        doc.def_members(inner).is_some(),
        "the nested definition is kept, not tombstoned"
    );
    assert!(
        doc.instance_ids().contains(&world),
        "its world placement unhides like on any other close (empty, but live)"
    );
    Document::load(&doc.save()).expect("the saved document must reopen");
    Document::load(&doc.save_for_persistence()).expect("so must a mid-edit save");

    doc.undo().expect("undo close");
    assert_eq!(doc.explode_session_instance(), Some(world));
    doc.redo().expect("redo close");
    assert!(doc.def_members(inner).is_some());
    Document::load(&doc.save()).expect("the redone state reopens too");
}

// -------------------------------------------------------------- spec 15

/// **The cycle gate sees the whole frame stack**: with a group frame
/// opened on top of a component frame, placing the definition on loan must
/// still refuse as a cycle — the placement folds into the group, which
/// folds into the definition. Reading only the innermost frame let it
/// through, and the saved file then failed to reopen with a component
/// cycle.
#[test]
fn placing_the_definition_on_loan_refuses_under_a_group_frame_too() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 2.0, 2.0, 1.0);
    let b = build_box(&mut doc, 4.0, 0.0, 0.0, 6.0, 2.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let (component, instance, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("wrap the group");

    doc.open_explode_session(instance).expect("open component");
    doc.open_group_session(group)
        .expect("open the member group");

    assert_eq!(
        doc.place_instance(component, Transform::IDENTITY)
            .unwrap_err(),
        DocumentError::ComponentCycle
    );

    doc.close_innermost_session().expect("close group");
    doc.close_innermost_session().expect("close component");
    Document::load(&doc.save()).expect("the saved document must reopen");
}

// -------------------------------------------------------------- spec 16

/// **The depth gate counts the open frames**: a chain of stacked sessions is
/// invisible to the committed definition graph (each entered instance is
/// hidden while its definition is on loan, and a definition placed
/// mid-session is not yet anyone's member), so reading only the committed
/// ancestry let a stack of sessions fold a chain deeper than the bound. The
/// close does not re-check depth, and the saved file then failed to reopen
/// with "definitions nest beyond 64 levels". The placement must refuse
/// typed instead, and everything that did open must still close into a
/// document that reopens.
#[test]
fn stacked_sessions_cannot_fold_a_chain_past_the_depth_bound() {
    const DEFS: usize = 70;
    let mut doc = Document::new();
    // Flat, unplaced definitions: delete every world placement but the
    // first, so the width bound never trips before the depth bound does.
    let mut defs = Vec::new();
    let mut firsts = Vec::new();
    for i in 0..DEFS {
        let b = build_box(
            &mut doc,
            3.0 * i as f64,
            0.0,
            0.0,
            3.0 * i as f64 + 1.0,
            1.0,
            1.0,
        );
        let (c, inst, _) = doc.make_component(&[NodeId::Object(b)]).expect("component");
        defs.push(c);
        firsts.push(inst);
    }
    for &inst in &firsts[1..] {
        doc.delete_node(NodeId::Instance(inst))
            .expect("drop the placement");
    }

    doc.open_explode_session(firsts[0])
        .expect("open the first frame");
    let mut refused = false;
    for &def in &defs[1..] {
        match doc.place_instance(def, Transform::IDENTITY) {
            Ok((inst, _)) => doc.open_explode_session(inst).map(|_| ()).expect("enter"),
            Err(e) => {
                assert_eq!(e, DocumentError::ComponentDepthExceeded);
                refused = true;
                break;
            }
        }
    }
    assert!(refused, "the 64-level bound must refuse a deeper stack");

    while doc.close_innermost_session().is_ok() {}
    Document::load(&doc.save()).expect("the saved document must reopen");
}

// -------------------------------------------------------------- spec 17

/// **Ungrouping a member group inside a component session keeps its
/// contents in the component**: dissolving the surfaced group drops it from
/// the definition's member list, and the released objects then sit at the
/// definition's top level. They must be listed there at close. Left
/// unlisted, the definition owned objects it could not reach, and the saved
/// file refused to reopen.
#[test]
fn ungrouping_a_member_group_in_a_component_session_keeps_the_objects() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let b = build_box(&mut doc, 3.0, 0.0, 0.0, 4.0, 1.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let (component, instance, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("wrap the group");

    doc.open_explode_session(instance).expect("open");
    doc.ungroup(group).expect("ungroup the member group");
    Document::load(&doc.save_for_persistence()).expect("a mid-session autosave must reopen");
    doc.close_explode_session().expect("close");

    let members = doc.def_members(component).expect("component survives");
    assert!(
        members.contains(&a) && members.contains(&b),
        "the released objects are direct members of the definition"
    );
    Document::load(&doc.save()).expect("the saved document must reopen");

    doc.undo().expect("undo close");
    Document::load(&doc.save_for_persistence()).expect("the reopened session autosaves");
    doc.redo().expect("redo close");
    Document::load(&doc.save()).expect("the redone state reopens too");
}

// -------------------------------------------------------------- spec 18

/// **The same, for a group of component instances** — the shape a user
/// reported: group four placed components, make that group a component,
/// open it, and ungroup. The released instances stay inside the component,
/// and neither the autosave nor the saved file panics or fails to reopen.
#[test]
fn ungrouping_a_member_group_of_instances_in_a_component_session_keeps_them() {
    let mut doc = Document::new();
    let mut placed = Vec::new();
    for i in 0..4 {
        let x = 3.0 * i as f64;
        let b = build_box(&mut doc, x, 0.0, 0.0, x + 1.0, 1.0, 1.0);
        let (_, inst, _) = doc.make_component(&[NodeId::Object(b)]).expect("component");
        placed.push(NodeId::Instance(inst));
    }
    let (group, _) = doc.group_nodes(&placed).expect("group the instances");
    let (component, wrapper, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("wrap the group");

    doc.open_explode_session(wrapper).expect("open");
    doc.ungroup(group).expect("ungroup the member group");
    Document::load(&doc.save_for_persistence()).expect("a mid-session autosave must reopen");
    doc.close_explode_session().expect("close");
    Document::load(&doc.save()).expect("the saved document must reopen");
    let members = doc.def_member_nodes(component).expect("component survives");
    for &n in &placed {
        let NodeId::Instance(i) = n else {
            unreachable!()
        };
        assert!(
            !doc.instance_ids().contains(&i),
            "a released instance is not back in the world"
        );
        assert!(
            members.contains(&n),
            "a released instance is a direct member of the definition: {members:?}"
        );
    }

    doc.undo().expect("undo close");
    Document::load(&doc.save_for_persistence()).expect("the reopened session autosaves");
    doc.redo().expect("redo close");
    Document::load(&doc.save()).expect("the redone state reopens too");
}

// -------------------------------------------------------------- spec 19

/// **A nested member group released by an ungroup is listed too**: with
/// `outer = { inner, c }` wrapped in a component, ungrouping `outer` in the
/// session leaves `inner` (a group, still owned by the definition) at the
/// top level next to `c`. Both must be direct members at close; a group
/// the definition owns but does not list is as unreachable as an object.
#[test]
fn ungrouping_the_outer_of_nested_member_groups_lists_the_inner_group() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let b = build_box(&mut doc, 3.0, 0.0, 0.0, 4.0, 1.0, 1.0);
    let c = build_box(&mut doc, 6.0, 0.0, 0.0, 7.0, 1.0, 1.0);
    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("inner group");
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .expect("outer group");
    let (component, instance, _) = doc
        .make_component(&[NodeId::Group(outer)])
        .expect("wrap the outer group");

    doc.open_explode_session(instance).expect("open");
    doc.ungroup(outer).expect("ungroup the outer group");
    Document::load(&doc.save_for_persistence()).expect("a mid-session autosave must reopen");
    doc.close_explode_session().expect("close");

    let members = doc.def_member_nodes(component).expect("component survives");
    assert!(
        members.contains(&NodeId::Group(inner)) && members.contains(&NodeId::Object(c)),
        "the released inner group and the loose box are direct members: {members:?}"
    );
    Document::load(&doc.save()).expect("the saved document must reopen");

    doc.undo().expect("undo close");
    doc.redo().expect("redo close");
    Document::load(&doc.save()).expect("the redone state reopens too");
}

// -------------------------------------------------------------- spec 20

/// **Ungroup reads the whole frame stack**: with a component frame opened
/// on top of a group frame, ungrouping a world group from OUTSIDE the
/// session must still refuse. Looking only at the innermost frame let it
/// through, and the group close's fold-in walk then absorbed the released
/// members into the group.
#[test]
fn ungrouping_an_outside_group_refuses_under_a_component_frame_on_a_group_frame() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let x = build_box(&mut doc, 3.0, 0.0, 0.0, 4.0, 1.0, 1.0);
    let w1 = build_box(&mut doc, 6.0, 0.0, 0.0, 7.0, 1.0, 1.0);
    let w2 = build_box(&mut doc, 9.0, 0.0, 0.0, 10.0, 1.0, 1.0);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(a)]).expect("component");
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(inst), NodeId::Object(x)])
        .expect("group");
    let (outside, _) = doc
        .group_nodes(&[NodeId::Object(w1), NodeId::Object(w2)])
        .expect("outside group");

    doc.open_group_session(g).expect("open the group");
    doc.open_explode_session(inst)
        .expect("open the instance inside it");

    assert_eq!(
        doc.ungroup(outside).unwrap_err(),
        DocumentError::ExplodeSessionScope
    );

    doc.close_innermost_session().expect("close component");
    doc.close_innermost_session().expect("close group");
    let members = doc.group_members(g).expect("group survives");
    assert!(
        !members.contains(&NodeId::Object(w1)) && !members.contains(&NodeId::Object(w2)),
        "the outside group's boxes never joined the session group: {members:?}"
    );
}

// ------------------------------------------------------- KB-44 regression

/// The sketch vertex positions of `s`, sorted, for an exact before/after
/// comparison.
fn sketch_points(doc: &Document, s: kernel::SketchId) -> Vec<(f64, f64, f64)> {
    let mut v: Vec<(f64, f64, f64)> = doc
        .sketch(s)
        .expect("sketch is live")
        .vertices()
        .values()
        .map(|v| (v.position.x, v.position.y, v.position.z))
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    v
}

/// KB-44, first half (v1.5 decisions D1): naming an object OUTSIDE the
/// open component as a draft participant is refused
/// `ExplodeSessionScope`, and the document is untouched. (The draft once
/// gave a loose line there to the outside object, and the close folded a
/// world object's sketch into the definition: the autosave did not reopen.)
#[test]
fn naming_an_outside_object_as_a_draft_participant_mid_session_is_refused() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (component, _first, _a, _b) = two_member_component(&mut doc);
    let outside = build_box(&mut doc, 10.0, 0.0, 0.0, 12.0, 2.0, 1.0);
    let (instance, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(0.0, 10.0, 0.0)))
        .expect("place");
    doc.open_explode_session(instance).expect("open");

    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    let objects = doc.drawable_objects_on_plane(top, None);
    assert!(
        objects.contains(&outside),
        "the outside box has a face on the plane"
    );
    let before = doc.state_hash();
    let err = doc
        .draft(top, None, &objects, "Line", |w| {
            w.add_segment(Point3::new(10.5, 0.5, 1.0), Point3::new(11.0, 1.5, 1.0))
                .map(|_| ())
        })
        .unwrap_err();
    assert_eq!(err, DocumentError::ExplodeSessionScope);
    assert_eq!(doc.state_hash(), before, "the document is untouched");
    assert!(doc.object_owned_sketches(outside).is_empty());
    Document::load(&doc.save_for_persistence()).expect("the autosave reopens");
}

/// KB-44, second half: the same line drawn with the session's own
/// participants ([`Document::draft_participants`]) is a free session
/// sketch. The close folds it into the definition through the inverse
/// pose; the autosave reopens; undo and redo across the close agree; the
/// outside box owns no sketch and its faces are unsplit.
#[test]
fn a_loose_line_on_an_outside_face_mid_session_is_session_drawing() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (component, _first, _a, _b) = two_member_component(&mut doc);
    let outside = build_box(&mut doc, 10.0, 0.0, 0.0, 12.0, 2.0, 1.0);
    let faces = doc.object(outside).expect("live").faces().len();
    // Enter a TRANSLATED placement, so the fold through its inverse pose
    // visibly moves the line.
    let (instance, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(0.0, 10.0, 0.0)))
        .expect("place");
    doc.open_explode_session(instance).expect("open");

    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    let objects = doc.draft_participants(top, None);
    assert!(!objects.contains(&outside), "the outside box takes no part");
    let (report, _) = doc
        .draft(top, None, &objects, "Line", |w| {
            w.add_segment(Point3::new(10.5, 0.5, 1.0), Point3::new(11.0, 1.5, 1.0))
                .map(|_| ())
        })
        .expect("draft a loose line on the outside box's face");
    assert_eq!(report.sketches.len(), 1, "one sketch: {report:?}");
    assert!(report.objects.is_empty(), "no face topology changed");
    let line = report.sketches[0];
    assert_eq!(doc.sketch_owner_object(line), None, "a free sketch");
    assert_eq!(
        sketch_points(&doc, line),
        vec![(10.5, 0.5, 1.0), (11.0, 1.5, 1.0)]
    );
    Document::load(&doc.save_for_persistence()).expect("the autosave reopens");

    doc.close_explode_session().expect("close");
    let local = vec![(10.5, -9.5, 1.0), (11.0, -8.5, 1.0)];
    assert_eq!(doc.sketch_owner_component(line), Some(component));
    assert_eq!(
        sketch_points(&doc, line),
        local,
        "folded through the inverse pose"
    );
    assert!(doc.object_owned_sketches(outside).is_empty());
    assert_eq!(doc.object(outside).expect("live").faces().len(), faces);
    Document::load(&doc.save()).expect("the closed document reopens");
    doc.undo().expect("undo the close");
    assert_eq!(
        sketch_points(&doc, line),
        vec![(10.5, 0.5, 1.0), (11.0, 1.5, 1.0)]
    );
    assert_eq!(doc.sketch_owner_component(line), None);
    doc.redo().expect("redo the close");
    assert_eq!(doc.sketch_owner_component(line), Some(component));
    assert_eq!(sketch_points(&doc, line), local);
    Document::load(&doc.save()).expect("the redone close reopens");
}

/// The member's-face counterpart: a loose line drafted on a session
/// member's face is owned by the member and folds into the definition
/// with it, and the autosave reopens.
#[test]
fn a_loose_line_on_a_member_mid_session_folds_in_with_its_owner() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (component, _first, member_a, _b) = two_member_component(&mut doc);
    let (instance, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(0.0, 10.0, 0.0)))
        .expect("place");
    doc.open_explode_session(instance).expect("open");

    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    let objects = doc.drawable_objects_on_plane(top, None);
    let (report, _) = doc
        .draft(top, None, &objects, "Line", |w| {
            w.add_segment(Point3::new(0.5, 10.5, 1.0), Point3::new(1.0, 11.5, 1.0))
                .map(|_| ())
        })
        .expect("draft a loose line on the member");
    let line = report.sketches[0];
    assert_eq!(doc.sketch_owner_object(line), Some(member_a));
    Document::load(&doc.save_for_persistence()).expect("the autosave reopens");

    doc.close_explode_session().expect("close");
    assert_eq!(doc.sketch_owner_object(line), Some(member_a));
    assert_eq!(doc.sketch_owner_component(line), Some(component));
    assert_eq!(
        sketch_points(&doc, line),
        vec![(0.5, 0.5, 1.0), (1.0, 1.5, 1.0)],
        "folded into the definition's local frame"
    );
    Document::load(&doc.save()).expect("the closed document reopens");
}

/// Draws one free line on the ground plane, clear of every box the specs
/// build, with the document's current frames open, and returns the sketch
/// it landed in.
fn draw_free_line(doc: &mut Document) -> kernel::SketchId {
    let objects = doc.draft_participants(ground(), None);
    let (report, _) = doc
        .draft(ground(), None, &objects, "Line", |s| {
            s.add_segment(Point3::new(20.0, 0.0, 0.0), Point3::new(21.0, 0.0, 0.0))
                .map(|_| ())
        })
        .expect("a free line drafts");
    report.sketches[0]
}

/// Saves `doc` and asserts the bytes reopen into the same state.
fn reopens_unchanged(doc: &Document, what: &str) {
    let back = Document::load(&doc.save()).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(back.state_hash(), doc.state_hash(), "{what}");
}

/// The mid-session autosave reopens into the session-closed state.
fn autosave_reopens_unchanged(doc: &Document) {
    let back = Document::load(&doc.save_for_persistence()).expect("the autosave bytes reopen");
    assert_eq!(back.state_hash(), doc.session_closed().state_hash());
}

/// Component `comp`, placed by `outer`, whose one member is group `g`
/// holding a linked placement and a box (and, with `drawing`, a line),
/// plus an unrelated world box that must stay out of it.
struct UngroupFixture {
    comp: ComponentId,
    outer: InstanceId,
    g: kernel::GroupId,
    linked: InstanceId,
    b: ObjectId,
    outside: ObjectId,
}

fn ungroup_fixture(doc: &mut Document, drawing: bool) -> UngroupFixture {
    let a = build_box(doc, 0.0, 0.0, 0.0, 2.0, 2.0, 1.0);
    let b = build_box(doc, 4.0, 0.0, 0.0, 6.0, 2.0, 1.0);
    let outside = build_box(doc, 30.0, 0.0, 0.0, 31.0, 1.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    if drawing {
        doc.open_group_session(g).expect("open group");
        let line = draw_free_line(doc);
        doc.close_innermost_session().expect("close group");
        assert_eq!(
            doc.sketch_owner_group(line),
            Some(g),
            "the group holds the line"
        );
    }
    let (_, linked, _) = doc.wrap_linked(NodeId::Object(a)).expect("wrap");
    let (comp, outer, _) = doc.make_component(&[NodeId::Group(g)]).expect("make");
    UngroupFixture {
        comp,
        outer,
        g,
        linked,
        b,
        outside,
    }
}

/// Opens the fixture's component, draws a box at the session's top level,
/// runs `ungroup` on the member group, then closes. Checks the
/// definition's exact member list, the unrelated box, the autosave and the
/// saves, and undo/redo through the close and the ungroup.
fn ungroup_in_session_round_trip(
    doc: &mut Document,
    f: &UngroupFixture,
    ungroup: impl FnOnce(&mut Document, kernel::GroupId),
) {
    doc.open_explode_session(f.outer).expect("open component");
    let drawn = build_box(doc, 0.0, 8.0, 0.0, 1.0, 9.0, 1.0);
    let opened = doc.state_hash();
    ungroup(doc, f.g);
    let ungrouped = doc.state_hash();
    autosave_reopens_unchanged(doc);

    doc.close_innermost_session().expect("close component");
    let closed = doc.state_hash();
    assert_eq!(
        doc.def_member_nodes(f.comp).expect("live definition"),
        vec![
            NodeId::Instance(f.linked),
            NodeId::Object(f.b),
            NodeId::Object(drawn),
        ]
    );
    assert_eq!(doc.object_owner_component(f.outside), None);
    assert_eq!(doc.node_parent(NodeId::Object(f.outside)), None);
    reopens_unchanged(doc, "after the close");

    doc.undo().expect("undo the close");
    assert_eq!(doc.state_hash(), ungrouped);
    doc.undo().expect("undo the ungroup");
    assert_eq!(doc.state_hash(), opened);
    doc.redo().expect("redo the ungroup");
    assert_eq!(doc.state_hash(), ungrouped);
    doc.redo().expect("redo the close");
    assert_eq!(doc.state_hash(), closed);
    reopens_unchanged(doc, "after redo");
}

/// Ungrouping a member group that holds drawing, inside a component
/// session: the ungroup's history entry carries the drawing's release
/// alongside it, and the close must still list the released contents (an
/// object and a linked placement) as direct members of the definition.
/// Before, they stayed definition-owned but unlisted: the close emptied the
/// definition's member list, and both the mid-session autosave and the
/// saved file after a real close were refused by the loader.
#[test]
fn ungrouping_a_drawing_group_in_a_component_session_keeps_its_contents_in_the_definition() {
    let mut doc = Document::new();
    let f = ungroup_fixture(&mut doc, true);
    ungroup_in_session_round_trip(&mut doc, &f, |doc, g| {
        doc.ungroup(g).expect("ungroup inside the session");
    });
}

/// The same for a plain group ungrouped through a transaction, as an API
/// envelope runs it: the commit records the ungroup inside one compound
/// entry, so this failed the same way with no drawing involved.
#[test]
fn ungrouping_in_a_transaction_in_a_component_session_keeps_the_contents() {
    let mut doc = Document::new();
    let f = ungroup_fixture(&mut doc, false);
    ungroup_in_session_round_trip(&mut doc, &f, |doc, g| {
        let txn = doc.begin_transaction();
        doc.ungroup(g).expect("ungroup inside the session");
        doc.commit_transaction(
            txn,
            kernel::CompoundMeta {
                label: "Ungroup".to_string(),
                origin: kernel::HistoryOrigin::Connection("spec".to_string()),
                coalesce: None,
            },
        )
        .expect("commit");
    });
}

/// Draws a `w` x `w` square at `(x, y)` on the ground as the app does (one
/// gesture, then the extrusion: two undo entries, each marked) and
/// returns the solid.
fn draw_solid_marked(
    doc: &mut Document,
    depths: &mut crate::common::replay::Depths,
    x: f64,
    y: f64,
    w: f64,
) -> ObjectId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).expect("gesture opens");
    {
        let sk = doc.sketch_mut(s).expect("sketch is live");
        let c = [
            Point3::new(x, y, 0.0),
            Point3::new(x + w, y, 0.0),
            Point3::new(x + w, y + w, 0.0),
            Point3::new(x, y + w, 0.0),
        ];
        for k in 0..4 {
            sk.add_segment(c[k], c[(k + 1) % 4]).expect("segment");
        }
    }
    doc.end_sketch_gesture(s).expect("gesture closes");
    depths.mark(doc);
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    let (solid, _) = doc.extrude_region(s, region, 1.0).expect("extrude");
    depths.mark(doc);
    solid
}

/// Duplicates `member` twice inside `def`, marked, and returns the copies.
fn duplicate_marked(
    doc: &mut Document,
    depths: &mut crate::common::replay::Depths,
    def: ComponentId,
    member: NodeId,
) -> Vec<NodeId> {
    let (copies, _) = doc
        .duplicate_def_members_array(
            def,
            &[member],
            &Transform::translation(Vec3::new(0.0, 8.0, 0.0)),
            std::num::NonZeroU32::new(2).expect("nonzero"),
        )
        .expect("duplicate inside the definition");
    depths.mark(doc);
    copies
}

/// Copies duplicated inside a definition after an editing session on it
/// closed come back with a full unwind and replay. Undoing the close puts
/// back the member list the session opened on; it may not drop the
/// duplicate's copies, which stay listed (hidden) while the duplicate is
/// undone, so that its redo has members to reveal.
#[test]
fn copies_made_after_a_session_close_survive_a_full_unwind_and_replay() {
    use crate::common::replay::{Depths, rows, then};
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);
    let mut depths = Depths::watching(&[component]);
    depths.mark(&doc);
    let prev = rows(&doc, component);
    doc.open_explode_session(instance).expect("open session");
    depths.mark(&doc);
    doc.delete_node(NodeId::Object(member_b))
        .expect("delete mid-session");
    depths.mark(&doc);
    doc.close_explode_session().expect("close session");
    depths.mark(&doc);
    let closed = rows(&doc, component);
    assert_eq!(
        closed,
        vec![NodeId::Object(member_a)],
        "the deleted member is dropped"
    );
    let copies = duplicate_marked(&mut doc, &mut depths, component, NodeId::Object(member_a));

    doc.undo().expect("undo the duplicate");
    doc.undo().expect("undo the close");
    assert_eq!(
        rows(&doc, component),
        then(&prev, &copies),
        "the open's list, then the copies"
    );
    doc.redo().expect("redo the close");
    assert_eq!(
        rows(&doc, component),
        then(&closed, &copies),
        "the close's list, then the copies"
    );
    doc.redo().expect("redo the duplicate");

    depths.assert_unwind_and_replay(&mut doc);
    let listed = rows(&doc, component);
    for n in &copies {
        assert!(listed.contains(n), "a copy left the definition: {n:?}");
    }
}

/// As above, with a solid drawn during the session and folded into the
/// definition at close: undoing the close drops the folded solid's row
/// and keeps the copies', and the redo puts the solid back before them,
/// member order and all.
#[test]
fn copies_made_after_a_session_that_folded_a_solid_survive_a_full_unwind_and_replay() {
    use crate::common::replay::{Depths, rows, then};
    let mut doc = Document::new();
    let (component, instance, member_a, _) = two_member_component(&mut doc);
    let mut depths = Depths::watching(&[component]);
    depths.mark(&doc);
    let prev = rows(&doc, component);
    doc.open_explode_session(instance).expect("open session");
    depths.mark(&doc);
    let solid = draw_solid_marked(&mut doc, &mut depths, 0.0, 4.0, 2.0);
    doc.close_explode_session().expect("close session");
    depths.mark(&doc);
    let closed = rows(&doc, component);
    assert_eq!(
        closed,
        then(&prev, &[NodeId::Object(solid)]),
        "the solid folded in"
    );
    let copies = duplicate_marked(&mut doc, &mut depths, component, NodeId::Object(member_a));

    doc.undo().expect("undo the duplicate");
    doc.undo().expect("undo the close");
    assert_eq!(
        rows(&doc, component),
        then(&prev, &copies),
        "no folded row, then the copies"
    );
    doc.redo().expect("redo the close");
    assert_eq!(
        rows(&doc, component),
        then(&closed, &copies),
        "the close's list, then the copies"
    );
    doc.redo().expect("redo the duplicate");

    depths.assert_unwind_and_replay(&mut doc);
}

/// The re-close that redoes a session close lists what it folds in and
/// what a mid-session ungroup released after the rows it keeps; rows a
/// later step added go back after all of them. A close that dissolved a
/// member group and folded in a new solid, redone with a duplicate's
/// copies listed, gives exactly the first close's list, then the copies.
#[test]
fn a_redone_close_that_released_and_folded_members_keeps_its_order() {
    use crate::common::replay::{Depths, rows, then};
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let b = build_box(&mut doc, 2.0, 0.0, 0.0, 3.0, 1.0, 1.0);
    let c = build_box(&mut doc, 4.0, 0.0, 0.0, 5.0, 1.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b), NodeId::Object(c)])
        .expect("group");
    let (component, instance, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Group(g)])
        .expect("component");
    let mut depths = Depths::watching(&[component]);
    depths.mark(&doc);
    let prev = rows(&doc, component);
    doc.open_explode_session(instance).expect("open session");
    depths.mark(&doc);
    doc.ungroup(g).expect("ungroup mid-session");
    depths.mark(&doc);
    let solid = draw_solid_marked(&mut doc, &mut depths, 0.0, 4.0, 2.0);
    doc.close_explode_session().expect("close session");
    depths.mark(&doc);
    let closed = rows(&doc, component);
    for n in [NodeId::Object(b), NodeId::Object(c), NodeId::Object(solid)] {
        assert!(closed.contains(&n), "{n:?} is listed after the close");
    }
    assert!(
        !closed.contains(&NodeId::Group(g)),
        "the dissolved group is not"
    );
    let copies = duplicate_marked(&mut doc, &mut depths, component, NodeId::Object(a));

    doc.undo().expect("undo the duplicate");
    doc.undo().expect("undo the close");
    assert_eq!(
        rows(&doc, component),
        then(&prev, &copies),
        "the open's list, then the copies"
    );
    doc.redo().expect("redo the close");
    assert_eq!(
        rows(&doc, component),
        then(&closed, &copies),
        "the first close's list, then the copies"
    );
    doc.redo().expect("redo the duplicate");

    depths.assert_unwind_and_replay(&mut doc);
}

/// What an emptied close leaves, seen from outside: the definition and
/// every placement of it are gone, and the saved file reopens without it.
fn assert_emptied(doc: &Document, component: ComponentId, placements: &[kernel::InstanceId]) {
    assert!(
        doc.def_members(component).is_none(),
        "the emptied definition is gone"
    );
    assert!(!doc.component_ids().contains(&component));
    for i in placements {
        assert!(
            !doc.instance_ids().contains(i),
            "a placement is gone with it"
        );
    }
    let reopened = Document::load(&doc.save()).expect("the document reopens");
    assert!(
        reopened.component_ids().is_empty(),
        "the reopened file holds no definition"
    );
}

/// The forward baseline both specs below are held to: a one-box
/// definition, its only member deleted in a session, closed.
#[test]
fn an_emptied_close_baseline_deletes_the_definition() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 2.0, 2.0, 1.0);
    let (component, instance, _) = doc.make_component(&[NodeId::Object(a)]).expect("component");
    let (sibling, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(a))
        .expect("delete the only member");
    doc.close_explode_session().expect("close");
    assert_emptied(&doc, component, &[instance, sibling]);
}

/// A definition whose other member was deleted outside any session
/// (`delete_def_member`: hidden, still listed) is emptied when a session
/// deletes its last live member, exactly like the baseline: a tombstone
/// row is not a member. Undo reopens the session over the same rows, and
/// the steps below it still undo, down to the member deleted first.
#[test]
fn a_close_that_leaves_only_deleted_rows_deletes_the_definition() {
    let mut doc = Document::new();
    let (component, instance, member_a, member_b) = two_member_component(&mut doc);
    let (sibling, _) = doc
        .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("second placement");
    doc.delete_def_member(component, member_b)
        .expect("delete one member outside a session");
    let rows = doc.def_member_nodes(component).expect("live");
    assert_eq!(
        rows,
        vec![NodeId::Object(member_a), NodeId::Object(member_b)]
    );

    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(member_a))
        .expect("delete the last live member");
    doc.close_explode_session().expect("close");
    assert_emptied(&doc, component, &[instance, sibling]);

    // Undo the close: the session is open again over the same rows.
    doc.undo().expect("undo close");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    assert_eq!(doc.def_member_nodes(component).expect("live"), rows);
    doc.redo().expect("redo close");
    assert_emptied(&doc, component, &[instance, sibling]);

    // Undo order runs through the close first, then the rest still undoes.
    doc.undo().expect("undo close");
    doc.undo().expect("undo the session delete");
    doc.undo().expect("undo open");
    assert_eq!(doc.explode_session_instance(), None);
    let live = |doc: &Document| -> Vec<ObjectId> {
        doc.def_members(component)
            .expect("live")
            .into_iter()
            .filter(|&o| doc.object(o).is_some())
            .collect()
    };
    assert_eq!(live(&doc), vec![member_a], "b is still deleted");
    doc.undo().expect("undo delete_def_member");
    assert_eq!(
        doc.def_members(component).expect("live"),
        vec![member_a, member_b],
        "both members are back"
    );
    assert!(doc.instance_ids().contains(&instance));
    assert!(doc.instance_ids().contains(&sibling));
}

/// A definition that lists a solid whose drawing was undone and then
/// dropped from the redo stack (hidden, still listed) is emptied when a
/// session deletes its only live member, like the baseline. Undo reopens
/// the session, and the history below it still undoes to the start.
#[test]
fn a_close_that_leaves_only_an_undone_birth_deletes_the_definition() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 2.0, 2.0, 1.0);
    let (component, instance, _) = doc.make_component(&[NodeId::Object(a)]).expect("component");
    let start = doc.undo_depth();
    let (sid, _) = doc
        .begin_sketch_on_plane_in_instance(instance, ground())
        .expect("sketch in the definition");
    doc.begin_sketch_gesture(sid).expect("gesture opens");
    draw_rect(
        &mut doc,
        sid,
        [
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(5.0, 0.0, 0.0),
            Point3::new(5.0, 1.0, 0.0),
            Point3::new(4.0, 1.0, 0.0),
        ],
    );
    doc.end_sketch_gesture(sid).expect("gesture closes");
    let region = doc.extrudable_regions(sid).expect("live")[0];
    let (drawn, _) = doc
        .extrude_region_in_instance(instance, sid, region, 1.0)
        .expect("extrude in the definition");
    doc.undo().expect("undo the extrusion");
    doc.undo().expect("undo the drawing");
    doc.add_guide_line(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0))
        .expect("a fresh edit drops the redo stack");
    let rows = doc.def_member_nodes(component).expect("live");
    assert_eq!(rows, vec![NodeId::Object(a), NodeId::Object(drawn)]);

    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(a))
        .expect("delete the only live member");
    doc.close_explode_session().expect("close");
    assert_emptied(&doc, component, &[instance]);

    doc.undo().expect("undo close");
    assert_eq!(doc.explode_session_instance(), Some(instance));
    assert_eq!(doc.def_member_nodes(component).expect("live"), rows);
    doc.undo().expect("undo the session delete");
    doc.undo().expect("undo open");
    doc.undo().expect("undo the guide");
    assert_eq!(doc.undo_depth(), start);
    let live: Vec<ObjectId> = doc
        .def_members(component)
        .expect("live")
        .into_iter()
        .filter(|&o| doc.object(o).is_some())
        .collect();
    assert_eq!(live, vec![a], "the undone birth stays hidden");
    while doc.can_undo() {
        doc.undo().expect("the rest undoes");
    }
}

/// The live members of `component`, hidden rows left out.
fn live_members(doc: &Document, component: ComponentId) -> Vec<NodeId> {
    doc.def_member_nodes(component)
        .expect("the definition is live")
        .into_iter()
        .filter(|&n| match n {
            NodeId::Object(o) => doc.object(o).is_some(),
            NodeId::Group(g) => doc.group_members(g).is_some(),
            NodeId::Instance(i) => doc.instance_def(i).is_some(),
        })
        .collect()
}

/// A hidden row does not empty a definition on its own: with a member
/// deleted earlier (`delete_def_member`), a session that deletes nothing,
/// or only adds a solid, closes on a live definition whose placements
/// stay.
#[test]
fn a_close_that_deletes_nothing_keeps_a_definition_with_deleted_rows() {
    for adds in [false, true] {
        let mut doc = Document::new();
        let (component, instance, member_a, member_b) = two_member_component(&mut doc);
        let (sibling, _) = doc
            .place_instance(component, Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
            .expect("second placement");
        doc.delete_def_member(component, member_b)
            .expect("delete one member outside a session");
        doc.open_explode_session(instance).expect("open");
        let added = adds.then(|| build_box(&mut doc, 0.0, 4.0, 0.0, 2.0, 6.0, 1.0));
        doc.close_explode_session().expect("close");

        let mut want = vec![NodeId::Object(member_a)];
        want.extend(added.map(NodeId::Object));
        assert_eq!(live_members(&doc, component), want, "adds: {adds}");
        assert!(doc.instance_ids().contains(&instance));
        assert!(doc.instance_ids().contains(&sibling));
    }
}

/// A member the user hid, or locked, is still a member: a session that
/// deletes every other live member closes on a live definition holding
/// it, beside a deleted row.
#[test]
fn a_hidden_or_locked_member_keeps_its_definition_through_a_close() {
    for locked in [false, true] {
        let mut doc = Document::new();
        let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        let b = build_box(&mut doc, 2.0, 0.0, 0.0, 3.0, 1.0, 1.0);
        let c = build_box(&mut doc, 4.0, 0.0, 0.0, 5.0, 1.0, 1.0);
        let (component, instance, _) = doc
            .make_component(&[NodeId::Object(a), NodeId::Object(b), NodeId::Object(c)])
            .expect("component");
        doc.delete_def_member(component, b).expect("delete b");
        if locked {
            doc.set_nodes_locked(&[NodeId::Object(c)], true)
                .expect("lock c");
        } else {
            doc.set_node_user_hidden(NodeId::Object(c), true);
        }
        doc.open_explode_session(instance).expect("open");
        doc.delete_node(NodeId::Object(a)).expect("delete a");
        doc.close_explode_session().expect("close");

        assert_eq!(
            live_members(&doc, component),
            vec![NodeId::Object(c)],
            "locked: {locked}"
        );
        assert!(doc.instance_ids().contains(&instance));
    }
}

/// A live member group and a live member instance keep their definition
/// through a close that deleted its only member object, beside a deleted
/// row.
#[test]
fn a_member_group_and_instance_keep_their_definition_through_a_close() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let b = build_box(&mut doc, 2.0, 0.0, 0.0, 3.0, 1.0, 1.0);
    let c = build_box(&mut doc, 4.0, 0.0, 0.0, 5.0, 1.0, 1.0);
    let d = build_box(&mut doc, 6.0, 0.0, 0.0, 7.0, 1.0, 1.0);
    let e = build_box(&mut doc, 8.0, 0.0, 0.0, 9.0, 1.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b), NodeId::Object(c)])
        .expect("group");
    let (_, inner, _) = doc
        .make_component(&[NodeId::Object(d)])
        .expect("inner part");
    let (component, instance, _) = doc
        .make_component(&[
            NodeId::Object(a),
            NodeId::Group(g),
            NodeId::Instance(inner),
            NodeId::Object(e),
        ])
        .expect("component");
    doc.delete_def_member(component, e).expect("delete e");
    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(a)).expect("delete a");
    doc.close_explode_session().expect("close");

    assert_eq!(
        live_members(&doc, component),
        vec![NodeId::Group(g), NodeId::Instance(inner)]
    );
    assert!(doc.instance_ids().contains(&instance));
}

/// Turns the component placed by `instance` into drawing only: its one
/// member is deleted inside a session and a free line drawn there, so the
/// definition survives the close with no member nodes.
fn make_drawing_only(doc: &mut Document, instance: InstanceId, member: ObjectId) {
    doc.open_explode_session(instance).expect("open");
    doc.delete_node(NodeId::Object(member))
        .expect("delete the member");
    let objects = doc.draft_participants(ground(), None);
    doc.draft(ground(), None, &objects, "Line", |s| {
        s.add_segment(Point3::new(20.0, 0.0, 0.0), Point3::new(21.0, 0.0, 0.0))
            .map(|_| ())
    })
    .expect("a free line drafts");
    doc.close_innermost_session().expect("close");
}

/// A box at `x`, clear of every other box these specs build.
fn spare_box(doc: &mut Document, x: f64) -> ObjectId {
    build_box(doc, x, 0.0, 0.0, x + 1.0, 1.0, 1.0)
}

/// A group of two boxes with `instance` at member index `slot` (0, 1 or 2).
fn group_around(
    doc: &mut Document,
    instance: InstanceId,
    slot: usize,
) -> (kernel::GroupId, Vec<NodeId>) {
    let mut nodes = vec![
        NodeId::Object(spare_box(doc, 40.0 + 4.0 * slot as f64)),
        NodeId::Object(spare_box(doc, 60.0 + 4.0 * slot as f64)),
    ];
    nodes.insert(slot, NodeId::Instance(instance));
    let (g, _) = doc.group_nodes(&nodes).expect("group");
    let members = doc.group_members(g).expect("live group");
    assert_eq!(members, nodes);
    (g, members)
}

/// A component whose one placement holds only drawing.
fn drawing_only_placement(doc: &mut Document, x: f64) -> InstanceId {
    let a = spare_box(doc, x);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    make_drawing_only(doc, inst, a);
    assert!(
        doc.def_member_nodes(comp)
            .expect("live")
            .iter()
            .all(|&n| !doc.node_is_live(n))
    );
    inst
}

/// A linked set of two copies, the first returned; with `drawing_only`
/// its definition holds only drawing.
fn linked_pair(doc: &mut Document, x: f64, drawing_only: bool) -> (InstanceId, InstanceId) {
    let a = spare_box(doc, x);
    let (_, inst, _) = doc.wrap_linked(NodeId::Object(a)).expect("wrap");
    let (other, _) = doc
        .duplicate_node(
            NodeId::Instance(inst),
            &Transform::translation(Vec3::new(0.0, 4.0, 0.0)),
            kernel::LinkPolicy::Linked,
        )
        .expect("linked copy");
    let NodeId::Instance(other) = other else {
        panic!("a placement copies as a placement");
    };
    if drawing_only {
        make_drawing_only(doc, inst, a);
    }
    (inst, other)
}

/// After one step that took `before` to `after`: undo, redo, undo, redo,
/// undo, each landing on the recorded state, with every group in `groups`
/// holding exactly its recorded members after each undo; then the saved
/// bytes reopen unchanged.
fn undo_redo_lands_exactly(
    doc: &mut Document,
    groups: &[(kernel::GroupId, Vec<NodeId>)],
    before: u64,
    after: u64,
) {
    for round in 0..3 {
        doc.undo().expect("undo");
        for (g, members) in groups {
            assert_eq!(&doc.group_members(*g).expect("live group"), members);
        }
        assert_eq!(doc.state_hash(), before);
        if round < 2 {
            doc.redo().expect("redo");
            assert_eq!(doc.state_hash(), after);
        }
    }
    let back = Document::load(&doc.save()).expect("the saved bytes reopen");
    assert_eq!(back.state_hash(), before);
}

/// Undo of an explode puts the placement back in its group at the slot it
/// held, first, middle or last, even when the definition holds only
/// drawing, so the explode spliced nothing into that slot. Before, undo had
/// no created node to find the slot by: the placement came back with the
/// group as its parent but missing from the group's member list.
#[test]
fn undoing_the_explode_of_a_grouped_drawing_only_placement_restores_its_slot() {
    for slot in 0..3 {
        let mut doc = Document::new();
        let inst = drawing_only_placement(&mut doc, 0.0);
        let (g, members) = group_around(&mut doc, inst, slot);
        let before = doc.state_hash();

        doc.explode_instance(inst).expect("explode");
        let mut left = members.clone();
        left.remove(slot);
        assert_eq!(doc.group_members(g).expect("live group"), left);
        let after = doc.state_hash();
        undo_redo_lands_exactly(&mut doc, &[(g, members)], before, after);
    }
}

/// The same slot through Unlink, and through deleting a linked set's other
/// copy, which makes the grouped copy left behind plain geometry.
#[test]
fn undoing_the_unlink_of_a_grouped_drawing_only_copy_restores_its_slot() {
    for slot in 0..3 {
        for via_delete in [false, true] {
            let mut doc = Document::new();
            let (inst, other) = linked_pair(&mut doc, 0.0, true);
            let (g, members) = group_around(&mut doc, inst, slot);
            let before = doc.state_hash();

            if via_delete {
                doc.delete_node(NodeId::Instance(other))
                    .expect("delete the other copy");
            } else {
                doc.unlink_copies(&[inst]).expect("unlink");
            }
            let mut left = members.clone();
            left.remove(slot);
            assert_eq!(doc.group_members(g).expect("live group"), left);
            let after = doc.state_hash();
            undo_redo_lands_exactly(&mut doc, &[(g, members)], before, after);
        }
    }
}

/// Two placements of one group, one drawing-only and one that bakes a
/// box into its slot, exploded or unlinked as one step: one undo puts
/// both back where they were.
#[test]
fn undoing_a_batch_explode_or_unlink_in_one_group_restores_both_slots() {
    for unlink in [false, true] {
        let mut doc = Document::new();
        let (bare, full) = if unlink {
            (
                linked_pair(&mut doc, 0.0, true).0,
                linked_pair(&mut doc, 10.0, false).0,
            )
        } else {
            let bare = drawing_only_placement(&mut doc, 0.0);
            let a = spare_box(&mut doc, 10.0);
            let (_, full, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
            (bare, full)
        };
        let nodes = vec![
            NodeId::Object(spare_box(&mut doc, 40.0)),
            NodeId::Instance(bare),
            NodeId::Object(spare_box(&mut doc, 44.0)),
            NodeId::Instance(full),
            NodeId::Object(spare_box(&mut doc, 48.0)),
        ];
        let (g, _) = doc.group_nodes(&nodes).expect("group");
        assert_eq!(doc.group_members(g).expect("live group"), nodes);
        let before = doc.state_hash();

        if unlink {
            doc.unlink_copies(&[bare, full]).expect("unlink both");
        } else {
            doc.explode_instances(&[bare, full]).expect("explode both");
        }
        let members = doc.group_members(g).expect("live group");
        assert!(!members.contains(&NodeId::Instance(bare)));
        assert!(!members.contains(&NodeId::Instance(full)));
        assert_eq!(members.len(), 4, "the full placement's box takes its slot");
        let after = doc.state_hash();
        undo_redo_lands_exactly(&mut doc, &[(g, nodes)], before, after);
    }
}

/// The slot is restored in a group nested in another group, and the outer
/// group is untouched.
#[test]
fn undoing_the_explode_of_a_placement_in_a_nested_group_restores_its_slot() {
    let mut doc = Document::new();
    let inst = drawing_only_placement(&mut doc, 0.0);
    let (inner, inner_members) = group_around(&mut doc, inst, 1);
    let side = spare_box(&mut doc, 80.0);
    let (outer, _) = doc
        .group_nodes(&[NodeId::Object(side), NodeId::Group(inner)])
        .expect("outer group");
    let outer_members = doc.group_members(outer).expect("live group");
    let before = doc.state_hash();

    doc.explode_instance(inst).expect("explode");
    let after = doc.state_hash();
    undo_redo_lands_exactly(
        &mut doc,
        &[(inner, inner_members), (outer, outer_members)],
        before,
        after,
    );
}

/// Exploded inside an open group session, where the group's members sit at
/// the top level: the close regroups what is left, and undo across the
/// close and the explode returns the placement to its slot.
#[test]
fn exploding_a_drawing_only_placement_in_a_group_session_undoes_across_the_close() {
    let mut doc = Document::new();
    let inst = drawing_only_placement(&mut doc, 0.0);
    let (g, members) = group_around(&mut doc, inst, 1);
    let before_open = doc.state_hash();

    doc.open_group_session(g).expect("open group");
    assert_eq!(doc.node_parent(NodeId::Instance(inst)), None);
    let opened = doc.state_hash();
    doc.explode_instance(inst).expect("explode");
    let exploded = doc.state_hash();
    doc.close_innermost_session().expect("close group");
    let closed = doc.state_hash();
    assert_eq!(
        doc.group_members(g).expect("live group"),
        vec![members[0], members[2]]
    );

    doc.undo().expect("undo the close");
    assert_eq!(doc.state_hash(), exploded);
    doc.undo().expect("undo the explode");
    assert_eq!(doc.state_hash(), opened);
    doc.redo().expect("redo the explode");
    assert_eq!(doc.state_hash(), exploded);
    doc.redo().expect("redo the close");
    assert_eq!(doc.state_hash(), closed);
    doc.undo().expect("undo the close");
    doc.undo().expect("undo the explode");
    doc.undo().expect("undo the open");
    assert_eq!(doc.group_members(g).expect("live group"), members);
    assert_eq!(doc.state_hash(), before_open);
    let back = Document::load(&doc.save()).expect("the saved bytes reopen");
    assert_eq!(back.state_hash(), before_open);
}

// -------------------------------------------------------------- spec 21

/// **Spec 17 for a member group that holds drawing**: ungrouping a group
/// with a line in it releases the line too, and that ungroup is recorded
/// with the release as one compound step. The close read only a bare
/// ungroup step, so it missed this one: the definition came out listing
/// none of the released objects, and the file it saved reopened as a
/// different document (the loader put the unlisted objects at the top).
#[test]
fn ungrouping_a_member_group_that_holds_drawing_keeps_the_objects() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    let b = build_box(&mut doc, 3.0, 0.0, 0.0, 4.0, 1.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let line = doc.add_sketch(ground());
    doc.sketch_mut(line)
        .expect("sketch")
        .add_segment(Point3::new(0.0, 3.0, 0.0), Point3::new(4.0, 3.0, 0.0))
        .expect("line");
    doc.set_sketch_group(line, Some(group))
        .expect("the line joins the group");
    let (component, instance, _) = doc
        .make_component(&[NodeId::Group(group)])
        .expect("wrap the group");

    doc.open_explode_session(instance).expect("open");
    doc.ungroup(group).expect("ungroup the member group");
    assert_eq!(
        doc.sketch_owner_group(line),
        None,
        "the ungroup released the line"
    );
    doc.close_explode_session().expect("close");

    let members = doc.def_member_nodes(component).expect("component survives");
    assert!(
        members.contains(&NodeId::Object(a)) && members.contains(&NodeId::Object(b)),
        "the released objects are direct members of the definition: {members:?}"
    );
    assert_eq!(
        doc.sketch_owner_component(line),
        Some(component),
        "the released line stays in the definition"
    );
    let saved = doc.save();
    let back = Document::load(&saved).expect("the saved document must reopen");
    assert!(
        back.save() == saved,
        "the reopened document saves the same bytes"
    );

    doc.undo().expect("undo close");
    doc.redo().expect("redo close");
    let saved = doc.save();
    let back = Document::load(&saved).expect("the redone state reopens");
    assert!(
        back.save() == saved,
        "the redone state saves the same bytes"
    );
}
