//! Executable specs for the invariants a component edit's close must keep:
//!
//! - the close's width backstop counts EVERY place the edited definition
//!   renders, nested placements inside other definitions included, so a
//!   close that succeeds never leaves a document that refuses to reopen;
//! - an annotation anchored to session geometry does not stay attached to
//!   a node that the close takes out of the world (a definition member, or
//!   the entered instance of an emptied definition), and undo of the close
//!   puts its attachment back;
//! - a definition left with no live member and no live drawing is emptied
//!   by the close, however its last drawing died;
//! - a solid or drawing made during the edit is never placed in a world
//!   group outside the edit;
//! - transactions that each open and close a component edit coalesce into
//!   one entry that undoes and redoes cleanly.

use kernel::{
    Anchor, Annotation, ComponentId, CompoundMeta, Document, DocumentError, FollowMePath,
    HistoryBudget, HistoryOrigin, InstanceId, KernelOp, NodeId, ObjectId, Plane, Point3, SketchId,
    SweepOptions, Transform, Vec3,
};

// ----------------------------------------------------------------- helpers

fn plane(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Plane {
    let p = |v: [f64; 3]| Point3::new(v[0], v[1], v[2]);
    Plane::from_polygon(&[p(a), p(b), p(c)]).expect("plane is well-defined")
}

fn ground() -> Plane {
    plane([0., 0., 0.], [1., 0., 0.], [0., 1., 0.])
}

fn polyline(doc: &mut Document, s: SketchId, pts: &[Point3], closed: bool) {
    doc.begin_sketch_gesture(s).expect("gesture opens");
    let sk = doc.sketch_mut(s).expect("sketch is live");
    let n = if closed { pts.len() } else { pts.len() - 1 };
    for i in 0..n {
        sk.add_segment(pts[i], pts[(i + 1) % pts.len()])
            .expect("segment");
    }
    doc.end_sketch_gesture(s).expect("gesture closes");
}

/// A `d`-sided cube at `(x0, y0, 0)`.
fn cube(doc: &mut Document, x0: f64, y0: f64, d: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let p = |x, y| Point3::new(x, y, 0.);
    polyline(
        doc,
        s,
        &[p(x0, y0), p(x0 + d, y0), p(x0 + d, y0 + d), p(x0, y0 + d)],
        true,
    );
    let r = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, r, d).expect("extrude").0
}

