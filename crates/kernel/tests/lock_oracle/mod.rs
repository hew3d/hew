//! The fuzz harnesses' lock oracle (OW-1), independent of the kernel's own
//! commit audit. Across a forward step, a node frozen before it:
//!
//! - is still there: a frozen node is never deleted. Two exceptions, both
//!   a linked set going away with its members: a Make Unique that took the
//!   set's last copy (the lock rides on the new shape's copies), and a
//!   step that left the set one copy, which is made plain again. There the
//!   member comes out as a new node, and one that is frozen with the same
//!   name, tags and vertex count must be there in its place;
//! - is still frozen, unless the step was an unlock: nothing moves a node
//!   out of its lock (out of a locked group, or out of a locked shape).
//!   One release is legal: a deep Make Unique of a locked placement gives
//!   it private locked copies of everything nested, so a node of an old
//!   nested shape is free once no lock reaches it any more. While a locked
//!   copy of the outer shape remains, it stays frozen, and the fork may
//!   repoint no frozen placement, and no member of a locked definition,
//!   but its own target;
//! - keeps its geometry where it stands (in its own frame, through
//!   placements' poses), its name and its tags.
//!
//! Record equality is the wrong test: a linked copy of a locked node
//! re-owns it into a new definition (its lock moves onto the shape)
//! without changing any of these.
//!
//! A node frozen by data from a newer Hew (future-proof-files D19, D20)
//! is held to the same, with two differences: it may be deleted when no
//! user lock reaches it (D20.2; the kernel refuses the delete when
//! something above it is frozen), and an unlock never frees it (D20.1).

#![allow(dead_code)]

use kernel::{ComponentId, Document, FreezeReason, InstanceId, NodeId, Point3, Transform};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

thread_local! {
    /// How many nodes this thread's checks have let go free after a deep
    /// Make Unique, so a spec can tell the release it is about happened.
    pub static DEEP_RELEASED: Cell<u64> = const { Cell::new(0) };
}

/// How many frozen nodes a component session boundary compared in world
/// space, and how many it could not (no pose known for the session).
pub static GEO_CHECKED: AtomicU64 = AtomicU64::new(0);
pub static GEO_SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The float tolerance for world-space comparisons across a session
/// boundary: absolute plus relative, a few orders above the drift the
/// session pose composition shows and far below the 1e-6 grid.
pub const FLOAT_EPS: f64 = 1e-13;

pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= FLOAT_EPS * (1.0 + a.abs().max(b.abs()))
}

/// What a lock keeps on one node.
pub type Kept = (Vec<[i64; 3]>, Option<String>, Vec<Vec<String>>);

/// One node frozen before a step: what it must keep, and the definition
/// owning it (an Object member), for the Make Unique exception.
#[derive(Debug, Clone)]
pub struct Frozen {
    pub node: NodeId,
    pub kept: Kept,
    pub owner: Option<ComponentId>,
    /// A user lock reaches it (`Document::node_frozen_by_lock`).
    pub by_lock: bool,
    /// Data from a newer Hew freezes it, whether or not a lock does too.
    pub newer: bool,
    /// Every vertex in its own frame, as floats (the quantized `kept` is
    /// too coarse for a pose comparison).
    pub world: Vec<Point3>,
    /// The definition whose members include this node (or, for an Object
    /// owned by one, that definition), `None` for a world node.
    pub enclosing: Option<ComponentId>,
    /// The node carried its own lock (not a freeze inherited from a
    /// locked group or placement around it).
    pub own: bool,
    /// The definitions that hold `enclosing` nested inside them: each
    /// places it, directly or through further definitions.
    pub outer: Vec<ComponentId>,
    /// The node the freeze came from (`Document::node_frozen`): this node
    /// itself, or the placement or container that holds it.
    pub cause: NodeId,
}

/// What kind of step ran, for the two transitions a step may make.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepKind<'a> {
    /// Any other forward step.
    Edit,
    /// An unlock (or a lock op that may unlock): a node may stop being
    /// frozen.
    Unlock,
    /// A Make Unique (or Unlink): it promotes a placement's own name onto
    /// its new shape, and may take an emptied linked set with it.
    MakeUnique,
    /// A deep Make Unique of a locked placement: a
    /// [`StepKind::MakeUnique`] that may also free a node of a shape
    /// nested in the one the placement left ([`deep_fork_may_free`]).
    DeepMakeUnique { fork: &'a DeepFork },
    /// Opening a COMPONENT editing session on `instance` (placing `def`,
    /// at `pose`): the members are baked into world ownership, so each
    /// frozen member now sits where `pose` maps its definition-frame
    /// points, every other frozen node where it was, and no lock may be
    /// lost.
    SessionOpen {
        instance: InstanceId,
        def: ComponentId,
        pose: Transform,
    },
    /// Closing it: the members are unbaked, so each frozen node now owned
    /// by `def` sits where the inverse of `pose` maps its points (`None`
    /// when the session's pose is not known, which skips only the
    /// geometry). A frozen node may stop being frozen only if it carried
    /// its OWN lock, it is now a top-level member of `def`, and `def` is
    /// now frozen because one of its placements carries its own lock (the
    /// close moved the lock onto the linked set; an open definition is
    /// never locked, so the set cannot have been before). A node frozen
    /// through a locked group or placement that loses its freeze is a
    /// failure.
    SessionClose {
        instance: InstanceId,
        def: ComponentId,
        pose: Option<Transform>,
    },
}

