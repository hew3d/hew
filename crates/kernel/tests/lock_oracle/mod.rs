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
//!   out of its lock (out of a locked group, or out of a locked shape);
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

use kernel::{ComponentId, Document, FreezeReason, NodeId, Transform};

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
}

/// What kind of step ran, for the two transitions a step may make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    /// Any other forward step.
    Edit,
    /// An unlock (or a lock op that may unlock): a node may stop being
    /// frozen.
    Unlock,
    /// A Make Unique (or Unlink): it promotes a placement's own name onto
    /// its new shape, and may take an emptied linked set with it.
    MakeUnique,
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
    let mut out = Vec::new();
    let mut stack = vec![(node, Transform::IDENTITY)];
    while let Some((n, xf)) = stack.pop() {
        match n {
            NodeId::Object(o) => {
                if let Some(object) = doc.object(o) {
                    for v in object.vertices().values() {
                        let p = xf.apply_point(v.position);
                        out.push([
                            (p.x * 1e6).round() as i64,
                            (p.y * 1e6).round() as i64,
                            (p.z * 1e6).round() as i64,
                        ]);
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
    out.sort_unstable();
    out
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
        })
        .collect()
}

/// Checks every node of `before` against `doc` after one forward step of
/// kind `step` (see the module comment).
pub fn check_frozen_kept(doc: &Document, before: &[Frozen], step: StepKind) -> Result<(), String> {
    for f in before {
        let n = f.node;
        if !live(doc, n) {
            // A Make Unique that emptied a linked set hid the set with its
            // members; nothing else removes a frozen node.
            let set_went = step == StepKind::MakeUnique
                && f.owner.is_some_and(|d| doc.def_member_nodes(d).is_none());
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
        if doc.node_frozen(n).is_none() {
            if step == StepKind::Unlock && !f.newer {
                continue;
            }
            if f.newer {
                return Err(format!("{n:?} was frozen by newer data and is free now"));
            }
            return Err(format!("{n:?} was moved out of its lock"));
        }
        let now = kept(doc, n);
        if now.0 != f.kept.0 {
            return Err(format!("{n:?} moved or changed shape while frozen"));
        }
        if now.2 != f.kept.2 {
            return Err(format!("{n:?} was retagged while frozen"));
        }
        if now.1 != f.kept.1 && !(step == StepKind::MakeUnique && matches!(n, NodeId::Instance(_)))
        {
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