fn top_face(doc: &Document, o: ObjectId) -> kernel::FaceId {
    doc.object(o)
        .expect("object is live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .expect("a top face")
        .0
}

fn meta(key: &str) -> CompoundMeta {
    CompoundMeta {
        label: "edit".into(),
        origin: HistoryOrigin::User,
        coalesce: Some(key.into()),
    }
}

fn leader(doc: &mut Document, node: NodeId) -> kernel::AnnotationId {
    doc.add_leader_text(
        Anchor {
            node: Some(node),
            point: Point3::new(0.5, 0.5, 1.0),
        },
        Vec3::new(1.0, 1.0, 1.0),
        "note".into(),
    )
    .expect("leader on a live node")
}

fn anchored_nodes(a: &Annotation) -> Vec<NodeId> {
    match a {
        Annotation::LeaderText { anchor, .. } => anchor.node.into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Every annotation that is not detached names only live nodes, and the
/// document's detached flags are exactly the ones a save and reload
/// derive.
fn assert_attachments_honest(label: &str, doc: &Document) {
    for (id, a, detached) in doc.annotations() {
        if !detached {
            for n in anchored_nodes(&a) {
                assert!(
                    doc.node_is_live(n),
                    "{label}: {id:?} is attached to {n:?}, which is not a live node"
                );
            }
        }
    }
    let reloaded = Document::load(&doc.save()).expect("the document reloads");
    let live: Vec<bool> = doc.annotations().iter().map(|(_, _, d)| *d).collect();
    let loaded: Vec<bool> = reloaded.annotations().iter().map(|(_, _, d)| *d).collect();
    assert_eq!(
        live, loaded,
        "{label}: detached flags differ between the live document and its reload"
    );
}

// ------------------------------------------------- width bound at the close

/// A one-cube component `leaf` placed once in the world (`entered`) and
/// also nested in tenfold wrappers five levels deep. Every wrapper keeps a
/// world placement and the outermost has five more, so `leaf` renders
/// 611,111 times, all but once through other definitions. The document
/// expands to 611,111 placements: legal, and a second leaf inside `leaf`
/// would double that past the bound.
fn nested_heavy_doc() -> (Document, ComponentId, InstanceId) {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (leaf, entered, _) = doc
        .make_component(&[NodeId::Object(a)])
        .expect("make component");
    let mut def = leaf;
    for level in 0..5 {
        let mut nodes = Vec::new();
        for k in 0..10 {
            let t =
                Transform::translation(Vec3::new(0., 2. * (k as f64 + 1.) * 10f64.powi(level), 0.));
            let (i, _) = doc.place_instance(def, t).expect("place");
            nodes.push(NodeId::Instance(i));
        }
        def = doc.make_component(&nodes).expect("wrap").0;
    }
    for k in 0..5 {
        doc.place_instance(
            def,
            Transform::translation(Vec3::new(10. * (k as f64 + 1.), 0., 0.)),
        )
        .expect("place outer");
    }
    assert_eq!(doc.expanded_total(), 611_111);
    Document::load(&doc.save()).expect("the starting document reopens");
    (doc, leaf, entered)
}

#[test]
fn close_refuses_when_nested_placements_multiply_new_geometry_past_the_bound() {
    let (mut doc, _leaf, entered) = nested_heavy_doc();
    doc.open_explode_session(entered).expect("open");
    cube(&mut doc, 5000., 0., 1.);
    // Folding a second cube into `leaf` renders it 611,111 more times:
    // the close must refuse, as it does when the placements are siblings.
    let closed = doc.close_explode_session();
    assert!(
        matches!(closed, Err(DocumentError::ComponentExpansionExceeded)),
        "close returned {:?}; expanded_total after = {}, reload = {:?}",
        closed.as_ref().map(|_| ()),
        doc.expanded_total(),
        Document::load(&doc.save()).map(|_| ())
    );
    assert!(
        doc.explode_session_instance() == Some(entered),
        "a refused close leaves the edit open"
    );
}

#[test]
fn mid_edit_placement_counts_nested_placements_of_the_edited_definition() {
    let (mut doc, _leaf, entered) = nested_heavy_doc();
    let b = cube(&mut doc, -10., 0., 1.);
    let (pair, _, _) = doc
        .make_component(&[NodeId::Object(b)])
        .expect("make component");
    doc.open_explode_session(entered).expect("open");
    // One placement of a one-leaf definition inside `leaf` renders
    // 611,111 times; with what is already there that passes the bound.
    let placed = doc.place_instance(pair, Transform::translation(Vec3::new(3., 0., 0.)));
    assert!(
        matches!(placed, Err(DocumentError::ComponentExpansionExceeded)),
        "mid-edit place_instance returned {:?}",
        placed.as_ref().map(|_| ())
    );
}

// ---------------------------------------------- annotation liveness at close

#[test]
fn leader_on_a_member_does_not_stay_attached_after_the_close() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (_c, i, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    doc.open_explode_session(i).expect("open");
    let note = leader(&mut doc, NodeId::Object(a));
    doc.close_explode_session().expect("close");
    assert_attachments_honest("after close", &doc);
    // Undo of the close re-opens the edit, where the member is a world
    // node again: the note is attached as it was before the close.
    doc.undo().expect("undo close");
    assert_eq!(doc.annotation_detached(note), Some(false));
    assert_attachments_honest("after undo of close", &doc);
    doc.redo().expect("redo close");
    assert_attachments_honest("after redo of close", &doc);
}

#[test]
fn leader_on_geometry_drawn_in_the_edit_does_not_stay_attached_after_the_close() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (_c, i, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    doc.open_explode_session(i).expect("open");
    let b = cube(&mut doc, 3., 0., 1.);
    leader(&mut doc, NodeId::Object(b));
    doc.close_explode_session().expect("close");
    assert_attachments_honest("after close", &doc);
}

#[test]
fn leader_on_a_surfaced_member_group_does_not_stay_attached_after_the_close() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).expect("group");
    let (_c, i, _) = doc.make_component(&[NodeId::Group(g)]).expect("make");
    doc.open_explode_session(i).expect("open");
    leader(&mut doc, NodeId::Group(g));
    doc.close_explode_session().expect("close");
    assert_attachments_honest("after close", &doc);
}

#[test]
fn leader_on_the_entered_instance_detaches_when_the_close_empties_the_definition() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (_c, i, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    let note = leader(&mut doc, NodeId::Instance(i));
    doc.open_explode_session(i).expect("open");
    doc.delete_node(NodeId::Object(a))
        .expect("delete the only member");
    doc.close_explode_session().expect("close");
    assert!(
        !doc.node_is_live(NodeId::Instance(i)),
        "the emptied close deletes the instance"
    );
    assert_attachments_honest("after emptied close", &doc);
    doc.undo().expect("undo close");
    doc.undo().expect("undo delete");
    doc.undo().expect("undo open");
    assert_eq!(doc.annotation_detached(note), Some(false));
}

// -------------------------------------------------- emptied-definition rule

#[test]
fn close_empties_a_definition_whose_only_drawing_died_with_its_owner() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let b = cube(&mut doc, 4., 0., 1.);
    let (component, instance, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("make");
    // A line drawn on `a`'s top belongs to `a`.
    doc.open_explode_session(instance).expect("open");
    let top = plane([0., 0., 1.], [1., 0., 1.], [0., 1., 1.]);
    let objs = doc.drawable_objects_on_plane(top, None);
    let (report, _) = doc
        .draft(top, None, &objs, "Line", |w| {
            w.add_segment(Point3::new(0.2, 0.2, 1.), Point3::new(0.6, 0.7, 1.))
                .map(|_| ())
        })
        .expect("draft a line");
    let line = report.sketches[0];
    assert_eq!(doc.sketch_owner_object(line), Some(a));
    doc.close_explode_session().expect("close");
    // Deleting `a` outside an edit takes its line with it.
    doc.delete_def_member(component, a)
        .expect("delete member a");
    // An edit that deletes the last member leaves nothing live.
    doc.open_explode_session(instance).expect("reopen");
    doc.delete_node(NodeId::Object(b)).expect("delete b");
    doc.close_explode_session().expect("close");
    assert!(
        !doc.component_ids().contains(&component),
        "a definition with no live member and no live drawing survived the close \
         (live members {:?}, sketches {:?})",
        doc.live_def_members(component),
        doc.def_member_sketches(component)
    );
    assert!(!doc.node_is_live(NodeId::Instance(instance)));
}

// ------------------------------------------------- births outside the edit

// ------------------------------------------------- coalesced edit brackets

#[test]
fn coalesced_component_edit_brackets_undo_and_redo() {
    let mut doc = Document::new();
    let o = cube(&mut doc, 0., 0., 1.);
    let (_c, i, _) = doc.make_component(&[NodeId::Object(o)]).expect("make");
    let before = doc.save();
    for _ in 0..2 {
        let txn = doc.begin_transaction();
        doc.open_explode_session(i).expect("open");
        let f = top_face(&doc, o);
        doc.apply_object_op(
            o,
            KernelOp::PushPull {
                face: f,
                distance: 0.25,
            },
        )
        .expect("push/pull");
        doc.close_explode_session().expect("close");
        assert!(doc.commit_transaction(txn, meta("k")).expect("commit"));
    }
    let after = doc.save();
    for _ in 0..2 {
        doc.undo().expect("undo");
        assert!(
            doc.save() == before,
            "undo restores the bytes before both brackets"
        );
        doc.redo().expect("redo");
        assert!(
            doc.save() == after,
            "redo restores the bytes after both brackets"
        );
    }
}

#[test]
fn coalesced_group_edit_brackets_undo_and_redo() {
    let mut doc = Document::new();
    let o = cube(&mut doc, 0., 0., 1.);
    let (g, _) = doc.group_nodes(&[NodeId::Object(o)]).expect("group");
    let before = doc.save();
    for _ in 0..2 {
        let txn = doc.begin_transaction();
        doc.open_group_session(g).expect("open");
        let f = top_face(&doc, o);
        doc.apply_object_op(
            o,
            KernelOp::PushPull {
                face: f,
                distance: 0.25,
            },
        )
        .expect("push/pull");
        doc.close_group_session().expect("close");
        assert!(doc.commit_transaction(txn, meta("k")).expect("commit"));
    }
    let after = doc.save();
    for _ in 0..2 {
        doc.undo().expect("undo");
        assert!(
            doc.save() == before,
            "undo restores the bytes before both brackets"
        );
        doc.redo().expect("redo");
        assert!(
            doc.save() == after,
            "redo restores the bytes after both brackets"
        );
    }
}

// ------------------------------------- width bound: no refusal of legal edits
//
// The close's backstop must refuse only a fold that would leave a document
// past the bound. Content already in the definition, and content an open
// frame surfaced, is already counted once in the document's total; a close
// that adds nothing leaves the total where it was before the edit opened.

#[test]
fn unchanged_close_of_a_definition_rendered_through_other_definitions_succeeds() {
    let (mut doc, _leaf, entered) = nested_heavy_doc();
    let before = doc.expanded_total();
    doc.open_explode_session(entered).expect("open");
    let closed = doc.close_explode_session();
    assert!(
        closed.is_ok(),
        "an unchanged close of a legal document was refused: {:?} \
         (expanded_total before the edit = {before})",
        closed.as_ref().map(|_| ())
    );
    assert_eq!(doc.expanded_total(), before);
    Document::load(&doc.save()).expect("the document reopens after the close");
}

/// `heavy` expands to 100,000 leaves (tenfold wrappers five levels deep,
/// each wrapper also keeping one world placement: 11,111 more). `outer`
/// holds one placement of `heavy` and is placed five times, so the
/// document expands to 511,111 placements. Returns `outer`'s first
/// placement.
fn surfaced_heavy_doc() -> (Document, InstanceId) {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (mut def, mut keep, _) = doc
        .make_component(&[NodeId::Object(a)])
        .expect("make component");
    for level in 0..5 {
        let mut nodes = Vec::new();
        for k in 0..10 {
            let t =
                Transform::translation(Vec3::new(0., 2. * (k as f64 + 1.) * 10f64.powi(level), 0.));
            let (i, _) = doc.place_instance(def, t).expect("place");
            nodes.push(NodeId::Instance(i));
        }
        (def, keep, _) = doc.make_component(&nodes).expect("wrap");
    }
    // `keep` is the last wrapper's world placement: wrap it into `outer`.
    let (outer, first, _) = doc
        .make_component(&[NodeId::Instance(keep)])
        .expect("make outer");
    for k in 0..4 {
        doc.place_instance(
            outer,
            Transform::translation(Vec3::new(0., -10. * (k as f64 + 1.), 0.)),
        )
        .expect("place outer");
    }
    assert_eq!(doc.expanded_total(), 511_111);
    Document::load(&doc.save()).expect("the starting document reopens");
    (doc, first)
}

#[test]
fn unchanged_close_of_a_definition_holding_a_heavy_placement_succeeds() {
    let (mut doc, first) = surfaced_heavy_doc();
    let before = doc.expanded_total();
    doc.open_explode_session(first).expect("open");
    let during = doc.expanded_total();
    let closed = doc.close_explode_session();
    assert!(
        closed.is_ok(),
        "an unchanged close of a legal document was refused: {:?} \
         (expanded_total before the edit = {before}, during = {during})",
        closed.as_ref().map(|_| ())
    );
    assert_eq!(doc.expanded_total(), before);
}

/// Definition `a` holds `k` placements of the one-cube definition `b`;
/// `a` is placed `n + 1` times in the world. Returns the document, `a`'s
/// first placement and `b`.
fn panel_doc(k: usize, n: usize) -> (Document, InstanceId, ComponentId) {
    let mut doc = Document::new();
    let o = cube(&mut doc, 0., 0., 1.);
    let (b, bi, _) = doc.make_component(&[NodeId::Object(o)]).expect("make b");
    let mut nodes = vec![NodeId::Instance(bi)];
    for j in 1..k {
        let (i, _) = doc
            .place_instance(b, Transform::translation(Vec3::new(2. * j as f64, 0., 0.)))
            .expect("place b");
        nodes.push(NodeId::Instance(i));
    }
    let (a, ai, _) = doc.make_component(&nodes).expect("make a");
    for j in 1..=n {
        doc.place_instance(a, Transform::translation(Vec3::new(0., 3. * j as f64, 0.)))
            .expect("place a");
    }
    assert_eq!(doc.expanded_total(), k * (n + 1));
    (doc, ai, b)
}

/// Opens an edit of `a`'s placement `ai`, then of one of the `b`
/// placements it surfaced.
fn open_nested(doc: &mut Document, ai: InstanceId, b: ComponentId) {
    doc.open_explode_session(ai).expect("open a");
    let inner = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(b))
        .expect("a surfaced placement of b");
    doc.open_explode_session(inner).expect("open b");
}

