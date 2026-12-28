//! Oracle specs for the width bound's gates: what a gate predicts equals
//! what the operation then does to [`Document::expanded_total`].
//!
//! A gate's prediction is read at the bound. The subject is built, a
//! filler of unrelated placements is added, and the operation is tried:
//! with the filler that makes the true total after the operation exactly
//! [`MAX`] it must succeed, and with one placement more it must be refused.
//! On a mismatch the failure names the total the gate predicted, found by
//! searching for the largest filler it accepts.

use std::num::NonZeroU32;

use kernel::{ComponentId, Document, DocumentError, InstanceId, LinkPolicy, NodeId};

use crate::common::sketch_ladder::{
    Ladder, Leaf, MAX, at, drawing, solid, solid_with_drawing, unit, unit_component,
};

type Op = Box<dyn Fn(&mut Document) -> Result<(), DocumentError>>;

/// A subject document and the operation to measure on it.
type Case = Box<dyn Fn() -> (Document, Op)>;

/// Runs the case beside `filler` unrelated placements.
fn run(case: &Case, filler: usize) -> (Document, Result<(), DocumentError>) {
    let (mut doc, op) = case();
    if filler > 0 {
        Ladder::totaling(&mut doc, Leaf::Solid, filler);
    }
    let got = op(&mut doc);
    if let Err(e) = &got {
        assert_eq!(*e, DocumentError::ComponentExpansionExceeded);
    }
    (doc, got)
}

/// What is left to do after the operation before its growth shows in the
/// total: close every open session.
fn close_all(doc: &mut Document) {
    while !doc.session_stack().is_empty() {
        doc.close_innermost_session()
            .expect("the close after the measured operation");
    }
}

/// `Ok` when the gate predicts exactly; otherwise what it predicted and
/// what happened, both as the total without the filler.
fn measure(case: &Case) -> Result<(), String> {
    let (before, actual) = {
        let (mut doc, op) = case();
        let before = doc.expanded_total();
        op(&mut doc).expect("far from the bound");
        close_all(&mut doc);
        (before, doc.expanded_total())
    };
    assert!(
        actual >= before,
        "the operations measured here never shrink"
    );
    let (mut full, at_bound) = run(case, MAX - actual);
    let fits = at_bound.is_ok();
    if fits {
        close_all(&mut full);
        assert_eq!(full.expanded_total(), MAX, "the filler adds up");
    }
    // One filler placement more only exists while the setup has room.
    let over_refused = MAX - actual + 1 > MAX - before || run(case, MAX - actual + 1).1.is_err();
    if fits && over_refused {
        return Ok(());
    }
    // The largest filler the gate accepts.
    let (mut lo, mut hi) = (0, MAX - before);
    if run(case, hi).1.is_ok() {
        return Err(format!(
            "predicted at most {before}, actual {actual} (before {before})"
        ));
    }
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if run(case, mid).1.is_ok() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Err(format!(
        "predicted {}, actual {actual} (before {before})",
        MAX - lo
    ))
}

fn assert_exact(cases: Vec<(String, Case)>) {
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(name, case)| measure(case).err().map(|e| format!("{name}: {e}")))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

// ───────────────────────────────── subjects ─────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Solid,
    Drawing,
    Both,
}

const KINDS: [Kind; 3] = [Kind::Solid, Kind::Drawing, Kind::Both];

/// A loose node of one leaf kind: a box, a group holding a placement of a
/// drawing-only definition, or a box that owns a drawing.
fn node(doc: &mut Document, kind: Kind, y: f64) -> NodeId {
    match kind {
        Kind::Solid => NodeId::Object(solid(doc, 0.0, y)),
        Kind::Both => NodeId::Object(solid_with_drawing(doc, 0.0, y).0),
        Kind::Drawing => {
            let (_, inst) = unit_component(doc, Leaf::Drawing);
            let (g, _) = doc.group_nodes(&[NodeId::Instance(inst)]).expect("group");
            NodeId::Group(g)
        }
    }
}

