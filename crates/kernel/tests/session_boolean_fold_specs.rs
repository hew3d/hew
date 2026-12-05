//! Executable specs for a boolean that leaves several pieces inside an open
//! editing session.
//!
//! `boolean_nodes` puts a result in more than one piece into a new group.
//! That group is a node created during the session, and every close folds
//! the session's created nodes into the open context: a component close
//! makes it a member of the definition (unbaked into definition-local
//! coordinates), a group close re-homes it inside the open group. Both
//! closes find the created nodes through the session's undo entries, so the
//! boolean's entry must name the group as well as its pieces. Left out, the
//! component close emptied the definition and deleted it with every
//! placement, a mid-session autosave wrote the same loss, and a group close
//! left the result outside the group.
//!
//! Each case is checked after the close, through undo and redo, through
//! `save_for_persistence` while the session is still open, and for a
//! placement opened at a moved and turned pose.

use kernel::{
    BooleanOp, ComponentId, Document, GroupId, InstanceId, NodeId, ObjectId, Plane, Point3,
    Transform, Vec3,
};

// ----------------------------------------------------------------- helpers

/// The horizontal plane at height `z`.
fn level(z: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .expect("a horizontal plane is well-defined")
}

/// An axis-aligned box `[x0,x1] x [y0,y1] x [z0,z1]` as a fresh world object.
fn build_box(doc: &mut Document, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> ObjectId {
    let s = doc.add_sketch(level(z0));
    let corners = [
        Point3::new(x0, y0, z0),
        Point3::new(x1, y0, z0),
        Point3::new(x1, y1, z0),
        Point3::new(x0, y1, z0),
    ];
    {
        let sk = doc.sketch_mut(s).expect("sketch is live");
        for i in 0..4 {
            sk.add_segment(corners[i], corners[(i + 1) % 4])
                .expect("rectangle segment");
        }
    }
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    let (id, _) = doc.extrude_region(s, region, z1 - z0).expect("extrude box");
    id
}

/// The axis-aligned bounds of an object's vertices, in whatever frame the
/// object is stored (definition-local for a definition member).
fn bounds(doc: &Document, o: ObjectId) -> Bounds {
    let obj = doc.object(o).expect("object is live");
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (_, v) in obj.vertices().iter() {
        let p = [v.position.x, v.position.y, v.position.z];
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6)
}

/// Which boolean the fixture sets up.
#[derive(Clone, Copy)]
enum Case {
    /// A Union of two boxes that do not touch: two pieces.
    UnionApart,
    /// A bar minus a cutter through its middle: two pieces.
    SubtractSplit,
}

/// The two operands of `case`, as world objects, and the def-local bounds
/// the two result pieces must have.
/// An axis-aligned box as its low and high corners.
type Bounds = ([f64; 3], [f64; 3]);

fn operands(doc: &mut Document, case: Case) -> (ObjectId, ObjectId, Vec<Bounds>) {
    match case {
        Case::UnionApart => {
            let a = build_box(doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
            let b = build_box(doc, 3.0, 0.0, 0.0, 4.0, 1.0, 1.0);
            (
                a,
                b,
                vec![
                    ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                    ([3.0, 0.0, 0.0], [4.0, 1.0, 1.0]),
                ],
            )
        }
        Case::SubtractSplit => {
            let bar = build_box(doc, 0.0, 0.0, 0.0, 3.0, 1.0, 1.0);
            let cutter = build_box(doc, 1.0, -1.0, -1.0, 2.0, 2.0, 2.0);
            (
                bar,
                cutter,
                vec![
                    ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                    ([2.0, 0.0, 0.0], [3.0, 1.0, 1.0]),
                ],
            )
        }
    }
}

fn op_of(case: Case) -> BooleanOp {
    match case {
        Case::UnionApart => BooleanOp::Union,
        Case::SubtractSplit => BooleanOp::Subtract,
    }
}

/// A component made of `case`'s operands, placed three times: the made
/// instance at the origin, one moved, and one moved and turned a quarter
/// about z.
struct Fixture {
    comp: ComponentId,
    placements: Vec<InstanceId>,
    a: ObjectId,
    b: ObjectId,
    expected: Vec<Bounds>,
}

fn fixture(doc: &mut Document, case: Case) -> Fixture {
    let (a, b, expected) = operands(doc, case);
    let (comp, made, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("make_component");
    let (moved, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(20.0, 0.0, 0.0)))
        .expect("place a moved copy");
    let turned_pose = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2)
        .expect("a quarter turn about z")
        .then(&Transform::translation(Vec3::new(40.0, 5.0, 0.0)));
    let (turned, _) = doc
        .place_instance(comp, turned_pose)
        .expect("place a turned copy");
    Fixture {
        comp,
        placements: vec![made, moved, turned],
        a,
        b,
        expected,
    }
}

/// The definition holds exactly one direct member, the result group, whose
/// two pieces are definition members with `f.expected`'s def-local bounds,
/// and every placement is still live.
fn assert_component_holds_result(doc: &Document, f: &Fixture, group: GroupId, when: &str) {
    assert!(
        doc.component_ids().contains(&f.comp),
        "{when}: the component survives"
    );
    let mut live = doc.instances_of(f.comp);
    live.sort();
    let mut want = f.placements.clone();
    want.sort();
    assert_eq!(live, want, "{when}: every placement is still live");
    assert_eq!(
        doc.def_member_nodes(f.comp).expect("live component"),
        vec![NodeId::Group(group)],
        "{when}: the result group is the definition's one direct member"
    );
    assert!(
        !doc.top_level_nodes().contains(&NodeId::Group(group)),
        "{when}: the result group is not left in the model"
    );
    let pieces: Vec<ObjectId> = doc
        .group_members(group)
        .expect("result group is live")
        .into_iter()
        .map(|n| match n {
            NodeId::Object(o) => o,
            other => panic!("{when}: unexpected member {other:?}"),
        })
        .collect();
    assert_eq!(pieces.len(), 2, "{when}: two pieces");
    for (lo, hi) in &f.expected {
        assert!(
            pieces.iter().any(|&p| {
                let (plo, phi) = bounds(doc, p);
                near(plo, *lo) && near(phi, *hi)
            }),
            "{when}: a piece at {lo:?}..{hi:?} in definition coordinates; got {:?}",
            pieces.iter().map(|&p| bounds(doc, p)).collect::<Vec<_>>()
        );
    }
}

/// The same facts read from a reloaded file: ids change across a load, so
/// only counts and shape are compared.
fn assert_reloaded_holds_result(bytes: &[u8], when: &str) {
    let doc = Document::load(bytes).unwrap_or_else(|e| panic!("{when}: reload failed: {e:?}"));
    let comps = doc.component_ids();
    assert_eq!(comps.len(), 1, "{when}: the component is in the file");
    assert_eq!(
        doc.instances_of(comps[0]).len(),
        3,
        "{when}: every placement is in the file"
    );
    let members = doc.def_member_nodes(comps[0]).expect("live component");
    assert_eq!(members.len(), 1, "{when}: one direct member");
    let NodeId::Group(g) = members[0] else {
        panic!("{when}: the direct member is the result group, got {members:?}");
    };
    assert_eq!(
        doc.group_members(g).expect("group live").len(),
        2,
        "{when}: the group holds both pieces"
    );
    assert!(
        doc.top_level_nodes()
            .iter()
            .all(|n| matches!(n, NodeId::Instance(_))),
        "{when}: nothing but the placements at the top level: {:?}",
        doc.top_level_nodes()
    );
}

/// Opens placement `which`, runs the boolean, and returns the result group.
fn split_in_session(doc: &mut Document, f: &Fixture, case: Case, which: usize) -> GroupId {
    doc.open_explode_session(f.placements[which])
        .expect("open the component");
    let (root, _) = doc
        .boolean_nodes(op_of(case), NodeId::Object(f.a), NodeId::Object(f.b))
        .expect("the boolean runs inside the session");
    let NodeId::Group(g) = root else {
        panic!("a two-piece result arrives as a group, got {root:?}");
    };
    g
}

// ------------------------------------------------------- component close

fn component_close_keeps_the_component(case: Case, which: usize) {
    let mut doc = Document::new();
    let f = fixture(&mut doc, case);
    let g = split_in_session(&mut doc, &f, case, which);
    assert!(
        doc.session_direct_members()
            .expect("session open")
            .contains(&NodeId::Group(g)),
        "the result group is session geometry, selectable inside the session"
    );
    doc.close_explode_session().expect("close");
    assert_component_holds_result(&doc, &f, g, "after close");
    assert_reloaded_holds_result(&doc.save(), "save after close");
}

#[test]
fn a_union_apart_in_a_component_session_keeps_the_component() {
    component_close_keeps_the_component(Case::UnionApart, 0);
}

#[test]
fn a_splitting_subtract_in_a_component_session_keeps_the_component() {
    component_close_keeps_the_component(Case::SubtractSplit, 0);
}

#[test]
fn a_union_apart_through_a_moved_placement_lands_in_definition_coordinates() {
    component_close_keeps_the_component(Case::UnionApart, 1);
}

#[test]
fn a_splitting_subtract_through_a_turned_placement_lands_in_definition_coordinates() {
    component_close_keeps_the_component(Case::SubtractSplit, 2);
}

#[test]
fn an_autosave_with_the_session_still_open_keeps_the_component() {
    for case in [Case::UnionApart, Case::SubtractSplit] {
        for which in [0, 2] {
            let mut doc = Document::new();
            let f = fixture(&mut doc, case);
            let _ = split_in_session(&mut doc, &f, case, which);
            assert_reloaded_holds_result(&doc.save_for_persistence(), "autosave mid-session");
        }
    }
}

#[test]
fn undo_and_redo_across_the_close_keep_the_component() {
    // Undo of a close re-bakes the folded pieces through the pose (a
    // reconstruction, `DocAction::SessionClosed`), so only a placement
    // whose pose round-trips exactly (the moved one) is held to exact
    // state hashes; the turned one is held to the structure.
    for case in [Case::UnionApart, Case::SubtractSplit] {
        for which in [1, 2] {
            let exact = which == 1;
            let mut doc = Document::new();
            let f = fixture(&mut doc, case);
            let before = doc.state_hash();
            let g = split_in_session(&mut doc, &f, case, which);
            let open_after_op = doc.state_hash();
            doc.close_explode_session().expect("close");
            let closed = doc.state_hash();

            doc.undo().expect("undo the close");
            if exact {
                assert_eq!(doc.state_hash(), open_after_op, "undo reopens exactly");
            }
            assert!(
                doc.session_direct_members()
                    .expect("undo reopens the session")
                    .contains(&NodeId::Group(g)),
                "the reopened session holds the result group"
            );
            assert_reloaded_holds_result(&doc.save_for_persistence(), "autosave after undo");
            doc.undo().expect("undo the boolean");
            doc.undo().expect("undo the open");
            if exact {
                assert_eq!(doc.state_hash(), before, "undo restores the start exactly");
            }
            assert_eq!(doc.instances_of(f.comp).len(), 3, "the start's placements");

            doc.redo().expect("redo the open");
            doc.redo().expect("redo the boolean");
            if exact {
                assert_eq!(doc.state_hash(), open_after_op, "redo of the boolean");
            }
            doc.redo().expect("redo the close");
            if exact {
                assert_eq!(doc.state_hash(), closed, "redo of the close");
            }
            assert_component_holds_result(&doc, &f, g, "after redo");
            assert_reloaded_holds_result(&doc.save(), "save after redo");
        }
    }
}

#[test]
fn a_split_inside_a_transaction_keeps_the_component() {
    let mut doc = Document::new();
    let f = fixture(&mut doc, Case::UnionApart);
    doc.open_explode_session(f.placements[1]).expect("open");
    let txn = doc.begin_transaction();
    let (root, _) = doc
        .boolean_nodes(BooleanOp::Union, NodeId::Object(f.a), NodeId::Object(f.b))
        .expect("boolean");
    doc.commit_transaction(
        txn,
        kernel::CompoundMeta {
            label: "combine".to_string(),
            origin: kernel::HistoryOrigin::Connection("test".to_string()),
            coalesce: None,
        },
    )
    .expect("commit");
    let NodeId::Group(g) = root else {
        panic!("a two-piece result arrives as a group");
    };
    doc.close_explode_session().expect("close");
    assert_component_holds_result(&doc, &f, g, "after close");
}

// ----------------------------------------------------------- group close

/// A group of `case`'s operands plus, when `extra`, an untouched box.
fn group_fixture(
    doc: &mut Document,
    case: Case,
    extra: bool,
) -> (GroupId, ObjectId, ObjectId, Option<ObjectId>) {
    let (a, b, _) = operands(doc, case);
    let c = extra.then(|| build_box(doc, 0.0, 5.0, 0.0, 1.0, 6.0, 1.0));
    let mut members = vec![NodeId::Object(a), NodeId::Object(b)];
    members.extend(c.map(NodeId::Object));
    let (outer, _) = doc.group_nodes(&members).expect("group");
    (outer, a, b, c)
}

fn assert_group_holds_result(
    doc: &Document,
    outer: GroupId,
    g: GroupId,
    c: Option<ObjectId>,
    when: &str,
) {
    assert_eq!(
        doc.node_parent(NodeId::Group(g)),
        Some(outer),
        "{when}: the result group stays inside the open group"
    );
    let members = doc.group_members(outer).expect("outer group survives");
    let mut want = vec![NodeId::Group(g)];
    want.extend(c.map(NodeId::Object));
    for n in &want {
        assert!(
            members.contains(n),
            "{when}: {n:?} is a member; got {members:?}"
        );
    }
    assert_eq!(
        members.len(),
        want.len(),
        "{when}: nothing else in the group"
    );
    assert_eq!(
        doc.top_level_nodes(),
        vec![NodeId::Group(outer)],
        "{when}: only the outer group at the top level"
    );
}

#[test]
fn a_split_in_a_group_session_stays_inside_the_group() {
    for case in [Case::UnionApart, Case::SubtractSplit] {
        for extra in [true, false] {
            let mut doc = Document::new();
            let (outer, a, b, c) = group_fixture(&mut doc, case, extra);
            doc.open_group_session(outer).expect("open the group");
            let (root, _) = doc
                .boolean_nodes(op_of(case), NodeId::Object(a), NodeId::Object(b))
                .expect("boolean");
            let NodeId::Group(g) = root else {
                panic!("a two-piece result arrives as a group");
            };
            let autosave = doc.save_for_persistence();
            doc.close_group_session().expect("close");
            assert_group_holds_result(&doc, outer, g, c, "after close");
            let closed = doc.state_hash();

            let reloaded = Document::load(&autosave).expect("mid-session autosave reloads");
            assert_eq!(
                reloaded.top_level_nodes().len(),
                1,
                "the autosave keeps the result inside the group"
            );
            let reloaded = Document::load(&doc.save()).expect("save reloads");
            assert_eq!(
                reloaded.top_level_nodes().len(),
                1,
                "the file keeps it inside too"
            );

            doc.undo().expect("undo the close");
            doc.undo().expect("undo the boolean");
            doc.redo().expect("redo the boolean");
            doc.redo().expect("redo the close");
            assert_eq!(doc.state_hash(), closed, "redo reproduces the close");
            assert_group_holds_result(&doc, outer, g, c, "after redo");
        }
    }
}

// -------------------------------------- other node-minting ops, controls

/// Controls for the other ops that mint a node inside a session: each
/// node they create folds into the definition at close, and the file
/// reopens with the component and all its placements.
#[test]
fn other_node_minting_ops_in_a_component_session_fold_at_close() {
    type Step = fn(&mut Document, ObjectId, ObjectId);
    let steps: [(&str, Step); 3] = [
        ("slice", |doc, a, _| {
            // Through the middle of `a` where the session placed it.
            let (lo, hi) = bounds(doc, a);
            let mid = Point3::new(
                0.5 * (lo[0] + hi[0]),
                0.5 * (lo[1] + hi[1]),
                0.5 * (lo[2] + hi[2]),
            );
            let plane = Plane::from_point_normal(mid, Vec3::new(1.0, 0.0, 0.0)).expect("plane");
            doc.slice_node(a, &plane).expect("slice");
        }),
        ("duplicate the split result", |doc, a, b| {
            let (root, _) = doc
                .boolean_nodes(BooleanOp::Union, NodeId::Object(a), NodeId::Object(b))
                .expect("boolean");
            doc.duplicate_node(
                root,
                &Transform::translation(Vec3::new(0.0, 3.0, 0.0)),
                kernel::LinkPolicy::Independent,
            )
            .expect("the split result can be copied inside the session");
        }),
        ("ungroup the split result", |doc, a, b| {
            let (root, _) = doc
                .boolean_nodes(BooleanOp::Union, NodeId::Object(a), NodeId::Object(b))
                .expect("boolean");
            let NodeId::Group(g) = root else {
                panic!("a two-piece result arrives as a group");
            };
            doc.ungroup(g)
                .expect("the split result can be ungrouped inside the session");
        }),
    ];
    for (name, step) in steps {
        let mut doc = Document::new();
        let f = fixture(&mut doc, Case::UnionApart);
        doc.open_explode_session(f.placements[2]).expect("open");
        step(&mut doc, f.a, f.b);
        let autosave = doc.save_for_persistence();
        doc.close_explode_session().expect("close");
        assert!(
            doc.component_ids().contains(&f.comp),
            "{name}: component survives"
        );
        assert_eq!(
            doc.instances_of(f.comp).len(),
            3,
            "{name}: placements survive"
        );
        assert!(
            doc.top_level_nodes()
                .iter()
                .all(|n| matches!(n, NodeId::Instance(_))),
            "{name}: nothing escaped to the model: {:?}",
            doc.top_level_nodes()
        );
        for bytes in [autosave, doc.save()] {
            let re = Document::load(&bytes).expect("reloads");
            assert_eq!(re.component_ids().len(), 1, "{name}: component in the file");
            assert_eq!(
                re.instances_of(re.component_ids()[0]).len(),
                3,
                "{name}: placements in the file"
            );
        }
    }
}

/// Controls for a group session: a group made and copied inside it folds
/// into the open group with the boolean's result.
#[test]
fn groups_made_in_a_group_session_fold_with_a_split_result() {
    let mut doc = Document::new();
    let (outer, a, b, c) = group_fixture(&mut doc, Case::UnionApart, true);
    let c = c.expect("extra box");
    doc.open_group_session(outer).expect("open the group");
    let (inner, _) = doc.group_nodes(&[NodeId::Object(c)]).expect("group inside");
    doc.duplicate_node(
        NodeId::Group(inner),
        &Transform::translation(Vec3::new(0.0, 3.0, 0.0)),
        kernel::LinkPolicy::Independent,
    )
    .expect("copy the inner group");
    let (root, _) = doc
        .boolean_nodes(BooleanOp::Union, NodeId::Object(a), NodeId::Object(b))
        .expect("boolean");
    doc.close_group_session().expect("close");
    assert_eq!(
        doc.top_level_nodes(),
        vec![NodeId::Group(outer)],
        "everything made in the session stays inside the group"
    );
    assert_eq!(doc.node_parent(root), Some(outer));
    assert_eq!(doc.group_members(outer).expect("live").len(), 3);
    Document::load(&doc.save()).expect("reloads");
}