#[test]
fn unchanged_close_of_a_nested_edit_succeeds() {
    // 2,002 placements in all: far below the bound.
    let (mut doc, ai, b) = panel_doc(2, 1000);
    let before = doc.expanded_total();
    open_nested(&mut doc, ai, b);
    let inner = doc.close_explode_session();
    assert!(
        inner.is_ok(),
        "an unchanged close of the inner edit was refused: {:?}",
        inner.as_ref().map(|_| ())
    );
    doc.close_explode_session().expect("close the outer edit");
    assert_eq!(doc.expanded_total(), before);
}

#[test]
fn edited_close_of_a_nested_edit_succeeds() {
    let (mut doc, ai, b) = panel_doc(2, 1000);
    open_nested(&mut doc, ai, b);
    let obj = doc.explode_session_objects().expect("edit is open")[0];
    doc.transform_object(obj, &Transform::translation(Vec3::new(0., 0., 0.5)))
        .expect("move the cube");
    doc.close_explode_session().expect("close the inner edit");
    doc.close_explode_session().expect("close the outer edit");
    Document::load(&doc.save()).expect("the document reopens");
}

#[test]
fn placement_inside_a_nested_edit_is_measured_by_its_real_renders() {
    // `b`'s content renders k * (n + 1) = 2,002 times; one more one-cube
    // placement inside it takes the document to 4,004.
    let (mut doc, ai, b) = panel_doc(2, 1000);
    let o = cube(&mut doc, -10., 0., 1.);
    let (single, _, _) = doc
        .make_component(&[NodeId::Object(o)])
        .expect("make single");
    let before = doc.expanded_total();
    open_nested(&mut doc, ai, b);
    let placed = doc.place_instance(single, Transform::translation(Vec3::new(0., 0., 3.)));
    assert!(
        placed.is_ok(),
        "a placement adding 2,002 renders to a {before}-placement document was refused: {:?}",
        placed.as_ref().map(|_| ())
    );
    doc.close_explode_session().expect("close the inner edit");
    doc.close_explode_session().expect("close the outer edit");
    assert_eq!(doc.expanded_total(), before + 2 * 1001);
}

// ------------------------------- Follow Me into a group outside the edit

/// A component edit open on a one-cube component, with an outside world
/// group, a path sketch and a closed profile drawn inside the edit.
fn follow_me_setup() -> (Document, ComponentId, kernel::GroupId, SketchId, SketchId) {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (c, i, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    let w = cube(&mut doc, 5., 0., 1.);
    let (g, _) = doc.group_nodes(&[NodeId::Object(w)]).expect("group");
    doc.open_explode_session(i).expect("open");
    let path = doc.add_sketch(ground());
    polyline(
        &mut doc,
        path,
        &[Point3::new(20., 0., 0.), Point3::new(20., 2., 0.)],
        false,
    );
    let prof = doc.add_sketch(plane([0., 0., 0.], [0., 0., 1.], [1., 0., 0.]));
    let q = |x, z| Point3::new(x, 0., z);
    polyline(
        &mut doc,
        prof,
        &[q(19.9, -0.1), q(20.1, -0.1), q(20.1, 0.1), q(19.9, 0.1)],
        true,
    );
    (doc, c, g, path, prof)
}

fn sketch_edges_path(doc: &Document, path: SketchId) -> FollowMePath {
    FollowMePath::SketchEdges {
        sketch: path,
        edges: doc.sketch(path).expect("path").edges().keys().collect(),
    }
}

/// Follow Me given a group outside the edit as the parent does not refuse:
/// the solid is a creation of the edit and joins the definition at the
/// close, and the saved file reopens.
#[test]
fn follow_me_with_an_outside_group_during_a_component_edit_lands_in_the_definition() {
    for with_options in [false, true] {
        let (mut doc, c, g, path, prof) = follow_me_setup();
        let region = doc.extrudable_regions(prof).expect("profile")[0];
        let p = sketch_edges_path(&doc, path);
        let r = if with_options {
            doc.follow_me_grouped_with(prof, region, &p, None, g, SweepOptions::default())
        } else {
            doc.follow_me_grouped(prof, region, &p, None, g)
        };
        let (obj, _) = r.unwrap_or_else(|e| panic!("follow me (options {with_options}): {e:?}"));
        doc.close_explode_session().expect("close");
        assert_eq!(doc.object_owner_component(obj), Some(c));
        assert!(
            !doc.group_members(g)
                .unwrap_or_default()
                .contains(&NodeId::Object(obj)),
            "the outside group took the result"
        );
        Document::load(&doc.save()).expect("the saved file reopens");
        Document::load(&doc.save_for_persistence()).expect("a persisted copy reopens");
    }
}

/// A mid-edit save of the same state reopens too.
#[test]
fn follow_me_with_an_outside_group_mid_edit_save_reopens() {
    let (mut doc, _c, g, path, prof) = follow_me_setup();
    let region = doc.extrudable_regions(prof).expect("profile")[0];
    let p = sketch_edges_path(&doc, path);
    doc.follow_me_grouped(prof, region, &p, None, g)
        .expect("follow me");
    Document::load(&doc.save_for_persistence()).expect("a mid-edit save reopens");
}

/// R-F8: the group being edited is hidden for the session, yet it is a
/// legal parent: the solid joins the session and folds into the group at
/// its close.
#[test]
fn follow_me_with_the_entered_group_as_parent_joins_the_group() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let b = cube(&mut doc, 3., 0., 1.);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    doc.open_group_session(g).expect("enter");
    let path_sk = doc.add_sketch(ground());
    polyline(
        &mut doc,
        path_sk,
        &[Point3::new(20., 0., 0.), Point3::new(20., 2., 0.)],
        false,
    );
    let prof = doc.add_sketch(plane([0., 0., 0.], [0., 0., 1.], [1., 0., 0.]));
    let q = |x, z| Point3::new(x, 0., z);
    polyline(
        &mut doc,
        prof,
        &[q(19.9, -0.1), q(20.1, -0.1), q(20.1, 0.1), q(19.9, 0.1)],
        true,
    );
    let region = doc.extrudable_regions(prof).expect("profile")[0];
    let path = sketch_edges_path(&doc, path_sk);
    let (obj, _) = doc
        .follow_me_grouped(prof, region, &path, None, g)
        .expect("follow me into the entered group");
    doc.close_group_session().expect("close");
    assert!(
        doc.group_members(g)
            .expect("live")
            .contains(&NodeId::Object(obj))
    );
    Document::load(&doc.save()).expect("the saved file reopens");
}

// ----------------------- assigning drawing across the edit's frame (R-F10)

/// Drawing made OUTSIDE the edit cannot join a member group the edit
/// surfaced: the close takes that group back into the definition, which
/// would leave the world sketch held by a definition-owned group, a file
/// that does not reopen.
#[test]
fn outside_drawing_cannot_join_a_member_group_of_a_component_edit() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let b = cube(&mut doc, 3., 0., 1.);
    let p = |x, y| Point3::new(x, y, 0.);
    let outside = doc.add_sketch(ground());
    polyline(
        &mut doc,
        outside,
        &[p(10., 0.), p(11., 0.), p(11., 1.), p(10., 1.)],
        true,
    );
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let (_c, i, _) = doc.make_component(&[NodeId::Group(g)]).expect("make");
    doc.open_explode_session(i).expect("open");
    assert_eq!(
        doc.set_sketch_group(outside, Some(g)).map(|_| ()),
        Err(DocumentError::SketchOwnerMismatch),
        "outside drawing joining a member group of the edit"
    );
    assert_eq!(doc.sketch_owner_group(outside), None);
    doc.close_explode_session().expect("close");
    Document::load(&doc.save()).expect("the document reloads");
}

/// The other side: drawing made in the edit cannot join a group outside
/// it.
#[test]
fn drawing_made_in_a_component_edit_cannot_join_an_outside_group() {
    let (mut doc, _c, g, path, _prof) = follow_me_setup();
    assert_eq!(
        doc.set_sketch_group(path, Some(g)).map(|_| ()),
        Err(DocumentError::SketchOwnerMismatch),
    );
    assert_eq!(doc.sketch_owner_group(path), None);
    doc.close_explode_session().expect("close");
    Document::load(&doc.save()).expect("the document reloads");
}