/// A definition holding the leaves of `kind` directly, and its one world
/// placement.
fn definition(doc: &mut Document, kind: Kind) -> (ComponentId, InstanceId) {
    match kind {
        Kind::Solid => unit_component(doc, Leaf::Solid),
        Kind::Drawing => unit_component(doc, Leaf::Drawing),
        Kind::Both => {
            let (o, _) = solid_with_drawing(doc, 0.0, 0.0);
            let (def, inst, _) = doc.make_component(&[NodeId::Object(o)]).expect("component");
            (def, inst)
        }
    }
}

/// Two more placements of `def`, nested in an outer definition placed
/// `outer` times. Returns the outer definition's first world placement.
fn nest(doc: &mut Document, def: ComponentId, outer: usize) -> InstanceId {
    let (a, _) = doc.place_instance(def, at(0.0, 20.0)).expect("place");
    let (b, _) = doc.place_instance(def, at(5.0, 20.0)).expect("place");
    let (outer_def, inst, _) = doc
        .make_component(&[NodeId::Instance(a), NodeId::Instance(b)])
        .expect("nest");
    for k in 1..outer {
        doc.place_instance(outer_def, at(0.0, 30.0 + 5.0 * k as f64))
            .expect("place");
    }
    inst
}

// ──────────────────────────────── the close gate ────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Levels {
    /// The edited definition is placed in the world only.
    One,
    /// It is also nested in another definition, and edited through a world
    /// placement.
    TwoThroughWorld,
    /// It is only nested, and edited by opening the outer definition and
    /// then the member.
    TwoByDrilling,
}

/// Open a definition placed `placements` times, add one leaf of each part
/// of `kind` when `add`, and close.
fn close_case(kind: Kind, levels: Levels, placements: usize, add: bool) -> Case {
    Box::new(move || {
        let mut doc = Document::new();
        let (def, inst) = definition(&mut doc, kind);
        let mut open = vec![inst];
        if levels == Levels::TwoByDrilling {
            let (second, _) = doc.place_instance(def, at(5.0, 0.0)).expect("place");
            let (outer, outer_inst, _) = doc
                .make_component(&[NodeId::Instance(inst), NodeId::Instance(second)])
                .expect("nest");
            for k in 1..placements {
                doc.place_instance(outer, at(0.0, 10.0 * k as f64))
                    .expect("place");
            }
            open = vec![outer_inst, inst];
        } else {
            for k in 1..placements {
                doc.place_instance(def, at(0.0, 5.0 * k as f64))
                    .expect("place");
            }
            if levels == Levels::TwoThroughWorld {
                nest(&mut doc, def, 2);
            }
        }
        let op: Op = Box::new(move |doc: &mut Document| {
            for &i in &open {
                doc.open_explode_session(i).expect("open");
            }
            if add {
                if kind != Kind::Drawing {
                    unit(doc, Leaf::Solid, 12.0, 0.0);
                }
                if kind != Kind::Solid {
                    drawing(doc, 16.0, 0.0);
                }
            }
            for _ in 0..open.len() {
                doc.close_explode_session()?;
            }
            Ok(())
        });
        (doc, op)
    })
}

fn close_cases(levels: Levels, placements: usize) -> Vec<(String, Case)> {
    let mut out = Vec::new();
    for kind in KINDS {
        for add in [false, true] {
            out.push((
                format!("{kind:?} {levels:?} x{placements} add={add}"),
                close_case(kind, levels, placements, add),
            ));
        }
    }
    out
}

// ───────────────────────────────── the wrap gate ────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrap {
    /// `wrap_linked`: the node becomes a placement.
    InPlace,
    /// A linked copy: the wrap and one more placement.
    LinkedCopy,
}

