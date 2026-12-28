//! Structure-and-session fuzz harness (DEVELOPMENT.md rule 3): random
//! sequences of the tree-shaping ops — make component, group, ungroup,
//! reparent, explode, place, make unique (one instance, and by occurrence
//! path), duplicate, delete, delete definition, transform and copy
//! definition members in place, linked copies (wrap, copy linked, delete a
//! linked placement, unlink one), and booleans over two nodes (the seed
//! boxes stand apart, so a Union lands in a new group of pieces, a node the
//! closes must fold) — interleaved with component and group EDITING SESSIONS
//! (opened, stacked, closed innermost-first) and undo/redo, over a document
//! of plain boxes.
//!
//! `document_fuzz.rs` covers geometry-heavy ops but never opens an editing
//! session, so a session that closed into an inconsistent tree went
//! unnoticed there. This harness exists for that gap; every defect it found
//! (a group close re-homing a node a component had taken, an emptied
//! definition tombstoned under a live nested placement, a placement gate
//! that ignored a group frame) saved a file the loader then refused.
//!
//! Invariants, after every op (applied or refused typed):
//! - the always-on validator (torture mode) and the debug tree assertions
//!   do not fire;
//! - `load(save_for_persistence())` succeeds — the autosave path, which
//!   serializes as if every open session were closed;
//! - with no session open, `load(save())` succeeds too;
//! - a make-unique-by-path fork keeps the occurrence walk's instance row
//!   count, and undo then redo of it reproduces the state hash both ways
//!   (a refused one leaves the document unchanged);
//! - a wrap renders exactly what it rendered before, a linked copy adds one
//!   world placement per copy (and one for the wrap, whose new set takes in
//!   any world placements inside the wrapped group), and undo then redo of
//!   either reproduces the state hash both ways;
//! - deleting a linked set's last live placement takes the set with it.
//!
//! Drawing joins in too (wireframe faces §11): lines in 3D between lattice
//! points (the boxes' corners and points above them), each drafted on a
//! plane through it as Line re-homes a slanted segment, Detached or not,
//! and moves and copies of free sketches — the edits that run the close
//! pass — at the top level and inside open editing sessions alike (a loose
//! line on an outside object's face drawn while a component is open once
//! left the autosave unable to reopen, KB-44). Drafts take their
//! participants from `Document::draft_participants`, which an open session
//! narrows to its own objects (v1.5 decisions D1); `OutsideParticipant`
//! names an object outside the session and expects the typed refusal with
//! the document untouched. For each,
//! one undo restores the document exactly and one redo returns the edit's
//! state. Whole axis-aligned rectangles between lattice points, and Make
//! Solid on a free sketch's faces, drive the cell search (§5): closed faces
//! become solids or grow the boxes, in the same step.
//!
//! Construction guides and annotations join in as well: guide points and
//! lines through lattice points, leader texts anchored to a live node (or to
//! nothing), and a mixed Delete that takes nodes, guides, and annotations in
//! one call. A mixed Delete is one undo step that undo then redo reproduce
//! exactly; salted with a stale guide handle it refuses with the document
//! and its history untouched. A mixed transform (a move, a rotation, a
//! scale or a reflection) and a mixed copy array (independent or linked)
//! carry the listed guides with the listed nodes, each as one undo step
//! that undo then redo reproduce exactly, and each refused whole, with
//! nothing changed, when salted with a stale guide handle.
//!
//! Locks join in too (OW-1): Lock and Unlock any live node (definition
//! members included), Unlock All, linked copies and joins over locked
//! operands, and face drafts on frozen Objects (opened detached). Besides the kernel's own commit audit (debug builds), the
//! harness holds an oracle of its own: a node frozen before a forward step
//! is still there after it, still frozen unless the step unlocked, and
//! keeps its geometry where it stands, its name and its tags
//! (`lock_oracle`), except across undo and redo, which jump between recorded
//! states. Opening and closing a component session re-owns its members
//! (world-baked for the session), so those steps are held to the weaker
//! `SessionBoundary` kind: frozen nodes stay live, keep name and tags and
//! stay frozen (a lock may move onto its own linked set), and their exact
//! state is held by the undo round trip below.
//!
//! History is held to an exact-state oracle across session boundaries too
//! (DEVELOPMENT.md rule 9):
//! - every op that records undo entries, session open and close and every
//!   op applied inside an open session included, is undone entry by entry
//!   back to the state and open-session stack it started from, then
//!   redone to the state it left (`check_op_round_trip`);
//! - a `Ledger` remembers the state seen at each undo depth on the
//!   current lineage, and every later visit to that depth, by an `Undo` or
//!   `Redo` op or by the walks below, must find the same state with the
//!   same sessions open (undoing a close reopens it; undoing an open
//!   leaves it closed); each undo and redo moves the depths by exactly one
//!   and must not be refused;
//! - at the end of every case, once with sessions still open and once with
//!   them closed, the history is replayed on a copy to its pending redos,
//!   unwound to the start and replayed twice (`full_round_trip`).
//!
//! The comparison is the parsed bytes `save` writes, exactly, with two
//! exceptions (`Ledger::agree`): floats only, within a small epsilon, where
//! a walk crossed a component session close, whose undo the kernel
//! documents as a reconstruction (or holds a session so re-baked); and the
//! `hew.library` provenance attribute on the rows a library stamp wrote,
//! which the kernel writes outside the history on purpose
//! (`Saved::without_library`). Newer-build data on those rows is compared
//! exactly: the stamp is not part of the fingerprint that decides whether
//! `tied` data is written, so it changes nothing there.
//!
//! Probe ops (`Op::Probe`) put newer data a build does not know into the
//! document, and the carry oracle (`common::carry_oracle`,
//! future-proof-files D29) holds the saved bytes to the carry rules after
//! every step, with a masked branch applying the next ops to a masked
//! reload.
//!
//! Failures shrink to a short op list. Run deeper than the default 256
//! cases with `PROPTEST_CASES=20000 cargo test -p kernel --test all
//! session_fuzz::`.

use kernel::{
    Anchor, ComponentId, Document, EntityRef, GuideId, InstanceId, KernelOp, LibraryProvenance,
    LibraryUpdate, LinkPolicy, NodeId, ObjectId, Plane, Point3, Transform, Vec3,
};
use proptest::prelude::*;
use std::num::NonZeroU32;

use crate::common::blend_ops;
use crate::common::{carry_oracle, format_scan};
use crate::lock_oracle;

/// Abstract op; selectors resolve against live ids at apply time, so a
/// shrunk sequence stays meaningful.
#[derive(Debug, Clone)]
enum Op {
    MakeComponent {
        sel: usize,
    },
    MakeComponentPair {
        a: usize,
        b: usize,
    },
    Group {
        a: usize,
        b: usize,
    },
    Ungroup {
        sel: usize,
    },
    Reparent {
        sel: usize,
        parent: usize,
    },
    Explode {
        sel: usize,
    },
    Place {
        comp: usize,
    },
    MakeUnique {
        sel: usize,
    },
    /// Fork one placement by its occurrence path (any depth).
    MakeUniqueByPath {
        sel: usize,
        cascade: bool,
        deep: bool,
    },
    Duplicate {
        sel: usize,
    },
    Delete {
        sel: usize,
    },
    DeleteSelection {
        sel: usize,
    },
    DeleteDefinition {
        comp: usize,
    },
    OpenComponentSession {
        sel: usize,
    },
    OpenGroupSession {
        sel: usize,
    },
    /// Move a member of a definition in the definition's frame
    /// (`transform_def_members`).
    TransformDefMember {
        comp: usize,
        sel: usize,
    },
    /// KB-25: a definition member shrunk to sub-micron size (`shrink`), or
    /// moved a fraction of a micron, so faces under the old 1e-12 m² area
    /// floor (kept now when at least 10 nm wide) go through sessions,
    /// structure ops, undo and the reopen check.
    MicroTransformDefMember {
        comp: usize,
        sel: usize,
        shrink: bool,
    },
    /// Copy a member of a definition into the same definition, twice
    /// (`duplicate_def_members_array`).
    DuplicateDefMembers {
        comp: usize,
        sel: usize,
    },
    /// Delete every object inside the open component session, so the close
    /// empties the definition (the grouped-sibling emptied-close defect).
    DeleteSessionMembers,
    /// Wrap a node as a linked set (`wrap_linked`).
    WrapLinked {
        sel: usize,
    },
    /// Copy a node with `LinkPolicy::Linked`.
    DuplicateLinked {
        sel: usize,
    },
    /// Delete a world placement of a linked set.
    DeleteLinkedPlacement {
        sel: usize,
    },
    /// Unlink a placement of a linked set (make unique by path, cascade).
    UnlinkPlacement {
        sel: usize,
    },
    /// Wrap a copy of a node's content as an unplaced definition
    /// (`insert_as_definition`); `key` picks one of three provenances so
    /// repeats reuse.
    InsertAsDefinition {
        sel: usize,
        key: u8,
    },
    /// Update from Library (OW-2): a definition with a world placement is
    /// saved as an item, linked to it, the item edited (a member's face
    /// pushed), and the definition updated from it: a refusal changes
    /// nothing, an update undoes and redoes exactly.
    UpdateFromItem {
        comp: usize,
        face: usize,
    },
    /// `boolean_nodes` over two live nodes (`kind`: Union, Subtract,
    /// Intersect). The seed boxes stand apart, so a Union of two of them
    /// lands in two pieces, in a group the boolean creates; inside an open
    /// session that group is a creation the close must fold.
    BooleanNodes {
        a: usize,
        b: usize,
        kind: u8,
    },
    CloseSession,
    Undo,
    Redo,
    /// A line between two lattice points, drafted at the top level on a
    /// plane through it (`tilt` picks which), Detached or not (a detached
    /// line closes against a box's edges ending on its shape, §16 R8).
    Line3D {
        a: usize,
        b: usize,
        tilt: u8,
        detached: bool,
    },
    /// A translation of a whole free sketch by a lattice step.
    MoveSketch {
        sel: usize,
        step: u8,
    },
    /// A copy of every island of a free sketch, a lattice step away.
    CopySketch {
        sel: usize,
        step: u8,
    },
    /// An axis-aligned rectangle with opposite corners at two lattice
    /// points, drafted at the top level on its plane (`flip`: facing the
    /// other way).
    Rect3D {
        a: usize,
        b: usize,
        flip: bool,
    },
    /// Make Solid on every face of a free sketch ([`Document::close_cells`]).
    CloseCells {
        sel: usize,
    },
    /// A half-metre box drawn as faces, one draft per face (its bottom
    /// only on the ground): on the ground, or on a box's top (where the
    /// faces close against it and grow it), Detached or not.
    FaceBox {
        at: u8,
        detached: bool,
    },
    /// A line drafted on the face of a box OUTSIDE the open session, naming
    /// that box as a participant: refused `ExplodeSessionScope`, nothing
    /// changed (v1.5 decisions D1). With no session open, or no outside box
    /// with a face on the plane, it does nothing.
    OutsideParticipant {
        sel: usize,
    },
    /// A construction guide through a lattice point: a point, or a line
    /// along a lattice step.
    AddGuide {
        at: usize,
        line: bool,
        dir: u8,
    },
    /// A leader text at a lattice point, anchored to a live node (`sel`
    /// past the nodes: to nothing).
    AddNote {
        sel: usize,
        at: usize,
    },
    /// One `delete_selection` over up to two nodes, a guide, and an
    /// annotation (`mask` picks which), salted with a stale guide handle
    /// when `stale`.
    DeleteMixed {
        a: usize,
        b: usize,
        guide: usize,
        note: usize,
        mask: u8,
        stale: bool,
    },
    /// A face draft on a frozen Object, as the app opens one (OW-1, v1.5
    /// owner's items D1): a rectangle on the `face`-th face of the
    /// `sel`-th live Object that `face_draw_detaches`, drawn as a NEW
    /// detached shape in the Object's own frame. It never changes an
    /// Object; a frozen frame (a member of a frozen shape) refuses
    /// `LockedNode` and changes nothing. A no-op while nothing is frozen.
    FrozenFaceDraft {
        sel: usize,
        face: usize,
    },
    /// Lock (or unlock) any live node, a definition member included.
    Lock {
        sel: usize,
        locked: bool,
    },
    /// Edit ▸ Unlock ▸ All.
    UnlockAll,
    /// "Link identical copies": a separate copy of a world Object, then
    /// joined to the linked set of a placement (refused unless it is one,
    /// and whenever a lock is involved).
    JoinLinked {
        set: usize,
        sel: usize,
    },
    /// One `transform_mixed_selection` over up to two nodes and two guides
    /// (`mask` picks which) through a move, a rotation, a scale or a
    /// reflection (`how`), salted with a stale guide handle when `stale`.
    TransformMixed {
        a: usize,
        b: usize,
        g: usize,
        h: usize,
        mask: u8,
        how: u8,
        stale: bool,
    },
    /// One `duplicate_mixed_array` over up to two nodes and two guides
    /// (`mask` picks which), `count` copies along a lattice step,
    /// independent or linked, salted with a stale guide handle when
    /// `stale`.
    CopyMixed {
        a: usize,
        b: usize,
        g: usize,
        h: usize,
        mask: u8,
        count: u32,
        linked: bool,
        stale: bool,
    },
    /// An uneven chamfer on a sharp edge of the `sel`-th visible Object
    /// (`blend_ops`): its record keeps a side for every edge.
    ChamferUneven {
        sel: usize,
        chamfer: blend_ops::UnevenChamfer,
    },
    /// Resize a blend of the `sel`-th visible Object to an uneven chamfer.
    ResizeUneven {
        sel: usize,
        pick: usize,
        factor: f64,
        ratio: f64,
        flip: bool,
    },
    /// Remove a blend of the `sel`-th visible Object.
    RemoveBlend {
        sel: usize,
        pick: usize,
    },
    /// Newer data a build does not know (the carry oracle, D29): written
    /// into, cleared from, or copied off the document. Replaces the
    /// document, so it runs only with no component session open.
    Probe(carry_oracle::ProbeOp),
}

fn arb_op() -> impl Strategy<Value = Op> {
    let sel = || any::<usize>();
    prop_oneof![
        3 => sel().prop_map(|sel| Op::MakeComponent { sel }),
        1 => (sel(), sel()).prop_map(|(a, b)| Op::MakeComponentPair { a, b }),
        2 => (sel(), sel()).prop_map(|(a, b)| Op::Group { a, b }),
        2 => sel().prop_map(|sel| Op::Ungroup { sel }),
        2 => (sel(), sel()).prop_map(|(sel, parent)| Op::Reparent { sel, parent }),
        1 => sel().prop_map(|sel| Op::Explode { sel }),
        2 => sel().prop_map(|comp| Op::Place { comp }),
        1 => sel().prop_map(|sel| Op::MakeUnique { sel }),
        2 => (sel(), any::<bool>(), any::<bool>())
            .prop_map(|(sel, cascade, deep)| Op::MakeUniqueByPath { sel, cascade, deep }),
        1 => sel().prop_map(|sel| Op::Duplicate { sel }),
        2 => sel().prop_map(|sel| Op::Delete { sel }),
        1 => sel().prop_map(|sel| Op::DeleteSelection { sel }),
        1 => sel().prop_map(|comp| Op::DeleteDefinition { comp }),
        2 => (sel(), sel()).prop_map(|(comp, sel)| Op::TransformDefMember { comp, sel }),
        1 => (sel(), sel(), any::<bool>())
            .prop_map(|(comp, sel, shrink)| Op::MicroTransformDefMember { comp, sel, shrink }),
        1 => (sel(), sel()).prop_map(|(comp, sel)| Op::DuplicateDefMembers { comp, sel }),
        3 => sel().prop_map(|sel| Op::OpenComponentSession { sel }),
        3 => sel().prop_map(|sel| Op::OpenGroupSession { sel }),
        2 => Just(Op::DeleteSessionMembers),
        2 => sel().prop_map(|sel| Op::WrapLinked { sel }),
        2 => sel().prop_map(|sel| Op::DuplicateLinked { sel }),
        1 => sel().prop_map(|sel| Op::DeleteLinkedPlacement { sel }),
        1 => sel().prop_map(|sel| Op::UnlinkPlacement { sel }),
        2 => (sel(), 0u8..3).prop_map(|(sel, key)| Op::InsertAsDefinition { sel, key }),
        2 => (sel(), sel()).prop_map(|(comp, face)| Op::UpdateFromItem { comp, face }),
        2 => (sel(), sel(), 0u8..3).prop_map(|(a, b, kind)| Op::BooleanNodes { a, b, kind }),
        3 => Just(Op::CloseSession),
        2 => Just(Op::Undo),
        2 => Just(Op::Redo),
        6 => (sel(), sel(), 0u8..3, any::<bool>())
            .prop_map(|(a, b, tilt, detached)| Op::Line3D { a, b, tilt, detached }),
        2 => (sel(), 0u8..6).prop_map(|(sel, step)| Op::MoveSketch { sel, step }),
        1 => (sel(), 0u8..6).prop_map(|(sel, step)| Op::CopySketch { sel, step }),
        4 => (sel(), sel(), any::<bool>()).prop_map(|(a, b, flip)| Op::Rect3D { a, b, flip }),
        1 => sel().prop_map(|sel| Op::CloseCells { sel }),
        3 => (any::<u8>(), any::<bool>()).prop_map(|(at, detached)| Op::FaceBox { at, detached }),
        1 => sel().prop_map(|sel| Op::OutsideParticipant { sel }),
        3 => (sel(), any::<bool>(), 0u8..6)
            .prop_map(|(at, line, dir)| Op::AddGuide { at, line, dir }),
        2 => (sel(), sel()).prop_map(|(sel, at)| Op::AddNote { sel, at }),
        3 => (sel(), sel(), sel(), sel(), 1u8..16, proptest::bool::weighted(0.15)).prop_map(
            |(a, b, guide, note, mask, stale)| Op::DeleteMixed {
                a,
                b,
                guide,
                note,
                mask,
                stale,
            }
        ),
        4 => (sel(), any::<bool>()).prop_map(|(sel, locked)| Op::Lock { sel, locked }),
        2 => (sel(), sel()).prop_map(|(sel, face)| Op::FrozenFaceDraft { sel, face }),
        1 => Just(Op::UnlockAll),
        1 => (sel(), sel()).prop_map(|(set, sel)| Op::JoinLinked { set, sel }),
        3 => (
            (sel(), sel(), sel(), sel()),
            1u8..16,
            0u8..4,
            proptest::bool::weighted(0.15),
        )
            .prop_map(|((a, b, g, h), mask, how, stale)| Op::TransformMixed {
                a,
                b,
                g,
                h,
                mask,
                how,
                stale,
            }),
        2 => (
            (sel(), sel(), sel(), sel()),
            1u8..16,
            1u32..4,
            any::<bool>(),
            proptest::bool::weighted(0.15),
        )
            .prop_map(|((a, b, g, h), mask, count, linked, stale)| Op::CopyMixed {
                a,
                b,
                g,
                h,
                mask,
                count,
                linked,
                stale,
            }),
        5 => (sel(), blend_ops::arb_uneven_chamfer())
            .prop_map(|(sel, chamfer)| Op::ChamferUneven { sel, chamfer }),
        2 => (sel(), sel(), 0.3..1.5f64, 0.3..0.9f64, any::<bool>()).prop_map(
            |(sel, pick, factor, ratio, flip)| Op::ResizeUneven {
                sel, pick, factor, ratio, flip,
            }
        ),
        1 => (sel(), sel()).prop_map(|(sel, pick)| Op::RemoveBlend { sel, pick }),
        5 => carry_oracle::arb_probe_op().prop_map(Op::Probe),
    ]
}