/// Object ownership follows the same rule: drawing made outside the edit
/// cannot become face drawing of a member of the edit.
#[test]
fn outside_drawing_cannot_become_owned_by_a_member_of_a_component_edit() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let top = plane([0., 0., 1.], [1., 0., 1.], [0., 1., 1.]);
    let outside = doc.add_sketch(top);
    polyline(
        &mut doc,
        outside,
        &[Point3::new(0.2, 0.2, 1.), Point3::new(0.6, 0.6, 1.)],
        false,
    );
    let (_c, i, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    assert_eq!(doc.sketch_owner_component(outside), None);
    doc.open_explode_session(i).expect("open");
    let m = doc.explode_session_objects().expect("open")[0];
    assert_eq!(
        doc.set_sketch_object_owner(outside, Some(m)).map(|_| ()),
        Err(DocumentError::SketchOwnerMismatch),
        "outside drawing becoming owned by a member of the edit"
    );
    assert_eq!(doc.sketch_owner_object(outside), None);
    doc.close_explode_session().expect("close");
    Document::load(&doc.save()).expect("the document reloads");
}

/// The reverse: drawing made in the edit cannot become face drawing of an
/// object outside it.
#[test]
fn drawing_made_in_a_component_edit_cannot_become_owned_by_an_outside_object() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let w = cube(&mut doc, 5., 0., 1.);
    let (_c, i, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    doc.open_explode_session(i).expect("open");
    let top = plane([5., 0., 1.], [6., 0., 1.], [5., 1., 1.]);
    let inside = doc.add_sketch(top);
    polyline(
        &mut doc,
        inside,
        &[Point3::new(5.2, 0.2, 1.), Point3::new(5.6, 0.6, 1.)],
        false,
    );
    assert_eq!(
        doc.set_sketch_object_owner(inside, Some(w)).map(|_| ()),
        Err(DocumentError::SketchOwnerMismatch),
    );
    doc.close_explode_session().expect("close");
    Document::load(&doc.save()).expect("the document reloads");
}

/// Assignments inside one side of the wall keep working: edit drawing
/// joins a group made in the edit, and a member group takes drawing of the
/// edit.
#[test]
fn drawing_of_the_edit_still_joins_groups_and_members_of_the_edit() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let b = cube(&mut doc, 3., 0., 1.);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let (_c, i, _) = doc.make_component(&[NodeId::Group(g)]).expect("make");
    doc.open_explode_session(i).expect("open");
    let s = doc.add_sketch(ground());
    polyline(
        &mut doc,
        s,
        &[Point3::new(10., 0., 0.), Point3::new(11., 0., 0.)],
        false,
    );
    doc.set_sketch_group(s, Some(g)).expect("member group");
    doc.set_sketch_group(s, None).expect("release");
    let m = doc.explode_session_objects().expect("open")[0];
    let top = plane([0., 0., 1.], [1., 0., 1.], [0., 1., 1.]);
    let t = doc.add_sketch(top);
    polyline(
        &mut doc,
        t,
        &[Point3::new(0.2, 0.2, 1.), Point3::new(0.6, 0.6, 1.)],
        false,
    );
    doc.set_sketch_object_owner(t, Some(m)).expect("member");
    doc.close_explode_session().expect("close");
    Document::load(&doc.save()).expect("the document reloads");
}

// ------------------- releasing an outside group's drawing in a group edit

/// T-F9: under [component edit, member group edit], releasing a sketch an
/// OUTSIDE group holds leaves it a free world sketch; it does not fold
/// into the member group (which the component close would take into the
/// definition, leaving an outside sketch under a definition-owned group).
#[test]
fn releasing_outside_drawing_in_a_member_group_edit_keeps_it_outside() {
    let mut doc = Document::new();
    let m = cube(&mut doc, 0., 0., 1.);
    let (g, _) = doc.group_nodes(&[NodeId::Object(m)]).expect("group");
    let (c, i, _) = doc.make_component(&[NodeId::Group(g)]).expect("make");
    let o = cube(&mut doc, 10., 0., 1.);
    let (og, _) = doc.group_nodes(&[NodeId::Object(o)]).expect("group");
    let s = doc.add_sketch(ground());
    polyline(
        &mut doc,
        s,
        &[Point3::new(20., 0., 0.), Point3::new(21., 0., 0.)],
        false,
    );
    doc.set_sketch_group(s, Some(og)).expect("hold");
    doc.open_explode_session(i).expect("open");
    doc.open_group_session(g).expect("enter");
    doc.set_sketch_group(s, None).expect("release");
    doc.close_group_session().expect("close group");
    assert_eq!(
        doc.sketch_owner_group(s),
        None,
        "folded into a member group"
    );
    doc.close_explode_session().expect("close component");
    assert_eq!(doc.sketch_owner_component(s), None);
    assert_eq!(doc.sketch_owner_group(s), None);
    let _ = c;
    Document::load(&doc.save()).expect("the saved file reopens");
}

// ------------------- one measure: a close that commits always reopens,
// and no legal placement is refused for content counted twice

/// Wraps `def` tenfold `levels` times, each wrap's ten placements spaced
/// apart; returns the outermost definition and each wrap's world
/// placement.
fn tenfold(
    doc: &mut Document,
    mut def: ComponentId,
    levels: usize,
) -> (ComponentId, Vec<InstanceId>) {
    let mut worlds = Vec::new();
    for level in 0..levels {
        let mut nodes = Vec::new();
        for k in 0..10 {
            let t = Transform::translation(Vec3::new(
                0.,
                2. * (k as f64 + 1.) * 10f64.powi(level as i32),
                0.,
            ));
            let (i, _) = doc.place_instance(def, t).expect("place");
            nodes.push(NodeId::Instance(i));
        }
        let (d, w, _) = doc.make_component(&nodes).expect("wrap");
        def = d;
        worlds.push(w);
    }
    (def, worlds)
}

/// undo T-F1: `n` holds two placements of the 100,000-leaf `c` and no
/// root reaches it (its wrapper placement was deleted). Placements made
/// in an edit of `c` grow `n` twice as fast as the world; every one the
/// edit accepts must leave a document whose close commits and reopens.
#[test]
fn placements_in_an_edit_count_a_definition_no_root_reaches() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (mut def, _e0, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    let mut d4 = def;
    let mut last: Option<InstanceId> = None;
    for level in 0..5 {
        if level == 4 {
            d4 = def;
        }
        let mut nodes = Vec::new();
        for k in 0..10 {
            let t =
                Transform::translation(Vec3::new(0., 2. * (k as f64 + 1.) * 10f64.powi(level), 0.));
            let (i, _) = doc.place_instance(def, t).expect("place");
            nodes.push(NodeId::Instance(i));
        }
        let (d, i, _) = doc.make_component(&nodes).expect("wrap");
        def = d;
        last = Some(i);
    }
    let c = def;
    let rc = last.expect("wrapper root");
    let mut rs = Vec::new();
    for j in 1..=3 {
        let (i, _) = doc
            .place_instance(
                c,
                Transform::translation(Vec3::new(1000. * j as f64, 0., 0.)),
            )
            .expect("place c");
        rs.push(i);
    }
    let (n, rn, _) = doc
        .make_component(&[NodeId::Instance(rs[0]), NodeId::Instance(rs[1])])
        .expect("wrap n");
    doc.delete_node(NodeId::Instance(rn)).expect("unroot n");
    doc.delete_node(NodeId::Instance(rc))
        .expect("unroot c's wrapper");
    Document::load(&doc.save()).expect("the starting document reopens");

    doc.open_explode_session(rs[2]).expect("open");
    let mut placed = 0;
    for j in 0..50 {
        match doc.place_instance(
            d4,
            Transform::translation(Vec3::new(0., 5000. + 100. * j as f64, 0.)),
        ) {
            Ok(_) => placed += 1,
            Err(DocumentError::ComponentExpansionExceeded) => break,
            Err(e) => panic!("place {j} refused with {e:?}"),
        }
    }
    let closed = doc.close_explode_session();
    assert!(
        closed.is_ok(),
        "after {placed} accepted placements the close was refused: {:?}",
        closed.as_ref().map(|_| ())
    );
    let reload = Document::load(&doc.save());
    assert!(
        reload.is_ok(),
        "a close that committed left a file that does not reopen: {:?} \
         (placed {placed}; n counts {})",
        reload.as_ref().map(|_| ()),
        doc.def_placement_count(n)
    );
}

