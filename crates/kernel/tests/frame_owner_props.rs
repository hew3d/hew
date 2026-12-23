//! The component frame has three views of "which sketches belong to the
//! frame", kept in step by hand: the frame's list (what a sibling
//! placement renders: `session_frame_sketches`), its scope (what the edit
//! may pick and draw into: `explode_session_sketches`), and what its close
//! folds into the definition. This property holds them to one set over
//! generated sessions, so a later refactor that derives all three from one
//! function cannot move any of them unseen.
//!
//! Sessions are built from ordinary public operations over a component
//! whose definition holds a member group and a nested component: free
//! sketches drawn in the edit, sketches an outside group or an outside
//! Object holds, sketches released from a group, copies and moves of
//! drawing, face drawing a boolean carries onto its result, undo and redo,
//! and edits opened and closed to two component levels (with the member
//! group's edit stacked between). After every step, whenever the innermost
//! frame is a component, the three sets are compared.
//!
//! Only the innermost frame is observable through the public surface; an
//! outer frame is compared at the steps where it is the innermost again.

use kernel::{
    BooleanOp, ComponentId, Document, DocumentError, GroupId, InstanceId, NodeId, ObjectId, Plane,
    Point3, SketchId, Transform, Vec3,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

fn plane_z(z: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .expect("plane")
}

fn up() -> Transform {
    Transform::translation(Vec3::new(0.0, 0.0, 3.0))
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

fn cube(doc: &mut Document, x0: f64) -> ObjectId {
    let s = doc.add_sketch(plane_z(0.0));
    let p = |x, y| Point3::new(x, y, 0.0);
    polyline(
        doc,
        s,
        &[p(x0, 0.0), p(x0 + 1.0, 0.0), p(x0 + 1.0, 1.0), p(x0, 1.0)],
        true,
    );
    let r = doc.extrudable_regions(s).expect("live")[0];
    doc.extrude_region(s, r, 1.0).expect("extrude").0
}

/// A generated step. Sketch picks are indexes into the live sketches.
#[derive(Debug, Clone)]
enum Op {
    /// A new free sketch with one line in it.
    DrawFree(u8),
    /// A new sketch with one line, owned by the outside Object.
    DrawOnOutsideObject(u8),
    /// Two lines on the top of the first session object, as a draft.
    DrawOnTop,
    /// A sketch joins the outside group.
    HoldOutside(u8),
    /// A sketch joins the member group.
    HoldMember(u8),
    /// A sketch is released from any group (`set_sketch_group(None)`).
    Release(u8),
    Copy(u8),
    Move(u8),
    Delete(u8),
    /// The first two session objects are unioned (carrying face drawing).
    Union,
    /// Enter the nth instance or group among the edit's direct members, or
    /// open the outer component when no edit is open.
    Open(u8),
    Close,
    Undo,
    Redo,
}

fn arb_op() -> impl Strategy<Value = Op> {
    arb_op_with(false)
}

/// `outside_holds` adds `HoldOutside` (undo S-F-P7a, see the test below).
fn arb_op_with(outside_holds: bool) -> BoxedStrategy<Op> {
    let hold = if outside_holds {
        any::<u8>().prop_map(Op::HoldOutside).boxed()
    } else {
        any::<u8>().prop_map(Op::HoldMember).boxed()
    };
    prop_oneof![
        3 => any::<u8>().prop_map(Op::DrawFree),
        2 => any::<u8>().prop_map(Op::DrawOnOutsideObject),
        3 => Just(Op::DrawOnTop),
        2 => hold,
        2 => any::<u8>().prop_map(Op::HoldMember),
        3 => any::<u8>().prop_map(Op::Release),
        2 => any::<u8>().prop_map(Op::Copy),
        2 => any::<u8>().prop_map(Op::Move),
        1 => any::<u8>().prop_map(Op::Delete),
        2 => Just(Op::Union),
        4 => any::<u8>().prop_map(Op::Open),
        3 => Just(Op::Close),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
    .boxed()
}

struct World {
    doc: Document,
    outer_instance: InstanceId,
    outside_object: ObjectId,
    outside_group: GroupId,
    member_group: GroupId,
}

fn world() -> World {
    let mut doc = Document::new();
    let a = cube(&mut doc, 0.0);
    let b = cube(&mut doc, 3.0);
    let c = cube(&mut doc, 6.0);
    let o = cube(&mut doc, 10.0);
    let (og, _) = doc
        .group_nodes(&[NodeId::Object(o)])
        .expect("outside group");
    let (mg, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("member group");
    // Drawing the member group already holds, baked into the definition.
    let s = doc.add_sketch(plane_z(0.0));
    polyline(
        &mut doc,
        s,
        &[Point3::new(0.2, 0.2, 0.0), Point3::new(0.8, 0.4, 0.0)],
        false,
    );
    doc.set_sketch_group(s, Some(mg)).expect("held");
    let (_inner, inner_i, _) = doc.make_component(&[NodeId::Object(c)]).expect("inner");
    let (_outer, outer_i, _) = doc
        .make_component(&[NodeId::Group(mg), NodeId::Instance(inner_i)])
        .expect("outer");
    World {
        doc,
        outer_instance: outer_i,
        outside_object: o,
        outside_group: og,
        member_group: mg,
    }
}

fn pick<T: Copy>(v: &[T], n: u8) -> Option<T> {
    if v.is_empty() {
        None
    } else {
        Some(v[n as usize % v.len()])
    }
}

fn apply(w: &mut World, op: &Op) {
    let sketches = w.doc.sketch_ids();
    let doc = &mut w.doc;
    match op {
        Op::DrawFree(k) | Op::DrawOnOutsideObject(k) => {
            let x = f64::from(*k % 16) * 0.5;
            let s = doc.add_sketch(plane_z(0.0));
            polyline(
                doc,
                s,
                &[Point3::new(x, 5.0, 0.0), Point3::new(x + 1.0, 6.0, 0.0)],
                false,
            );
            if matches!(op, Op::DrawOnOutsideObject(_)) {
                let _ = doc.set_sketch_object_owner(s, Some(w.outside_object));
            }
        }
        Op::DrawOnTop => {
            let top = plane_z(1.0);
            let parts = doc.draft_participants(top, None);
            let _ = doc.draft(top, None, &parts, "Line", |wr| {
                wr.add_segment(Point3::new(0.1, 0.2, 1.0), Point3::new(0.3, 0.6, 1.0))?;
                wr.add_segment(Point3::new(0.15, 0.8, 1.0), Point3::new(0.35, 0.9, 1.0))
                    .map(|_| ())
            });
        }
        Op::HoldOutside(k) => {
            if let Some(s) = pick(&sketches, *k) {
                let _ = doc.set_sketch_group(s, Some(w.outside_group));
            }
        }
        Op::HoldMember(k) => {
            if let Some(s) = pick(&sketches, *k) {
                let _ = doc.set_sketch_group(s, Some(w.member_group));
            }
        }
        Op::Release(k) => {
            if let Some(s) = pick(&sketches, *k) {
                let _ = doc.set_sketch_group(s, None);
            }
        }
        Op::Copy(k) => {
            if let Some(s) = pick(&sketches, *k)
                && let Some(sk) = doc.sketch(s)
            {
                let islands: Vec<_> = sk.islands().keys().collect();
                let _ = doc.copy_sketch_islands(s, &islands, &up());
            }
        }
        Op::Move(k) => {
            if let Some(s) = pick(&sketches, *k) {
                let _ = doc.transform_sketch(s, &up());
            }
        }
        Op::Delete(k) => {
            if let Some(s) = pick(&sketches, *k) {
                let _ = doc.delete_sketch(s);
            }
        }
        Op::Union => {
            if let Some(m) = doc.explode_session_objects()
                && m.len() >= 2
            {
                let _ = doc.boolean(BooleanOp::Union, m[0], m[1]);
            }
        }
        Op::Open(k) => match doc.session_direct_members() {
            None => {
                let _ = doc.open_explode_session(w.outer_instance);
            }
            Some(members) => {
                let nodes: Vec<NodeId> = members
                    .into_iter()
                    .filter(|n| matches!(n, NodeId::Instance(_) | NodeId::Group(_)))
                    .collect();
                match pick(&nodes, *k) {
                    Some(NodeId::Instance(i)) => {
                        let _ = doc.open_explode_session(i);
                    }
                    Some(NodeId::Group(g)) => {
                        let _ = doc.open_group_session(g);
                    }
                    _ => {}
                }
            }
        },
        Op::Close => {
            let _ = doc.close_innermost_session();
        }
        Op::Undo => {
            let _ = doc.undo();
        }
        Op::Redo => {
            let _ = doc.redo();
        }
    }
}

/// The three views, when the innermost frame is a component.
fn check(doc: &Document, trace: &str) -> Result<(), TestCaseError> {
    let Some(def) = doc.explode_session_component() else {
        return Ok(());
    };
    let list: BTreeSet<SketchId> = doc.session_frame_sketches().into_iter().collect();
    let scope: BTreeSet<SketchId> = doc
        .explode_session_sketches()
        .expect("a component frame is innermost")
        .into_iter()
        .collect();
    prop_assert_eq!(
        &list,
        &scope,
        "list vs scope differ\nlist-only: {:?}\nscope-only: {:?}\n{}",
        list.difference(&scope).collect::<Vec<_>>(),
        scope.difference(&list).collect::<Vec<_>>(),
        trace
    );
    // The close's fold-in, on a copy: the definition's drawing afterwards
    // is exactly the frame's drawing.
    let mut closed = doc.clone();
    if closed.close_explode_session().is_ok() {
        let folded: BTreeSet<SketchId> = closed
            .def_member_sketches(def)
            .unwrap_or_default()
            .into_iter()
            .filter(|&s| closed.sketch(s).is_some())
            .collect();
        prop_assert_eq!(
            &list,
            &folded,
            "list vs fold differ\nlist-only: {:?}\nfold-only: {:?}\n{}",
            list.difference(&folded).collect::<Vec<_>>(),
            folded.difference(&list).collect::<Vec<_>>(),
            trace
        );
    }
    // The renderer's entry point agrees with the innermost list.
    let rendered: BTreeSet<SketchId> = doc
        .def_rendered_sketches(def)
        .map(|(v, _)| v.into_iter().collect())
        .unwrap_or_default();
    prop_assert_eq!(&list, &rendered, "list vs def_rendered_sketches\n{}", trace);
    let _: Option<ComponentId> = Some(def);
    Ok(())
}

fn run(ops: &[Op]) -> Result<(), TestCaseError> {
    let mut w = world();
    for (i, op) in ops.iter().enumerate() {
        apply(&mut w, op);
        check(&w.doc, &format!("after op {i}: {:?}\nops: {ops:?}", op))?;
    }
    Ok(())
}

proptest! {
    /// The frame's list, scope and fold-in are one set at every step.
    #[test]
    fn the_frames_list_scope_and_fold_are_one_set(
        ops in proptest::collection::vec(arb_op(), 1..30),
    ) {
        run(&ops)?;
    }

    /// The same with sketches handed to the outside group in an edit.
    ///
    /// Guards undo S-F-P7a: with an inner component edit open over the
    /// outer one, `set_sketch_group(s, Some(outside))` on the outer
    /// definition's baked drawing used to succeed (a single-level edit
    /// refuses it); the outer list and scope then left `s` outside while
    /// the outer close folded it in, and the file did not reopen. Shrunk
    /// case: [Open(0), Open(47), HoldOutside(0), Close].
    #[test]
    fn the_frames_list_scope_and_fold_are_one_set_with_outside_holds(
        ops in proptest::collection::vec(arb_op_with(true), 1..30),
    ) {
        run(&ops)?;
    }
}

/// Guard against a vacuous property: a scripted session reaches the
/// comparison with drawing in the frame, and the three views agree on it.
#[test]
fn a_scripted_edit_reaches_the_comparison_with_drawing_in_it() {
    let mut w = world();
    let ops = [
        Op::Open(0),
        Op::DrawFree(1),
        Op::DrawOnTop,
        Op::DrawOnOutsideObject(2),
        Op::HoldOutside(0),
        Op::Release(0),
        Op::Copy(0),
        Op::Union,
        Op::Open(0),
        Op::Close,
    ];
    let mut max_list = 0;
    for op in &ops {
        apply(&mut w, op);
        check(&w.doc, &format!("{op:?}")).expect("views agree");
        if w.doc.explode_session_component().is_some() {
            max_list = max_list.max(w.doc.session_frame_sketches().len());
        }
    }
    assert!(
        max_list >= 4,
        "the frame held only {max_list} sketches; the property would be vacuous"
    );
}

/// undo S-F-P7a, shrunk: with the nested component's edit open over the
/// outer one, the outer definition's held drawing cannot join the outside
/// group (as in a single-level edit), the outer frame keeps it, and the
/// file after both closes reopens.
#[test]
fn an_outer_edits_drawing_cannot_join_an_outside_group_under_a_nested_edit() {
    let mut w = world();
    apply(&mut w, &Op::Open(0));
    let held = w.doc.session_frame_sketches();
    assert_eq!(held.len(), 1, "the outer edit holds its baked drawing");
    let s = held[0];
    apply(&mut w, &Op::Open(47));
    assert!(
        w.doc.explode_session_component().is_some(),
        "the nested component's edit is open"
    );
    assert_eq!(
        w.doc.set_sketch_group(s, Some(w.outside_group)).map(|_| ()),
        Err(DocumentError::SketchOwnerMismatch)
    );
    // Its own member group still takes it back.
    assert!(w.doc.set_sketch_group(s, Some(w.member_group)).is_ok());
    apply(&mut w, &Op::Close);
    check(&w.doc, "after the inner close").expect("views agree");
    assert!(w.doc.session_frame_sketches().contains(&s));
    w.doc.close_explode_session().expect("outer close");
    Document::load(&w.doc.save()).expect("the closed document reopens");
}

/// A free world sketch drawn on the first cube's base plane.
fn world_sketch(w: &mut World) -> SketchId {
    let s = w.doc.add_sketch(plane_z(0.0));
    polyline(
        &mut w.doc,
        s,
        &[Point3::new(0.3, 0.6, 0.0), Point3::new(0.7, 0.9, 0.0)],
        false,
    );
    s
}

/// undo U-1 (group): with [outer, inner] component edits open, a world
/// sketch cannot join the outer definition's member group, and the file
/// after both closes reopens with the sketch still in the world.
#[test]
fn a_world_sketch_cannot_join_an_outer_members_group_under_a_nested_edit() {
    let mut w = world();
    let world_s = world_sketch(&mut w);
    apply(&mut w, &Op::Open(0));
    apply(&mut w, &Op::Open(47));
    assert!(w.doc.explode_session_component().is_some());
    assert_eq!(
        w.doc
            .set_sketch_group(world_s, Some(w.member_group))
            .map(|_| ()),
        Err(DocumentError::SketchOwnerMismatch)
    );
    apply(&mut w, &Op::Close);
    w.doc.close_explode_session().expect("outer close");
    Document::load(&w.doc.save()).expect("the closed document reopens");
}

/// undo U-1 (object): the same stack, a world sketch lying on a face of
/// an outer definition's member Object cannot take it as its owner.
#[test]
fn a_world_sketch_cannot_join_an_outer_members_object_under_a_nested_edit() {
    let mut w = world();
    let world_s = world_sketch(&mut w);
    apply(&mut w, &Op::Open(0));
    let members = w.doc.explode_session_objects().expect("outer edit open");
    assert!(!members.is_empty());
    apply(&mut w, &Op::Open(47));
    assert!(w.doc.explode_session_component().is_some());
    let mut tried = 0;
    for m in members {
        if w.doc.object(m).is_none() {
            continue;
        }
        tried += 1;
        assert_eq!(
            w.doc.set_sketch_object_owner(world_s, Some(m)).map(|_| ()),
            Err(DocumentError::SketchOwnerMismatch)
        );
    }
    assert!(tried > 0);
    apply(&mut w, &Op::Close);
    w.doc.close_explode_session().expect("outer close");
    Document::load(&w.doc.save()).expect("the closed document reopens");
}