/// The nodes and guides a mixed op lists: bits 0 and 1 of `mask` pick a
/// node each, bits 2 and 3 a guide each; a pick listed twice is dropped (a
/// selection is a set). Only nodes the document calls live are picked (a
/// definition member is not a world node and is refused), so every handle
/// is live but the one `stale` adds: the null guide key, never live.
fn mixed_pick(
    doc: &Document,
    nodes: &[NodeId],
    (a, b, g, h): (usize, usize, usize, usize),
    mask: u8,
    stale: bool,
) -> (Vec<NodeId>, Vec<GuideId>) {
    let guides = doc.guide_ids();
    let world: Vec<NodeId> = nodes
        .iter()
        .copied()
        .filter(|&n| doc.node_is_live(n))
        .collect();
    let mut sel_nodes: Vec<NodeId> = Vec::new();
    let mut sel_guides: Vec<GuideId> = Vec::new();
    for (bit, at) in [(1, a), (2, b)] {
        if mask & bit != 0
            && let Some(n) = pick(&world, at)
            && !sel_nodes.contains(&n)
        {
            sel_nodes.push(n);
        }
    }
    for (bit, at) in [(4, g), (8, h)] {
        if mask & bit != 0
            && let Some(x) = pick(&guides, at)
            && !sel_guides.contains(&x)
        {
            sel_guides.push(x);
        }
    }
    if stale {
        sel_guides.push(GuideId::default());
    }
    (sel_nodes, sel_guides)
}

/// Whether one of `nodes` sits inside a group another of them is (at any
/// depth): the listing a linked copy refuses `DuplicateMember`.
fn nests(doc: &Document, nodes: &[NodeId]) -> bool {
    nodes.iter().any(|&n| {
        let mut up = doc.node_parent(n);
        while let Some(g) = up {
            if nodes.contains(&NodeId::Group(g)) {
                return true;
            }
            up = doc.node_parent(NodeId::Group(g));
        }
        false
    })
}

/// The drawing lattice: the boxes' corners (x = 3i, 3i + 1; y = 0, 1;
/// z = 0, 1) and the points 1 m above their tops and halfway across.
fn lattice() -> Vec<Point3> {
    let mut v = Vec::new();
    for x in [0.0, 0.5, 1.0, 3.0, 3.5, 4.0] {
        for y in [0.0, 0.5, 1.0] {
            for z in [0.0, 1.0, 2.0] {
                v.push(Point3::new(x, y, z));
            }
        }
    }
    v
}

/// A lattice step: one unit along an axis, either way.
fn step_of(step: u8) -> Vec3 {
    match step % 6 {
        0 => Vec3::new(1.0, 0.0, 0.0),
        1 => Vec3::new(-1.0, 0.0, 0.0),
        2 => Vec3::new(0.0, 1.0, 0.0),
        3 => Vec3::new(0.0, -1.0, 0.0),
        4 => Vec3::new(0.0, 0.0, 1.0),
        _ => Vec3::new(0.0, 0.0, -1.0),
    }
}

/// A plane through `a–b`: the vertical one (`tilt` 0), the one holding the
/// x axis direction (1), or the y axis direction (2); for a line along that
/// direction, the plane facing +x through it.
fn home_plane(a: Point3, b: Point3, tilt: u8) -> Option<Plane> {
    let d = b - a;
    let other = match tilt % 3 {
        0 => Vec3::new(0.0, 0.0, 1.0),
        1 => Vec3::new(1.0, 0.0, 0.0),
        _ => Vec3::new(0.0, 1.0, 0.0),
    };
    let n = d.cross(other);
    let n = if n.length() > 1e-6 {
        n
    } else {
        d.cross(Vec3::new(1.0, 1.0, 0.0))
    };
    Plane::from_point_normal(a, n).ok()
}

/// The free world sketches a move or copy picks from.
fn free_sketches(doc: &Document) -> Vec<kernel::SketchId> {
    doc.sketch_ids()
        .into_iter()
        .filter(|&s| doc.sketch_owner_object(s).is_none())
        .collect()
}

fn add_box(doc: &mut Document, x: f64) -> ObjectId {
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined");
    let s = doc.add_sketch(plane);
    let corners = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        sk.add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .expect("segment");
    }
    let regions = doc.extrudable_regions(s).expect("sketch is live");
    doc.extrude_region(s, regions[0], 1.0).expect("extrude").0
}

/// Every live node, in a stable order, for selectors to index into.
fn live_nodes(doc: &Document) -> Vec<NodeId> {
    let mut v: Vec<NodeId> = doc
        .live_object_ids()
        .into_iter()
        .map(NodeId::Object)
        .collect();
    v.extend(doc.group_ids().into_iter().map(NodeId::Group));
    v.extend(doc.instance_ids().into_iter().map(NodeId::Instance));
    v
}

fn pick<T: Copy>(items: &[T], sel: usize) -> Option<T> {
    (!items.is_empty()).then(|| items[sel % items.len()])
}

/// Every visible instance placement as its occurrence path (instance ids
/// from the world down, the placement itself last).
fn instance_paths(doc: &Document) -> Vec<Vec<InstanceId>> {
    doc.occurrences(None, false)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|o| match o.node {
            NodeId::Instance(i) => {
                let mut path = o.path;
                path.push(i);
                Some(path)
            }
            _ => None,
        })
        .collect()
}

/// Every instance row, hidden ones included, except the rows expanded
/// from a definition on loan to an open component edit. Those come from
/// the definition record as it stood when the edit opened, while the
/// edit's own geometry is listed once as world rows; an edit can re-own
/// what that record names (a wrap made mid-edit, then emptied by a fork),
/// so the rows under a loaned placement are not a count an op inside the
/// edit keeps. With no edit open every row counts.
fn instance_rows(doc: &Document) -> usize {
    let rows = doc.occurrences(None, true).unwrap_or_default();
    let entered = doc.session_stack();
    let places: std::collections::BTreeMap<InstanceId, kernel::ComponentId> = rows
        .iter()
        .filter_map(|o| match o.node {
            NodeId::Instance(i) => o.definition.map(|d| (i, d)),
            _ => None,
        })
        .collect();
    let loaned: Vec<kernel::ComponentId> = rows
        .iter()
        .filter(|o| entered.contains(&o.node))
        .filter_map(|o| o.definition)
        .collect();
    rows.iter()
        .filter(|o| matches!(o.node, NodeId::Instance(_)))
        .filter(|o| {
            !o.path
                .iter()
                .any(|p| places.get(p).is_some_and(|d| loaned.contains(d)))
        })
        .count()
}

/// What draws, without ids: each expanded placement as its exact pose and
/// the face count of the object it draws, sorted, plus the visible world
/// objects the same way. The render walk expands a definition on loan
/// from the edit's current content, so this sees the rows under a loaned
/// placement that [`instance_rows`] leaves out.
fn render_shape(doc: &Document) -> Vec<String> {
    let faces = |o: ObjectId| doc.object(o).map_or(0, |obj| obj.faces().len());
    let mut out: Vec<String> = doc
        .expanded_placements()
        .into_iter()
        .map(|(o, pose, _)| format!("placed {pose:?} {}", faces(o)))
        .chain(
            doc.visible_object_ids()
                .into_iter()
                .map(|o| format!("world {}", faces(o))),
        )
        .collect();
    out.sort();
    out
}

/// `make_unique_by_path` on the path `sel` picks. A refusal is legal; a
/// fork must keep the placement count and undo then redo exactly.
fn make_unique_by_path(
    doc: &mut Document,
    sel: usize,
    cascade: bool,
    deep: bool,
) -> Result<(), String> {
    let paths = instance_paths(doc);
    let Some(path) = (!paths.is_empty()).then(|| paths[sel % paths.len()].clone()) else {
        return Ok(());
    };
    let rows = instance_rows(doc);
    let drawn = render_shape(doc);
    let before = doc.state_hash();
    if doc.make_unique_by_path(&path, cascade, deep).is_err() {
        if doc.state_hash() != before {
            return Err("a refused fork changed the document".to_string());
        }
        return Ok(());
    }
    if instance_rows(doc) != rows {
        return Err(format!(
            "the fork changed the placement count from {rows} to {}",
            instance_rows(doc)
        ));
    }
    if render_shape(doc) != drawn {
        return Err("the fork changed what draws".to_string());
    }
    let after = doc.state_hash();
    doc.undo()
        .map_err(|e| format!("undo of the fork refused: {e}"))?;
    if doc.state_hash() != before {
        return Err("undo of the fork did not restore the document".to_string());
    }
    doc.redo()
        .map_err(|e| format!("redo of the fork refused: {e}"))?;
    if doc.state_hash() != after {
        return Err("redo of the fork did not reproduce it".to_string());
    }
    Ok(())
}

/// What renders right now: visible world objects plus every expanded
/// placement.
fn rendered(doc: &Document) -> usize {
    doc.visible_object_ids().len() + doc.expanded_placements().len()
}

/// A stand-in for the API layer's SHA-256: the kernel's content print
/// needs some digest, and these specs only compare prints.
fn fuzz_digest(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for lane in 0..4u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ lane.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        out[lane as usize * 8..lane as usize * 8 + 8].copy_from_slice(&h.to_le_bytes());
    }
    out
}

/// [`Op::UpdateFromItem`].
fn update_from_item(doc: &mut Document, comp: usize, face: usize) -> Result<(), String> {
    let defs = doc.component_ids();
    let Some(def) = pick(&defs, comp) else {
        return Ok(());
    };
    let Some(inst) = doc
        .instance_ids()
        .into_iter()
        .find(|&i| doc.instance_def(i) == Some(def) && doc.instance_is_world(i))
    else {
        return Ok(());
    };
    let Ok(mut item) = doc.extract_item(&[NodeId::Instance(inst)], true) else {
        return Ok(());
    };
    let Some(NodeId::Instance(top)) = item.top_level_nodes().first().copied() else {
        return Ok(());
    };
    let Some(item_def) = item.instance_def(top) else {
        return Ok(());
    };
    let Some(sid) = item.sid_of(&EntityRef::Component(item_def)) else {
        return Ok(());
    };
    // Link the definition to the item as saved, then edit the item.
    let saved = LibraryProvenance {
        source_id: "fuzz-item".to_string(),
        content_hash: "v1".to_string(),
        prints: item.content_prints_by_sid(fuzz_digest),
    };
    let before_stamp = Saved::of(doc);
    doc.stamp_library_source(&[NodeId::Instance(inst)], &saved, Some(sid));
    let after_stamp = Saved::of(doc);
    let written = library_rows_changed(&before_stamp, &after_stamp);
    STAMPED_ROWS.with(|rows| rows.borrow_mut().extend(written));
    if let Some(o) = item.def_members(item_def).and_then(|m| m.first().copied()) {
        let faces: Vec<kernel::FaceId> = item
            .object(o)
            .map(|obj| obj.faces().keys().collect())
            .unwrap_or_default();
        if let Some(&f) = faces.get(face % faces.len().max(1)) {
            let _ = item.apply_def_op(
                item_def,
                o,
                KernelOp::PushPull {
                    face: f,
                    distance: 0.25,
                },
            );
        }
    }
    let edited = LibraryProvenance {
        source_id: "fuzz-item".to_string(),
        content_hash: "v2".to_string(),
        prints: item.content_prints_by_sid(fuzz_digest),
    };
    let before = doc.state_hash();
    let (report, _) = doc
        .update_definitions_from_items(
            &[LibraryUpdate {
                definition: def,
                item: &item,
                provenance: edited,
            }],
            fuzz_digest,
        )
        .map_err(|e| format!("the update refused whole: {e}"))?;
    if report.updated.is_empty() {
        if doc.state_hash() != before {
            return Err(format!(
                "an update that changed nothing changed the document: {report:?}"
            ));
        }
        return Ok(());
    }
    if doc.content_print(def, fuzz_digest) != item.content_print(item_def, fuzz_digest) {
        return Err("the updated definition does not hold the item's content".to_string());
    }
    undo_redo_exact(doc, before, "update from library")
}

/// Undo then redo of the op just committed must land on `before` and then
/// `after` exactly.
fn undo_redo_exact(doc: &mut Document, before: u64, what: &str) -> Result<(), String> {
    let after = doc.state_hash();
    doc.undo()
        .map_err(|e| format!("undo of the {what} refused: {e}"))?;
    if doc.state_hash() != before {
        return Err(format!("undo of the {what} did not restore the document"));
    }
    doc.redo()
        .map_err(|e| format!("redo of the {what} refused: {e}"))?;
    if doc.state_hash() != after {
        return Err(format!("redo of the {what} did not reproduce it"));
    }
    Ok(())
}