/// Every live node a harness can name: every live Object (definition
/// members included), and the world groups and placements.
pub fn all_live_nodes(doc: &Document) -> Vec<NodeId> {
    let mut v: Vec<NodeId> = doc
        .live_object_ids()
        .into_iter()
        .map(NodeId::Object)
        .collect();
    v.extend(doc.group_ids().into_iter().map(NodeId::Group));
    v.extend(doc.instance_ids().into_iter().map(NodeId::Instance));
    v
}

/// Whether `node` is live (not deleted, not a tombstone), wherever it is
/// owned now.
pub fn live(doc: &Document, node: NodeId) -> bool {
    match node {
        NodeId::Object(o) => doc.object(o).is_some(),
        NodeId::Group(g) => doc.group_members(g).is_some(),
        NodeId::Instance(i) => doc.instance_def(i).is_some(),
    }
}

/// Every vertex `node` renders in its own frame, quantized and sorted.
pub fn points(doc: &Document, node: NodeId) -> Vec<[i64; 3]> {
    let mut out: Vec<[i64; 3]> = points_f(doc, node)
        .into_iter()
        .map(|p| {
            [
                (p.x * 1e6).round() as i64,
                (p.y * 1e6).round() as i64,
                (p.z * 1e6).round() as i64,
            ]
        })
        .collect();
    out.sort_unstable();
    out
}

/// [`points`] as unrounded floats, in traversal order.
pub fn points_f(doc: &Document, node: NodeId) -> Vec<Point3> {
    let mut out = Vec::new();
    let mut stack = vec![(node, Transform::IDENTITY)];
    while let Some((n, xf)) = stack.pop() {
        match n {
            NodeId::Object(o) => {
                if let Some(object) = doc.object(o) {
                    for v in object.vertices().values() {
                        out.push(xf.apply_point(v.position));
                    }
                }
            }
            NodeId::Group(g) => {
                for m in doc.group_members(g).unwrap_or_default() {
                    stack.push((m, xf));
                }
            }
            NodeId::Instance(i) => {
                if let (Some(pose), Some(def)) = (doc.instance_pose(i), doc.instance_def(i)) {
                    for m in doc.def_member_nodes(def).unwrap_or_default() {
                        stack.push((m, pose.then(&xf)));
                    }
                }
            }
        }
    }
    out
}

/// The definition whose member tree holds `node` (an Object owned by a
/// definition, or a group or instance listed under one, through nested
/// groups; nested instances are members, their own contents are not
/// searched).
pub fn enclosing_def(doc: &Document, node: NodeId) -> Option<ComponentId> {
    if let NodeId::Object(o) = node
        && let Some(d) = doc.object_owner_component(o)
    {
        return Some(d);
    }
    doc.component_ids().into_iter().find(|&d| {
        let mut stack = doc.def_member_nodes(d).unwrap_or_default();
        while let Some(n) = stack.pop() {
            if n == node {
                return true;
            }
            if let NodeId::Group(g) = n {
                stack.extend(doc.group_members(g).unwrap_or_default());
            }
        }
        false
    })
}

/// Whether `a` and `b` hold the same points up to [`FLOAT_EPS`], as
/// multisets.
fn same_points(a: &[Point3], b: &[Point3]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut free: Vec<bool> = vec![true; b.len()];
    a.iter().all(|p| {
        b.iter().enumerate().any(|(i, q)| {
            if free[i] && near(p.x, q.x) && near(p.y, q.y) && near(p.z, q.z) {
                free[i] = false;
                true
            } else {
                false
            }
        })
    })
}

pub fn kept(doc: &Document, n: NodeId) -> Kept {
    let name = match n {
        NodeId::Object(o) => doc.object_name(o),
        NodeId::Group(g) => doc.group_name(g),
        NodeId::Instance(i) => doc.instance_name(i),
    };
    (
        points(doc, n),
        name.map(str::to_string),
        doc.node_tags(n).to_vec(),
    )
}

