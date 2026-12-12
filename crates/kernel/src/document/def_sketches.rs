//! The definition owner of every definition-owned sketch, with the reverse
//! index from a definition to its sketches.
//!
//! The two maps are private to this type, so every write goes through
//! [`DefSketches::insert`] or [`DefSketches::remove`] and the reverse index
//! cannot drift from the forward one. Reads that ask for one definition's
//! sketches ([`DefSketches::of`]) cost that definition's entries, not a scan
//! of every definition-owned sketch in the document.

use std::collections::{BTreeMap, BTreeSet};

use crate::ids::{ComponentId, SketchId};

/// Sketch → owning definition, and definition → its sketches.
#[derive(Debug, Clone, Default)]
pub(super) struct DefSketches {
    owner: BTreeMap<SketchId, ComponentId>,
    by_def: BTreeMap<ComponentId, BTreeSet<SketchId>>,
}

impl DefSketches {
    /// Records `sketch` as owned by `def`, returning its previous owner.
    pub(super) fn insert(&mut self, sketch: SketchId, def: ComponentId) -> Option<ComponentId> {
        let prior = self.owner.insert(sketch, def);
        if let Some(p) = prior {
            self.unlink(sketch, p);
        }
        self.by_def.entry(def).or_default().insert(sketch);
        prior
    }

    /// Forgets `sketch`'s owner, returning it.
    pub(super) fn remove(&mut self, sketch: &SketchId) -> Option<ComponentId> {
        let prior = self.owner.remove(sketch);
        if let Some(p) = prior {
            self.unlink(*sketch, p);
        }
        prior
    }

    fn unlink(&mut self, sketch: SketchId, def: ComponentId) {
        if let Some(set) = self.by_def.get_mut(&def) {
            set.remove(&sketch);
            if set.is_empty() {
                self.by_def.remove(&def);
            }
        }
    }

    pub(super) fn get(&self, sketch: &SketchId) -> Option<&ComponentId> {
        self.owner.get(sketch)
    }

    pub(super) fn contains_key(&self, sketch: &SketchId) -> bool {
        self.owner.contains_key(sketch)
    }

    /// Every (sketch, owner) pair, in sketch-key order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&SketchId, &ComponentId)> {
        self.owner.iter()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.owner.is_empty()
    }

    /// The sketches `def` owns, live or not, in sketch-key order: the order
    /// a filter of [`DefSketches::iter`] by owner gives.
    pub(super) fn of(&self, def: ComponentId) -> impl Iterator<Item = SketchId> + '_ {
        self.by_def.get(&def).into_iter().flatten().copied()
    }

    /// Whether the reverse index holds exactly the forward map's pairs.
    pub(super) fn agrees(&self) -> bool {
        let mut pairs = 0usize;
        for (def, set) in &self.by_def {
            if set.is_empty() {
                return false;
            }
            for s in set {
                if self.owner.get(s) != Some(def) {
                    return false;
                }
                pairs += 1;
            }
        }
        pairs == self.owner.len()
    }
}