thread_local! {
    /// The `(table, sid)` rows the last `stamp_library_source` call wrote.
    static STAMPED_ROWS: std::cell::RefCell<Vec<(String, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn take_stamped_rows() -> Vec<(String, u64)> {
    STAMPED_ROWS.with(|rows| std::mem::take(&mut *rows.borrow_mut()))
}

thread_local! {
    /// How many of this thread's undo steps gave a stamped row, still
    /// holding its stamp, newer-build data that the same row lacked before
    /// that undo, so a spec can tell its case reached that state.
    static NEWER_CAME_BACK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Whether the row is in both saves, holds newer-build data and the
/// library stamp in `shallow`, and no newer-build data in `deep`.
fn newer_came_back(deep: &Saved, shallow: &Saved, (table, sid): &(String, u64)) -> bool {
    let Some((_, baseline)) = format_scan::ENTRY_BASELINE.iter().find(|(t, _)| t == table) else {
        return false;
    };
    let row = |saved: &Saved| {
        saved
            .manifest
            .get(table)?
            .as_array()?
            .iter()
            .find(|r| r.get("sid").and_then(serde_json::Value::as_u64) == Some(*sid))?
            .as_object()
            .cloned()
    };
    let (Some(deep), Some(shallow)) = (row(deep), row(shallow)) else {
        return false;
    };
    let newer = |r: &serde_json::Map<String, serde_json::Value>| {
        r.keys().any(|k| !baseline.contains(&k.as_str()))
    };
    let stamp = shallow.get("attrs").and_then(|a| a.get("hew.library"));
    stamp.is_some() && newer(&shallow) && !newer(&deep)
}

/// The rows whose `hew.library` attribute differs between two saves,
/// identified by table and stable id.
fn library_rows_changed(a: &Saved, b: &Saved) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for table in ["objects", "groups", "components", "instances"] {
        let lib_of = |s: &Saved| -> std::collections::BTreeMap<u64, serde_json::Value> {
            s.manifest
                .get(table)
                .and_then(serde_json::Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|r| {
                            let sid = r.get("sid")?.as_u64()?;
                            let lib = r.get("attrs")?.get("hew.library")?.clone();
                            Some((sid, lib))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let (before, after) = (lib_of(a), lib_of(b));
        for (sid, lib) in &after {
            if before.get(sid) != Some(lib) {
                out.push((table.to_string(), *sid));
            }
        }
    }
    out
}

thread_local! {
    /// The state hash before the last undo step an op recorded, when the
    /// op records several (a [`Op::FaceBox`] drafts one face at a time).
    static LAST_STEP_BEFORE: std::cell::Cell<Option<(u64, u64)>> =
        const { std::cell::Cell::new(None) };
}

/// Applies one op. A typed refusal is a legal answer and is ignored; what
/// must never happen is a panic or a document that no longer reopens, both
/// checked by the caller.
fn apply(doc: &mut Document, op: &Op) -> Result<(), String> {
    let nodes = live_nodes(doc);
    let instances = doc.instance_ids();
    let groups = doc.group_ids();
    let comps = doc.component_ids();
    match *op {
        Op::MakeComponent { sel } => {
            if let Some(n) = pick(&nodes, sel) {
                let _ = doc.make_component(&[n]);
            }
        }
        Op::MakeComponentPair { a, b } => {
            if let (Some(a), Some(b)) = (pick(&nodes, a), pick(&nodes, b)) {
                let _ = doc.make_component(&[a, b]);
            }
        }
        Op::Group { a, b } => {
            if let (Some(a), Some(b)) = (pick(&nodes, a), pick(&nodes, b)) {
                let _ = doc.group_nodes(&[a, b]);
            }
        }
        Op::Ungroup { sel } => {
            if let Some(g) = pick(&groups, sel) {
                let _ = doc.ungroup(g);
            }
        }
        Op::Reparent { sel, parent } => {
            if let Some(n) = pick(&nodes, sel) {
                // One extra slot past the groups means "to the top level".
                let at = parent % (groups.len() + 1);
                let target = groups.get(at).copied();
                let _ = doc.reparent_nodes(&[n], target);
            }
        }
        Op::Explode { sel } => {
            if let Some(i) = pick(&instances, sel) {
                let _ = doc.explode_instance(i);
            }
        }
        Op::Place { comp } => {
            if let Some(c) = pick(&comps, comp) {
                let _ = doc.place_instance(c, Transform::translation(Vec3::new(1.0, 2.0, 0.0)));
            }
        }
        Op::MakeUnique { sel } => {
            if let Some(i) = pick(&instances, sel) {
                let _ = doc.make_unique(i);
            }
        }
        Op::MakeUniqueByPath { sel, cascade, deep } => {
            return make_unique_by_path(doc, sel, cascade, deep);
        }
        Op::Duplicate { sel } => {
            if let Some(n) = pick(&nodes, sel) {
                let _ = doc.duplicate_node(
                    n,
                    &Transform::translation(Vec3::new(0.5, 0.5, 0.0)),
                    kernel::LinkPolicy::Independent,
                );
            }
        }
        Op::Delete { sel } => {
            if let Some(n) = pick(&nodes, sel) {
                let _ = doc.delete_node(n);
            }
        }
        Op::DeleteSelection { sel } => {
            if let Some(n) = pick(&nodes, sel) {
                let _ = doc.delete_selection(&[n], &[], &[]);
            }
        }
        Op::DeleteDefinition { comp } => {
            if let Some(c) = pick(&comps, comp) {
                let _ = doc.delete_definition(c);
            }
        }
        Op::TransformDefMember { comp, sel } => {
            if let Some(c) = pick(&comps, comp)
                && let Some(n) = pick(&doc.def_member_nodes(c).unwrap_or_default(), sel)
            {
                let t = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.25)
                    .expect("rotation")
                    .then(&Transform::translation(Vec3::new(0.3, -0.2, 0.1)));
                let _ = doc.transform_def_members(c, &[n], &t);
            }
        }
        Op::MicroTransformDefMember { comp, sel, shrink } => {
            if let Some(c) = pick(&comps, comp)
                && let Some(n) = pick(&doc.def_member_nodes(c).unwrap_or_default(), sel)
            {
                // A 1 m box at 3e-7 has 0.3 µm faces: twice their area is
                // 9e-14 m², deep in the width band.
                let t = if shrink {
                    Transform::uniform_scale(3e-7)
                } else {
                    Transform::translation(Vec3::new(3e-7, -2e-7, 1e-7))
                };
                let _ = doc.transform_def_members(c, &[n], &t);
            }
        }
        Op::DuplicateDefMembers { comp, sel } => {
            if let Some(c) = pick(&comps, comp)
                && let Some(n) = pick(&doc.def_member_nodes(c).unwrap_or_default(), sel)
            {
                let step = Transform::translation(Vec3::new(0.0, 1.5, 0.0));
                let count = std::num::NonZeroU32::new(2).expect("nonzero");
                let _ = doc.duplicate_def_members_array(c, &[n], &step, count);
            }
        }
        Op::OpenComponentSession { sel } => {
            if let Some(i) = pick(&instances, sel) {
                let _ = doc.open_explode_session(i);
            }
        }
        Op::OpenGroupSession { sel } => {
            if let Some(g) = pick(&groups, sel) {
                let _ = doc.open_group_session(g);
            }
        }
        Op::BooleanNodes { a, b, kind } => {
            // Operands must be top-level, and inside a session they must
            // be session geometry: pick from those so the op mostly runs.
            let operands = doc
                .session_direct_members()
                .unwrap_or_else(|| doc.top_level_nodes());
            if let (Some(a), Some(b)) = (pick(&operands, a), pick(&operands, b)) {
                let op = match kind {
                    0 => kernel::BooleanOp::Union,
                    1 => kernel::BooleanOp::Subtract,
                    _ => kernel::BooleanOp::Intersect,
                };
                let _ = doc.boolean_nodes(op, a, b);
            }
        }
        Op::DeleteSessionMembers => {
            for o in doc.explode_session_objects().unwrap_or_default() {
                let _ = doc.delete_node(NodeId::Object(o));
            }
        }
        Op::WrapLinked { sel } => {
            if let Some(n) = pick(&nodes, sel) {
                let shown = rendered(doc);
                let before = doc.state_hash();
                match doc.wrap_linked(n) {
                    Ok(_) => {
                        if rendered(doc) != shown {
                            return Err(format!(
                                "a wrap changed what renders from {shown} to {}",
                                rendered(doc)
                            ));
                        }
                        return undo_redo_exact(doc, before, "wrap");
                    }
                    Err(_) if doc.state_hash() != before => {
                        return Err("a refused wrap changed the document".to_string());
                    }
                    Err(_) => {}
                }
            }
        }
        Op::DuplicateLinked { sel } => {
            if let Some(n) = pick(&nodes, sel) {
                let placements = doc.instance_ids().len();
                // A wrapped group's own instances become members of the new
                // set, so they stop being world placements.
                let folded = match n {
                    NodeId::Instance(_) => 0,
                    _ => doc.leaf_instances_under(n).len(),
                };
                let before = doc.state_hash();
                let t = Transform::translation(Vec3::new(0.5, 0.5, 0.0));
                match doc.duplicate_node(n, &t, kernel::LinkPolicy::Linked) {
                    Ok((_, change)) => {
                        let want = placements + 1 + change.linked.len() - folded;
                        if doc.instance_ids().len() != want {
                            return Err(format!(
                                "a linked copy left {} world placements, not {want}",
                                doc.instance_ids().len()
                            ));
                        }
                        return undo_redo_exact(doc, before, "linked copy");
                    }
                    Err(_) if doc.state_hash() != before => {
                        return Err("a refused linked copy changed the document".to_string());
                    }
                    Err(_) => {}
                }
            }
        }
        Op::DeleteLinkedPlacement { sel } => {
            let linked: Vec<InstanceId> = instances
                .iter()
                .copied()
                .filter(|&i| doc.instance_def(i).is_some_and(|d| doc.is_linked_set(d)))
                .collect();
            if let Some(i) = pick(&linked, sel) {
                let def = doc.instance_def(i).expect("live");
                let last = doc.definition_usage(def) == 1;
                if doc.delete_node(NodeId::Instance(i)).is_ok()
                    && last
                    && doc.session_stack().is_empty()
                    && doc.is_linked_set(def)
                {
                    return Err("a linked set outlived its last placement".to_string());
                }
            }
        }
        Op::UnlinkPlacement { sel } => {
            let paths: Vec<Vec<InstanceId>> = instance_paths(doc)
                .into_iter()
                .filter(|p| {
                    doc.instance_def(*p.last().expect("a path"))
                        .is_some_and(|d| doc.is_linked_set(d))
                })
                .collect();
            if paths.is_empty() {
                return Ok(());
            }
            let path = paths[sel % paths.len()].clone();
            let rows = instance_rows(doc);
            let drawn = render_shape(doc);
            let before = doc.state_hash();
            if doc.make_unique_by_path(&path, true, false).is_err() {
                if doc.state_hash() != before {
                    return Err("a refused unlink changed the document".to_string());
                }
                return Ok(());
            }
            if instance_rows(doc) != rows {
                return Err(format!(
                    "the unlink changed the placement count from {rows} to {}",
                    instance_rows(doc)
                ));
            }
            if render_shape(doc) != drawn {
                return Err("the unlink changed what draws".to_string());
            }
            return undo_redo_exact(doc, before, "unlink");
        }
        Op::InsertAsDefinition { sel, key } => {
            let Some(n) = pick(&nodes, sel) else {
                return Ok(());
            };
            let Ok(item) = doc.extract_item(&[n], false) else {
                return Ok(());
            };
            let prov = LibraryProvenance {
                source_id: "import:fuzz".to_string(),
                content_hash: key.to_string(),
                ..Default::default()
            };
            let before = doc.state_hash();
            match doc.insert_as_definition(&item, Some("Wrapped"), prov) {
                Err(_) if doc.state_hash() != before => {
                    return Err("a refused insert_as_definition changed the document".to_string());
                }
                Err(_) => {}
                Ok((_, true, _)) if doc.state_hash() != before => {
                    return Err("a reused definition changed the document".to_string());
                }
                Ok((_, true, _)) => {}
                Ok((_, false, _)) => return undo_redo_exact(doc, before, "definition insert"),
            }
        }
        Op::UpdateFromItem { comp, face } => return update_from_item(doc, comp, face),
        Op::ChamferUneven { sel, ref chamfer } => {
            if let Some(o) = pick(&doc.visible_object_ids(), sel) {
                blend_ops::apply_uneven_chamfer(doc, o, chamfer)?;
            }
        }
        Op::ResizeUneven {
            sel,
            pick: blend,
            factor,
            ratio,
            flip,
        } => {
            if let Some(o) = pick(&doc.visible_object_ids(), sel) {
                blend_ops::apply_resize_uneven(doc, o, blend, factor, ratio, flip)?;
            }
        }
        Op::RemoveBlend { sel, pick: blend } => {
            if let Some(o) = pick(&doc.visible_object_ids(), sel)
                && let Ok(feats) = doc.blend_features(o)
                && let Some(f) = pick(&feats.iter().map(|f| f.id).collect::<Vec<_>>(), blend)
            {
                let _ = doc.remove_blend(o, f);
            }
        }
        Op::Probe(ref p) => {
            carry_oracle::apply_probe(doc, p)?;
        }
        Op::CloseSession => {
            let _ = doc.close_innermost_session();
        }
        // A pending entry must replay (DEVELOPMENT.md rule 9: a test arm
        // that tolerates a failing undo is a bug); nothing pending is a
        // plain no-op, as before.
        Op::Undo => {
            if doc.can_undo() {
                doc.undo().map_err(|e| format!("undo refused: {e}"))?;
            }
        }
        Op::Redo => {
            if doc.can_redo() {
                doc.redo().map_err(|e| format!("redo refused: {e}"))?;
            }
        }
        Op::Line3D {
            a,
            b,
            tilt,
            detached,
        } => {
            let pts = lattice();
            let (a, b) = (pts[a % pts.len()], pts[b % pts.len()]);
            if a == b {
                return Ok(());
            }
            let Some(h) = home_plane(a, b, tilt) else {
                return Ok(());
            };
            let edit = |w: &mut kernel::Sketch| w.add_segment(a, b).map(|_| ());
            let _ = if detached {
                doc.draft_detached_new(h, None, "Line", edit)
            } else {
                let objects = doc.draft_participants(h, None);
                doc.draft(h, None, &objects, "Line", edit)
            };
        }
        Op::MoveSketch { sel, step } => {
            if let Some(s) = pick(&free_sketches(doc), sel) {
                let _ = doc.transform_sketch(s, &Transform::translation(step_of(step)));
            }
        }
        Op::Rect3D { a, b, flip } => {
            let pts = lattice();
            let (a, b) = (pts[a % pts.len()], pts[b % pts.len()]);
            let d = b - a;
            let flat = [d.x, d.y, d.z].iter().filter(|c| c.abs() < 1e-12).count();
            if flat != 1 {
                return Ok(());
            }
            let n = if d.x.abs() < 1e-12 {
                Vec3::new(1.0, 0.0, 0.0)
            } else if d.y.abs() < 1e-12 {
                Vec3::new(0.0, 1.0, 0.0)
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            let n = if flip { n * -1.0 } else { n };
            let Ok(h) = Plane::from_point_normal(a, n) else {
                return Ok(());
            };
            // The other two corners: each varies one of the two free axes.
            let (c, e) = if d.x.abs() < 1e-12 {
                (Point3::new(a.x, b.y, a.z), Point3::new(a.x, a.y, b.z))
            } else if d.y.abs() < 1e-12 {
                (Point3::new(b.x, a.y, a.z), Point3::new(a.x, a.y, b.z))
            } else {
                (Point3::new(b.x, a.y, a.z), Point3::new(a.x, b.y, a.z))
            };
            let objects = doc.draft_participants(h, None);
            let _ = doc.draft(h, None, &objects, "Rectangle", |w| {
                for (p, q) in [(a, c), (c, b), (b, e), (e, a)] {
                    w.add_segment(p, q)?;
                }
                Ok(())
            });
        }
        Op::FaceBox { at, detached } => {
            let x0 = [0.0, 0.5, 3.0, 3.5][usize::from(at % 4)];
            let y0 = [0.0, 0.5][usize::from(at / 4 % 2)];
            let z0 = [0.0, 1.0][usize::from(at / 8 % 2)];
            let c = [
                Point3::new(x0, y0, z0),
                Point3::new(x0 + 0.5, y0, z0),
                Point3::new(x0 + 0.5, y0 + 0.5, z0),
                Point3::new(x0, y0 + 0.5, z0),
            ];
            let up = |q: Point3| Point3::new(q.x, q.y, z0 + 0.5);
            let mut faces: Vec<(Vec3, [Point3; 4])> = Vec::new();
            if z0 == 0.0 {
                faces.push((Vec3::new(0.0, 0.0, 1.0), c));
            }
            for i in 0..4 {
                let (u, v) = (c[i], c[(i + 1) % 4]);
                faces.push((
                    (v - u).cross(Vec3::new(0.0, 0.0, 1.0)),
                    [u, v, up(v), up(u)],
                ));
            }
            // The order the faces go down in follows `at` too.
            let k = usize::from(at / 16) % faces.len();
            faces.rotate_left(k);
            for (n, q) in faces {
                let Ok(h) = Plane::from_point_normal(q[0], n) else {
                    return Ok(());
                };
                let (hash0, gen0) = (doc.state_hash(), doc.history_generation());
                let edit = |w: &mut kernel::Sketch| {
                    for i in 0..4 {
                        w.add_segment(q[i], q[(i + 1) % 4])?;
                    }
                    Ok(())
                };
                let _ = if detached {
                    doc.draft_detached_new(h, None, "Rectangle", edit)
                } else {
                    let objects = doc.draft_participants(h, None);
                    doc.draft(h, None, &objects, "Rectangle", edit)
                };
                // The baseline is the state before the last face that
                // recorded a step: a refused last face leaves it on the
                // one before, not on a step that never happened.
                if doc.history_generation() != gen0 {
                    LAST_STEP_BEFORE.set(Some((hash0, gen0)));
                }
            }
        }
        Op::CloseCells { sel } => {
            if let Some(s) = pick(&free_sketches(doc), sel) {
                let scope = kernel::CellScope::default();
                let out = doc.close_cells(&[kernel::CellSeed::Sketch(s)], &scope);
                // Every solid made validates.
                for o in out {
                    if let kernel::CellOutcome::Created(id)
                    | kernel::CellOutcome::Grew { to: id, .. }
                    | kernel::CellOutcome::Unjoined { object: id, .. } = o
                    {
                        let obj = doc.object(id).expect("a made solid is visible");
                        assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
                        obj.validate().expect("a made solid validates");
                    }
                }
            }
        }
        Op::OutsideParticipant { sel } => {
            if doc.session_stack().is_empty() {
                return Ok(());
            }
            let top =
                Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
                    .expect("plane");
            let outside: Vec<ObjectId> = doc
                .drawable_objects_on_plane(top, None)
                .into_iter()
                .filter(|&o| !doc.draft_scope_holds_object(o))
                .collect();
            let Some(o) = pick(&outside, sel) else {
                return Ok(());
            };
            let mut objects = doc.draft_participants(top, None);
            assert!(
                !objects.contains(&o),
                "an outside object is never a participant"
            );
            objects.push(o);
            let before = (doc.state_hash(), doc.history_generation());
            let at = doc
                .object(o)
                .and_then(|obj| {
                    obj.vertices()
                        .values()
                        .map(|v| v.position)
                        .find(|q| q.z > 0.5)
                })
                .expect("a box has a top corner");
            let refused = doc.draft(top, None, &objects, "Line", |w| {
                w.add_segment(at, at + Vec3::new(0.25, 0.25, 0.0))
                    .map(|_| ())
            });
            assert_eq!(
                refused.err(),
                Some(kernel::DocumentError::ExplodeSessionScope),
                "an outside participant is refused"
            );
            assert_eq!(
                (doc.state_hash(), doc.history_generation()),
                before,
                "a refused draft changes nothing"
            );
        }
        Op::AddGuide { at, line, dir } => {
            let p = lattice()[at % lattice().len()];
            let _ = if line {
                doc.add_guide_line(p, step_of(dir))
            } else {
                doc.add_guide_point(p)
            };
        }
        Op::AddNote { sel, at } => {
            // One slot past the nodes anchors to nothing.
            let node = nodes.get(sel % (nodes.len() + 1)).copied();
            let point = lattice()[at % lattice().len()];
            let _ = doc.add_leader_text(Anchor { node, point }, Vec3::ZERO, "n".to_string());
        }
        Op::DeleteMixed {
            a,
            b,
            guide,
            note,
            mask,
            stale,
        } => {
            let guides = doc.guide_ids();
            let notes = doc.annotation_ids();
            let mut sel_nodes = Vec::new();
            let mut sel_guides = Vec::new();
            let mut sel_notes = Vec::new();
            // A definition member is not a world node and is refused; the
            // batch lists only nodes the document calls live.
            let world: Vec<NodeId> = nodes
                .iter()
                .copied()
                .filter(|&n| doc.node_is_live(n))
                .collect();
            if mask & 1 != 0 {
                sel_nodes.extend(pick(&world, a));
            }
            if mask & 2 != 0 {
                sel_nodes.extend(pick(&world, b));
            }
            if mask & 4 != 0 {
                sel_guides.extend(pick(&guides, guide));
            }
            if mask & 8 != 0 {
                sel_notes.extend(pick(&notes, note));
            }
            if stale {
                // The null key: never a live guide.
                sel_guides.push(GuideId::default());
            }
            if sel_nodes.is_empty() && sel_guides.is_empty() && sel_notes.is_empty() {
                return Ok(());
            }
            let before = (doc.state_hash(), doc.history_generation());
            match doc.delete_selection(&sel_nodes, &sel_guides, &sel_notes) {
                Ok(_) if stale => {
                    return Err("a batch with a stale guide was not refused".to_string());
                }
                Ok(_) => {
                    if doc.history_generation() == before.1 {
                        return Err("a mixed delete recorded no undo step".to_string());
                    }
                    for &g in &sel_guides {
                        if doc.guide(g).is_some() {
                            return Err(format!("listed guide {g:?} survived the delete"));
                        }
                    }
                    for &n in &sel_notes {
                        if doc.annotation(n).is_some() {
                            return Err(format!("listed annotation {n:?} survived the delete"));
                        }
                    }
                    return undo_redo_exact(doc, before.0, "mixed delete");
                }
                Err(_) if (doc.state_hash(), doc.history_generation()) != before => {
                    return Err("a refused mixed delete changed the document".to_string());
                }
                Err(
                    kernel::DocumentError::LockedNode { .. }
                    | kernel::DocumentError::NewerNode { .. },
                ) => {
                    // A lock on a listed node (or on what holds it) refuses
                    // the whole batch, and it changed nothing (checked
                    // above).
                }
                Err(e) => {
                    // Every handle here is live (a stale guide is the only
                    // deliberate bad one), so any other refusal is a defect.
                    if !stale {
                        return Err(format!("a batch of live items was refused: {e:?}"));
                    }
                }
            }
        }
        Op::FrozenFaceDraft { sel, face } => {
            let frozen: Vec<ObjectId> = doc
                .live_object_ids()
                .into_iter()
                .filter(|&o| doc.face_draw_detaches(o))
                .collect();
            let Some(o) = pick(&frozen, sel) else {
                return Ok(());
            };
            if doc.node_frozen(NodeId::Object(o)).is_none() {
                return Err("face_draw_detaches on an Object that is not frozen".to_string());
            }
            let obj = doc.object(o).expect("live");
            let f = obj
                .faces()
                .keys()
                .nth(face % obj.faces().len())
                .expect("a solid has faces");
            let plane = obj.faces()[f].plane;
            let ring: Vec<Point3> = obj.loop_positions(obj.faces()[f].outer_loop).collect();
            let Ok(u) = (ring[1] - ring[0]).normalized() else {
                return Ok(());
            };
            let v = plane.normal().cross(u);
            let at = |x: f64, y: f64| ring[0] + u * x + v * y;
            let c = [at(0.1, 0.1), at(0.3, 0.1), at(0.3, 0.3), at(0.1, 0.3)];
            let frame = doc.object_owner_component(o);
            let before = (doc.state_hash(), doc.history_generation());
            let drawn = doc.draft_detached_new(plane, frame, "Rectangle", |w| {
                for i in 0..4 {
                    w.add_segment(c[i], c[(i + 1) % 4])?;
                }
                Ok(())
            });
            match drawn {
                Ok((report, _)) if !report.objects.is_empty() => {
                    return Err(format!(
                        "a face draft on a frozen Object changed an Object: {report:?}"
                    ));
                }
                Ok((report, _)) if report.sketches.len() != 1 => {
                    return Err(format!(
                        "a face draft on a frozen Object made no one sketch: {report:?}"
                    ));
                }
                Ok(_) => {}
                Err(e) => {
                    if (doc.state_hash(), doc.history_generation()) != before {
                        return Err(format!("a refused face draft changed the document: {e:?}"));
                    }
                    let frame_frozen = frame.is_some_and(|d| doc.def_frozen(d).is_some());
                    let expected = match e {
                        kernel::DocumentError::LockedNode { .. }
                        | kernel::DocumentError::NewerNode { .. } => frame_frozen,
                        kernel::DocumentError::ExplodeSessionScope
                        | kernel::DocumentError::UnknownComponent => true,
                        _ => false,
                    };
                    if !expected {
                        return Err(format!("a face draft on a frozen Object refused: {e:?}"));
                    }
                }
            }
        }
        Op::Lock { sel, locked } => {
            let all = lock_oracle::all_live_nodes(doc);
            if let Some(n) = pick(&all, sel) {
                let before = doc.state_hash();
                if doc.set_nodes_locked(&[n], locked).is_err() && doc.state_hash() != before {
                    return Err("a refused lock changed the document".to_string());
                }
            }
        }
        Op::UnlockAll => {
            let _ = doc.unlock_all();
        }
        Op::JoinLinked { set, sel } => {
            let linked: Vec<InstanceId> = instances
                .iter()
                .copied()
                .filter(|&i| doc.instance_def(i).is_some_and(|d| doc.is_linked_set(d)))
                .collect();
            let (Some(set), Some(NodeId::Object(joiner))) = (pick(&linked, set), pick(&nodes, sel))
            else {
                return Ok(());
            };
            // The pose that lands the set's solid on the joiner when both
            // are the same unrotated box: the step between their corners.
            let min = |o: ObjectId| {
                doc.object(o).map(|obj| {
                    obj.vertices().values().fold(
                        Point3::new(f64::MAX, f64::MAX, f64::MAX),
                        |m, v| {
                            Point3::new(
                                m.x.min(v.position.x),
                                m.y.min(v.position.y),
                                m.z.min(v.position.z),
                            )
                        },
                    )
                })
            };
            let def = doc.instance_def(set).expect("live");
            let member = doc.def_members(def).unwrap_or_default().first().copied();
            let (Some(m), Some(w)) = (member.and_then(min), min(joiner)) else {
                return Ok(());
            };
            let pose = Transform::translation(w - m);
            let before = doc.state_hash();
            if doc.join_linked(set, joiner, pose).is_err() && doc.state_hash() != before {
                return Err("a refused join changed the document".to_string());
            }
        }
        Op::TransformMixed {
            a,
            b,
            g,
            h,
            mask,
            how,
            stale,
        } => {
            let (sel_nodes, sel_guides) = mixed_pick(doc, &nodes, (a, b, g, h), mask, stale);
            if sel_nodes.is_empty() && sel_guides.is_empty() {
                return Ok(());
            }
            let t = match how {
                0 => Transform::translation(Vec3::new(0.5, -1.5, 0.25)),
                1 => Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.75)
                    .expect("unit axis")
                    .then(&Transform::translation(Vec3::new(1.0, 0.0, 0.0))),
                2 => Transform::scale(Vec3::new(2.0, 0.5, 1.0)),
                _ => Transform::reflection(Point3::new(1.5, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0))
                    .expect("unit normal"),
            };
            let before = (doc.state_hash(), doc.history_generation());
            match doc.transform_mixed_selection(&sel_nodes, &[], &sel_guides, &t) {
                Ok(_) if stale => {
                    return Err("a transform with a stale guide was not refused".to_string());
                }
                Ok(_) => {
                    if doc.history_generation() == before.1 {
                        return Err("a mixed transform recorded no undo step".to_string());
                    }
                    return undo_redo_exact(doc, before.0, "mixed transform");
                }
                Err(_) if (doc.state_hash(), doc.history_generation()) != before => {
                    return Err("a refused mixed transform changed the document".to_string());
                }
                Err(
                    kernel::DocumentError::LockedNode { .. }
                    | kernel::DocumentError::NewerNode { .. },
                ) => {
                    // A lock on a listed node (or on what holds it) refuses
                    // the whole batch, and it changed nothing (checked
                    // above).
                }
                Err(kernel::DocumentError::ExplodeSessionScope)
                    if !doc.session_stack().is_empty() =>
                {
                    // An open session refuses geometry from outside it (the
                    // close would fold it into the open definition).
                }
                Err(kernel::DocumentError::EmptySelection) if sel_guides.is_empty() => {
                    // Nodes that flatten to nothing visible (a group whose
                    // members were all deleted) and no guide beside them.
                }
                Err(e) => {
                    // Every handle here is live (a stale guide is the only
                    // deliberate bad one), so any other refusal is a defect.
                    if !stale {
                        return Err(format!(
                            "a mixed transform of live items was refused: {e:?}"
                        ));
                    }
                }
            }
        }
        Op::CopyMixed {
            a,
            b,
            g,
            h,
            mask,
            count,
            linked,
            stale,
        } => {
            let (sel_nodes, sel_guides) = mixed_pick(doc, &nodes, (a, b, g, h), mask, stale);
            if sel_nodes.is_empty() && sel_guides.is_empty() {
                return Ok(());
            }
            let policy = if linked {
                LinkPolicy::Linked
            } else {
                LinkPolicy::Independent
            };
            let count = NonZeroU32::new(count).expect("count is at least one");
            let step = Transform::translation(Vec3::new(0.0, 2.5, 0.0));
            let before = (doc.state_hash(), doc.history_generation());
            let guides_before = doc.guide_ids().len();
            match doc.duplicate_mixed_array(&sel_nodes, &sel_guides, &step, count, policy) {
                Ok(_) if stale => {
                    return Err("a copy with a stale guide was not refused".to_string());
                }
                Ok((_, copies, _)) => {
                    if doc.history_generation() == before.1 {
                        return Err("a mixed copy recorded no undo step".to_string());
                    }
                    let expected = sel_guides.len() * count.get() as usize;
                    if copies.len() != expected || doc.guide_ids().len() != guides_before + expected
                    {
                        return Err(format!(
                            "{} guide copies made, {expected} expected",
                            copies.len()
                        ));
                    }
                    return undo_redo_exact(doc, before.0, "mixed copy");
                }
                Err(_) if (doc.state_hash(), doc.history_generation()) != before => {
                    return Err("a refused mixed copy changed the document".to_string());
                }
                Err(
                    kernel::DocumentError::LockedNode { .. }
                    | kernel::DocumentError::NewerNode { .. },
                ) => {
                    // A lock on a listed node (or on what holds it) refuses
                    // the whole batch, and it changed nothing (checked
                    // above).
                }
                Err(kernel::DocumentError::ExplodeSessionScope)
                    if !doc.session_stack().is_empty() =>
                {
                    // An open session refuses geometry from outside it (the
                    // close would fold it into the open definition).
                }
                Err(kernel::DocumentError::DuplicateMember) if linked && nests(doc, &sel_nodes) => {
                    // A linked copy of a node beside the group that holds it
                    // would place the node twice.
                }
                Err(e) => {
                    // Every handle here is live (a stale guide is the only
                    // deliberate bad one), so any other refusal is a defect.
                    if !stale {
                        return Err(format!("a mixed copy of live items was refused: {e:?}"));
                    }
                }
            }
        }
        Op::CopySketch { sel, step } => {
            if let Some(s) = pick(&free_sketches(doc), sel) {
                let islands: Vec<_> = doc
                    .sketch(s)
                    .map(|sk| sk.islands().keys().collect())
                    .unwrap_or_default();
                let _ =
                    doc.copy_sketch_islands(s, &islands, &Transform::translation(step_of(step)));
            }
        }
    }
    Ok(())
}

/// For a drawing op that recorded a step (lens 2 of the design's review):
/// one undo restores the document exactly, one redo returns the edit's
/// state.
fn check_one_step(
    doc: &mut Document,
    before: (u64, u64),
    step: usize,
    op: &Op,
) -> Result<(), TestCaseError> {
    if !matches!(
        op,
        Op::Line3D { .. }
            | Op::MoveSketch { .. }
            | Op::CopySketch { .. }
            | Op::Rect3D { .. }
            | Op::CloseCells { .. }
            | Op::FaceBox { .. }
            | Op::ChamferUneven { .. }
            | Op::ResizeUneven { .. }
            | Op::RemoveBlend { .. }
    ) || doc.history_generation() == before.1
    {
        return Ok(());
    }
    let after = doc.state_hash();
    if let Err(e) = doc.undo() {
        return Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): undo refused: {e}"
        )));
    }
    if doc.state_hash() != before.0 {
        return Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): one undo does not restore the document"
        )));
    }
    if let Err(e) = doc.redo() {
        return Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): redo refused: {e}"
        )));
    }
    if doc.state_hash() != after {
        return Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): redo does not return the edit's state"
        )));
    }
    Ok(())
}