/// undo T-F2: `w` wraps the one-cube `c` five tenfold levels deep and has
/// no placement anywhere. Drawing ten cubes inside an edit of `c` makes
/// `w` count 1,100,000. The close must not commit a file that does not
/// reopen.
#[test]
fn close_never_commits_a_definition_no_root_reaches_past_the_bound() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (c, entered, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    let (w, worlds) = tenfold(&mut doc, c, 5);
    for i in worlds {
        doc.delete_node(NodeId::Instance(i)).expect("unplace");
    }
    Document::load(&doc.save()).expect("the starting document reopens");
    doc.open_explode_session(entered).expect("open");
    for k in 0..10 {
        cube(&mut doc, 5000. + 3. * k as f64, 0., 1.);
    }
    let closed = doc.close_explode_session();
    if closed.is_ok() {
        let reload = Document::load(&doc.save());
        assert!(
            reload.is_ok(),
            "a close that committed left a file that does not reopen: {:?} (w counts {})",
            reload.as_ref().map(|_| ()),
            doc.def_placement_count(w)
        );
    } else {
        assert!(matches!(
            closed,
            Err(DocumentError::ComponentExpansionExceeded)
        ));
        assert_eq!(doc.explode_session_instance(), Some(entered));
    }
}

/// undo T-F3: an edit of `outer` (five placements of the 100,000-leaf
/// `heavy`, 500,000 in all) surfaces a heavy placement. Placing a
/// one-cube component in the edit takes the document to 500,001 after
/// the close: legal, so it is not refused.
#[test]
fn placement_in_an_edit_that_surfaces_heavy_content_is_not_refused() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (leaf, keep, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    let (heavy, worlds) = tenfold(&mut doc, leaf, 5);
    for i in worlds.iter().take(4) {
        doc.delete_node(NodeId::Instance(*i)).expect("delete");
    }
    doc.delete_node(NodeId::Instance(keep)).expect("delete");
    let mut nodes = vec![NodeId::Instance(worlds[4])];
    for k in 1..5 {
        let (i, _) = doc
            .place_instance(
                heavy,
                Transform::translation(Vec3::new(100. * k as f64, 0., 0.)),
            )
            .expect("place heavy");
        nodes.push(NodeId::Instance(i));
    }
    let (_outer, oi, _) = doc.make_component(&nodes).expect("make outer");
    let o = cube(&mut doc, -10., 0., 1.);
    let (single, si, _) = doc
        .make_component(&[NodeId::Object(o)])
        .expect("make single");
    doc.delete_node(NodeId::Instance(si)).expect("delete");
    let before = doc.expanded_total();
    Document::load(&doc.save()).expect("the starting document reopens");
    doc.open_explode_session(oi).expect("open");
    let placed = doc.place_instance(single, Transform::translation(Vec3::new(0., 0., 5.)));
    assert!(
        placed.is_ok(),
        "a placement taking a {before}-placement document to {} was refused: {:?}",
        before + 1,
        placed.as_ref().map(|_| ())
    );
    doc.close_explode_session().expect("close");
    assert_eq!(doc.expanded_total(), before + 1);
    Document::load(&doc.save()).expect("the document reopens");
}

/// undo T-F7: `c` is placed 1,000 times; `h` is a 600-leaf component with
/// no world placement. In an edit of `c` the first placement of `h`
/// (601,000 after the close) is legal; a second would take the document
/// to 1,201,000. Every placement the edit accepts leaves an edit that can
/// close.
#[test]
fn placements_an_edit_accepts_leave_an_edit_that_closes() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (c, entered, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    for k in 1..1000 {
        doc.place_instance(c, Transform::translation(Vec3::new(0., 3. * k as f64, 0.)))
            .expect("place c");
    }
    let o = cube(&mut doc, -10., 0., 1.);
    let (one, oi, _) = doc.make_component(&[NodeId::Object(o)]).expect("make one");
    let mut nodes = vec![NodeId::Instance(oi)];
    for k in 1..600 {
        let (i, _) = doc
            .place_instance(
                one,
                Transform::translation(Vec3::new(-10., 0., 2. * k as f64)),
            )
            .expect("place one");
        nodes.push(NodeId::Instance(i));
    }
    let (h, hi, _) = doc.make_component(&nodes).expect("make h");
    doc.delete_node(NodeId::Instance(hi)).expect("delete");
    doc.open_explode_session(entered).expect("open");
    let p1 = doc.place_instance(h, Transform::translation(Vec3::new(0., 0., 5.)));
    assert!(
        p1.is_ok(),
        "a legal placement was refused: {:?}",
        p1.as_ref().map(|_| ())
    );
    let _ = doc.place_instance(h, Transform::translation(Vec3::new(0., 0., 50.)));
    let closed = doc.close_explode_session();
    assert!(
        closed.is_ok(),
        "the edit accepted a placement it cannot close: {:?}",
        closed.as_ref().map(|_| ())
    );
    Document::load(&doc.save()).expect("the document reopens");
}

/// An outer edit of `adef` (placed 600,001 times through wrappers) gains
/// a cube, so closing the OUTER edit would exceed the bound. Closing an
/// unchanged inner edit of `b` inside it adds nothing and is not refused.
#[test]
fn unchanged_inner_close_is_not_refused_for_the_outer_edits_content() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (b, bi, _) = doc.make_component(&[NodeId::Object(a)]).expect("make b");
    let (adef, ai, _) = doc.make_component(&[NodeId::Instance(bi)]).expect("make a");
    let (w, _) = tenfold(&mut doc, adef, 5);
    for k in 0..5 {
        doc.place_instance(
            w,
            Transform::translation(Vec3::new(10. * (k as f64 + 1.), 0., 0.)),
        )
        .expect("place w");
    }
    doc.open_explode_session(ai).expect("open a");
    cube(&mut doc, 5000., 0., 1.);
    let inner = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(b))
        .expect("a surfaced placement of b");
    doc.open_explode_session(inner).expect("open b");
    let closed = doc.close_explode_session();
    assert!(
        closed.is_ok(),
        "an unchanged inner close was refused: {:?}",
        closed.as_ref().map(|_| ())
    );
}

/// `b` is one cube, `adef` one placement of `b`, and `adef` is placed
/// 600,001 times (once directly, the rest through six 100,000-fold
/// wrappers). In an edit of `adef`, an edit of the `b` inside it draws a
/// second cube: once folded, `b` doubles every one of those placements,
/// past the bound. Whatever the inner close answers, a save with the outer
/// edit still open (and one with both edits open) must write a file that
/// reopens, and the drawn cube must be in it.
fn nested_edit_that_grows_past_the_bound() -> (Document, ComponentId) {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (b, bi, _) = doc.make_component(&[NodeId::Object(a)]).expect("make b");
    let (adef, ai, _) = doc.make_component(&[NodeId::Instance(bi)]).expect("make a");
    let (w, worlds) = tenfold(&mut doc, adef, 5);
    for i in worlds.iter().take(4) {
        doc.delete_node(NodeId::Instance(*i)).expect("delete");
    }
    for k in 0..5 {
        doc.place_instance(
            w,
            Transform::translation(Vec3::new(10. * (k as f64 + 1.), 0., 0.)),
        )
        .expect("place w");
    }
    assert_eq!(doc.expanded_total(), 600_001);
    Document::load(&doc.save()).expect("the starting document reopens");
    doc.open_explode_session(ai).expect("open a");
    let inner = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(b))
        .expect("a surfaced placement of b");
    doc.open_explode_session(inner).expect("open b");
    cube(&mut doc, 5000., 0., 1.);
    (doc, b)
}

/// The drawn cube (x from 5000) is somewhere in the reopened file: a world
/// solid, or a member of a definition.
fn holds_the_drawn_cube(back: &Document) -> bool {
    let near = |bx: &Aabb| bx.1[0] > 4000.;
    world_boxes(back).iter().any(near)
        || back.component_ids().into_iter().any(|c| {
            back.live_def_members(c).into_iter().any(|o| {
                let bx = aabb(back.object(o).expect("live"));
                // Definition-local: the cube sits 5000 out in any frame
                // the open poses are translations of.
                (bx.1[0] - bx.0[0] - 1.).abs() < 1e-9 && bx.0[0].abs() > 4000.
            })
        })
}

#[test]
fn a_save_after_an_inner_close_that_grows_past_the_bound_reopens() {
    let (mut doc, _b) = nested_edit_that_grows_past_the_bound();
    let _ = doc.close_explode_session();
    let back = Document::load(&doc.save_for_persistence())
        .unwrap_or_else(|e| panic!("the save with the outer edit open does not reopen: {e:?}"));
    assert!(holds_the_drawn_cube(&back), "the drawn cube is lost");
}