fn wrap_op(wrap: Wrap, node: NodeId) -> Op {
    Box::new(move |doc: &mut Document| match wrap {
        Wrap::InPlace => doc.wrap_linked(node).map(|_| ()),
        Wrap::LinkedCopy => doc
            .duplicate_nodes_array(
                &[node],
                &at(0.0, 100.0),
                NonZeroU32::new(1).unwrap(),
                LinkPolicy::Linked,
            )
            .map(|_| ()),
    })
}

/// Wrap a world node whose leaves are `levels` deep: its own, or a group
/// holding them beside a placement of a definition that places them twice.
fn wrap_case(kind: Kind, levels: usize, wrap: Wrap) -> Case {
    Box::new(move || {
        let mut doc = Document::new();
        let target = if levels == 1 {
            node(&mut doc, kind, 9.0)
        } else {
            let (def, inst) = definition(&mut doc, kind);
            let (second, _) = doc.place_instance(def, at(5.0, 0.0)).expect("place");
            let (_, outer, _) = doc
                .make_component(&[NodeId::Instance(inst), NodeId::Instance(second)])
                .expect("nest");
            let own = node(&mut doc, kind, 9.0);
            let (g, _) = doc
                .group_nodes(&[own, NodeId::Instance(outer)])
                .expect("group");
            NodeId::Group(g)
        };
        (doc, wrap_op(wrap, target))
    })
}

/// Wrap a member of an open definition placed `placements` times, which
/// with `nested` is also nested in another definition. The growth shows
/// once the session closes.
fn session_wrap_case(kind: Kind, placements: usize, nested: bool, wrap: Wrap) -> Case {
    Box::new(move || {
        let mut doc = Document::new();
        let member = node(&mut doc, kind, 0.0);
        let (def, inst, _) = doc.make_component(&[member]).expect("component");
        for k in 1..placements {
            doc.place_instance(def, at(0.0, 5.0 * k as f64))
                .expect("place");
        }
        if nested {
            nest(&mut doc, def, 2);
        }
        let inner = wrap_op(wrap, member);
        let op: Op = Box::new(move |doc: &mut Document| {
            doc.open_explode_session(inst).expect("open");
            inner(doc)
        });
        (doc, op)
    })
}

fn wrap_cases(levels: usize, wrap: Wrap) -> Vec<(String, Case)> {
    KINDS
        .into_iter()
        .map(|kind| {
            (
                format!("{kind:?} {wrap:?} levels={levels}"),
                wrap_case(kind, levels, wrap),
            )
        })
        .collect()
}

#[test]
fn closing_a_definition_placed_in_the_world_is_predicted_exactly() {
    assert_exact(
        [1, 3]
            .into_iter()
            .flat_map(|p| close_cases(Levels::One, p))
            .collect(),
    );
}

#[test]
fn closing_a_definition_also_nested_elsewhere_is_predicted_exactly() {
    let through_world = |p| close_cases(Levels::TwoThroughWorld, p);
    assert_exact([1, 3].into_iter().flat_map(through_world).collect());
}

#[test]
fn closing_a_drilled_definition_in_a_repeated_one_is_predicted_exactly() {
    assert_exact(close_cases(Levels::TwoByDrilling, 3));
}

#[test]
fn closing_a_drilled_definition_in_a_single_one_is_predicted_exactly() {
    assert_exact(close_cases(Levels::TwoByDrilling, 1));
}

#[test]
fn wrapping_a_world_node_is_predicted_exactly() {
    let mut cases = Vec::new();
    for levels in [1, 2] {
        cases.extend(wrap_cases(levels, Wrap::InPlace));
        cases.extend(wrap_cases(levels, Wrap::LinkedCopy));
    }
    assert_exact(cases);
}