fn check_reopens(doc: &Document, step: usize, op: &Op) -> Result<(), TestCaseError> {
    if let Err(e) = Document::load(&doc.save_for_persistence()) {
        return Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): the autosave bytes do not reopen: {e}"
        )));
    }
    if !doc.session_stack().is_empty() {
        return Ok(());
    }
    let saved = doc.save();
    match Document::load(&saved) {
        Err(e) => Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): the saved bytes do not reopen: {e}"
        ))),
        // The file stores every plane the reader would not refit bit for
        // bit, so the reopened document saves the same bytes: every face
        // came back on the plane it was validated against.
        Ok(back) if back.save() != saved => Err(TestCaseError::fail(format!(
            "step {step} ({op:?}): the reopened document saves other bytes"
        ))),
        Ok(_) => Ok(()),
    }
}

/// Live sibling placements (ARCHITECTURE.md 2.11): with a component frame
/// open, every placement a renderer would draw — `expanded_placements` —
/// is a LIVE, WORLD-owned object (a sibling renders the frame's world
/// geometry, never a tombstoned or still-definition-owned record), its
/// placing instance is live, and every `session_placements` entry is a
/// live world instance. With nothing open, `session_placements` is empty.
fn check_sibling_render(doc: &Document, step: usize, op: &Op) -> Result<(), TestCaseError> {
    let fail = |what: String| TestCaseError::fail(format!("step {step} ({op:?}): {what}"));
    let live_instances = doc.instance_ids();
    let live_objects = doc.live_object_ids();
    for (o, _, i) in doc.expanded_placements() {
        if !live_instances.contains(&i) {
            return Err(fail(format!("placement by a non-live instance {i:?}")));
        }
        if !live_objects.contains(&o) {
            return Err(fail(format!(
                "a placement renders a non-live object {o:?} through {i:?}"
            )));
        }
    }
    let placements = doc.session_placements();
    if doc.session_stack().is_empty() && !placements.is_empty() {
        return Err(fail("session placements with no session open".to_string()));
    }
    for &i in &placements {
        if !live_instances.contains(&i) {
            return Err(fail(format!(
                "session placement {i:?} is not a live instance"
            )));
        }
    }
    // The innermost component frame's definition renders, on every live
    // sibling, exactly the session's live world objects (not a stale
    // def-local member, not a tombstone): the live-sibling contract itself.
    if let Some(def) = doc.explode_session_component() {
        // `explode_session_objects` lists what the frame's actions created,
        // liveness-filtered only — a creation that a deeper frame has since
        // folded into ITS definition is def-owned now and renders as a
        // member of that nested placement, so compare world objects only.
        let mut expected: Vec<ObjectId> = doc
            .explode_session_objects()
            .unwrap_or_default()
            .into_iter()
            .filter(|&o| doc.is_world_object(o))
            .collect();
        // A nested instance the frame surfaced or placed renders ITS
        // definition; when that definition is on loan to an OUTER frame
        // (a component holding a copy of the component being edited two
        // frames up), it renders that frame's in-progress world geometry
        // through its own pose: the on-loan rule one level down. Those
        // world objects are expected too, reached the same way a renderer
        // reaches them. The frame's direct members are its top-level
        // nodes; a surfaced member group is descended, because the open
        // surfaces the instances inside it as well.
        let mut pending = doc.session_direct_members().unwrap_or_default();
        while let Some(node) = pending.pop() {
            match node {
                NodeId::Group(g) => pending.extend(doc.group_members(g).unwrap_or_default()),
                NodeId::Instance(i) => {
                    let Some(nested) = doc.instance_def(i) else {
                        continue;
                    };
                    expected.extend(
                        doc.expanded_def_placements(nested)
                            .iter()
                            .map(|(o, _)| *o)
                            .filter(|&o| doc.is_world_object(o)),
                    );
                }
                NodeId::Object(_) => {}
            }
        }
        expected.sort();
        expected.dedup();
        // A nested member instance surfaced by the frame expands to ITS
        // definition's def-owned members through its pose, so the world
        // objects among the rendered set are exactly the session's, and
        // every other rendered object is a live definition member.
        let rendered: Vec<ObjectId> = doc
            .expanded_def_placements(def)
            .iter()
            .map(|(o, _)| *o)
            .collect();
        for &o in &rendered {
            if !live_objects.contains(&o) {
                return Err(fail(format!(
                    "a sibling of the open definition renders non-live object {o:?}"
                )));
            }
        }
        let mut rendered_world: Vec<ObjectId> = rendered
            .iter()
            .copied()
            .filter(|&o| doc.is_world_object(o))
            .collect();
        rendered_world.sort();
        rendered_world.dedup();
        if rendered_world != expected {
            return Err(fail(format!(
                "siblings render world objects {rendered_world:?} but the session holds {expected:?}"
            )));
        }
        // World placements only: a def-owned placement of the open
        // definition inside another definition renders through THAT
        // definition's world instances, which `placing_instances` lists.
        for i in doc.instances_of(def) {
            if !doc.instance_is_world(i) {
                continue;
            }
            if !placements.contains(&i) {
                return Err(fail(format!(
                    "live sibling {i:?} missing from session_placements"
                )));
            }
        }
    }
    // A linked set goes with its last live placement, transitively: no
    // live linked set is left placed by nothing. Checked with nothing
    // open only, since a definition on loan has its entered instance
    // hidden by the bake.
    if doc.session_stack().is_empty() {
        for c in doc.component_ids() {
            if doc.is_linked_set(c) && doc.definition_usage(c) == 0 {
                return Err(fail(format!(
                    "linked set {c:?} is live with no live placement"
                )));
            }
        }
    }
    // Every live group lists only live members (the invariant an emptied
    // close with a grouped sibling once broke).
    let groups = doc.group_ids();
    for &g in &groups {
        for m in doc.group_members(g).unwrap_or_default() {
            let live = match m {
                NodeId::Object(o) => live_objects.contains(&o),
                NodeId::Group(gg) => groups.contains(&gg),
                NodeId::Instance(i) => live_instances.contains(&i),
            };
            if !live {
                return Err(fail(format!("group {g:?} lists non-live member {m:?}")));
            }
        }
    }
    Ok(())
}

/// Counters for `FUZZ_STATS=1` (printed every 50 cases to stderr; run with
/// `--nocapture`).
mod stats {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    macro_rules! counters {
        ($($n:ident),*) => { $(pub static $n: AtomicU64 = AtomicU64::new(0);)* };
    }
    counters!(
        CASES,
        CMP_EXACT,
        CMP_TOL_ALLOWED_BUT_EXACT,
        CMP_TOL_USED,
        CMP_STRIPPED,
        RT_RUN,
        RT_SKIP_REFUSED,
        RT_SKIP_COALESCED,
        LEDGER_FIRST,
        LEDGER_REVISIT,
        FWD_DEPTH_DROP,
        NOHIST_CHECKED,
        CLOSE_REFUSED,
        DRIFT_EVENTS,
        MAX_ABS,
        MAX_REL
    );
    pub fn bump(c: &AtomicU64) {
        c.fetch_add(1, Relaxed);
    }
    pub fn max_f(c: &AtomicU64, v: f64) {
        let _ = c.try_update(Relaxed, Relaxed, |old| {
            (v > f64::from_bits(old)).then(|| v.to_bits())
        });
    }
    pub fn report(force: bool) {
        if std::env::var("FUZZ_STATS").is_err() {
            return;
        }
        let n = CASES.load(Relaxed);
        if !force && !n.is_multiple_of(50) {
            return;
        }
        let g = |c: &AtomicU64| c.load(Relaxed);
        eprintln!(
            "FUZZ_STATS cases={n} cmp_exact={} cmp_tol_allowed_but_exact={} cmp_tol_used={} \
             cmp_lib_stripped={} rt_run={} rt_skip_refused={} rt_skip_coalesced={} \
             ledger_first={} ledger_revisit={} fwd_depth_drop={} nohist_checked={} \
             close_refused={} drift_events={} max_abs={:e} max_rel={:e} lock_geo_checked={} \
             lock_geo_skipped={}",
            g(&CMP_EXACT),
            g(&CMP_TOL_ALLOWED_BUT_EXACT),
            g(&CMP_TOL_USED),
            g(&CMP_STRIPPED),
            g(&RT_RUN),
            g(&RT_SKIP_REFUSED),
            g(&RT_SKIP_COALESCED),
            g(&LEDGER_FIRST),
            g(&LEDGER_REVISIT),
            g(&FWD_DEPTH_DROP),
            g(&NOHIST_CHECKED),
            g(&CLOSE_REFUSED),
            g(&DRIFT_EVENTS),
            f64::from_bits(g(&MAX_ABS)),
            f64::from_bits(g(&MAX_REL)),
            crate::lock_oracle::GEO_CHECKED.load(Relaxed),
            crate::lock_oracle::GEO_SKIPPED.load(Relaxed),
        );
    }
}

/// A document as `save` writes it, parsed: the manifest, and every other
/// entry (the geometry buffers) as bytes.
#[derive(Clone, PartialEq)]
struct Saved {
    manifest: serde_json::Value,
    blobs: std::collections::BTreeMap<String, Vec<u8>>,
}

impl Saved {
    fn of(doc: &Document) -> Saved {
        use std::io::Read;
        let mut zip =
            zip::ZipArchive::new(std::io::Cursor::new(doc.save())).expect("save is a zip");
        let mut manifest = serde_json::Value::Null;
        let mut blobs = std::collections::BTreeMap::new();
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).expect("entry");
            let name = file.name().expect("name").to_string();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).expect("entry reads");
            if name == "manifest.json" {
                manifest = serde_json::from_slice(&bytes).expect("manifest is json");
            } else {
                blobs.insert(name, bytes);
            }
        }
        Saved { manifest, blobs }
    }

    /// The same document without the `hew.library` provenance attribute
    /// on the listed `(table, sid)` rows, the whole attribute there. Those
    /// are the rows `stamp_library_source` wrote outside the history on
    /// purpose ("undoing model work should never un-label a library
    /// source"); every other row keeps its attribute. Only the `attrs` of
    /// an object, group, component or instance row is touched, never a
    /// client dictionary that holds a key of that name.
    ///
    /// Newer-build data on those rows is compared like any other: the
    /// stamp is left out of the fingerprint that decides whether `tied`
    /// data is written, so whether a save holds it follows from the
    /// history depth alone.
    fn without_library(&self, rows: &std::collections::BTreeSet<(String, u64)>) -> Saved {
        let mut out = self.clone();
        for table in ["objects", "groups", "components", "instances"] {
            if let Some(serde_json::Value::Array(rows_of_table)) = out.manifest.get_mut(table) {
                for row in rows_of_table {
                    let sid = row.get("sid").and_then(serde_json::Value::as_u64);
                    if !sid.is_some_and(|sid| rows.contains(&(table.to_string(), sid))) {
                        continue;
                    }
                    if let Some(serde_json::Value::Object(attrs)) = row.get_mut("attrs") {
                        attrs.remove("hew.library");
                        if attrs.is_empty()
                            && let Some(r) = row.as_object_mut()
                        {
                            r.remove("attrs");
                        }
                    }
                }
            }
        }
        out
    }
}

/// One cell of a geometry buffer: an integer or flag field (exact), or a
/// float (compared within the drift epsilon).
enum Tok {
    Raw(Vec<u8>),
    Flt(f64),
}

/// A face of a geometry buffer, split so the parts a float drift can
/// reorder (which vertex a loop starts at, the vertex and face tables'
/// order: the format sorts them by a bit-exact comparison) can be matched
/// by value.
struct FaceP {
    /// Material, UV frame, surface.
    pre: Vec<Tok>,
    outer: Vec<u32>,
    holes: Vec<Vec<u32>>,
    /// The stored plane (normal, offset), when the face stores one rather
    /// than leaving the reader to refit it from the outer loop.
    plane: Option<[f64; 4]>,
    /// Everything stored per edge (outer edges, then each hole's), by edge.
    edges: Vec<Vec<Tok>>,
    /// Section flags, back paint, attribute dictionary, blend tag.
    post: Vec<Tok>,
}

struct BufP {
    head: Vec<Tok>,
    verts: Vec<[f64; 3]>,
    faces: Vec<FaceP>,
    /// The version-12 block list after the faces: the count, then each
    /// block's tag, length and payload. Empty for version 11. Holds no
    /// floats, so it compares exactly.
    blocks: Vec<Tok>,
}