/// Every node in the member trees of the definition `def`: its members and,
/// through nested groups, theirs.
fn member_tree(doc: &Document, def: ComponentId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = doc.def_member_nodes(def).unwrap_or_default();
    while let Some(n) = stack.pop() {
        out.push(n);
        if let NodeId::Group(g) = n {
            stack.extend(doc.group_members(g).unwrap_or_default());
        }
    }
    out
}

/// Whether `outer` places `inner`, directly or through further definitions.
fn nests(doc: &Document, outer: ComponentId, inner: ComponentId) -> bool {
    member_tree(doc, outer).into_iter().any(|n| match n {
        NodeId::Instance(i) => doc
            .instance_def(i)
            .is_some_and(|d| d == inner || nests(doc, d, inner)),
        _ => false,
    })
}

/// Whether a user lock reaches `node`, worked out from the lock flags and
/// containment alone, not from the kernel's own freeze queries: the node is
/// locked, a group above it is, or it belongs to a definition that is
/// locked or has a placement a lock reaches.
pub fn lock_reaches(doc: &Document, node: NodeId) -> bool {
    if doc.node_locked(node) {
        return true;
    }
    let mut groups = doc.group_ids();
    for d in doc.component_ids() {
        groups.extend(member_tree(doc, d).into_iter().filter_map(|n| match n {
            NodeId::Group(g) => Some(g),
            _ => None,
        }));
    }
    let above = groups.into_iter().any(|g| {
        doc.group_members(g).unwrap_or_default().contains(&node)
            && lock_reaches(doc, NodeId::Group(g))
    });
    if above {
        return true;
    }
    let Some(def) = enclosing_def(doc, node) else {
        return false;
    };
    if doc.component_locked(def) {
        return true;
    }
    all_placements(doc)
        .into_iter()
        .any(|i| doc.instance_def(i) == Some(def) && lock_reaches(doc, NodeId::Instance(i)))
}

/// Every placement, the world's and the members of definitions.
fn all_placements(doc: &Document) -> Vec<InstanceId> {
    let mut out = doc.instance_ids();
    for d in doc.component_ids() {
        out.extend(member_tree(doc, d).into_iter().filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        }));
    }
    out
}

/// A placement a deep Make Unique must leave alone.
#[derive(Debug, Clone, PartialEq)]
struct Holder {
    placement: InstanceId,
    def: ComponentId,
    /// The definition it is a member of, `None` in the world.
    within: Option<ComponentId>,
}

/// What a deep Make Unique of a locked placement is held to, taken before
/// it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct DeepFork {
    /// The definition the forked placement places.
    pub old: ComponentId,
    /// Every other placement that is frozen or is a member of a locked
    /// definition, with what it places.
    holders: Vec<Holder>,
}

impl DeepFork {
    /// The snapshot for a deep Make Unique that forks `target`, a
    /// placement of `old`, and repoints the placement `repointed` in place
    /// (`target` itself, or the outermost placement of a cascade).
    pub fn before(doc: &Document, old: ComponentId, repointed: InstanceId) -> DeepFork {
        let holders = all_placements(doc)
            .into_iter()
            .filter(|&i| i != repointed)
            .filter_map(|placement| {
                let node = NodeId::Instance(placement);
                let within = enclosing_def(doc, node);
                let held = doc.node_frozen(node).is_some()
                    || within.is_some_and(|d| doc.component_locked(d));
                Some(Holder {
                    placement,
                    def: doc.instance_def(placement).filter(|_| held)?,
                    within,
                })
            })
            .collect();
        DeepFork { old, holders }
    }

    /// Whether every holder still places what it placed. One may be gone
    /// only along with the definition it was a member of.
    fn holders_kept(&self, doc: &Document) -> bool {
        self.holders
            .iter()
            .all(|h| match doc.instance_def(h.placement) {
                Some(now) => now == h.def,
                None => h.within.is_some_and(|d| doc.def_member_nodes(d).is_none()),
            })
    }
}

/// Whether a deep Make Unique may have left `f` free: it was frozen by a
/// lock it did not carry itself, as part of a shape nested in the one the
/// forked placement left, no lock reaches it in `doc` any more (a remaining
/// locked copy of that shape would), and the fork repointed no other
/// placement that could have been holding it.
pub fn deep_fork_may_free(doc: &Document, f: &Frozen, fork: &DeepFork) -> bool {
    !f.newer
        && !f.own
        && f.outer.contains(&fork.old)
        && !lock_reaches(doc, f.node)
        && fork.holders_kept(doc)
}