/// The session wraps of each kind of leaf, in a definition placed once and
/// three times, at each depth named.
fn session_wraps(kinds: &[Kind], wrap: Wrap, depths: &[bool]) -> Vec<(String, Case)> {
    let mut cases = Vec::new();
    for &kind in kinds {
        for &nested in depths {
            for placements in [1, 3] {
                cases.push((
                    format!("{kind:?} {wrap:?} x{placements} nested={nested}"),
                    session_wrap_case(kind, placements, nested, wrap),
                ));
            }
        }
    }
    cases
}

#[test]
fn wrapping_a_drawing_group_in_an_open_definition_is_predicted_exactly() {
    assert_exact(session_wraps(
        &[Kind::Drawing],
        Wrap::InPlace,
        &[false, true],
    ));
}

#[test]
fn wrapping_a_solid_in_an_open_definition_is_predicted_exactly() {
    let kinds = [Kind::Solid, Kind::Both];
    assert_exact(session_wraps(&kinds, Wrap::InPlace, &[false, true]));
}

#[test]
fn a_linked_copy_in_an_open_definition_is_predicted_exactly() {
    assert_exact(session_wraps(&KINDS, Wrap::LinkedCopy, &[false]));
}

#[test]
fn a_linked_copy_in_an_open_nested_definition_is_predicted_exactly() {
    assert_exact(session_wraps(&KINDS, Wrap::LinkedCopy, &[true]));
}

// ─────────────────────────── drawing in a placement ─────────────────────────

/// A component placed once in the world, and `2^levels` times by a
/// definition nothing in the world places.
fn also_held_by_an_unplaced_definition(levels: usize) -> (Document, InstanceId) {
    let mut doc = Document::new();
    let ladder = Ladder::build(&mut doc, Leaf::Solid, levels);
    doc.delete_node(NodeId::Instance(ladder.top))
        .expect("delete the outer placement");
    let (placed, _) = doc
        .place_instance(ladder.defs[0], at(0.0, 0.0))
        .expect("place");
    assert_eq!(doc.expanded_total(), 1);
    (doc, placed)
}

fn draw_in(doc: &mut Document, placed: InstanceId) -> Result<(), DocumentError> {
    let (s, _) =
        doc.begin_sketch_on_plane_in_instance(placed, crate::common::sketch_ladder::plane_at(0.0))?;
    let sk = doc.sketch_mut(s).expect("live");
    sk.add_segment(
        kernel::Point3::new(3.0, 0.0, 0.0),
        kernel::Point3::new(4.0, 0.0, 0.0),
    )
    .expect("segment");
    Ok(())
}

/// The file loader bounds every definition, placed or not, so drawing in a
/// placement is measured against the unplaced ones that hold it too.
#[test]
fn drawing_in_a_placement_counts_the_unplaced_definitions_that_hold_it() {
    // 2^18 leaves become 2^19: the drawing fits and the file reopens.
    let (mut doc, placed) = also_held_by_an_unplaced_definition(18);
    draw_in(&mut doc, placed).expect("the drawing fits");
    Document::load(&doc.save()).expect("the saved document reopens");

    // 2^19 leaves become 2^20, past the bound.
    let (mut doc, placed) = also_held_by_an_unplaced_definition(19);
    assert_eq!(
        draw_in(&mut doc, placed),
        Err(DocumentError::ComponentExpansionExceeded)
    );
    Document::load(&doc.save()).expect("the saved document reopens");
}

/// The refused drawing changes nothing, and what is left still reopens.
#[test]
fn a_refused_drawing_in_a_placement_leaves_the_document_unchanged() {
    let (mut doc, placed) = also_held_by_an_unplaced_definition(19);
    let before = doc.save();
    assert_eq!(
        draw_in(&mut doc, placed),
        Err(DocumentError::ComponentExpansionExceeded)
    );
    assert_eq!(doc.expanded_total(), 1);
    assert!(doc.sketch_ids().is_empty());
    let after = doc.save();
    assert_eq!(after, before);
    let reopened = Document::load(&after).expect("the saved document reopens");
    assert_eq!(reopened.expanded_total(), 1);
}