/// Reads a geometry buffer (HEW_FILE_FORMAT.md section 3.1, versions 11
/// and 12), `None` if it does not parse to its last byte as that layout (the caller
/// then compares the bytes exactly).
fn parse_buffer(b: &[u8]) -> Option<BufP> {
    struct R<'a> {
        b: &'a [u8],
        at: usize,
        out: Vec<Tok>,
    }
    impl R<'_> {
        fn raw(&mut self, n: usize) -> Option<&[u8]> {
            let s = self.b.get(self.at..self.at.checked_add(n)?)?;
            self.at += n;
            self.out.push(Tok::Raw(s.to_vec()));
            Some(s)
        }
        fn u8(&mut self) -> Option<u8> {
            Some(self.raw(1)?[0])
        }
        fn u32(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.raw(4)?.try_into().ok()?))
        }
        fn f64s(&mut self, n: usize) -> Option<()> {
            for _ in 0..n {
                let s = self.b.get(self.at..self.at.checked_add(8)?)?;
                self.at += 8;
                self.out
                    .push(Tok::Flt(f64::from_le_bytes(s.try_into().ok()?)));
            }
            Some(())
        }
        /// A flag byte followed, when set, by `n` floats.
        fn flagged(&mut self, n: usize) -> Option<bool> {
            let f = self.u8()? == 1;
            if f {
                self.f64s(n)?;
            }
            Some(f)
        }
        /// The cells read since `mark`.
        fn since(&mut self, mark: usize) -> Vec<Tok> {
            self.out.split_off(mark)
        }
        fn loop_of(&mut self, n: usize) -> Option<Vec<u32>> {
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                v.push(self.u32()?);
            }
            self.out.truncate(self.out.len() - n);
            Some(v)
        }
    }
    let mut r = R {
        b,
        at: 0,
        out: Vec::new(),
    };
    if r.raw(4)? != b"HEWG" {
        return None;
    }
    let version = r.u32()?;
    if !matches!(version, 11 | 12) {
        return None;
    }
    r.u8()?;
    r.u32()?;
    r.u8()?;
    let n = r.u32()? as usize;
    let head = r.since(0);
    let mut verts = Vec::with_capacity(n);
    for _ in 0..n {
        let m = r.out.len();
        r.f64s(3)?;
        let t = r.since(m);
        let f = |i: usize| match t[i] {
            Tok::Flt(x) => x,
            Tok::Raw(_) => f64::NAN,
        };
        verts.push([f(0), f(1), f(2)]);
    }
    let count = r.u32()?;
    r.out.clear();
    let mut faces = Vec::new();
    for _ in 0..count {
        r.u32()?;
        r.flagged(8)?;
        let payload = match r.u8()? {
            0 => 0,
            1 | 4 => 7,
            2 => 4,
            3 => 8,
            _ => return None,
        };
        r.f64s(payload)?;
        let pre = r.since(0);
        let k = r.u32()? as usize;
        r.out.clear();
        let outer = r.loop_of(k)?;
        let nholes = r.u32()?;
        r.out.clear();
        let mut holes = Vec::new();
        for _ in 0..nholes {
            let j = r.u32()? as usize;
            r.out.clear();
            holes.push(r.loop_of(j)?);
        }
        let edge_count = k + holes.iter().map(Vec::len).sum::<usize>();
        let mut edges: Vec<Vec<Tok>> = (0..edge_count).map(|_| Vec::new()).collect();
        r.flagged(4)?;
        let plane_cells = r.since(0);
        let plane = match plane_cells.as_slice() {
            [_, Tok::Flt(a), Tok::Flt(b), Tok::Flt(c), Tok::Flt(d)] => Some([*a, *b, *c, *d]),
            _ => None,
        };
        let mut post = Vec::new();
        // soft edges, circle claims, polygon claims: a flag, then per edge
        for section in 0..3 {
            let on = r.u8()? == 1;
            post.extend(r.since(0));
            if on {
                for e in edges.iter_mut() {
                    if section == 0 {
                        r.u8()?;
                    } else {
                        r.flagged(4)?;
                    }
                    e.extend(r.since(0));
                }
            }
        }
        if r.u8()? == 1 {
            r.u32()?;
        }
        post.extend(r.since(0));
        if r.u8()? == 1 {
            let l = r.u32()? as usize;
            r.raw(l)?;
        }
        post.extend(r.since(0));
        let on = r.u8()? == 1;
        post.extend(r.since(0));
        if on {
            for e in edges.iter_mut() {
                if r.u8()? == 1 {
                    let l = r.u32()? as usize;
                    r.raw(l)?;
                }
                e.extend(r.since(0));
            }
        }
        let on = r.u8()? == 1;
        post.extend(r.since(0));
        if on {
            for e in edges.iter_mut() {
                r.u8()?;
                e.extend(r.since(0));
            }
        }
        if r.u8()? == 1 {
            r.u32()?;
            r.u8()?;
            r.u8()?;
        }
        post.extend(r.since(0));
        faces.push(FaceP {
            pre,
            outer,
            holes,
            plane,
            edges,
            post,
        });
    }
    r.out.clear();
    if version == 12 {
        let count = r.u32()?;
        let mut previous: Option<[u8; 4]> = None;
        for _ in 0..count {
            let tag: [u8; 4] = r.raw(4)?.try_into().ok()?;
            if previous.is_some_and(|p| p >= tag) {
                return None;
            }
            previous = Some(tag);
            let len = u64::from_le_bytes(r.raw(8)?.try_into().ok()?);
            r.raw(usize::try_from(len).ok()?)?;
        }
    }
    let blocks = r.since(0);
    (r.at == b.len()).then_some(BufP {
        head,
        verts,
        faces,
        blocks,
    })
}

fn toks_close(a: &[Tok], b: &[Tok]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (Tok::Raw(m), Tok::Raw(n)) => m == n,
            (Tok::Flt(m), Tok::Flt(n)) => close_enough(*m, *n),
            _ => false,
        })
}

fn pos_close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| close_enough(a[i], b[i]))
}

/// Whether loop `la` of `a` is loop `lb` of `b` started at another vertex:
/// the same cycle of positions in the same winding, with the same per-edge
/// cells (`ea`/`eb` hold this loop's edges).
fn loops_close(
    a: &BufP,
    la: &[u32],
    ea: &[Vec<Tok>],
    b: &BufP,
    lb: &[u32],
    eb: &[Vec<Tok>],
) -> bool {
    let k = la.len();
    k == lb.len()
        && (0..k.max(1)).any(|r| {
            (0..k).all(|i| {
                let j = (i + r) % k;
                match (a.verts.get(la[i] as usize), b.verts.get(lb[j] as usize)) {
                    (Some(&p), Some(&q)) => pos_close(p, q) && toks_close(&ea[i], &eb[j]),
                    _ => false,
                }
            })
        })
}

/// The plane a face resolves to: the stored one, or the one the reader
/// refits from the outer loop (the Newell normal through the loop's
/// positions).
fn resolved_plane(buf: &BufP, f: &FaceP) -> Option<[f64; 4]> {
    if f.plane.is_some() {
        return f.plane;
    }
    let pts: Vec<[f64; 3]> = f
        .outer
        .iter()
        .map(|&i| buf.verts.get(i as usize).copied())
        .collect::<Option<_>>()?;
    let mut n = [0.0f64; 3];
    for (i, p) in pts.iter().enumerate() {
        let q = pts[(i + 1) % pts.len()];
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len == 0.0 || !len.is_finite() {
        return None;
    }
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let p = pts[0];
    Some([n[0], n[1], n[2], n[0] * p[0] + n[1] * p[1] + n[2] * p[2]])
}

/// Two faces are the same up to drift when: material, UV frame, surface
/// claim (kind and payload), flags, attribute dictionaries, crease and
/// blend tags are equal (floats within epsilon, everything else exact; a
/// surface claim one side lost is a difference); the outer loops are one
/// cycle of positions, each hole matches one hole by value, per-edge cells
/// travelling with their edges; and the resolved planes agree (a plane the
/// writer stores on one side and leaves to the reader's refit on the other
/// is compared as a value, since the flag follows a bit-exact test).
fn faces_close(a: &BufP, fa: &FaceP, b: &BufP, fb: &FaceP) -> bool {
    if !toks_close(&fa.pre, &fb.pre)
        || !toks_close(&fa.post, &fb.post)
        || fa.holes.len() != fb.holes.len()
        || fa.edges.len() != fb.edges.len()
    {
        return false;
    }
    match (&fa.plane, &fb.plane) {
        (Some(x), Some(y)) => {
            if !(0..4).all(|i| close_enough(x[i], y[i])) {
                return false;
            }
        }
        (None, None) => {}
        _ => match (resolved_plane(a, fa), resolved_plane(b, fb)) {
            (Some(x), Some(y)) if (0..4).all(|i| close_enough(x[i], y[i])) => {}
            _ => return false,
        },
    }
    let (ka, kb) = (fa.outer.len(), fb.outer.len());
    if !loops_close(a, &fa.outer, &fa.edges[..ka], b, &fb.outer, &fb.edges[..kb]) {
        return false;
    }
    let slices = |f: &FaceP, k: usize| -> Vec<(usize, usize)> {
        let mut at = k;
        f.holes
            .iter()
            .map(|h| {
                let s = (at, at + h.len());
                at += h.len();
                s
            })
            .collect()
    };
    let (sa, sb) = (slices(fa, ka), slices(fb, kb));
    let mut free = vec![true; sb.len()];
    fa.holes.iter().zip(&sa).all(|(ha, &(a0, a1))| {
        let hit = (0..sb.len()).find(|&i| {
            free[i]
                && loops_close(
                    a,
                    ha,
                    &fa.edges[a0..a1],
                    b,
                    &fb.holes[i],
                    &fb.edges[sb[i].0..sb[i].1],
                )
        });
        match hit {
            Some(i) => {
                free[i] = false;
                true
            }
            None => false,
        }
    })
}

/// Whether two geometry buffers hold the same object up to float drift:
/// the same header, the same block list, the same vertex positions and the same faces (matched
/// by value, since drift can reorder the tables the format sorts by a
/// bit-exact comparison and move where a loop starts), each face with the
/// same loops (as cycles of positions), per-edge flags and payloads.
fn buffers_close(x: &[u8], y: &[u8]) -> Option<bool> {
    let (a, b) = (parse_buffer(x)?, parse_buffer(y)?);
    if !toks_close(&a.head, &b.head)
        || !toks_close(&a.blocks, &b.blocks)
        || a.verts.len() != b.verts.len()
        || a.faces.len() != b.faces.len()
    {
        return Some(false);
    }
    let mut free = vec![true; b.verts.len()];
    for p in &a.verts {
        let hit = (0..b.verts.len()).find(|&i| free[i] && pos_close(*p, b.verts[i]));
        match hit {
            Some(i) => free[i] = false,
            None => return Some(false),
        }
    }
    let mut free = vec![true; b.faces.len()];
    for fa in &a.faces {
        let hit = (0..b.faces.len()).find(|&i| free[i] && faces_close(&a, fa, &b, &b.faces[i]));
        match hit {
            Some(i) => free[i] = false,
            None => return Some(false),
        }
    }
    Some(true)
}

/// The float drift tolerated across a component session close's
/// reconstruction (the pose composition and its inverse): absolute plus
/// relative, see [`close_enough`].
const DRIFT_EPS: f64 = crate::lock_oracle::FLOAT_EPS;

fn close_enough(a: f64, b: f64) -> bool {
    if a == b {
        return true;
    }
    let abs = (a - b).abs();
    let rel = abs / (1.0 + a.abs().max(b.abs()));
    if abs.is_nan() {
        return false;
    }
    let ok = abs <= DRIFT_EPS * (1.0 + a.abs().max(b.abs()));
    if ok {
        stats::max_f(&stats::MAX_ABS, abs);
        stats::max_f(&stats::MAX_REL, rel);
    }
    ok
}

/// The first difference between two manifests (or buffers): every key,
/// string, bool, integer and array length must match exactly and in order;
/// floats within `eps` when `tolerant`.
fn diff_json(
    a: &serde_json::Value,
    b: &serde_json::Value,
    tolerant: bool,
    at: &str,
) -> Option<String> {
    use serde_json::Value as V;
    match (a, b) {
        (V::Object(x), V::Object(y)) => {
            if x.len() != y.len() || x.keys().ne(y.keys()) {
                return Some(format!(
                    "{at}: keys {:?} vs {:?}",
                    x.keys().collect::<Vec<_>>(),
                    y.keys().collect::<Vec<_>>()
                ));
            }
            x.iter()
                .find_map(|(k, v)| diff_json(v, &y[k], tolerant, &format!("{at}.{k}")))
        }
        (V::Array(x), V::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{at}: length {} vs {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (u, v))| diff_json(u, v, tolerant, &format!("{at}[{i}]")))
        }
        (V::Number(x), V::Number(y)) if x.is_f64() && y.is_f64() => {
            let (u, v) = (
                x.as_f64().unwrap_or(f64::NAN),
                y.as_f64().unwrap_or(f64::NAN),
            );
            let same = if tolerant { close_enough(u, v) } else { u == v };
            (!same).then(|| format!("{at}: {u:e} vs {v:e}"))
        }
        _ => (a != b).then(|| format!("{at}: {a} vs {b}")),
    }
}

fn diff_saved(a: &Saved, b: &Saved, tolerant: bool) -> Option<String> {
    if let Some(d) = diff_json(&a.manifest, &b.manifest, tolerant, "manifest") {
        return Some(d);
    }
    if a.blobs.keys().ne(b.blobs.keys()) {
        return Some(format!(
            "geometry entries {:?} vs {:?}",
            a.blobs.keys().collect::<Vec<_>>(),
            b.blobs.keys().collect::<Vec<_>>()
        ));
    }
    for (name, x) in &a.blobs {
        let y = &b.blobs[name];
        if x == y {
            continue;
        }
        if !tolerant {
            return Some(format!("{name}: bytes differ"));
        }
        match buffers_close(x, y) {
            Some(true) => {}
            Some(false) => {
                return Some(format!(
                    "{name}: not the same object within the drift (vertices, faces, loops or flags differ)"
                ));
            }
            None => {
                return Some(format!(
                    "{name}: bytes differ and the buffer does not parse as format 11 or 12"
                ));
            }
        }
    }
    None
}

/// What a history depth looked like: the document as saved, its
/// open-session stack (outermost first), and the ledger clock readings
/// when it was taken.
#[derive(Clone)]
struct Snap {
    saved: std::rc::Rc<Saved>,
    sessions: Vec<NodeId>,
    /// The ledger clock: drift events later than this can have moved it.
    epoch: u64,
    /// The document was holding a session re-baked by an undo of its
    /// close (see [`Ledger::tainted`]) when this was taken.
    tainted: bool,
}

/// An undo or redo crossed a component session close, whose undo the
/// kernel documents as a reconstruction (`DocAction::SessionClosed`): the
/// session's members were re-baked through the session pose. States at
/// depths above `open_depth` (the history index of the session's open)
/// may differ from older snapshots by float drift.
#[derive(Clone)]
struct Drift {
    epoch: u64,
    open_depth: usize,
}

/// The states this case has seen at each undo depth, on the lineage the
/// history now holds. A forward op at depth `d` drops everything deeper
/// (the redo stack was cleared), except that one that only entered or left
/// an edit sets it aside in [`Ledger::held`] (the redo stack stays, and a
/// redo steps back over the look); undo and redo only walk the lineage, so
/// every later visit to a recorded depth must find the same state with the
/// same sessions open: byte for byte (DEVELOPMENT.md rule 9: replay
/// restores the accepted state exactly), except
/// - past a component session close the walk itself crossed, after the
///   snapshot was taken: floats only, within [`DRIFT_EPS`]; everything
///   else (tree shape, names, tags, locks, attributes, ids, order) is
///   still exact;
/// - the `hew.library` stamp on the rows `stamp_library_source` wrote,
///   once the case has called it (written outside the history by design;
///   [`Saved::without_library`]).
#[derive(Default, Clone)]
struct Ledger {
    at: std::collections::BTreeMap<usize, Snap>,
    /// The step and op that recorded each history entry (index = depth - 1).
    made_by: std::collections::BTreeMap<usize, String>,
    clock: u64,
    /// The `(table, sid)` rows a library stamp wrote outside the history.
    stamped: std::collections::BTreeSet<(String, u64)>,
    drifts: Vec<Drift>,
    /// The history indices of component session opens whose session the
    /// document now holds re-baked by an undo of its close, so its members
    /// carry the reconstruction's drift. It lasts until the open itself is
    /// undone (which restores the members' pristine snapshots verbatim); a
    /// later redo of the open bakes fresh and drops it. A snapshot taken
    /// while tainted differs from a clean state at the same depth by drift
    /// alone, whichever order they were seen in.
    tainted: Vec<usize>,
    /// History entry kinds (undo stack then redo stack) per history
    /// generation, with the undo count.
    kinds: Option<(u64, usize, Vec<&'static str>)>,
    /// What each look recorded over a pending redo set aside, oldest first.
    held: Vec<Held>,
}

/// The part of a [`Ledger`] deeper than `base`, where a look was recorded
/// while there were entries to redo from there.
#[derive(Clone)]
struct Held {
    base: usize,
    at: std::collections::BTreeMap<usize, Snap>,
    made_by: std::collections::BTreeMap<usize, String>,
    drifts: Vec<Drift>,
}

/// History entries that only enter or leave an edit.
const LOOKS: [&str; 4] = [
    "edit-component",
    "finish-editing-component",
    "edit-group",
    "finish-editing-group",
];

impl Ledger {
    fn snap(&mut self, doc: &Document) -> Snap {
        self.clock += 1;
        Snap {
            saved: std::rc::Rc::new(Saved::of(doc)),
            sessions: doc.session_stack(),
            epoch: self.clock,
            tainted: self.tainted.iter().any(|&o| doc.undo_depth() > o),
        }
    }

