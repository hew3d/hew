//! Rule 9 at every depth: a recorder of the state each history depth was
//! built at, checked after a full unwind and a full replay, and of the
//! document reopening after it.

use std::collections::BTreeMap;

use kernel::{ComponentId, Document, NodeId};

/// What one depth looked like: the state hash and each watched
/// definition's live members, in list order. Hidden rows are left out: a
/// definition keeps an undone member listed, hidden (hide-not-delete), so
/// the rows differ between a depth built forward and the same depth
/// reached by undo while what the definition holds does not. Specs check
/// the raw rows themselves with [`rows`] where the order of hidden rows is
/// the point.
type Seen = (u64, Vec<Option<Vec<NodeId>>>);

fn live(doc: &Document, n: NodeId) -> bool {
    match n {
        NodeId::Object(o) => doc.object(o).is_some(),
        NodeId::Group(g) => doc.group_members(g).is_some(),
        NodeId::Instance(i) => doc.instance_def(i).is_some(),
    }
}

/// `def`'s raw member list, hidden rows included.
pub fn rows(doc: &Document, def: ComponentId) -> Vec<NodeId> {
    doc.def_member_nodes(def).expect("a live definition")
}

/// `a` followed by `b`.
pub fn then(a: &[NodeId], b: &[NodeId]) -> Vec<NodeId> {
    a.iter().chain(b).copied().collect()
}

/// The states a forward build passed through, keyed by undo depth. Every
/// depth from the first mark up must be marked: the depths below it are
/// the fixture's, built before the spec began watching.
#[derive(Default)]
pub struct Depths {
    defs: Vec<ComponentId>,
    at: BTreeMap<usize, Seen>,
}

impl Depths {
    /// Watches `defs`' member lists from here on.
    pub fn watching(defs: &[ComponentId]) -> Self {
        Depths {
            defs: defs.to_vec(),
            at: BTreeMap::new(),
        }
    }

    fn seen(&self, doc: &Document) -> Seen {
        (
            doc.state_hash(),
            self.defs
                .iter()
                .map(|&d| {
                    doc.def_member_nodes(d)
                        .map(|m| m.into_iter().filter(|&n| live(doc, n)).collect())
                })
                .collect(),
        )
    }

    /// Records the document's current depth.
    pub fn mark(&mut self, doc: &Document) {
        self.at.insert(doc.undo_depth(), self.seen(doc));
    }

    /// Undoes the whole history, then redoes it, and asserts that every
    /// depth from the first mark up is reached again exactly, on the way
    /// down and on the way back up. Then the document must save and
    /// reopen as itself.
    pub fn assert_unwind_and_replay(&self, doc: &mut Document) {
        let floor = *self.at.keys().next().expect("at least one mark");
        let check = |doc: &Document, pass: &str| {
            let depth = doc.undo_depth();
            if depth < floor {
                return;
            }
            let want = self
                .at
                .get(&depth)
                .unwrap_or_else(|| panic!("{pass}: depth {depth} was never marked"));
            assert_eq!(
                &self.seen(doc),
                want,
                "{pass}: depth {depth} is not the state built there"
            );
        };
        check(doc, "end");
        while doc.can_undo() {
            doc.undo().expect("undo");
            check(doc, "unwind");
        }
        while doc.can_redo() {
            doc.redo().expect("redo");
            check(doc, "replay");
        }
        self.assert_reopens(doc);
    }

    /// The document saves and reopens with the same state hash, and each
    /// watched definition holds as many live members as it did.
    pub fn assert_reopens(&self, doc: &Document) {
        let reopened = Document::load(&doc.save()).expect("the document reopens");
        assert_eq!(
            reopened.state_hash(),
            doc.state_hash(),
            "reopened as itself"
        );
        let ids = doc.component_ids();
        let reopened_ids = reopened.component_ids();
        assert_eq!(ids.len(), reopened_ids.len(), "every definition reopens");
        for &d in &self.defs {
            let at = ids.iter().position(|&c| c == d).expect("a live definition");
            let count = |doc: &Document, c: ComponentId| {
                doc.def_member_nodes(c)
                    .expect("live")
                    .into_iter()
                    .filter(|&n| live(doc, n))
                    .count()
            };
            assert_eq!(
                count(&reopened, reopened_ids[at]),
                count(doc, d),
                "the reopened definition holds the same members"
            );
        }
    }
}