/// The same drawing made through a draft, as the app's drawing tools make
/// it: what the document accepts and saves must reopen.
#[test]
#[ignore = "open defect: a draft does not count the unplaced definitions that hold the component, so the saved file fails to load as TooManyPlacements"]
fn a_draft_in_a_placement_held_by_an_unplaced_definition_reopens() {
    let (mut doc, placed) = also_held_by_an_unplaced_definition(19);
    let def = doc.instance_def(placed).expect("live");
    doc.begin_draft(
        crate::common::sketch_ladder::plane_at(0.0),
        Some(def),
        &[],
        "Line",
    )
    .expect("the draft opens");
    doc.draft_sketch_mut()
        .expect("open draft")
        .add_segment(
            kernel::Point3::new(3.0, 0.0, 0.0),
            kernel::Point3::new(4.0, 0.0, 0.0),
        )
        .expect("segment");
    doc.end_draft().expect("the drawing is made");
    let loaded = Document::load(&doc.save());
    assert!(loaded.is_ok(), "the saved document: {:?}", loaded.err());
}

/// An unplaced definition already past the bound does not stop drawing in a
/// component it does not hold.
#[test]
fn drawing_in_a_placement_ignores_definitions_that_do_not_hold_it() {
    let (mut doc, _) = also_held_by_an_unplaced_definition(19);
    let (_, other) = unit_component(&mut doc, Leaf::Solid);
    draw_in(&mut doc, other).expect("an unrelated component");
}

// ───────────────────────────── the ways a drawing dies ──────────────────────

/// A definition of one plain box beside what `other` puts in the world, and
/// its one world placement.
fn beside_a_plain_box(
    doc: &mut Document,
    other: impl FnOnce(&mut Document) -> NodeId,
) -> (ComponentId, InstanceId) {
    let plain = NodeId::Object(solid(doc, 3.0, 0.0));
    let other = other(doc);
    let (def, inst, _) = doc.make_component(&[other, plain]).expect("component");
    (def, inst)
}

fn counts(doc: &Document, def: ComponentId) -> (usize, usize) {
    (doc.def_placement_count(def), doc.expanded_total())
}

/// A drawing owned by an Object that is deleted is no longer a placement.
#[test]
fn a_drawing_dies_with_the_object_that_owns_it() {
    let mut doc = Document::new();
    let (mut owner, mut drawn) = (None, None);
    let (def, inst) = beside_a_plain_box(&mut doc, |d| {
        let (o, s) = solid_with_drawing(d, 0.0, 0.0);
        (owner, drawn) = (Some(o), Some(s));
        NodeId::Object(o)
    });
    let (owner, drawn) = (owner.unwrap(), drawn.unwrap());
    assert_eq!(counts(&doc, def), (3, 3));

    doc.open_explode_session(inst).expect("open");
    doc.delete_node(NodeId::Object(owner)).expect("delete");
    assert!(doc.sketch(drawn).is_none());
    assert_eq!(doc.def_placement_count(def), 1, "while open");
    doc.close_explode_session().expect("close");
    assert_eq!(counts(&doc, def), (1, 1));

    doc.undo().expect("undo the close");
    doc.undo().expect("undo the delete");
    doc.undo().expect("undo the open");
    assert_eq!(counts(&doc, def), (3, 3));
}