    fn kinds(&mut self, doc: &Document) -> (usize, &[&'static str]) {
        let generation = doc.history_generation();
        if self.kinds.as_ref().is_none_or(|k| k.0 != generation) {
            let e = doc.history_entries();
            let list: Vec<&'static str> = e
                .undo
                .iter()
                .chain(e.redo.iter())
                .map(|x| x.kind.id)
                .collect();
            self.kinds = Some((generation, e.undo.len(), list));
        }
        let k = self.kinds.as_ref().expect("filled above");
        (k.1, &k.2)
    }

    /// The history index of the open that the component session close
    /// about to be undone (`undo`) or redone pairs with, if the entry is
    /// one.
    fn crossing(&mut self, doc: &Document, undo: bool) -> Option<usize> {
        let (u, kinds) = self.kinds(doc);
        let j = if undo { u.checked_sub(1)? } else { u };
        Self::open_of(&kinds[..j], kinds.get(j)?)
    }

    /// [`Ledger::crossing`] for an entry of kind `kind` over the entries
    /// `under`.
    fn open_of(under: &[&'static str], kind: &str) -> Option<usize> {
        if kind != "finish-editing-component" {
            return None;
        }
        let mut open: Vec<usize> = Vec::new();
        for (i, k) in under.iter().enumerate() {
            match *k {
                "edit-component" | "edit-group" => open.push(i),
                "finish-editing-component" | "finish-editing-group" => {
                    open.pop();
                }
                _ => {}
            }
        }
        open.pop()
    }

    /// Whether `now` (at history `depth`) is the state `seen` recorded
    /// there, allowing session-close drift where the path calls for it.
    fn agree(&self, seen: &Snap, now: &Snap, depth: usize) -> Result<(), String> {
        self.compare(seen, now, depth, true)
    }

    /// [`Ledger::agree`] for a step where nothing was re-baked (an op that
    /// recorded no history, an undo or redo with nothing pending): the
    /// bytes must be identical.
    fn agree_exact(&self, seen: &Snap, now: &Snap, depth: usize) -> Result<(), String> {
        self.compare(seen, now, depth, false)
    }

    fn compare(
        &self,
        seen: &Snap,
        now: &Snap,
        depth: usize,
        allow_drift: bool,
    ) -> Result<(), String> {
        if seen.sessions != now.sessions {
            return Err(format!(
                "the open sessions are {:?}, were {:?}",
                now.sessions, seen.sessions
            ));
        }
        // `stamp_library_source` wrote the library attribute of the rows it
        // touched outside the history, so the history can restore another
        // value over it (an update entry replays the stamp recorded when it
        // ran). Those rows, and only those, are compared without that
        // attribute; every other row, every other attribute and all
        // newer-build data exactly.
        // The update op's own undo/redo check compares the stamp exactly.
        let strip = !self.stamped.is_empty();
        let (a, b);
        let (x, y): (&Saved, &Saved) = if strip {
            stats::bump(&stats::CMP_STRIPPED);
            a = seen.saved.without_library(&self.stamped);
            b = now.saved.without_library(&self.stamped);
            (&a, &b)
        } else {
            (&seen.saved, &now.saved)
        };
        let tolerant = allow_drift
            && (seen.tainted
                || now.tainted
                || self
                    .drifts
                    .iter()
                    .any(|d| d.epoch > seen.epoch && d.open_depth < depth));
        if x == y {
            stats::bump(if tolerant {
                &stats::CMP_TOL_ALLOWED_BUT_EXACT
            } else {
                &stats::CMP_EXACT
            });
            return Ok(());
        }
        match diff_saved(x, y, tolerant) {
            None => {
                stats::bump(&stats::CMP_TOL_USED);
                Ok(())
            }
            Some(d) => Err(format!(
                "the document is not the state seen there before ({}; first difference {d})",
                if tolerant {
                    "floats compared within the session-close drift"
                } else {
                    "exact comparison"
                }
            )),
        }
    }

    /// A forward op moved the history from depth `d0` (whose state was
    /// `before`) to `d1` (now `after`), or changed the top entry in place.
    fn forward(&mut self, d0: usize, before: Snap, d1: usize, after: Snap, by: &str) {
        // The redo tail is gone, and with it every session open in it.
        let cut = if d1 > d0 { d0 } else { d1.min(d0) };
        self.drifts.retain(|d| d.open_depth < cut);
        self.tainted.retain(|&o| o < cut);
        if d1 > d0 {
            self.at.retain(|&k, _| k <= d0);
            self.at.insert(d0, before);
            self.made_by.retain(|&k, _| k < d0);
            for k in d0..d1 {
                self.made_by.insert(k, by.to_string());
            }
        } else {
            self.at.retain(|&k, _| k < d1.min(d0));
            self.made_by.retain(|&k, _| k < d1.min(d0));
        }
        self.at.insert(d1, after);
    }

    /// The forward op that moved the history from depth `d0`, with `redo0`
    /// entries to redo, to where `doc` is now: entering or leaving an edit
    /// must have left the redo entries alone, and anything else must have
    /// cleared them. A look sets the deeper states aside for the redo.
    fn check_redo_kept(&mut self, doc: &Document, d0: usize, redo0: usize) -> Result<(), String> {
        let (u, kinds) = self.kinds(doc);
        if u <= d0 {
            return Ok(());
        }
        let look = kinds[d0..u].iter().all(|k| LOOKS.contains(k));
        let want = if look { redo0 } else { 0 };
        if doc.redo_depth() != want {
            return Err(format!(
                "{redo0} entries to redo became {}, not {want}",
                doc.redo_depth()
            ));
        }
        if want == 0 {
            self.held.clear();
        } else {
            self.held.push(Held {
                base: d0,
                at: self.at.split_off(&(d0 + 1)),
                made_by: self.made_by.split_off(&d0),
                drifts: self
                    .drifts
                    .iter()
                    .filter(|d| d.open_depth >= d0)
                    .cloned()
                    .collect(),
            });
        }
        Ok(())
    }

    /// A redo took the document from `before` to `after` by stepping back
    /// over the looks recorded since the redone entry was undone. It must
    /// be the state seen there when the entry was made.
    fn redo_over_looks(
        &mut self,
        before: &Document,
        after: &Document,
        what: &str,
    ) -> Result<(), String> {
        let (d0, d1) = (before.undo_depth(), after.undo_depth());
        let entries = before.history_entries();
        let kinds: Vec<&'static str> = entries.undo.iter().map(|e| e.kind.id).collect();
        let base = d1.wrapping_sub(1);
        let over_looks = base < d0 && kinds[base..].iter().all(|k| LOOKS.contains(k));
        if !over_looks || after.redo_depth() + 1 != before.redo_depth() {
            return Err(format!(
                "{what}: redo moved the history (undo {d0}, redo {}) to (undo {d1}, redo {})",
                before.redo_depth(),
                after.redo_depth()
            ));
        }
        while let Some(held) = self.held.pop() {
            if held.base == base {
                self.at.split_off(&d1);
                self.at.extend(held.at);
                self.made_by.split_off(&base);
                self.made_by.extend(held.made_by);
                self.drifts.retain(|d| d.open_depth < base);
                self.drifts.extend(held.drifts);
                break;
            }
        }
        let drift = |ledger: &mut Ledger, open_depth: usize| {
            stats::bump(&stats::DRIFT_EVENTS);
            ledger.clock += 1;
            let epoch = ledger.clock;
            ledger.drifts.push(Drift { epoch, open_depth });
        };
        for i in (base..d0).rev() {
            if let Some(open_depth) = Self::open_of(&kinds[..i], kinds[i]) {
                drift(self, open_depth);
                self.tainted.push(open_depth);
            }
            self.tainted.retain(|&o| i > o);
        }
        if let Some(open_depth) = Self::open_of(&kinds[..base], entries.redo[0].kind.id) {
            drift(self, open_depth);
        }
        self.tainted.retain(|&o| d1 > o);
        self.visit(after, d1, what)
    }

    /// The document now sits at `depth` after an undo or redo: it must be
    /// the state seen there before, if any.
    fn visit(&mut self, doc: &Document, depth: usize, what: &str) -> Result<(), String> {
        let now = self.snap(doc);
        match self.at.get(&depth) {
            Some(seen) => {
                stats::bump(&stats::LEDGER_REVISIT);
                self.agree(seen, &now, depth).map_err(|e| {
                    format!(
                        "{what}: at history depth {depth} (entry above made by {}): {e}",
                        self.made_by.get(&depth).map_or("unknown", String::as_str)
                    )
                })
            }
            None => {
                stats::bump(&stats::LEDGER_FIRST);
                self.at.insert(depth, now);
                Ok(())
            }
        }
    }
}

/// One undo, with the history bookkeeping that must hold across it: the
/// undo stack shrinks by exactly one and the redo stack grows by one.
fn step_undo(doc: &mut Document, ledger: &mut Ledger, what: &str) -> Result<(), String> {
    let (u0, r0) = (doc.undo_depth(), doc.redo_depth());
    let crossing = ledger.crossing(doc, true);
    // Taken from the document itself: the ledger keeps the first state it
    // saw at a depth, which may predate the stamp.
    let deep = (!ledger.stamped.is_empty()).then(|| Saved::of(doc));
    doc.undo()
        .map_err(|e| format!("{what}: undo of entry {} refused: {e}", u0 - 1))?;
    if let Some(deep) = deep {
        let shallow = Saved::of(doc);
        if ledger
            .stamped
            .iter()
            .any(|row| newer_came_back(&deep, &shallow, row))
        {
            NEWER_CAME_BACK.set(NEWER_CAME_BACK.get() + 1);
        }
    }
    if let Some(open_depth) = crossing {
        stats::bump(&stats::DRIFT_EVENTS);
        let epoch = {
            ledger.clock += 1;
            ledger.clock
        };
        ledger.drifts.push(Drift { epoch, open_depth });
        ledger.tainted.push(open_depth);
    }
    ledger.tainted.retain(|&o| u0 - 1 > o);
    if (doc.undo_depth(), doc.redo_depth()) != (u0 - 1, r0 + 1) {
        return Err(format!(
            "{what}: undo moved the history (undo {u0}, redo {r0}) to (undo {}, redo {})",
            doc.undo_depth(),
            doc.redo_depth()
        ));
    }
    ledger.visit(doc, u0 - 1, what)
}

/// [`step_undo`]'s mirror.
fn step_redo(doc: &mut Document, ledger: &mut Ledger, what: &str) -> Result<(), String> {
    let (u0, r0) = (doc.undo_depth(), doc.redo_depth());
    let crossing = ledger.crossing(doc, false);
    let looked = (!ledger.held.is_empty()).then(|| doc.clone());
    doc.redo()
        .map_err(|e| format!("{what}: redo of entry {u0} refused: {e}"))?;
    if let Some(before) = looked
        && doc.undo_depth() != u0 + 1
    {
        return ledger.redo_over_looks(&before, doc, what);
    }
    if let Some(open_depth) = crossing {
        stats::bump(&stats::DRIFT_EVENTS);
        ledger.clock += 1;
        let epoch = ledger.clock;
        ledger.drifts.push(Drift { epoch, open_depth });
    }
    ledger.tainted.retain(|&o| u0 + 1 > o);
    if (doc.undo_depth(), doc.redo_depth()) != (u0 + 1, r0 - 1) {
        return Err(format!(
            "{what}: redo moved the history (undo {u0}, redo {r0}) to (undo {}, redo {})",
            doc.undo_depth(),
            doc.redo_depth()
        ));
    }
    ledger.visit(doc, u0 + 1, what)
}

/// For a forward op that recorded `d1 - d0` undo entries: undoing exactly
/// those lands on the state (and open sessions) the op started from, and
/// redoing them lands on the state it left. Covers session open and close
/// and every op applied inside an open session, not only drawing.
fn check_op_round_trip(
    doc: &mut Document,
    ledger: &mut Ledger,
    before: &Snap,
    d0: usize,
    step: usize,
    op: &Op,
) -> Result<(), TestCaseError> {
    let d1 = doc.undo_depth();
    let after = ledger.snap(doc);
    let fail = |m: String| TestCaseError::fail(format!("step {step} ({op:?}): {m}"));
    stats::bump(&stats::RT_RUN);
    for _ in d0..d1 {
        step_undo(doc, ledger, "op round trip").map_err(&fail)?;
    }
    let back = ledger.snap(doc);
    ledger
        .agree(before, &back, d0)
        .map_err(|e| fail(format!("undoing the op's {} entries: {e}", d1 - d0)))?;
    for _ in d0..d1 {
        step_redo(doc, ledger, "op round trip").map_err(&fail)?;
    }
    let again = ledger.snap(doc);
    ledger
        .agree(&after, &again, d1)
        .map_err(|e| fail(format!("redoing the op's entries: {e}")))?;
    Ok(())
}

/// The whole history, unwound and replayed twice (modeled on
/// `document_fuzz`'s round trip). Redoing what the ops left pending on a
/// copy gives the state every full replay must land on; the unwind must
/// land on `seed_bottom`, what unwinding only the seed boxes leaves
/// (computed before any op ran); each depth on the way must match what the
/// case saw there; every undo and redo must succeed.
fn full_round_trip(
    doc: &Document,
    ledger: &mut Ledger,
    seed_bottom: &Snap,
    label: &str,
) -> Result<(), TestCaseError> {
    // The walks below run on copies: what they cross is theirs, not the
    // document's, and the second pass starts from its own crossings.
    let (base_drifts, base_taint) = (ledger.drifts.len(), ledger.tainted.clone());
    if ledger.held.is_empty() {
        let out = full_round_trip_walks(doc, ledger, seed_bottom, label, base_drifts);
        ledger.drifts.truncate(base_drifts);
        ledger.tainted = base_taint;
        return out;
    }
    // Over a look the walks move what was set aside, which the document's
    // own next steps still need.
    let kept = ledger.clone();
    let out = full_round_trip_walks(doc, ledger, seed_bottom, label, base_drifts);
    let clock = ledger.clock;
    *ledger = kept;
    ledger.clock = clock;
    out
}

fn full_round_trip_walks(
    doc: &Document,
    ledger: &mut Ledger,
    seed_bottom: &Snap,
    label: &str,
    base_drifts: usize,
) -> Result<(), TestCaseError> {
    let fail = |m: String| TestCaseError::fail(format!("{label}: {m}"));
    let mut doc = doc.clone();
    let mut built = doc.clone();
    let kept_taint = ledger.tainted.clone();
    let kept = (!ledger.held.is_empty()).then(|| ledger.clone());
    while built.can_redo() {
        step_redo(&mut built, ledger, "pending redo").map_err(&fail)?;
    }
    let built_snap = ledger.snap(&built);
    if let Some(kept) = kept {
        let clock = ledger.clock;
        *ledger = kept;
        ledger.clock = clock;
    }
    ledger.drifts.truncate(base_drifts);
    ledger.tainted = kept_taint;
    let built_depth = built.undo_depth();
    drop(built);

    for pass in ["first", "second"] {
        ledger.drifts.truncate(base_drifts);
        while doc.can_undo() {
            step_undo(&mut doc, ledger, &format!("{pass} unwind")).map_err(&fail)?;
        }
        let bottom = ledger.snap(&doc);
        ledger.agree(seed_bottom, &bottom, 0).map_err(|e| {
            fail(format!(
                "{pass} full undo did not reproduce what unwinding only the seed boxes leaves: {e}"
            ))
        })?;
        while doc.can_redo() {
            step_redo(&mut doc, ledger, &format!("{pass} replay")).map_err(&fail)?;
        }
        let top = ledger.snap(&doc);
        ledger.agree(&built_snap, &top, built_depth).map_err(|e| {
            fail(format!(
                "{pass} full redo did not reproduce the state the ops built: {e}"
            ))
        })?;
    }
    Ok(())
}

/// What the lock oracle needs from before a step.
struct LockPre {
    frozen: Vec<lock_oracle::Frozen>,
    /// The instance a component open would enter, its definition and pose.
    open: Option<(InstanceId, kernel::ComponentId, Transform)>,
    /// The instance whose component session a close would end, and its
    /// definition.
    close: Option<(InstanceId, kernel::ComponentId)>,
    /// What a deep Make Unique about to fork a locked placement is held
    /// to.
    deep_fork: Option<lock_oracle::DeepFork>,
}

fn lock_pre(doc: &Document, op: &Op) -> LockPre {
    let open = match *op {
        Op::OpenComponentSession { sel } => pick(&doc.instance_ids(), sel)
            .and_then(|i| Some((i, doc.instance_def(i)?, doc.instance_pose(i)?))),
        _ => None,
    };
    let close = match (op, doc.session_stack().last()) {
        (Op::CloseSession, Some(&NodeId::Instance(i))) => {
            doc.explode_session_component().map(|d| (i, d))
        }
        _ => None,
    };
    let deep_fork = match *op {
        Op::MakeUniqueByPath {
            sel,
            cascade,
            deep: true,
        } => {
            let paths = instance_paths(doc);
            (!paths.is_empty())
                .then(|| &paths[sel % paths.len()])
                .and_then(|path| {
                    let (&first, &last) = (path.first()?, path.last()?);
                    if !doc.node_locked(NodeId::Instance(last)) {
                        return None;
                    }
                    let repointed = if cascade { first } else { last };
                    let old = doc.instance_def(last)?;
                    Some(lock_oracle::DeepFork::before(doc, old, repointed))
                })
        }
        _ => None,
    };
    LockPre {
        frozen: lock_oracle::frozen_snapshot(doc),
        open,
        close,
        deep_fork,
    }
}

/// The lock oracle after a forward step (see the module comment); `before`
/// is the open-session stack the step started from.
fn lock_check(
    doc: &Document,
    pre: &LockPre,
    op: &Op,
    before: &[NodeId],
    poses: &std::collections::BTreeMap<InstanceId, Transform>,
) -> Result<(), String> {
    let after = doc.session_stack();
    let kind = match (op, pre.open, pre.close) {
        (Op::OpenComponentSession { .. }, Some((instance, def, pose)), _)
            if after.len() == before.len() + 1
                && after.last() == Some(&NodeId::Instance(instance)) =>
        {
            lock_oracle::StepKind::SessionOpen {
                instance,
                def,
                pose,
            }
        }
        (Op::CloseSession, _, Some((instance, def))) if after.len() + 1 == before.len() => {
            lock_oracle::StepKind::SessionClose {
                instance,
                def,
                pose: poses.get(&instance).copied(),
            }
        }
        (Op::MakeUnique { .. } | Op::MakeUniqueByPath { .. } | Op::UnlinkPlacement { .. }, ..) => {
            match &pre.deep_fork {
                Some(fork) => lock_oracle::StepKind::DeepMakeUnique { fork },
                None => lock_oracle::StepKind::MakeUnique,
            }
        }
        (Op::Lock { locked: false, .. } | Op::UnlockAll, ..) => lock_oracle::StepKind::Unlock,
        _ => lock_oracle::StepKind::Edit,
    };
    lock_oracle::check_frozen_kept(doc, &pre.frozen, kind)
}

fn run_case(boxes: usize, ops: Vec<Op>) -> Result<(), TestCaseError> {
    carry_oracle::reset();
    // A case that failed after a stamp left its rows behind.
    take_stamped_rows();
    stats::bump(&stats::CASES);
    stats::report(false);
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let mut ledger = Ledger::default();
    for i in 0..boxes {
        add_box(&mut doc, 3.0 * i as f64);
    }
    // What undoing only the seed boxes leaves (their sketches stay): an
    // independent state for the end-of-case unwind to land on.
    let mut seed_bottom = {
        let mut seed = doc.clone();
        while seed.can_undo() {
            seed.undo()
                .map_err(|e| TestCaseError::fail(format!("unwinding the seed boxes: {e}")))?;
        }
        ledger.snap(&seed)
    };
    let seeded = ledger.snap(&doc);
    ledger.at.insert(doc.undo_depth(), seeded);
    let mut poses = std::collections::BTreeMap::new();
    for (step, op) in ops.iter().enumerate() {
        let mut before = (doc.state_hash(), doc.history_generation());
        let snap0 = ledger.snap(&doc);
        let (d0, redo0) = (doc.undo_depth(), doc.redo_depth());
        for i in doc.instance_ids() {
            if let Some(p) = doc.instance_pose(i) {
                poses.insert(i, p);
            }
        }
        LAST_STEP_BEFORE.set(None);
        let looked =
            (matches!(op, Op::Redo) && redo0 > 0 && !ledger.held.is_empty()).then(|| doc.clone());
        let pre = lock_pre(&doc, op);
        // An undo or redo that crosses a component session close
        // reconstructs the session (see `Drift`).
        let crossing = match op {
            Op::Undo if doc.can_undo() => ledger.crossing(&doc, true),
            Op::Redo if doc.can_redo() => ledger.crossing(&doc, false),
            _ => None,
        };
        apply(&mut doc, op)
            .map_err(|e| TestCaseError::fail(format!("step {step} ({op:?}): {e}")))?;
        // A probe that sets or clears newer data replaces the document with
        // one loaded from the edited bytes, with no history: the ledger
        // starts over on it, and so does what a full unwind must land on.
        let replaced = matches!(
            op,
            Op::Probe(carry_oracle::ProbeOp::Set { .. } | carry_oracle::ProbeOp::Clear { .. })
        ) && doc.undo_depth() == 0
            && doc.redo_depth() == 0;
        if replaced {
            ledger = Ledger::default();
            seed_bottom = ledger.snap(&doc);
            ledger.at.insert(0, seed_bottom.clone());
        } else {
            let fail = |m: String| TestCaseError::fail(format!("step {step} ({op:?}): {m}"));
            if matches!(op, Op::UpdateFromItem { .. }) {
                // `stamp_library_source` ran inside the op, outside the
                // history: older snapshots no longer hold the library stamp.
                ledger.stamped.extend(take_stamped_rows());
            }
            let looked = looked.filter(|_| doc.undo_depth() != d0 + 1);
            if let Some(open_depth) = crossing
                && doc.undo_depth() != d0
                && looked.is_none()
            {
                stats::bump(&stats::DRIFT_EVENTS);
                ledger.clock += 1;
                let epoch = ledger.clock;
                ledger.drifts.push(Drift { epoch, open_depth });
                if matches!(op, Op::Undo) {
                    ledger.tainted.push(open_depth);
                }
            }
            ledger.tainted.retain(|&o| doc.undo_depth() > o);
            // History coherence: undo and redo walk the lineage the ledger
            // holds; a forward op that recorded entries replaces its tail.
            let d1 = doc.undo_depth();
            match op {
                _ if let Some(before) = &looked => {
                    ledger
                        .redo_over_looks(before, &doc, "redo")
                        .map_err(&fail)?;
                }
                Op::Undo | Op::Redo => {
                    let (want, what) = match op {
                        Op::Undo => (d0.saturating_sub(1), "undo"),
                        _ => (d0 + 1, "redo"),
                    };
                    if d1 != d0 {
                        if d1 != want {
                            return Err(fail(format!("{what} moved the undo depth {d0} to {d1}")));
                        }
                        ledger.visit(&doc, d1, what).map_err(&fail)?;
                    } else {
                        let now = ledger.snap(&doc);
                        ledger.agree_exact(&snap0, &now, d0).map_err(|e| {
                            fail(format!(
                                "{what} with nothing pending changed the document: {e}"
                            ))
                        })?;
                    }
                }
                _ => {
                    let after = ledger.snap(&doc);
                    if doc.history_generation() != before.1 {
                        if d1 < d0 {
                            stats::bump(&stats::FWD_DEPTH_DROP);
                        }
                        ledger.check_redo_kept(&doc, d0, redo0).map_err(&fail)?;
                        ledger.forward(
                            d0,
                            snap0.clone(),
                            d1,
                            after,
                            &format!("step {step} ({op:?})"),
                        );
                    } else {
                        // Nothing recorded: nothing may have changed (the
                        // library stamp, which the ledger knows of, aside).
                        stats::bump(&stats::NOHIST_CHECKED);
                        ledger.agree_exact(&snap0, &after, d0).map_err(|e| {
                            fail(format!(
                                "an op that recorded no history changed the document: {e}"
                            ))
                        })?;
                    }
                }
            }
            if !matches!(op, Op::Undo | Op::Redo | Op::Probe(_)) {
                lock_check(&doc, &pre, op, &snap0.sessions, &poses).map_err(&fail)?;
            }
        }
        if let Some(last) = LAST_STEP_BEFORE.take() {
            before = last;
        }
        check_one_step(&mut doc, before, step, op)?;
        if !matches!(op, Op::Undo | Op::Redo) && !replaced {
            if doc.undo_depth() > d0 {
                check_op_round_trip(&mut doc, &mut ledger, &snap0, d0, step, op)?;
            } else if doc.history_generation() != before.1 {
                stats::bump(&stats::RT_SKIP_COALESCED);
            } else {
                stats::bump(&stats::RT_SKIP_REFUSED);
            }
        }
        check_reopens(&doc, step, op)?;
        check_sibling_render(&doc, step, op)?;
        // The carry oracle (D29): the saved bytes against what the file the
        // document was loaded from carried, then the masked branch with
        // the next ops applied to the masked copy.
        let carry =
            |e: String| TestCaseError::fail(format!("step {step} ({op:?}): carry oracle: {e}"));
        carry_oracle::check_main(&doc).map_err(carry)?;
        carry_oracle::check_branch(&doc, &mut |m| {
            let next = ops
                .iter()
                .skip(step + 1)
                .filter(|o| !matches!(o, Op::Probe(_) | Op::Undo | Op::Redo));
            for next in next.take(2) {
                apply(m, next)?;
            }
            // A save is taken between sessions.
            while !m.session_stack().is_empty() {
                let open = m.session_stack().len();
                let _ = m.close_innermost_session();
                if m.session_stack().len() >= open {
                    break;
                }
            }
            Ok(())
        })
        .map_err(carry)?;
        // The masked branch ran ops on its own copy: any library stamps it
        // wrote are not the document's.
        take_stamped_rows();
    }
    // The whole history, sessions still open as the ops left them.
    full_round_trip(
        &doc,
        &mut ledger,
        &seed_bottom,
        "end of ops (sessions as left)",
    )?;
    // Close whatever is still open: the close itself is an op that can
    // corrupt the tree, and the result must reopen too. A close the kernel
    // refuses is counted, the reopen check still runs on the document as
    // it stands, and the last round trip is labeled for what it holds.
    let mut closed_all = true;
    while !doc.session_stack().is_empty() {
        let sessions0 = doc.session_stack();
        let snap0 = ledger.snap(&doc);
        let (d0, redo0) = (doc.undo_depth(), doc.redo_depth());
        for i in doc.instance_ids() {
            if let Some(p) = doc.instance_pose(i) {
                poses.insert(i, p);
            }
        }
        let pre = lock_pre(&doc, &Op::CloseSession);
        let _ = doc.close_innermost_session();
        if doc.session_stack().len() >= sessions0.len() {
            closed_all = false;
            stats::bump(&stats::CLOSE_REFUSED);
            break;
        }
        let d1 = doc.undo_depth();
        let after = ledger.snap(&doc);
        ledger
            .check_redo_kept(&doc, d0, redo0)
            .map_err(|e| TestCaseError::fail(format!("end-of-case close: {e}")))?;
        ledger.forward(d0, snap0.clone(), d1, after, "the end-of-case close");
        lock_check(&doc, &pre, &Op::CloseSession, &sessions0, &poses)
            .map_err(|e| TestCaseError::fail(format!("end-of-case close: {e}")))?;
        check_op_round_trip(
            &mut doc,
            &mut ledger,
            &snap0,
            d0,
            ops.len(),
            &Op::CloseSession,
        )?;
        check_reopens(&doc, ops.len(), &Op::CloseSession)?;
    }
    if !closed_all {
        check_reopens(&doc, ops.len(), &Op::CloseSession)?;
    }
    full_round_trip(
        &doc,
        &mut ledger,
        &seed_bottom,
        if closed_all {
            "after closing sessions"
        } else {
            "a session refused to close"
        },
    )?;
    stats::report(false);
    Ok(())
}

proptest! {
    /// Random tree-shaping and session sequences never leave a document the
    /// loader refuses, and never trip the validator.
    #[test]
    fn structure_and_session_sequences_stay_reopenable(
        boxes in 3usize..6,
        ops in proptest::collection::vec(arb_op(), 1..40),
    ) {
        run_case(boxes, ops)?;
    }
}

/// Fuzz find: an object carrying a newer build's data is saved as a
/// version-12 geometry buffer, and a component session close leaves its
/// chamfered faces within the float drift of where they were. The drift
/// comparator has to read the block list to tell that from a lost object.
#[test]
fn a_carried_block_survives_a_drifting_session_close() {
    let chamfer = |flip| blend_ops::UnevenChamfer {
        pick: 0,
        size_frac: 0.05,
        ratio: 0.3,
        flip,
        side: 0,
        logical: false,
        picked: 0,
    };
    let ops = vec![
        Op::AddGuide {
            at: 0,
            line: false,
            dir: 0,
        },
        Op::InsertAsDefinition { sel: 0, key: 0 },
        Op::ChamferUneven {
            sel: 18046742112410118962,
            chamfer: chamfer(true),
        },
        Op::Probe(carry_oracle::ProbeOp::Set {
            owner: 3184492701439337152,
            what: 14353401583634758546,
            v: 0,
        }),
        Op::MakeComponent {
            sel: 7532950434238553198,
        },
        Op::OpenComponentSession { sel: 0 },
        Op::FaceBox {
            at: 0,
            detached: false,
        },
        Op::ChamferUneven {
            sel: 9824254469762489858,
            chamfer: chamfer(false),
        },
    ];
    run_case(3, ops).unwrap();
}

/// KB-41 (nightly fuzz): with a component, a group inside it, and a
/// component inside that group all open, the
/// innermost component's siblings render the OUTER frame's world objects through
/// the nested copy it holds, which the check did not expect.
#[test]
fn nested_component_group_component_renders_the_outer_frame_through_the_nested_copy() {
    let ops = vec![
        Op::Duplicate { sel: 0 },
        Op::Group {
            a: 772239617138806239,
            b: 9941832662847844180,
        },
        Op::MakeComponent {
            sel: 15742533718512779,
        },
        Op::MakeComponent {
            sel: 6736377549977266289,
        },
        Op::Explode { sel: 0 },
        Op::Undo,
        Op::Place {
            comp: 6095189737473883388,
        },
        Op::OpenComponentSession {
            sel: 2515554890444926613,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::OpenComponentSession { sel: 0 },
    ];
    run_case(4, ops).unwrap();
}

/// KB-41's first sighting (nightly fuzz): the same shape with a group
/// session closed earlier in the sequence.
#[test]
fn nested_component_group_component_after_a_closed_group_session() {
    let ops = vec![
        Op::Group {
            a: 26031354693265861,
            b: 5039752818948471677,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::Delete { sel: 0 },
        Op::CloseSession,
        Op::MakeComponent {
            sel: 3669795555711896687,
        },
        Op::Place { comp: 0 },
        Op::MakeComponent {
            sel: 5298141792758286970,
        },
        Op::OpenComponentSession {
            sel: 589821356543176086,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::OpenComponentSession { sel: 0 },
    ];
    run_case(3, ops).unwrap();
}

/// The nested copy sits INSIDE a surfaced member group of the innermost
/// component: the copy is not a top-level session node, but a sibling of
/// the inner component still renders the outer frame through it.
#[test]
fn nested_copy_inside_a_surfaced_group_renders_the_outer_frame() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let b1 = add_box(&mut doc, 0.0);
    let b2 = add_box(&mut doc, 3.0);
    let b3 = add_box(&mut doc, 6.0);
    // A = { G1 { b1, b2 } }, placed as a1.
    let (g1, _) = doc
        .group_nodes(&[NodeId::Object(b1), NodeId::Object(b2)])
        .expect("group");
    let (comp_a, a1, _) = doc
        .make_component(&[NodeId::Group(g1)])
        .expect("component A");
    // B = { G2 { a1, b3 } }, placed as b_inst.
    let (g2, _) = doc
        .group_nodes(&[NodeId::Instance(a1), NodeId::Object(b3)])
        .expect("group 2");
    let (_comp_b, b_inst, _) = doc
        .make_component(&[NodeId::Group(g2)])
        .expect("component B");
    // A second copy of A to edit; the check compares B's definition
    // rendering against the session, so B needs no sibling of its own.
    let (a2, _) = doc
        .place_instance(comp_a, Transform::translation(Vec3::new(0.0, 10.0, 0.0)))
        .expect("place A");
    doc.open_explode_session(a2).expect("open A");
    doc.open_group_session(g1).expect("open G1");
    doc.open_explode_session(b_inst).expect("open B");
    check_reopens(&doc, 0, &Op::CloseSession).unwrap();
    check_sibling_render(&doc, 0, &Op::CloseSession).unwrap();
}

/// A diagonal drawn across a box's side passes a corner of a face box
/// drawn against that side, so it lands as two collinear edges meeting at
/// that corner; a rectangle drawn later on the same side runs one edge from
/// that joint up to the box's top. One undo of the rectangle gives the
/// diagonal back as the two edges it was (the joint is not healed away),
/// and one redo draws the rectangle again. (The group session opens on
/// nothing, and the explode only adds an object; both are kept as found.)
#[test]
fn a_rectangle_from_the_joint_of_a_split_diagonal_undoes_exactly() {
    let ops = vec![
        Op::MakeComponent {
            sel: 78530323837611835,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::FaceBox {
            at: 180,
            detached: true,
        },
        Op::Line3D {
            a: 17466740122684460622,
            b: 326555661605004685,
            tilt: 2,
            detached: false,
        },
        Op::Explode { sel: 195343 },
        Op::FaceBox {
            at: 108,
            detached: true,
        },
        Op::Rect3D {
            a: 7346897907336210354,
            b: 16510158797029363534,
            flip: true,
        },
    ];
    run_case(3, ops).unwrap();
}

/// A line drawn while a group is open joins that group; the group is
/// wrapped in a component, the component opened, and the group ungrouped
/// there. The ungroup releases the line in the same step, recorded as a
/// compound, which the close did not read as an ungroup: the definition
/// lost its two boxes and the saved file reopened as another document.
/// (The deletion only steers which node the component wraps.)
#[test]
fn ungrouping_a_group_with_drawing_inside_a_component_keeps_its_boxes() {
    let ops = vec![
        Op::Group {
            a: 1532755200583974702,
            b: 254738634737828782,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::Line3D {
            a: 82041,
            b: 110069212956245947,
            tilt: 0,
            detached: false,
        },
        Op::DeleteMixed {
            a: 3314492634108337175,
            b: 0,
            guide: 0,
            note: 0,
            mask: 1,
            stale: false,
        },
        Op::CloseSession,
        Op::MakeComponent {
            sel: 4285098644335079408,
        },
        Op::OpenComponentSession { sel: 0 },
        Op::Ungroup { sel: 0 },
    ];
    run_case(3, ops).unwrap();
}

/// Fuzz find (OW-1): a plane draft rewrote the drawing a locked group holds
/// (the group's own lines on the plane). A frozen sketch takes no part in a
/// plane draft: the new drawing is separate from it, as from a frozen Object.
#[test]
fn a_plane_draft_leaves_a_locked_groups_drawing_alone() {
    let ops = vec![
        Op::Group {
            a: 1908474449339777841,
            b: 509374639357145375,
        },
        Op::Delete {
            sel: 4918931407275104233,
        },
        Op::InsertAsDefinition { sel: 0, key: 0 },
        Op::OpenGroupSession { sel: 0 },
        Op::FaceBox {
            at: 182,
            detached: false,
        },
        Op::DuplicateLinked {
            sel: 8090201386819040159,
        },
        Op::DeleteLinkedPlacement { sel: 0 },
        Op::CloseSession,
        Op::InsertAsDefinition {
            sel: 245807946417544745,
            key: 1,
        },
        Op::Lock {
            sel: 13016010298318116339,
            locked: true,
        },
        Op::Rect3D {
            a: 1505235401332051149,
            b: 6629831233827239613,
            flip: false,
        },
    ];
    run_case(3, ops).unwrap();
}

/// Fuzz find: a group holding a locked box is copied as a linked set, and
/// one of the two copies is deleted. The copy left behind becomes a plain
/// group again, so the locked box comes out of the shared shape as a new
/// Object. It is still locked, with its name, tags and shape: the lock
/// oracle reads that as the lock carried over, not as a frozen node deleted.
#[test]
fn a_locked_part_survives_its_set_turning_plain() {
    let ops = vec![
        Op::Duplicate { sel: 0 },
        Op::Group {
            a: 1092683716634947615,
            b: 7404981378812678266,
        },
        Op::Lock {
            sel: 4631545717330657277,
            locked: true,
        },
        Op::DuplicateLinked {
            sel: 5963565961606652284,
        },
        Op::Delete {
            sel: 1439616416049823810,
        },
    ];
    run_case(3, ops).unwrap();
}

#[test]
fn diag_lock_audit_exploded_seed() {
    let ops = vec![
        Op::Group {
            a: 86817080445296943,
            b: 12915479165621230482,
        },
        Op::WrapLinked {
            sel: 6755546744897516992,
        },
        Op::Lock {
            sel: 10726424748204414650,
            locked: true,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::Rect3D {
            a: 2850625110138380501,
            b: 4677056151294486377,
            flip: false,
        },
        Op::Duplicate {
            sel: 4131241289737267774,
        },
        Op::CloseSession,
        Op::Delete {
            sel: 78838371696440251,
        },
        Op::DuplicateLinked {
            sel: 8000612254452076029,
        },
        Op::DeleteMixed {
            a: 75920501175143899,
            b: 0,
            guide: 0,
            note: 0,
            mask: 3,
            stale: false,
        },
    ];
    run_case(4, ops).unwrap();
}

/// Fuzz find: ungrouping, inside an open component session, a member group
/// that holds drawing (the line drawn in its own session) records the
/// ungroup together with the drawing's release in one compound entry. The
/// close missed the released linked placement and object, so the
/// definition owned nodes it no longer listed, and the autosave bytes did
/// not reopen.
#[test]
fn ungroup_inside_a_component_session_autosaves_reopenably() {
    let ops = vec![
        Op::Group {
            a: 2132782872254391470,
            b: 9879182987081302824,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::Line3D {
            a: 5820,
            b: 0,
            tilt: 0,
            detached: false,
        },
        Op::CloseSession,
        Op::WrapLinked {
            sel: 7691158941876915398,
        },
        Op::MakeComponent {
            sel: 9568765302231140898,
        },
        Op::OpenComponentSession { sel: 0 },
        Op::Ungroup { sel: 0 },
    ];
    run_case(3, ops).unwrap();
}

/// Fuzz find: a placement of a component whose member is locked is placed
/// and exploded while a linked copy is open. The explode carries the
/// member's lock onto its baked copy, and the close folds that copy into
/// the linked set as a root member. A lock on a root member of a linked set
/// is the set's lock (HEW_FILE_FORMAT.md 4.4), so the close moves it onto
/// the set, as the loader does: the saved file reopens to the same lock
/// state and saves the same bytes again.
#[test]
fn a_locked_part_exploded_into_a_linked_copy_reopens_as_saved() {
    let ops = vec![
        Op::InsertAsDefinition { sel: 0, key: 0 },
        Op::Lock {
            sel: 8215683696543913379,
            locked: true,
        },
        Op::OutsideParticipant { sel: 0 },
        Op::Duplicate {
            sel: 6596770906644245916,
        },
        Op::WrapLinked {
            sel: 231689463823300008,
        },
        Op::InsertAsDefinition {
            sel: 77608185183759530,
            key: 1,
        },
        Op::Redo,
        Op::OpenComponentSession { sel: 0 },
        Op::Place {
            comp: 3893974922537398419,
        },
        Op::Explode { sel: 0 },
    ];
    run_case(5, ops).unwrap();
}

/// A linked copy open for editing, with a component `part` placed inside
/// it and exploded there: `part`'s members are `parts` (each a box, or a
/// group of two boxes), and those `locked` carry their own lock. Returns
/// the set, its open placement, and the root nodes the explode baked out,
/// in member order.
fn linked_copy_with_baked_parts(
    doc: &mut Document,
    groups: bool,
    locked: &[bool],
) -> (ComponentId, InstanceId, Vec<NodeId>) {
    let mut members = Vec::new();
    for i in 0..locked.len() {
        let x = 3.0 * i as f64;
        let a = add_box(doc, x);
        members.push(if groups {
            let b = add_box(doc, x + 1.5);
            let (g, _) = doc
                .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
                .expect("group");
            NodeId::Group(g)
        } else {
            NodeId::Object(a)
        });
    }
    let (part, _, _) = doc.make_component(&members).expect("component");
    for (&m, &lock) in members.iter().zip(locked) {
        if lock {
            doc.set_nodes_locked(&[m], true).expect("lock the member");
        }
    }
    let wrapped = add_box(doc, 30.0);
    let (set, copy, _) = doc.wrap_linked(NodeId::Object(wrapped)).expect("wrap");
    doc.open_explode_session(copy)
        .expect("open the linked copy");
    let (placed, _) = doc
        .place_instance(part, Transform::translation(Vec3::new(1.0, 2.0, 0.0)))
        .expect("place");
    let groups_before = doc.group_ids();
    let (objects, _) = doc.explode_instance(placed).expect("explode");
    let baked: Vec<NodeId> = if groups {
        doc.group_ids()
            .into_iter()
            .filter(|g| !groups_before.contains(g))
            .map(NodeId::Group)
            .collect()
    } else {
        objects.into_iter().map(NodeId::Object).collect()
    };
    assert_eq!(baked.len(), locked.len(), "one root per member: {baked:?}");
    for (&n, &lock) in baked.iter().zip(locked) {
        assert_eq!(doc.node_locked(n), lock, "the explode carries the lock");
    }
    (set, copy, baked)
}

/// The same find reduced to its parts: closing a linked copy whose session
/// baked out a locked part leaves the lock on the set, not on the part,
/// so every copy is locked in memory exactly as it is after a reopen, and
/// one undo of the close gives the part its own lock back, however often
/// the close is redone and undone.
#[test]
fn closing_a_linked_copy_moves_a_baked_parts_lock_onto_the_set() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (set, copy, baked) = linked_copy_with_baked_parts(&mut doc, false, &[true]);
    let open = doc.state_hash();

    doc.close_innermost_session().expect("close");
    let closed = doc.state_hash();
    assert!(doc.component_locked(set), "the part's lock is the set's");
    for m in doc.def_member_nodes(set).expect("members") {
        assert!(
            !doc.node_locked(m),
            "a root member of a linked set keeps no lock: {m:?}"
        );
    }
    assert_eq!(
        doc.node_frozen(NodeId::Instance(copy)),
        Some(NodeId::Instance(copy))
    );
    check_reopens(&doc, 0, &Op::CloseSession).unwrap();

    doc.undo().expect("undo the close");
    assert_eq!(
        doc.state_hash(),
        open,
        "one undo reopens the copy as it was"
    );
    assert!(!doc.component_locked(set));
    assert!(doc.node_locked(baked[0]));
    doc.redo().expect("redo the close");
    assert_eq!(doc.state_hash(), closed, "redo closes it the same way");
    // The second undo reads the original entry the redo pushed back.
    doc.undo().expect("undo the close again");
    assert_eq!(doc.state_hash(), open, "and undoes the same way again");
    assert!(!doc.component_locked(set));
    assert!(doc.node_locked(baked[0]));
}

/// After the close the baked part is a member of the set, and unlocking it
/// unlocks the set it stands for: nothing is left locked that the person
/// cannot unlock.
#[test]
fn unlocking_the_baked_part_after_the_close_unlocks_the_set() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (set, copy, baked) = linked_copy_with_baked_parts(&mut doc, false, &[true]);
    doc.close_innermost_session().expect("close");
    doc.set_nodes_locked(&[baked[0]], false)
        .expect("unlock the part");
    assert!(!doc.component_locked(set));
    assert!(!doc.node_locked(baked[0]));
    assert_eq!(doc.node_frozen(NodeId::Instance(copy)), None);
    check_reopens(&doc, 0, &Op::CloseSession).unwrap();
}

/// Two parts baked out in one session, one locked and one not: the close
/// locks the set once, and its undo gives the lock back to the locked part
/// alone.
#[test]
fn a_close_with_a_locked_and_a_plain_part_locks_the_set_once() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (set, _, baked) = linked_copy_with_baked_parts(&mut doc, false, &[true, false]);
    let open = doc.state_hash();
    doc.close_innermost_session().expect("close");
    assert!(doc.component_locked(set));
    assert!(!doc.node_locked(baked[0]) && !doc.node_locked(baked[1]));
    check_reopens(&doc, 0, &Op::CloseSession).unwrap();
    doc.undo().expect("undo the close");
    assert_eq!(doc.state_hash(), open);
    assert!(!doc.component_locked(set));
    assert!(doc.node_locked(baked[0]));
    assert!(!doc.node_locked(baked[1]));
}

/// A locked group baked out of a placement inside the open copy: the
/// close moves the group's lock onto the set, and one undo gives it back.
#[test]
fn closing_a_linked_copy_moves_a_baked_groups_lock_onto_the_set() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (set, _, baked) = linked_copy_with_baked_parts(&mut doc, true, &[true]);
    assert!(matches!(baked[0], NodeId::Group(_)));
    let open = doc.state_hash();
    doc.close_innermost_session().expect("close");
    assert!(doc.component_locked(set));
    assert!(!doc.node_locked(baked[0]));
    check_reopens(&doc, 0, &Op::CloseSession).unwrap();
    doc.undo().expect("undo the close");
    assert_eq!(doc.state_hash(), open);
    assert!(!doc.component_locked(set));
    assert!(doc.node_locked(baked[0]));
}

/// The reopened file holds the lock where the closed document does: on
/// the set, with no member locked of its own.
#[test]
fn the_reopened_file_holds_the_lock_on_the_set() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    linked_copy_with_baked_parts(&mut doc, false, &[true]);
    doc.close_innermost_session().expect("close");
    let back = Document::load(&doc.save()).expect("reopen");
    let sets: Vec<ComponentId> = back
        .component_ids()
        .into_iter()
        .filter(|&c| back.is_linked_set(c))
        .collect();
    assert_eq!(sets.len(), 1);
    assert!(back.component_locked(sets[0]));
    for m in back.def_member_nodes(sets[0]).expect("members") {
        assert!(!back.node_locked(m), "{m:?}");
    }
}

/// Fuzz find: deleting one copy of a linked set whose definition holds
/// only drawing made the other copy, inside a group, plain geometry; undo
/// brought that copy back without relisting it in its group.
#[test]
fn undoing_a_last_copy_bake_inside_a_group_relists_the_copy() {
    let ops = vec![
        Op::DuplicateLinked {
            sel: 7910912278408866842,
        },
        Op::DuplicateLinked { sel: 27238795160 },
        Op::MakeComponentPair {
            a: 0,
            b: 4948056201733978509,
        },
        Op::Delete {
            sel: 11344172116474911731,
        },
        Op::Group {
            a: 11921680595740322972,
            b: 832714071054344731,
        },
        Op::OpenComponentSession {
            sel: 2047292205197598613,
        },
        Op::DeleteSessionMembers,
        Op::Line3D {
            a: 486546090575,
            b: 6126,
            tilt: 0,
            detached: false,
        },
        Op::DeleteSelection {
            sel: 321587356779135870,
        },
        Op::CloseSession,
        Op::DeleteMixed {
            a: 12941263799089561925,
            b: 0,
            guide: 0,
            note: 0,
            mask: 3,
            stale: false,
        },
    ];
    run_case(5, ops).unwrap();
}

/// Fuzz find: inside an open component edit, a group holding a linked
/// pair is wrapped as a linked set of one placement, and that placement is
/// made unique. The fork empties the wrapped set, which hides the group,
/// and the entered instance's hidden rows (expanded from the definition
/// record on loan to the edit, which still names the group) lose the
/// group's two placements. Nothing that renders, closes or saves changes,
/// so those rows are not part of the placement count.
#[test]
fn a_fork_of_a_wrap_made_in_a_component_edit_keeps_the_placement_count() {
    let ops = vec![
        Op::Undo,
        Op::Group {
            a: 13114433026947594084,
            b: 457664607246026884,
        },
        Op::MakeComponent {
            sel: 2003638137876994407,
        },
        Op::OpenComponentSession { sel: 0 },
        Op::DuplicateLinked {
            sel: 54676174792047980,
        },
        Op::WrapLinked {
            sel: 3840512095534585449,
        },
        Op::MakeUniqueByPath {
            sel: 0,
            cascade: false,
            deep: false,
        },
        Op::MakeComponent { sel: 0 },
    ];
    run_case(4, ops).unwrap();
}

/// [`instance_rows`] on a component holding a group with a nested
/// placement, placed twice: every instance row with no edit open; with an
/// edit open on one placement, the entered row, the live sibling's row and
/// the nested placement surfaced into the world, but none of the rows
/// expanded from the loaned record under either placement.
#[test]
fn instance_rows_leaves_out_only_the_rows_under_loaned_placements() {
    let mut doc = Document::new();
    let b1 = add_box(&mut doc, 0.0);
    let b2 = add_box(&mut doc, 3.0);
    let (_, inner, _) = doc.make_component(&[NodeId::Object(b2)]).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b1), NodeId::Instance(inner)])
        .unwrap();
    let (def, entered, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();
    doc.place_instance(def, Transform::translation(Vec3::new(0.0, 5.0, 0.0)))
        .unwrap();
    // entered, entered/inner, sibling, sibling/inner.
    assert_eq!(instance_rows(&doc), 4);
    doc.open_explode_session(entered).unwrap();
    // entered (hidden), sibling, and inner as a world row.
    assert_eq!(instance_rows(&doc), 3);
    doc.close_innermost_session().unwrap();
    assert_eq!(instance_rows(&doc), 4);
}

/// A component session closed, the close undone (the kernel re-bakes the members through the session pose, so
/// the reopened session differs from its first state by float drift only),
/// then a forward op that drops the close from the redo stack. The close
/// is gone from the history, but the re-baked members are still there, so
/// the later unwind and replay across the session's depths must still
/// compare floats within the drift, not byte for byte.
#[test]
fn a_session_reopened_by_undo_and_kept_by_a_later_edit_compares_within_drift() {
    let ops = vec![
        Op::MakeComponent { sel: 0 },
        Op::OpenComponentSession { sel: 0 },
        Op::Line3D {
            a: 8744540249470339098,
            b: 5208853058383334019,
            tilt: 0,
            detached: false,
        },
        Op::CloseSession,
        Op::Undo,
        Op::AddGuide {
            at: 0,
            line: false,
            dir: 0,
        },
    ];
    run_case(4, ops).unwrap();
}

/// Float drift across a session close can move where a face's loop starts
/// in the geometry buffer (the format starts each loop at its lexicographic
/// minimum, compared bit for bit): the buffers then differ in the vertex
/// indices of that face and in nothing else. The tolerant comparison
/// matches loops as cycles of positions, so the end-of-case close of this
/// case undoes and redoes within the drift.
#[test]
fn a_loop_started_elsewhere_by_session_drift_is_the_same_loop() {
    let ops = vec![
        Op::WrapLinked {
            sel: 13106731666252515175,
        },
        Op::DuplicateLinked {
            sel: 1170368882443056569,
        },
        Op::MakeComponent { sel: 0 },
        Op::CloseSession,
        Op::WrapLinked {
            sel: 61150132717398173,
        },
        Op::FaceBox {
            at: 0,
            detached: false,
        },
        Op::TransformMixed {
            a: 15461453949809653644,
            b: 0,
            g: 0,
            h: 0,
            mask: 7,
            how: 1,
            stale: false,
        },
        Op::OpenComponentSession {
            sel: 482457792335658619,
        },
        Op::FaceBox {
            at: 6,
            detached: false,
        },
    ];
    run_case(5, ops).unwrap();
}

/// The ledger's exclusion is the `hew.library` attribute of the rows a
/// library stamp wrote, and nothing else: their newer-build data, a key
/// the format defines and any other attribute are still compared.
#[test]
fn only_the_library_attribute_is_left_out_on_rows_a_stamp_wrote() {
    use serde_json::json;
    let saved = |manifest: serde_json::Value| Saved {
        manifest,
        blobs: Default::default(),
    };
    let row = |sid: u64| ("instances".to_string(), sid);
    let agree = |a: &Saved, b: &Saved, stamped: &[(String, u64)]| {
        let stamped = stamped.iter().cloned().collect();
        a.without_library(&stamped) == b.without_library(&stamped)
    };
    let plain = saved(json!({"instances": [{"sid": 1}, {"sid": 2}]}));
    let stamped = saved(json!({
        "instances": [{"sid": 1, "attrs": {"hew.library": 1}}, {"sid": 2}],
    }));
    assert!(agree(&plain, &stamped, &[row(1)]));
    assert!(!agree(&plain, &stamped, &[]));
    assert!(!agree(&plain, &stamped, &[row(2)]));

    // Another attribute beside the stamp stays.
    let other = saved(json!({
        "instances": [{"sid": 1, "attrs": {"hew.library": 1, "other": 1}}, {"sid": 2}],
    }));
    assert!(!agree(&other, &stamped, &[row(1)]));
    let other_only = saved(json!({
        "instances": [{"sid": 1, "attrs": {"other": 1}}, {"sid": 2}],
    }));
    assert!(agree(&other, &other_only, &[row(1)]));

    // A key the format defines still shows on a stamped row.
    let renamed = saved(json!({"instances": [{"sid": 1, "name": "renamed"}, {"sid": 2}]}));
    assert!(!agree(&renamed, &stamped, &[row(1)]));

    // Newer-build data on a stamped row is compared: the two saves share
    // the declaration and container it needs and differ in that key alone.
    let newer = |row: serde_json::Value| {
        saved(json!({
            "format_version": 34,
            "needs_hew": "1.5.1",
            "features": {"format-probe-tied": {
                "rule": "tied",
                "claims": ["instances.probe_tied"],
            }},
            "instances": [row, {"sid": 2}],
        }))
    };
    let without_data = newer(json!({"sid": 1, "attrs": {"hew.library": 1}}));
    let with_data = newer(json!({"sid": 1, "probe_tied": 7, "attrs": {"hew.library": 1}}));
    assert!(!agree(&with_data, &without_data, &[row(1)]));
}

/// A placement that loses newer-build data to Make Unique before a stamp
/// writes it gets the data back when the Make Unique is undone: the stamp
/// stays on it, but is not part of its fingerprint. The ledger compares
/// the data exactly at every depth.
#[test]
fn undo_past_a_stamp_brings_newer_data_back() {
    use Op::*;
    let came_back = NEWER_CAME_BACK.get();
    run_case(
        3,
        vec![
            Duplicate { sel: 0 },
            DuplicateLinked { sel: 0 },
            Probe(carry_oracle::ProbeOp::Set {
                owner: 9007179354592832433,
                what: 6934855627456743421,
                v: 0,
            }),
            MakeUniqueByPath {
                sel: 1662886700284522680,
                cascade: false,
                deep: false,
            },
            UpdateFromItem {
                comp: 7129860613703433229,
                face: 0,
            },
        ],
    )
    .unwrap();
    assert!(
        NEWER_CAME_BACK.get() > came_back,
        "no undo gave a stamped row its newer data back"
    );
}

/// A deep Make Unique of a locked placement gives it private locked copies
/// of everything nested, and releases the old nested shape.
#[test]
fn a_deep_make_unique_releases_the_old_nested_shape() {
    use Op::*;
    let run_case = |boxes: usize, ops: Vec<Op>| {
        let released = lock_oracle::DEEP_RELEASED.get();
        let out = run_case(boxes, ops);
        assert!(
            out.is_err() || lock_oracle::DEEP_RELEASED.get() > released,
            "the case released no node"
        );
        out
    };
    run_case(
        4,
        vec![
            WrapLinked {
                sel: 2719534548311212712,
            },
            MakeComponent {
                sel: 17406249003196956681,
            },
            Explode {
                sel: 1741072262600481493,
            },
            OpenComponentSession { sel: 0 },
            Place {
                comp: 745729915367254709,
            },
            CloseSession,
            Lock {
                sel: 1165979153942837009,
                locked: true,
            },
            MakeUniqueByPath {
                sel: 16841514258913930220,
                cascade: false,
                deep: true,
            },
        ],
    )
    .unwrap();
    run_case(
        3,
        vec![
            DuplicateLinked {
                sel: 1586370566884260507,
            },
            Place { comp: 0 },
            Group {
                a: 364305606910054021,
                b: 6962852646597004786,
            },
            DeleteLinkedPlacement {
                sel: 747354004550187938,
            },
            Lock {
                sel: 3889856702498284665,
                locked: true,
            },
            WrapLinked {
                sel: 9500827457015194623,
            },
            MakeUniqueByPath {
                sel: 8208650882454263398,
                cascade: false,
                deep: true,
            },
        ],
    )
    .unwrap();
    run_case(
        3,
        vec![
            WrapLinked {
                sel: 16115241423739752526,
            },
            WrapLinked {
                sel: 12836296619793345189,
            },
            UnlinkPlacement {
                sel: 2203128651985086680,
            },
            Lock {
                sel: 219201115708284231,
                locked: true,
            },
            Place {
                comp: 403172428637776068,
            },
            MakeUniqueByPath {
                sel: 380869510499545266,
                cascade: false,
                deep: true,
            },
        ],
    )
    .unwrap();
    run_case(
        3,
        vec![
            MakeComponent {
                sel: 5219379115008701565,
            },
            InsertAsDefinition {
                sel: 3672285361377683237,
                key: 0,
            },
            Undo,
            DuplicateLinked {
                sel: 7306648143978921409,
            },
            Place { comp: 0 },
            FaceBox {
                at: 0,
                detached: false,
            },
            WrapLinked {
                sel: 2431477838862269419,
            },
            Group {
                a: 2888181711730573942,
                b: 1245034776875335448,
            },
            UpdateFromItem {
                comp: 3697618783546308,
                face: 0,
            },
            WrapLinked {
                sel: 12649939787441334694,
            },
            DuplicateLinked {
                sel: 1649715113125154089,
            },
            DeleteMixed {
                a: 11243736768325968184,
                b: 15550922346306170344,
                guide: 0,
                note: 0,
                mask: 13,
                stale: false,
            },
            Lock {
                sel: 3000324091096830943,
                locked: true,
            },
            MakeComponent {
                sel: 1946611405392470828,
            },
            MakeUniqueByPath {
                sel: 4007662472010725509,
                cascade: false,
                deep: true,
            },
        ],
    )
    .unwrap();
}

/// Fuzz find (GitHub #140): a component holding a group with drawing,
/// placed twice, opened, and the group ungrouped inside the open session.
/// The autosave bytes must still reopen.
#[test]
fn ungroup_in_a_component_session_keeps_the_autosave_reopenable() {
    let ops = vec![
        Op::MakeComponent {
            sel: 1716619590008235180,
        },
        Op::MakeUnique { sel: 0 },
        Op::FaceBox {
            at: 192,
            detached: false,
        },
        Op::Group {
            a: 8243404517139283885,
            b: 1908041902205167097,
        },
        Op::OpenGroupSession { sel: 0 },
        Op::Line3D {
            a: 0,
            b: 1,
            tilt: 0,
            detached: false,
        },
        Op::CloseSession,
        Op::MakeComponent {
            sel: 15930007139676316188,
        },
        Op::Place { comp: 0 },
        Op::OpenComponentSession {
            sel: 4381970357066469774,
        },
        Op::Ungroup { sel: 0 },
    ];
    run_case(3, ops).unwrap();
}

/// A read-only linked set L (newer data on its definition row) whose
/// contents place a second linked set S, with two copies of L. Make Unique
/// of one copy of L (allowed: another stays, D20.4) gives a plain shape
/// that also places S; deleting L's remaining copy (allowed: delete rule,
/// D20.2) takes L and its data, undoably. S is then placed by nothing
/// frozen, so its member is legitimately editable. Seed from a fuzz find.
#[test]
fn deleting_a_newer_set_frees_a_shared_shape_it_no_longer_holds() {
    use Op::*;
    run_case(
        4,
        vec![
            Delete {
                sel: 3483630676864357424,
            },
            WrapLinked { sel: 0 },
            Line3D {
                a: 37205553165351,
                b: 16537012539721486,
                tilt: 0,
                detached: false,
            },
            UpdateFromItem { comp: 0, face: 0 },
            WrapLinked {
                sel: 1246805365606140582,
            },
            Probe(carry_oracle::ProbeOp::Set {
                owner: 2092581981684373365,
                what: 13279198073730354783,
                v: 0,
            }),
            Place {
                comp: 5640547799860642488,
            },
            FaceBox {
                at: 0,
                detached: false,
            },
            MakeUniqueByPath {
                sel: 6088156425116033728,
                cascade: false,
                deep: false,
            },
            DeleteMixed {
                a: 166943647023712314,
                b: 0,
                guide: 0,
                note: 0,
                mask: 3,
                stale: false,
            },
        ],
    )
    .unwrap();
}

/// The `blend_sides` of every object a save writes, in manifest order.
fn saved_blend_sides(doc: &Document) -> Vec<serde_json::Value> {
    let saved = Saved::of(doc);
    saved
        .manifest
        .get("objects")
        .and_then(serde_json::Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r.get("blend_sides").cloned())
                .collect()
        })
        .unwrap_or_default()
}