/// The frozen nodes and what each must keep.
pub fn frozen_snapshot(doc: &Document) -> Vec<Frozen> {
    all_live_nodes(doc)
        .into_iter()
        .filter(|&n| doc.node_frozen(n).is_some())
        .map(|node| Frozen {
            node,
            kept: kept(doc, node),
            owner: match node {
                NodeId::Object(o) => doc.object_owner_component(o),
                _ => None,
            },
            by_lock: doc.node_frozen_by_lock(node).is_some(),
            newer: matches!(
                doc.node_frozen_reason(node),
                Some(FreezeReason::Newer { .. })
            ),
            world: points_f(doc, node),
            enclosing: enclosing_def(doc, node),
            own: doc.node_frozen(node) == Some(node),
            cause: doc.node_frozen(node).unwrap_or(node),
            outer: enclosing_def(doc, node)
                .map(|inner| {
                    doc.component_ids()
                        .into_iter()
                        .filter(|&d| nests(doc, d, inner))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

fn made_unique(step: StepKind) -> bool {
    matches!(step, StepKind::MakeUnique | StepKind::DeepMakeUnique { .. })
}

/// Checks every node of `before` against `doc` after one forward step of
/// kind `step` (see the module comment).
pub fn check_frozen_kept(doc: &Document, before: &[Frozen], step: StepKind) -> Result<(), String> {
    // The entered instance is hidden for the session, by design.
    let entered = match step {
        StepKind::SessionOpen { instance, .. } | StepKind::SessionClose { instance, .. } => {
            Some(NodeId::Instance(instance))
        }
        _ => None,
    };
    let boundary = entered.is_some();
    for f in before {
        let n = f.node;
        if Some(n) == entered {
            continue;
        }
        if !live(doc, n) {
            // A Make Unique that emptied a linked set hid the set with its
            // members; nothing else removes a frozen node.
            let set_went =
                made_unique(step) && f.owner.is_some_and(|d| doc.def_member_nodes(d).is_none());
            if set_went {
                continue;
            }
            // The set's last copy was made plain: the lock is carried onto
            // the node the member became.
            let baked = f.owner.is_some_and(|d| doc.def_member_nodes(d).is_none())
                && all_live_nodes(doc).into_iter().any(|m| {
                    doc.node_frozen(m).is_some() && {
                        let now = kept(doc, m);
                        now.0.len() == f.kept.0.len() && now.1 == f.kept.1 && now.2 == f.kept.2
                    }
                });
            if baked {
                continue;
            }
            // Frozen only by newer data: a delete may take it (D20.2).
            if !f.by_lock {
                continue;
            }
            return Err(format!("{n:?} was deleted while frozen"));
        }
        let released = doc.node_frozen(n).is_none()
            && matches!(
                step,
                StepKind::DeepMakeUnique { fork } if deep_fork_may_free(doc, f, fork)
            );
        if released {
            DEEP_RELEASED.set(DEEP_RELEASED.get() + 1);
        }
        if doc.node_frozen(n).is_none() && !released {
            // An unlock never frees a node newer data froze (D20.1).
            if matches!(step, StepKind::Unlock) && !f.newer {
                continue;
            }
            // A close may move a member's lock onto the linked set that
            // owns it: only when that set became locked in this very step
            // and the node is now one of its top-level members.
            if let StepKind::SessionClose { def, .. } = step
                && !f.newer
                && f.own
                && doc.def_member_nodes(def).is_some_and(|m| m.contains(&n))
                && doc
                    .def_frozen(def)
                    .is_some_and(|cause| doc.node_frozen(cause) == Some(cause))
            {
                continue;
            }
            // Newer data froze it only through a holder (a placement of a
            // set carrying the data), and a delete took that holder: D20.2
            // lets a delete take data, so the node it held is free, and
            // Undo freezes it again.
            if f.newer
                && !f.by_lock
                && !f.own
                && f.cause != n
                && (!live(doc, f.cause) || doc.node_frozen(f.cause).is_none())
            {
                continue;
            }
            if f.newer {
                return Err(format!("{n:?} was frozen by newer data and is free now"));
            }
            return Err(format!("{n:?} was moved out of its lock"));
        }
        let now = kept(doc, n);
        if boundary {
            // Across a session boundary the frame changes by the session
            // pose: compare in world space.
            let expect: Option<Vec<Point3>> = match step {
                StepKind::SessionOpen { pose, def, .. } => Some(if f.enclosing == Some(def) {
                    f.world.iter().map(|&p| pose.apply_point(p)).collect()
                } else {
                    f.world.clone()
                }),
                StepKind::SessionClose { def, pose, .. } => {
                    if enclosing_def(doc, n) == Some(def) {
                        pose.and_then(|p| p.inverse().ok())
                            .map(|inv| f.world.iter().map(|&p| inv.apply_point(p)).collect())
                    } else {
                        Some(f.world.clone())
                    }
                }
                _ => None,
            };
            match expect {
                Some(want) => {
                    GEO_CHECKED.fetch_add(1, Relaxed);
                    if !same_points(&want, &points_f(doc, n)) {
                        return Err(format!(
                            "{n:?} is not where the session pose puts it while frozen"
                        ));
                    }
                }
                None => {
                    GEO_SKIPPED.fetch_add(1, Relaxed);
                }
            }
        } else if now.0 != f.kept.0 {
            return Err(format!("{n:?} moved or changed shape while frozen"));
        }
        if now.2 != f.kept.2 {
            return Err(format!("{n:?} was retagged while frozen"));
        }
        if now.1 != f.kept.1 && !(made_unique(step) && matches!(n, NodeId::Instance(_))) {
            return Err(format!("{n:?} was renamed while frozen"));
        }
    }
    Ok(())
}

/// The oracle's own specs: it must see a frozen node removed or moved out
/// of its lock. The kernel refuses both, so each hole is made the only way
/// the public API allows: the snapshot is taken locked, and the document
/// it is checked against reached the removal through an unlock the check
/// is not told about, as one unguarded step would.
mod self_test {
    use super::*;
    use kernel::{Plane, Point3};

    fn board(doc: &mut Document, x: f64) -> NodeId {
        let ground = Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .expect("ground plane");
        let s = doc.add_sketch(ground);
        let c = [
            Point3::new(x, 0.0, 0.0),
            Point3::new(x + 1.0, 0.0, 0.0),
            Point3::new(x + 1.0, 1.0, 0.0),
            Point3::new(x, 1.0, 0.0),
        ];
        let sk = doc.sketch_mut(s).expect("sketch is live");
        for i in 0..4 {
            sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
        }
        let region = doc.extrudable_regions(s).expect("sketch is live")[0];
        NodeId::Object(doc.extrude_region(s, region, 1.0).expect("extrude").0)
    }

    #[test]
    fn the_oracle_sees_a_deleted_frozen_node() {
        let mut doc = Document::new();
        let n = board(&mut doc, 0.0);
        doc.set_nodes_locked(&[n], true).unwrap();
        let before = frozen_snapshot(&doc);
        doc.set_nodes_locked(&[n], false).unwrap();
        doc.delete_node(n).unwrap();
        for step in [StepKind::Edit, StepKind::Unlock, StepKind::MakeUnique] {
            let err = check_frozen_kept(&doc, &before, step).unwrap_err();
            assert!(err.contains("deleted"), "{err}");
        }
    }

    #[test]
    fn the_oracle_sees_a_node_moved_out_of_its_lock() {
        let mut doc = Document::new();
        let n = board(&mut doc, 0.0);
        let m = board(&mut doc, 3.0);
        let (g, _) = doc.group_nodes(&[n, m]).unwrap();
        doc.set_nodes_locked(&[NodeId::Group(g)], true).unwrap();
        let before = frozen_snapshot(&doc);
        assert!(before.iter().any(|f| f.node == n));
        doc.set_nodes_locked(&[NodeId::Group(g)], false).unwrap();
        doc.reparent_nodes(&[n], None).unwrap();
        let err = check_frozen_kept(&doc, &before, StepKind::Edit).unwrap_err();
        assert!(err.contains("moved out of its lock"), "{err}");
        // An unlock is the one step after which a node may be free.
        check_frozen_kept(&doc, &before, StepKind::Unlock).unwrap();
    }

    /// A locked placement of a linked set that holds a placement of a
    /// component also placed, unlocked, in the world: the document, the
    /// locked placement, the set's definition, the nested definition and
    /// the board inside it.
    fn nested_locked() -> (Document, InstanceId, ComponentId, ComponentId, NodeId) {
        let mut doc = Document::new();
        let n = board(&mut doc, 0.0);
        let (inner, i, _) = doc.make_component(&[n]).unwrap();
        doc.place_instance(inner, shift(9.0)).unwrap();
        let (g, _) = doc.group_nodes(&[NodeId::Instance(i)]).unwrap();
        doc.wrap_linked(NodeId::Group(g)).unwrap();
        let outer = doc
            .component_ids()
            .into_iter()
            .find(|&d| d != inner)
            .expect("the wrap made a set");
        let p = doc
            .instance_ids()
            .into_iter()
            .find(|&p| doc.instance_def(p) == Some(outer))
            .expect("the set is placed");
        doc.set_nodes_locked(&[NodeId::Instance(p)], true).unwrap();
        let n = doc.def_member_nodes(inner).unwrap()[0];
        (doc, p, outer, inner, n)
    }

    fn shift(x: f64) -> Transform {
        Transform::translation(kernel::Vec3::new(x, 0.0, 0.0))
    }

    fn reach_matches_the_kernel(doc: &Document) {
        for n in all_live_nodes(doc) {
            assert_eq!(
                lock_reaches(doc, n),
                doc.node_frozen_by_lock(n).is_some(),
                "{n:?}"
            );
        }
    }

    /// A deep Make Unique of the only locked placement frees the old nested
    /// shape, and only a step that is that, of that shape, may.
    #[test]
    fn a_deep_make_unique_may_free_the_old_nested_shape() {
        let (mut doc, p, outer, inner, n) = nested_locked();
        reach_matches_the_kernel(&doc);
        let before = frozen_snapshot(&doc);
        let f = before.iter().find(|f| f.node == n).expect("nested, frozen");
        assert!(!f.own && f.outer == [outer]);
        let fork = DeepFork::before(&doc, outer, p);
        let elsewhere = DeepFork::before(&doc, inner, p);
        doc.make_unique_by_path(&[p], true, true).unwrap();
        reach_matches_the_kernel(&doc);
        assert!(live(&doc, n) && doc.node_frozen(n).is_none());
        assert!(deep_fork_may_free(&doc, f, &fork));
        let nested: Vec<Frozen> = vec![f.clone()];
        check_frozen_kept(&doc, &nested, StepKind::DeepMakeUnique { fork: &fork }).unwrap();
        for step in [
            StepKind::Edit,
            StepKind::MakeUnique,
            StepKind::DeepMakeUnique { fork: &elsewhere },
        ] {
            let err = check_frozen_kept(&doc, &nested, step).unwrap_err();
            assert!(err.contains("moved out of its lock"), "{err}");
        }
        // A node that carried its own lock is never freed this way.
        let mut own = f.clone();
        own.own = true;
        assert!(!deep_fork_may_free(&doc, &own, &fork));
    }

    /// While a locked copy of the outer shape remains, the old nested shape
    /// stays frozen, and the oracle would not excuse its release.
    #[test]
    fn a_remaining_locked_copy_keeps_the_old_nested_shape_frozen() {
        let (mut doc, p, outer, _, n) = nested_locked();
        let (q, _) = doc
            .duplicate_node(NodeId::Instance(p), &shift(5.0), kernel::LinkPolicy::Linked)
            .unwrap();
        assert!(doc.node_locked(q));
        let before = frozen_snapshot(&doc);
        let f = before.iter().find(|f| f.node == n).expect("nested, frozen");
        let fork = DeepFork::before(&doc, outer, p);
        doc.make_unique_by_path(&[p], true, true).unwrap();
        reach_matches_the_kernel(&doc);
        assert!(doc.node_frozen(n).is_some() && lock_reaches(&doc, n));
        assert!(!deep_fork_may_free(&doc, f, &fork));
        check_frozen_kept(&doc, &before, StepKind::DeepMakeUnique { fork: &fork }).unwrap();
    }

    /// [`nested_locked`] with the loose placement of the nested shape put
    /// inside a holder that is then locked: a linked set when `linked`, a
    /// world group otherwise. Returns what [`nested_locked`] does, then the
    /// holder's lockable world node and the path to the placement in it.
    fn nested_locked_with_holder(
        linked: bool,
    ) -> (
        Document,
        InstanceId,
        ComponentId,
        ComponentId,
        NodeId,
        NodeId,
        Vec<InstanceId>,
    ) {
        let (mut doc, p, outer, inner, n) = nested_locked();
        let loose = doc
            .instance_ids()
            .into_iter()
            .find(|&i| doc.instance_def(i) == Some(inner))
            .expect("the loose placement");
        let (g, _) = doc.group_nodes(&[NodeId::Instance(loose)]).unwrap();
        let (top, path) = if linked {
            doc.wrap_linked(NodeId::Group(g)).unwrap();
            let (h, m) = doc
                .instance_ids()
                .into_iter()
                .filter(|&h| h != p)
                .find_map(|h| {
                    let def = doc.instance_def(h)?;
                    member_tree(&doc, def).into_iter().find_map(|m| match m {
                        NodeId::Instance(m) if doc.instance_def(m) == Some(inner) => Some((h, m)),
                        _ => None,
                    })
                })
                .expect("the wrap made a holding set");
            (NodeId::Instance(h), vec![h, m])
        } else {
            (NodeId::Group(g), vec![loose])
        };
        doc.set_nodes_locked(&[top], true).unwrap();
        (doc, p, outer, inner, n, top, path)
    }

    /// A deep Make Unique that also repointed another frozen placement of
    /// the nested shape would leave no lock on it, and must not be excused.
    /// The kernel does not do that, so the second repoint is made through
    /// an unlock the check is not told about.
    fn the_oracle_sees_a_holder_repointed(linked: bool) {
        let (mut doc, p, outer, inner, n, top, path) = nested_locked_with_holder(linked);
        let m = *path.last().expect("a path");
        assert!(doc.node_frozen(NodeId::Instance(m)).is_some());
        let before = frozen_snapshot(&doc);
        let f = before.iter().find(|f| f.node == n).expect("nested, frozen");
        let fork = DeepFork::before(&doc, outer, p);
        let nested = vec![f.clone()];
        let step = StepKind::DeepMakeUnique { fork: &fork };

        // The honest fork: the holder keeps the shape frozen.
        let mut honest = doc.clone();
        honest.make_unique_by_path(&[p], false, true).unwrap();
        assert!(honest.node_frozen(n).is_some());
        check_frozen_kept(&honest, &nested, step).unwrap();

        doc.make_unique_by_path(&[p], false, true).unwrap();
        doc.set_nodes_locked(&[top], false).unwrap();
        doc.make_unique_by_path(&path, false, false).unwrap();
        doc.set_nodes_locked(&[top], true).unwrap();
        reach_matches_the_kernel(&doc);
        assert_ne!(doc.instance_def(m), Some(inner));
        // Everything but the holder check would excuse it.
        assert!(live(&doc, n) && doc.node_frozen(n).is_none());
        assert!(!f.own && f.outer.contains(&outer) && !lock_reaches(&doc, n));
        assert!(!deep_fork_may_free(&doc, f, &fork));
        let err = check_frozen_kept(&doc, &nested, step).unwrap_err();
        assert!(err.contains("moved out of its lock"), "{err}");
    }

    #[test]
    fn the_oracle_sees_a_member_of_a_locked_set_repointed_by_a_deep_fork() {
        the_oracle_sees_a_holder_repointed(true);
    }

    #[test]
    fn the_oracle_sees_a_placement_in_a_locked_group_repointed_by_a_deep_fork() {
        the_oracle_sees_a_holder_repointed(false);
    }

    use crate::common::future_file as ff;
    use kernel::{DocumentError, EntityRef, LinkPolicy};

    fn by_sid(doc: &Document, sid: u64) -> NodeId {
        ff::node_by_sid(doc, sid)
    }

    /// A newer-frozen node is in the snapshot, by its reason; a delete may
    /// take it (D20.2), but not a locked one.
    #[test]
    fn the_oracle_lets_a_newer_frozen_node_go_but_not_a_locked_one() {
        let fx = ff::readonly();
        let mut doc = Document::load(&fx.bytes).unwrap();
        let loose = by_sid(&doc, fx.sid("loose"));
        let plain = by_sid(&doc, fx.sid("plain"));
        doc.set_nodes_locked(&[plain], true).unwrap();
        let before = frozen_snapshot(&doc);
        let f = before.iter().find(|f| f.node == loose).expect("listed");
        assert!(f.newer && !f.by_lock);
        let p = before.iter().find(|f| f.node == plain).expect("listed");
        assert!(!p.newer && p.by_lock);
        doc.delete_node(loose).unwrap();
        check_frozen_kept(&doc, &before, StepKind::Edit).unwrap();
        // The same delete of the locked box, past its lock: caught.
        doc.set_nodes_locked(&[plain], false).unwrap();
        doc.delete_node(plain).unwrap();
        let err = check_frozen_kept(&doc, &before, StepKind::Edit).unwrap_err();
        assert!(err.contains("deleted"), "{err}");
    }

    /// An unlock never frees a newer-frozen node (D20.1): the oracle sees
    /// one freed. The kernel cannot free one, so the snapshot is checked
    /// against the same model loaded without the newer data.
    #[test]
    fn the_oracle_sees_a_newer_frozen_node_freed() {
        let mut plain = Document::new();
        let a = ff::board(&mut plain, 0.0);
        let baseline = plain.save();
        let kit = ff::Kit::from_saved(&baseline);
        let i = kit.index_of("objects", ff::sid(&plain, EntityRef::Object(a)));
        let bytes = kit
            .feature(ff::Feature::new(
                "future-ro",
                "readonly",
                &["objects.future_ro"],
            ))
            .entry_key("objects", i, "future_ro", "1")
            .finish();
        let newer = Document::load(&bytes).unwrap();
        let before = frozen_snapshot(&newer);
        assert_eq!(before.len(), 1);
        let freed = Document::load(&baseline).unwrap();
        assert!(live(&freed, before[0].node), "the same handle");
        for step in [StepKind::Edit, StepKind::Unlock, StepKind::MakeUnique] {
            let err = check_frozen_kept(&freed, &before, step).unwrap_err();
            assert!(err.contains("newer"), "{err}");
        }
    }

    /// The oracle over the read-only fixtures, op by op: every edit a lock
    /// refuses is refused with `NewerNode` and keeps what the oracle
    /// checks; what D20 allows passes it.
    #[test]
    fn newer_frozen_nodes_hold_across_the_commands() {
        let fx = ff::readonly();
        let mut doc = Document::load(&fx.bytes).unwrap();
        let loose = by_sid(&doc, fx.sid("loose"));
        let group = by_sid(&doc, fx.sid("group"));
        let group_ro = by_sid(&doc, fx.sid("group_ro"));
        let plain = by_sid(&doc, fx.sid("plain"));
        let NodeId::Object(lo) = loose else { panic!() };
        let NodeId::Group(g) = group else { panic!() };

        type Op = Box<dyn Fn(&mut Document) -> Result<(), DocumentError>>;
        let refused: Vec<(&str, Op)> = vec![
            (
                "move",
                Box::new(move |d| d.transform_object(lo, &ff::shift(1.0)).map(|_| ())),
            ),
            (
                "move the group",
                Box::new(move |d| d.transform_group(g, &ff::shift(1.0)).map(|_| ())),
            ),
            (
                "rename",
                Box::new(move |d| d.set_node_name(loose, Some("x".into())).map(|_| ())),
            ),
            (
                "tag",
                Box::new(move |d| d.add_node_tag(loose, vec!["t".into()]).map(|_| ())),
            ),
            (
                "group",
                Box::new(move |d| d.group_nodes(&[loose, plain]).map(|_| ())),
            ),
            (
                "cut",
                Box::new(move |d| d.cut_selection(&[loose]).map(|_| ())),
            ),
            (
                "cut the group",
                Box::new(move |d| d.cut_selection(&[group]).map(|_| ())),
            ),
            ("rescale", Box::new(|d| d.rescale_document(2.0).map(|_| ()))),
        ];
        for (what, op) in &refused {
            let before = frozen_snapshot(&doc);
            match op(&mut doc) {
                Err(DocumentError::NewerNode { .. }) => {}
                other => panic!("{what}: expected NewerNode, got {other:?}"),
            }
            check_frozen_kept(&doc, &before, StepKind::Edit)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
        }

        // Unlock All leaves it frozen.
        doc.set_nodes_locked(&[plain], true).unwrap();
        let before = frozen_snapshot(&doc);
        doc.unlock_all().unwrap();
        check_frozen_kept(&doc, &before, StepKind::Unlock).unwrap();
        assert!(doc.node_frozen(loose).is_some());

        // Copies are allowed and plain; the original holds.
        let before = frozen_snapshot(&doc);
        let (copy, _) = doc
            .duplicate_node(loose, &ff::shift(9.0), LinkPolicy::Independent)
            .unwrap();
        check_frozen_kept(&doc, &before, StepKind::Edit).unwrap();
        assert!(doc.node_frozen(copy).is_none(), "the copy is plain");

        // Delete, undo: the loose box, the newer member of a group that is
        // not frozen itself, and the group with it.
        for n in [loose, group_ro, group] {
            let before = frozen_snapshot(&doc);
            doc.delete_node(n).unwrap();
            check_frozen_kept(&doc, &before, StepKind::Edit).unwrap();
            doc.undo().unwrap();
            for back in [loose, group_ro] {
                assert!(doc.node_frozen(back).is_some(), "back, still frozen");
            }
        }

        // A read-only definition: a placement moves and takes Make Unique,
        // the contents hold, and no placement explodes.
        let fx = ff::readonly_def();
        let mut doc = Document::load(&fx.bytes).unwrap();
        let NodeId::Instance(i1) = by_sid(&doc, fx.sid("instance_1")) else {
            panic!()
        };
        let NodeId::Instance(i2) = by_sid(&doc, fx.sid("instance_2")) else {
            panic!()
        };
        let before = frozen_snapshot(&doc);
        assert!(!before.is_empty());
        assert!(before.iter().all(|f| f.newer && !f.by_lock));
        doc.transform_instance(i1, &ff::shift(1.0)).unwrap();
        check_frozen_kept(&doc, &before, StepKind::Edit).unwrap();
        let before = frozen_snapshot(&doc);
        doc.make_unique(i1).unwrap();
        check_frozen_kept(&doc, &before, StepKind::MakeUnique).unwrap();
        match doc.explode_instance(i2) {
            Err(DocumentError::NewerNode { .. }) => {}
            other => panic!("explode: expected NewerNode, got {other:?}"),
        }
    }
}