/// A drawing held by a group that is deleted is no longer a placement.
#[test]
fn a_drawing_dies_with_the_group_that_holds_it() {
    let mut doc = Document::new();
    let (mut group, mut drawn) = (None, None);
    let (def, inst) = beside_a_plain_box(&mut doc, |d| {
        let o = solid(d, 0.0, 0.0);
        let (g, _) = d.group_nodes(&[NodeId::Object(o)]).expect("group");
        let s = drawing(d, 6.0, 0.0);
        d.set_sketch_group(s, Some(g)).expect("hold");
        (group, drawn) = (Some(g), Some(s));
        NodeId::Group(g)
    });
    let (group, drawn) = (group.unwrap(), drawn.unwrap());
    assert_eq!(counts(&doc, def), (3, 3));

    doc.open_explode_session(inst).expect("open");
    doc.delete_node(NodeId::Group(group)).expect("delete");
    assert!(doc.sketch(drawn).is_none());
    assert_eq!(doc.def_placement_count(def), 1, "while open");
    doc.close_explode_session().expect("close");
    assert_eq!(counts(&doc, def), (1, 1));

    doc.undo().expect("undo the close");
    doc.undo().expect("undo the delete");
    doc.undo().expect("undo the open");
    assert_eq!(counts(&doc, def), (3, 3));
}

/// A drawing in a deleted component is no longer a placement.
#[test]
fn a_drawing_dies_with_its_component() {
    let mut doc = Document::new();
    let (def, inst) = unit_component(&mut doc, Leaf::Drawing);
    let drawn = doc.def_member_sketches(def).expect("live")[0];
    doc.delete_node(NodeId::Instance(inst)).expect("delete");
    doc.delete_definition(def).expect("delete the component");
    assert!(doc.sketch(drawn).is_none());
    assert_eq!(counts(&doc, def), (0, 0));
    assert!(doc.expanded_def_sketch_placements(def).is_empty());

    doc.undo().expect("undo");
    assert_eq!(doc.def_placement_count(def), 1);
}

// ─────────────────────────────── past the bound ─────────────────────────────

/// A document filled to the bound and then pushed one past it by slicing a
/// part, which is not gated. `bystander` is a placement of a definition
/// holding a box and its drawing.
fn past_the_bound() -> (Document, InstanceId) {
    let mut doc = Document::new();
    let (host_def, host) = unit_component(&mut doc, Leaf::Solid);
    let (_, bystander) = definition(&mut doc, Kind::Both);
    Ladder::totaling(&mut doc, Leaf::Solid, MAX - 3);
    assert_eq!(doc.expanded_total(), MAX);
    let part = doc.def_members(host_def).expect("live")[0];
    let cut = kernel::Plane::from_polygon(&[
        kernel::Point3::new(0.5, 0.0, 0.0),
        kernel::Point3::new(0.5, 1.0, 0.0),
        kernel::Point3::new(0.5, 0.0, 1.0),
    ])
    .expect("a plane");
    doc.slice_through_placement(&[host], part, &cut)
        .expect("slice a part");
    assert!(doc.expanded_total() > MAX);
    (doc, bystander)
}

#[test]
fn undo_and_redo_past_the_bound_are_never_refused() {
    let (mut doc, bystander) = past_the_bound();
    // Redo of the edit that crossed the bound.
    doc.undo().expect("undo the slice");
    assert_eq!(doc.expanded_total(), MAX);
    doc.redo().expect("redo the slice");
    assert!(doc.expanded_total() > MAX);

    // Undo and redo of an edit made while past it.
    doc.delete_node(NodeId::Instance(bystander))
        .expect("delete");
    doc.undo().expect("undo the delete, back past the bound");
    assert!(doc.expanded_total() > MAX);
    doc.redo().expect("redo the delete");
    doc.undo().expect("and back again");
    assert!(doc.expanded_total() > MAX);
}

/// Explode leaves loose copies of the definition's leaves in the world, and
/// is not refused with the document already past the bound.
#[test]
fn exploding_past_the_bound_is_not_refused() {
    let (mut doc, bystander) = past_the_bound();
    let loose = doc.visible_object_ids().len();
    let drawn = doc.sketch_ids().len();
    doc.explode_instance(bystander).expect("explode");
    assert_eq!(doc.visible_object_ids().len(), loose + 1);
    assert_eq!(doc.sketch_ids().len(), drawn + 1);
    doc.undo().expect("undo the explode");
    assert!(doc.expanded_total() > MAX);
    doc.redo().expect("redo the explode");
}