/// Nightly fuzz: a chamfer made inside a session on a mirrored placement
/// loses its blend record when the close unbakes it through the
/// reflection (a record does not follow faces turned over). Undoing the
/// close re-bakes the definition's copy, which no longer has the record,
/// so the session came back without the chamfer's sides.
#[test]
fn undoing_a_mirrored_session_close_brings_back_the_blend_records() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let b = add_box(&mut doc, 0.0);
    let (_comp, inst, _) = doc.make_component(&[NodeId::Object(b)]).expect("component");
    let mirror = Transform::reflection(Point3::new(1.5, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0))
        .expect("unit normal");
    doc.transform_instance(inst, &mirror).expect("mirror");
    doc.open_explode_session(inst).expect("open");
    let member = doc.visible_object_ids()[0];
    let chamfer = blend_ops::UnevenChamfer {
        pick: 0,
        size_frac: 0.05,
        ratio: 0.3,
        flip: false,
        side: 0,
        logical: false,
        picked: 0,
    };
    blend_ops::apply_uneven_chamfer(&mut doc, member, &chamfer).expect("chamfer");
    let inside = saved_blend_sides(&doc);
    assert!(!inside.is_empty(), "the uneven chamfer records its sides");

    doc.close_innermost_session().expect("close");
    doc.undo().expect("undo the close");
    assert_eq!(saved_blend_sides(&doc), inside, "undo of the close");

    doc.redo().expect("redo the close");
    doc.undo().expect("undo the close again");
    assert_eq!(saved_blend_sides(&doc), inside, "undo after a redo");
}