#[test]
fn a_save_with_both_nested_edits_open_that_grow_past_the_bound_reopens() {
    let (doc, _b) = nested_edit_that_grows_past_the_bound();
    let back = Document::load(&doc.save_for_persistence())
        .unwrap_or_else(|e| panic!("the save with both edits open does not reopen: {e:?}"));
    assert!(holds_the_drawn_cube(&back), "the drawn cube is lost");
}

// ------------------------------- saving an edit whose close would refuse
//
// A save, autosave, Library save or mesh export during a component edit
// writes the document as if the edit were closed. When the real close
// would refuse (a part too small to hold at definition scale, or folds
// that multiply past the width bound), the written file still reopens:
// the definition as it was when the edit opened, the edit's solids kept
// as ordinary world solids where they are seen, the entered placement
// left out. Only the component link of that one edit is given up.

type Aabb = ([f64; 3], [f64; 3]);

fn aabb(obj: &kernel::Object) -> Aabb {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in obj.vertices().values() {
        let p = [v.position.x, v.position.y, v.position.z];
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn sorted_boxes(mut boxes: Vec<Aabb>) -> Vec<Aabb> {
    boxes.sort_by(|a, b| a.partial_cmp(b).expect("finite boxes"));
    boxes
}

/// The boxes of the visible world solids: what is drawn outside every
/// placement.
fn world_boxes(doc: &Document) -> Vec<Aabb> {
    sorted_boxes(
        doc.visible_object_ids()
            .into_iter()
            .map(|o| aabb(doc.object(o).expect("live")))
            .collect(),
    )
}

/// The boxes of a definition's live member solids, definition-local.
fn def_boxes(doc: &Document, c: ComponentId) -> Vec<Aabb> {
    sorted_boxes(
        doc.live_def_members(c)
            .into_iter()
            .map(|o| aabb(doc.object(o).expect("live")))
            .collect(),
    )
}

fn assert_boxes_eq(label: &str, got: &[Aabb], want: &[Aabb]) {
    assert_eq!(got.len(), want.len(), "{label}: {got:?} vs {want:?}");
    for (g, w) in got.iter().zip(want) {
        for k in 0..3 {
            assert!(
                (g.0[k] - w.0[k]).abs() <= 1e-9 && (g.1[k] - w.1[k]).abs() <= 1e-9,
                "{label}: {got:?} vs {want:?}"
            );
        }
    }
}

const UNIT: Aabb = ([0., 0., 0.], [1., 1., 1.]);

/// A unit-cube component placed twice: `entered` scaled a thousandfold at
/// the origin and `sibling` at unit scale at x = -10. In an edit of
/// `entered` the member's top is pushed up 100 m and a cube 0.01 mm wide
/// is drawn at x = 2000: at definition scale that cube is 10 nm, which no
/// saved file holds, so the real close refuses.
fn scaled_edit_the_close_refuses() -> (Document, ComponentId, InstanceId, InstanceId) {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (c, entered, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    doc.transform_instance(entered, &Transform::uniform_scale(1000.))
        .expect("scale the placement");
    let (sibling, _) = doc
        .place_instance(c, Transform::translation(Vec3::new(-10., 0., 0.)))
        .expect("place a sibling");
    doc.open_explode_session(entered).expect("open");
    let member = doc.explode_session_objects().expect("open")[0];
    let top = top_face(&doc, member);
    doc.apply_object_op(
        member,
        KernelOp::PushPull {
            face: top,
            distance: 100.,
        },
    )
    .expect("push the member up");
    cube(&mut doc, 2000., 0., 0.00001);
    (doc, c, entered, sibling)
}

#[test]
fn a_save_during_an_edit_the_close_refuses_reopens_as_it_looks() {
    let (doc, _c, entered, _sibling) = scaled_edit_the_close_refuses();
    assert!(
        matches!(
            doc.clone().close_explode_session(),
            Err(DocumentError::Transform(_))
        ),
        "the real close refuses this edit"
    );
    let on_screen = world_boxes(&doc);
    assert_boxes_eq(
        "the edit as seen",
        &on_screen,
        &[
            ([0., 0., 0.], [1000., 1000., 1100.]),
            ([2000., 0., 0.], [2000.00001, 0.00001, 0.00001]),
        ],
    );

    for (label, bytes) in [
        ("save", doc.save_for_persistence()),
        (
            "library save",
            doc.save_for_persistence_without_document_id(),
        ),
    ] {
        let back = Document::load(&bytes)
            .unwrap_or_else(|e| panic!("{label}: the saved file does not reopen: {e:?}"));
        assert_boxes_eq(
            &format!("{label}: world solids"),
            &world_boxes(&back),
            &on_screen,
        );
        let defs = back.component_ids();
        assert_eq!(defs.len(), 1, "{label}: one definition");
        assert_boxes_eq(
            &format!("{label}: the definition as it was at open"),
            &def_boxes(&back, defs[0]),
            &[UNIT],
        );
        let placements = back.instance_ids();
        assert_eq!(placements.len(), 1, "{label}: only the sibling is placed");
        let pose = back.instance_pose(placements[0]).expect("live");
        let origin = pose.apply_point(Point3::new(0., 0., 0.));
        assert!(
            (origin.x + 10.).abs() < 1e-12
                && pose.apply_point(Point3::new(1., 0., 0.)).x - origin.x == 1.,
            "{label}: the sibling keeps its unit placement at x = -10"
        );
    }

    // Mesh export reads the same closed view.
    let view = doc.session_closed();
    assert_boxes_eq("closed view: world solids", &world_boxes(&view), &on_screen);
    assert_eq!(
        view.instance_ids().len(),
        1,
        "closed view: the sibling alone"
    );

    // The live edit is untouched.
    assert_eq!(doc.explode_session_instance(), Some(entered));
    assert_boxes_eq("live edit", &world_boxes(&doc), &on_screen);
}

/// The same edit with a drawn part the close accepts: the save writes
/// exactly the bytes of the document closed the ordinary way.
#[test]
fn a_save_during_an_edit_the_close_accepts_writes_the_closed_bytes() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (c, entered, _) = doc.make_component(&[NodeId::Object(a)]).expect("make");
    doc.transform_instance(entered, &Transform::uniform_scale(1000.))
        .expect("scale the placement");
    doc.place_instance(c, Transform::translation(Vec3::new(-10., 0., 0.)))
        .expect("place a sibling");
    doc.open_explode_session(entered).expect("open");
    cube(&mut doc, 2000., 0., 1.);
    let mut closed = doc.clone();
    closed.close_explode_session().expect("the close accepts");
    assert_eq!(doc.save_for_persistence(), closed.save());
    assert_eq!(def_boxes(&closed, c).len(), 2, "the drawn cube folded in");
}

/// A save during a nested edit whose inner close would refuse reopens,
/// and the inner definition is as it was at open.
#[test]
fn a_save_during_a_nested_edit_the_inner_close_refuses_reopens() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (b, bi, _) = doc.make_component(&[NodeId::Object(a)]).expect("make b");
    doc.transform_instance(bi, &Transform::uniform_scale(1000.))
        .expect("scale b's placement");
    let (_outer, oi, _) = doc.make_component(&[NodeId::Instance(bi)]).expect("wrap b");
    doc.open_explode_session(oi).expect("open the outer edit");
    let inner = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(b))
        .expect("a surfaced placement of b");
    doc.open_explode_session(inner).expect("open b");
    cube(&mut doc, 2000., 0., 0.00001);
    assert!(doc.clone().close_explode_session().is_err());
    let back = Document::load(&doc.save_for_persistence()).expect("the save reopens");
    assert!(
        back.component_ids()
            .into_iter()
            .any(|c| def_boxes(&back, c) == vec![UNIT]),
        "b is as it was at open"
    );
    assert!(
        world_boxes(&back)
            .iter()
            .any(|w| (w.1[0] - 2000.00001).abs() < 1e-9),
        "the drawn part is kept where it is seen"
    );
}