/// The nightly fuzz's minimal input for the same defect.
#[test]
fn mirrored_session_chamfer_survives_the_close_round_trip() {
    let ops = vec![
        Op::Duplicate { sel: 0 },
        Op::DuplicateLinked {
            sel: 9405185347604556722,
        },
        Op::TransformMixed {
            a: 5610050136556446628,
            b: 0,
            g: 0,
            h: 0,
            mask: 9,
            how: 3,
            stale: false,
        },
        Op::OpenComponentSession {
            sel: 15750007592814096480,
        },
        Op::ChamferUneven {
            sel: 8344595288147526437,
            chamfer: blend_ops::UnevenChamfer {
                pick: 0,
                size_frac: 0.05,
                ratio: 0.3,
                flip: false,
                side: 0,
                logical: false,
                picked: 0,
            },
        },
    ];
    run_case(4, ops).unwrap();
}

/// Fuzz find (undo FIX3): the seed boxes' base sketches are filled through
/// `sketch_mut` and stay fresh. The component edit's close folded them
/// into the definition through the inverse pose; undoing the close re-baked
/// them and undoing the open did not restore them, so the state before the
/// open came back with a drifted vertex.
#[test]
fn a_component_edit_close_leaves_the_seed_drawing_unmoved_through_undo() {
    let ops = vec![
        Op::Undo,
        Op::ChamferUneven {
            sel: 0,
            chamfer: blend_ops::UnevenChamfer {
                pick: 0,
                size_frac: 0.05,
                ratio: 0.3,
                flip: false,
                side: 0,
                logical: false,
                picked: 0,
            },
        },
        Op::Line3D {
            a: 0,
            b: 0,
            tilt: 0,
            detached: true,
        },
        Op::MakeComponent { sel: 0 },
        Op::MakeUniqueByPath {
            sel: 0,
            cascade: false,
            deep: true,
        },
        Op::TransformMixed {
            a: 0,
            b: 1,
            g: 0,
            h: 0,
            mask: 10,
            how: 1,
            stale: false,
        },
        Op::OpenComponentSession { sel: 0 },
    ];
    run_case(3, ops).unwrap();
}