/// The width variant: two cubes drawn in an edit of a component placed
/// 1,000 times fold past the bound, so the close refuses; the save still
/// reopens, with the drawn cubes and the entered placement's content as
/// world solids where they are seen.
#[test]
fn a_save_during_an_edit_the_width_bound_refuses_reopens_as_it_looks() {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (leaf, entered, _) = doc.make_component(&[NodeId::Object(a)]).expect("make leaf");
    for k in 0..999 {
        doc.place_instance(
            leaf,
            Transform::translation(Vec3::new(0., 2. * (k as f64 + 1.), 0.)),
        )
        .expect("place leaf");
    }
    // A filler of 1,000 leaf placements, placed 998 times in all.
    let f = cube(&mut doc, -10., 0., 1.);
    let (mut def, _, _) = doc
        .make_component(&[NodeId::Object(f)])
        .expect("make filler");
    for level in 0..3 {
        let mut nodes = Vec::new();
        for k in 0..10 {
            let (i, _) = doc
                .place_instance(
                    def,
                    Transform::translation(Vec3::new(
                        -20.,
                        2. * (k as f64 + 1.) * 10f64.powi(level),
                        0.,
                    )),
                )
                .expect("place filler");
            nodes.push(NodeId::Instance(i));
        }
        def = doc.make_component(&nodes).expect("wrap filler").0;
    }
    for k in 0..997 {
        doc.place_instance(
            def,
            Transform::translation(Vec3::new(-40. - 2. * k as f64, 0., 0.)),
        )
        .expect("place filler wrap");
    }
    Document::load(&doc.save()).expect("the starting document reopens");
    doc.open_explode_session(entered).expect("open");
    cube(&mut doc, 5000., 0., 1.);
    cube(&mut doc, 5005., 0., 1.);
    assert!(
        matches!(
            doc.clone().close_explode_session(),
            Err(DocumentError::ComponentExpansionExceeded)
        ),
        "the real close refuses this edit"
    );
    let on_screen = world_boxes(&doc);
    let back = Document::load(&doc.save_for_persistence()).expect("the save reopens");
    assert_boxes_eq("world solids", &world_boxes(&back), &on_screen);
    assert_eq!(
        back.instance_ids().len(),
        doc.instance_ids().len(),
        "every placement but the entered one"
    );
}

// ------------------------------------- an undrawn fresh sketch holds nothing

/// Two boxes as a component, placed twice. In an edit of one placement a
/// fresh sketch is minted and never drawn into, then both members are
/// deleted and the edit closes. With or without the empty sketch the
/// definition is emptied and every placement goes; undo brings it all back.
#[test]
fn an_undrawn_fresh_sketch_does_not_keep_an_emptied_definition() {
    for extra_sketch in [false, true] {
        let mut doc = Document::new();
        let a = cube(&mut doc, 0., 0., 1.);
        let b = cube(&mut doc, 4., 0., 1.);
        let (c, first, _) = doc
            .make_component(&[NodeId::Object(a), NodeId::Object(b)])
            .expect("make");
        let (second, _) = doc
            .place_instance(c, Transform::translation(Vec3::new(0., 10., 0.)))
            .expect("place a sibling");
        doc.open_explode_session(first).expect("open");
        if extra_sketch {
            doc.add_sketch(ground());
        }
        let members = doc.explode_session_objects().expect("open");
        assert_eq!(members.len(), 2);
        for m in members {
            doc.delete_node(NodeId::Object(m)).expect("delete member");
        }
        doc.close_explode_session().expect("close");
        let label = format!("extra sketch: {extra_sketch}");
        assert!(
            !doc.component_ids().contains(&c),
            "{label}: the emptied definition survived"
        );
        assert!(!doc.node_is_live(NodeId::Instance(first)), "{label}");
        assert!(!doc.node_is_live(NodeId::Instance(second)), "{label}");
        let back = Document::load(&doc.save_for_persistence())
            .unwrap_or_else(|e| panic!("{label}: the saved file does not reopen: {e:?}"));
        assert!(back.instance_ids().is_empty(), "{label}");

        doc.undo().expect("undo close");
        assert!(doc.component_ids().contains(&c), "{label}: undo");
        doc.undo().expect("undo deletes");
        doc.undo().expect("undo deletes");
        let back = Document::load(&doc.save_for_persistence())
            .unwrap_or_else(|e| panic!("{label}: reopen after undo: {e:?}"));
        assert_eq!(back.instance_ids().len(), 2, "{label}: undo restores");
    }
}

// -------------------------------------- a refused edit saved keeps locks

/// The locks of a definition's members, root members first then each
/// group's members, as a flat list: one bool per Object or group.
fn def_lock_flags(doc: &Document, c: ComponentId) -> Vec<bool> {
    fn walk(doc: &Document, nodes: Vec<NodeId>, out: &mut Vec<(u8, bool)>) {
        for n in nodes {
            match n {
                NodeId::Object(_) => out.push((0, doc.node_locked(n))),
                NodeId::Group(g) => {
                    out.push((1, doc.node_locked(n)));
                    walk(doc, doc.group_members(g).unwrap_or_default(), out);
                }
                NodeId::Instance(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(doc, doc.def_member_nodes(c).expect("live"), &mut out);
    out.sort();
    out.into_iter().map(|(_, l)| l).collect()
}

/// A component of one locked Object and one locked group (holding an
/// unlocked Object), scaled so a tiny cube drawn in an edit makes the
/// close refuse. A save during that edit keeps every lock.
#[test]
fn a_save_during_a_refused_edit_keeps_the_locks_of_the_definition() {
    for edit in [false, true] {
        let mut doc = Document::new();
        let a = cube(&mut doc, 0., 0., 1.);
        let b = cube(&mut doc, 3., 0., 1.);
        let c2 = cube(&mut doc, 6., 0., 1.);
        let (g, _) = doc
            .group_nodes(&[NodeId::Object(b), NodeId::Object(c2)])
            .expect("group");
        let (c, entered, _) = doc
            .make_component(&[NodeId::Object(a), NodeId::Group(g)])
            .expect("make");
        doc.place_instance(c, Transform::translation(Vec3::new(-100., 0., 0.)))
            .expect("place a sibling");
        let member_group = doc
            .def_member_nodes(c)
            .expect("live")
            .into_iter()
            .find_map(|n| match n {
                NodeId::Group(g) => Some(g),
                _ => None,
            })
            .expect("a member group");
        let member_obj = doc.live_def_members(c)[0];
        doc.set_nodes_locked(
            &[NodeId::Object(member_obj), NodeId::Group(member_group)],
            true,
        )
        .expect("lock");
        let at_open = def_lock_flags(&doc, c);
        assert_eq!(at_open.iter().filter(|&&l| l).count(), 2, "set-up");
        doc.transform_instance(entered, &Transform::uniform_scale(1000.))
            .expect("scale the placement");
        let reloaded = Document::load(&doc.save_for_persistence()).expect("reload");
        let locks_in_file = def_lock_flags(&reloaded, reloaded.component_ids()[0]);
        assert_eq!(locks_in_file, at_open, "set-up: the file at open");

        if edit {
            doc.open_explode_session(entered).expect("open");
            cube(&mut doc, 2000., 100., 0.00001);
            let closed = doc.clone().close_explode_session();
            assert!(
                matches!(closed, Err(DocumentError::Transform(_))),
                "the real close refuses this edit: {closed:?}"
            );
        }
        let back = Document::load(&doc.save_for_persistence())
            .unwrap_or_else(|e| panic!("edit {edit}: reopen: {e:?}"));
        let defs = back.component_ids();
        assert_eq!(defs.len(), 1, "edit {edit}");
        assert_eq!(
            def_lock_flags(&back, defs[0]),
            at_open,
            "edit {edit}: locks in the saved file"
        );
    }
}

/// A world drawing filled straight through `sketch_mut` (a script, or a
/// test seed) records no gesture, so it stays fresh. A component edit
/// opened and closed elsewhere leaves it in the world, where it was drawn:
/// the close folds in only drawing the edit can account for, and undoing
/// the close and the open lands on the state before the open, bit for bit.
#[test]
fn a_component_edit_close_leaves_unrecorded_world_drawing_in_the_world() {
    let mut doc = Document::new();
    let loose = doc.add_sketch(ground());
    doc.sketch_mut(loose)
        .expect("sketch is live")
        .add_segment(Point3::new(5.0, 0.0, 0.0), Point3::new(6.0, 0.0, 0.0))
        .expect("segment");
    let o = cube(&mut doc, 0.0, 0.0, 1.0);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).expect("component");
    let turn = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.75)
        .expect("unit axis")
        .then(&Transform::translation(Vec3::new(1.0, 0.0, 0.0)));
    doc.transform_instance(inst, &turn).expect("turn");
    let before_open = doc.state_hash();
    let drawn = doc.sketch(loose).expect("live").clone();

    doc.open_explode_session(inst).expect("open");
    doc.close_innermost_session().expect("close");
    assert_eq!(
        doc.sketch_owner_component(loose),
        None,
        "the close took a world drawing into the definition"
    );
    assert_eq!(
        doc.sketch(loose).expect("live"),
        &drawn,
        "the close moved a world drawing"
    );

    doc.undo().expect("undo close");
    doc.undo().expect("undo open");
    assert_eq!(
        doc.state_hash(),
        before_open,
        "undoing the close and the open did not land on the state before the open"
    );
}

/// A sketch minted DURING a component edit and filled straight through
/// `sketch_mut` is the edit's drawing: the close folds it into the
/// definition, undoing the close gives it back to the reopened edit, and
/// undoing the open leaves it in the world. Redoing the open and the close
/// folds it in again, as the original close did. Once a fresh open at the
/// same point in history discards that redo, it is world drawing made
/// before the open, and the new edit's close leaves it in the world.
#[test]
fn a_component_edits_own_unrecorded_drawing_round_trips_through_undo_and_redo() {
    let mut doc = Document::new();
    let o = cube(&mut doc, 0.0, 0.0, 1.0);
    let (def, inst, _) = doc.make_component(&[NodeId::Object(o)]).expect("component");
    let turn = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.75)
        .expect("unit axis")
        .then(&Transform::translation(Vec3::new(1.0, 0.0, 0.0)));
    doc.transform_instance(inst, &turn).expect("turn");

    doc.open_explode_session(inst).expect("open");
    let mid = doc.add_sketch(ground());
    doc.sketch_mut(mid)
        .expect("sketch is live")
        .add_segment(Point3::new(5.0, 0.0, 0.0), Point3::new(6.0, 0.0, 0.0))
        .expect("segment");
    doc.close_innermost_session().expect("close");
    assert_eq!(
        doc.sketch_owner_component(mid),
        Some(def),
        "the close left the edit's own drawing in the world"
    );
    let closed = doc.state_hash();

    doc.undo().expect("undo close");
    assert_eq!(doc.sketch_owner_component(mid), None, "reopened edit");
    doc.undo().expect("undo open");
    assert_eq!(doc.sketch_owner_component(mid), None, "undone open");
    doc.redo().expect("redo open");
    doc.redo().expect("redo close");
    assert_eq!(
        doc.sketch_owner_component(mid),
        Some(def),
        "the redone close did not fold in what the original close did"
    );
    assert_eq!(doc.state_hash(), closed, "redo of the open and the close");

    doc.undo().expect("undo close");
    doc.undo().expect("undo open");
    let before_reopen = doc.state_hash();
    let drawn = doc.sketch(mid).expect("live").clone();
    doc.open_explode_session(inst).expect("fresh open");
    doc.close_innermost_session().expect("close");
    assert_eq!(
        doc.sketch_owner_component(mid),
        None,
        "a fresh edit took in drawing made before its open"
    );
    assert_eq!(doc.sketch(mid).expect("live"), &drawn, "moved");
    doc.undo().expect("undo close");
    doc.undo().expect("undo open");
    assert_eq!(
        doc.state_hash(),
        before_reopen,
        "round trip of the fresh edit"
    );
}

/// A history trim shifts every frame boundary; the mint marks of unrecorded
/// sketches shift with them. A sketch minted in the outer edit stays the
/// outer edit's after a trim between its mint and the inner close.
#[test]
fn a_history_trim_keeps_an_outer_edits_unrecorded_sketch_with_the_outer_edit() {
    let (mut doc, ai, b) = panel_doc(2, 1);
    let a = doc.instance_def(ai).expect("a");
    doc.open_explode_session(ai).expect("open a");
    let mid = doc.add_sketch(ground());
    doc.sketch_mut(mid)
        .expect("sketch is live")
        .add_segment(Point3::new(5.0, 0.0, 0.0), Point3::new(6.0, 0.0, 0.0))
        .expect("segment");
    let inner = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(b))
        .expect("a surfaced placement of b");
    doc.open_explode_session(inner).expect("open b");
    doc.set_history_budget(HistoryBudget {
        max_bytes: 0,
        min_steps: 1,
    });
    let trim = doc
        .enforce_history_budget()
        .expect("steps below the edits go");
    assert!(trim.dropped > 0, "nothing was trimmed");
    doc.close_explode_session().expect("close the inner edit");
    assert_eq!(
        doc.sketch_owner_component(mid),
        None,
        "the inner close took the outer edit's drawing"
    );
    doc.close_explode_session().expect("close the outer edit");
    assert_eq!(
        doc.sketch_owner_component(mid),
        Some(a),
        "the outer close did not fold in its own drawing"
    );
}

// ------------- what a save writes for definitions the refused edit reaches

/// `b` holds cube `a`, locked; `adef` places `b` and is placed 600,001
/// times, so adding anything to `adef` makes its close refuse. With the
/// edit of `adef` open, `inner` decides whether an edit of the `b` inside
/// it is opened and closed first, and `grow_b` whether that edit draws a
/// cube. A cube is drawn in `adef` when `b` is left alone. Returns the
/// reopened save written with the outer edit still open.
fn save_with_refused_outer_edit(inner: bool, grow_b: bool) -> Document {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0., 0., 1.);
    let (b, bi, _) = doc.make_component(&[NodeId::Object(a)]).expect("make b");
    doc.set_nodes_locked(&[NodeId::Object(a)], true)
        .expect("lock a");
    let (adef, ai, _) = doc.make_component(&[NodeId::Instance(bi)]).expect("make a");
    let (w, worlds) = tenfold(&mut doc, adef, 5);
    for i in worlds.iter().take(4) {
        doc.delete_node(NodeId::Instance(*i)).expect("delete");
    }
    for k in 0..5 {
        doc.place_instance(
            w,
            Transform::translation(Vec3::new(10. * (k as f64 + 1.), 0., 0.)),
        )
        .expect("place w");
    }
    assert_eq!(doc.expanded_total(), 600_001);
    doc.open_explode_session(ai).expect("open a");
    if inner {
        let inner = doc
            .instance_ids()
            .into_iter()
            .find(|&i| doc.instance_def(i) == Some(b))
            .expect("a surfaced placement of b");
        doc.open_explode_session(inner).expect("open b");
        if grow_b {
            cube(&mut doc, 5000., 0., 1.);
        }
        doc.close_explode_session().expect("close b");
    }
    if !grow_b {
        cube(&mut doc, 7000., 0., 1.);
    }
    assert!(
        doc.clone().close_explode_session().is_err(),
        "the outer close must refuse for this spec to reach the graft"
    );
    Document::load(&doc.save_for_persistence()).expect("the save reopens")
}

/// Every copy of the locked cube `a` (the unit cube at the origin, in
/// whichever definition holds it) in `back`, with its lock.
fn locks_of_the_locked_cube(back: &Document) -> Vec<bool> {
    back.component_ids()
        .into_iter()
        .flat_map(|c| back.live_def_members(c))
        .filter(|&o| {
            let bx = aabb(back.object(o).expect("live"));
            bx.0[0].abs() < 1e-9 && (bx.1[0] - 1.).abs() < 1e-9
        })
        .map(|o| back.node_locked(NodeId::Object(o)))
        .collect()
}

/// A definition an inner close changed is written twice: grown where the
/// edit's world nodes place it, and as it was where the content at open
/// places it. The copy is the same document's own content, so it keeps
/// its parts' locks.
#[test]
fn a_definition_copied_for_a_refused_edit_keeps_its_locks() {
    let back = save_with_refused_outer_edit(true, true);
    let locks = locks_of_the_locked_cube(&back);
    assert!(
        locks.len() >= 2,
        "the copy of `b` is in the file: {locks:?}"
    );
    assert!(
        locks.iter().all(|&l| l),
        "every copy of the locked cube stays locked: {locks:?}"
    );
}

/// An inner edit that was opened and closed with nothing done in it
/// changed nothing: the save writes the same definitions as when it was
/// never opened, so the placements of `b` stay one linked definition.
#[test]
fn an_untouched_inner_edit_does_not_split_a_definition_in_the_save() {
    let control = save_with_refused_outer_edit(false, false);
    let back = save_with_refused_outer_edit(true, false);
    assert_eq!(
        back.component_ids().len(),
        control.component_ids().len(),
        "an untouched inner edit added a definition to the save"
    );
    let locks = locks_of_the_locked_cube(&back);
    assert!(!locks.is_empty(), "the save has no locked cube");
    assert!(locks.iter().all(|&l| l));
}
