//! The memory behind [`Document::push_pull_check`] for the length of a
//! drag: the tool asks for a verdict at every pointer move, and the
//! expensive parts of the answer (scans of every face or edge of the
//! object) depend on the face and the sign of the distance, not on the
//! distance itself.

use super::*;
use crate::ops::{OvershootPrep, WallTouchPrep};
use crate::topo::ObjectStamp;

#[cfg(test)]
thread_local! {
    /// How many scans this thread's memo ran (a cache miss each), for the
    /// specs that tell a remembered answer from a fresh scan.
    static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The scans run on this thread so far (a cache miss runs one).
#[cfg(test)]
pub(super) fn scans_run() -> usize {
    SCANS.with(std::cell::Cell::get)
}

#[cfg(test)]
fn count_scan() {
    SCANS.with(|c| c.set(c.get() + 1));
}

/// What is remembered of one object: the object, the stamp of its state
/// when the scans ran, and per face the scans asked for so far.
struct PushCheckEntry {
    object: ObjectId,
    stamp: ObjectStamp,
    /// [`Object::overshoot_prep`] by face and direction (`true`: a pull).
    overshoots: BTreeMap<(crate::ids::FaceId, bool), std::sync::Arc<OvershootPrep>>,
    /// [`Object::push_sweep_wall_line_start`] by face (a push only: a pull
    /// never meets a wall line).
    wall_starts: BTreeMap<crate::ids::FaceId, Option<f64>>,
    /// The same on the solid without the blends the push takes off.
    sharp_scans: BTreeMap<crate::ids::FaceId, SharpScan>,
    /// How deep a push of a face reaches through the solid without the
    /// blends it meets, by face (`None`: it meets none).
    sharp_reaches: BTreeMap<crate::ids::FaceId, Option<f64>>,
    /// [`Object::wall_touch_prep`] by face.
    wall_touches: BTreeMap<crate::ids::FaceId, std::sync::Arc<WallTouchPrep>>,
}

/// The wall-line scans of one face on the solid without the blends in its
/// way ([`PushCheckMemo::sharp_meets_wall_line`]).
#[derive(Clone)]
struct SharpScan {
    /// The solid without the blends touching the face, and the face there;
    /// `None` when none does, and the object itself is that solid.
    beside: Option<std::sync::Arc<(Object, crate::ids::FaceId)>>,
    /// Its wall-line start.
    start: Option<f64>,
    /// The wall-line start without the blends the push meets only deeper
    /// in as well, by which blends those are. Taking blends off is the slow
    /// part (from a fraction of a millisecond to a second for a plate full
    /// of them), so a drag pays it once per blend it comes to, not at every
    /// pointer move.
    deeper: BTreeMap<std::collections::BTreeSet<crate::topo::BlendId>, Option<f64>>,
}

/// The scans, served again while the object still has the stamp it had
/// when they ran. Each is a pure function of the object's state, and the
/// stamp proves that state unchanged (an edit, an undo or redo, a
/// rolled-back bracket and a replaced object all leave a different one,
/// even where a face keeps its id), so a remembered scan is the one a
/// fresh call would make, and the verdict built on it is the same. One
/// entry, for the object asked about last; the stamp holds no table's
/// contents, and of solids only the ones without blends are kept. A clone
/// starts empty.
#[derive(Default)]
pub(super) struct PushCheckMemo(std::sync::Mutex<Option<PushCheckEntry>>);

impl Clone for PushCheckMemo {
    fn clone(&self) -> PushCheckMemo {
        PushCheckMemo::default()
    }
}

impl std::fmt::Debug for PushCheckMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PushCheckMemo")
    }
}

impl PushCheckMemo {
    /// The entry, a poisoned lock taken as it stands: the entry is only
    /// ever replaced whole or given one more answer, so a panic elsewhere
    /// cannot leave it torn.
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<PushCheckEntry>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The entry for `object` in its current state, under the lock: the
    /// remembered one when it still holds, else a fresh, empty one.
    fn current<'a>(
        entry: &'a mut Option<PushCheckEntry>,
        object: ObjectId,
        obj: &Object,
    ) -> &'a mut PushCheckEntry {
        let holds = entry
            .as_ref()
            .is_some_and(|e| e.object == object && obj.has_stamp(&e.stamp));
        if !holds {
            *entry = Some(PushCheckEntry {
                object,
                stamp: obj.stamp(),
                overshoots: BTreeMap::new(),
                wall_starts: BTreeMap::new(),
                sharp_scans: BTreeMap::new(),
                sharp_reaches: BTreeMap::new(),
                wall_touches: BTreeMap::new(),
            });
        }
        entry.as_mut().expect("the entry was just set")
    }

    /// [`Object::push_pull_overshoots`] of `face` of `obj` (the document's
    /// `object`) by `distance`, the scans remembered.
    pub(super) fn overshoots(
        &self,
        object: ObjectId,
        obj: &Object,
        face: crate::ids::FaceId,
        distance: f64,
    ) -> bool {
        let key = (face, distance >= 0.0);
        let held = self
            .lock()
            .as_ref()
            .filter(|e| e.object == object && obj.has_stamp(&e.stamp))
            .and_then(|e| e.overshoots.get(&key).cloned());
        let prep = held.unwrap_or_else(|| {
            // Scanned with the lock released: the scan is the slow part.
            #[cfg(test)]
            count_scan();
            let prep = std::sync::Arc::new(obj.overshoot_prep(face, key.1));
            Self::current(&mut self.lock(), object, obj)
                .overshoots
                .insert(key, prep.clone());
            prep
        });
        obj.push_pull_overshoots_prepared(face, distance, &prep)
    }

    /// `Object::push_sweep_meets_wall_line` of `face` of `obj` (the
    /// document's `object`) at `distance`, the scan remembered.
    pub(super) fn meets_wall_line(
        &self,
        object: ObjectId,
        obj: &Object,
        face: crate::ids::FaceId,
        distance: f64,
    ) -> bool {
        if distance.is_nan() || distance >= 0.0 {
            return false;
        }
        let held = self
            .lock()
            .as_ref()
            .filter(|e| e.object == object && obj.has_stamp(&e.stamp))
            .and_then(|e| e.wall_starts.get(&face).copied());
        let start = held.unwrap_or_else(|| {
            #[cfg(test)]
            count_scan();
            let start = obj.push_sweep_wall_line_start(face);
            Self::current(&mut self.lock(), object, obj)
                .wall_starts
                .insert(face, start);
            start
        });
        Object::wall_line_within(start, distance)
    }

    /// [`PushCheckMemo::meets_wall_line`] on the solid without the blends a
    /// push of `face` by `distance` takes off ([`Object::sharp_for_push`]):
    /// those beside the face, and those it meets only deeper in. Their
    /// corners stand there where the blends took them off. A push that
    /// meets no blend is scanned on the object as it stands.
    pub(super) fn sharp_meets_wall_line(
        &self,
        object: ObjectId,
        obj: &Object,
        face: crate::ids::FaceId,
        distance: f64,
    ) -> bool {
        if distance.is_nan() || distance >= 0.0 {
            return false;
        }
        let start_without = |lifted: &Option<(Object, crate::ids::FaceId)>| match lifted {
            Some((sharp, target)) => sharp.push_sweep_wall_line_start(*target),
            None => obj.push_sweep_wall_line_start(face),
        };
        let held = self
            .lock()
            .as_ref()
            .filter(|e| e.object == object && obj.has_stamp(&e.stamp))
            .and_then(|e| e.sharp_scans.get(&face).cloned());
        let scan = held.unwrap_or_else(|| {
            #[cfg(test)]
            count_scan();
            let lifted = obj.sharp_for_push(face, -tol::POINT_MERGE);
            let scan = SharpScan {
                start: start_without(&lifted),
                beside: lifted.map(std::sync::Arc::new),
                deeper: BTreeMap::new(),
            };
            Self::current(&mut self.lock(), object, obj)
                .sharp_scans
                .insert(face, scan.clone());
            scan
        });
        let (sharp, target) = scan
            .beside
            .as_deref()
            .map_or((obj, face), |(sharp, target)| (sharp, *target));
        let reached = sharp.blends_in_sweep(target, distance);
        let start = if reached.is_empty() {
            scan.start
        } else if let Some(&start) = scan.deeper.get(&reached) {
            start
        } else {
            #[cfg(test)]
            count_scan();
            let start = start_without(&obj.sharp_for_push(face, distance));
            if let Some(s) = Self::current(&mut self.lock(), object, obj)
                .sharp_scans
                .get_mut(&face)
            {
                s.deeper.insert(reached, start);
            }
            start
        };
        Object::wall_line_within(start, distance)
    }

    /// [`Object::push_pull_reach`] of a push of `face` of `obj` (the
    /// document's `object`) on the solid without the blends a push by
    /// `reach`, the object's own reach, meets. `None` when it meets none
    /// that comes off. Remembered.
    pub(super) fn sharp_reach(
        &self,
        object: ObjectId,
        obj: &Object,
        face: crate::ids::FaceId,
        reach: f64,
    ) -> Option<f64> {
        let held = self
            .lock()
            .as_ref()
            .filter(|e| e.object == object && obj.has_stamp(&e.stamp))
            .and_then(|e| e.sharp_reaches.get(&face).copied());
        held.unwrap_or_else(|| {
            #[cfg(test)]
            count_scan();
            let deep = obj
                .sharp_for_push(face, -reach.max(tol::POINT_MERGE))
                .and_then(|(sharp, target)| sharp.push_pull_reach(target, -reach));
            Self::current(&mut self.lock(), object, obj)
                .sharp_reaches
                .insert(face, deep);
            deep
        })
    }

    /// `Object::wall_offset_meets_prepared` of `face` of `obj`
    /// (the document's `object`) by `distance`, the scan remembered.
    pub(super) fn wall_offset_meets(
        &self,
        object: ObjectId,
        obj: &Object,
        face: crate::ids::FaceId,
        distance: f64,
    ) -> bool {
        let held = self
            .lock()
            .as_ref()
            .filter(|e| e.object == object && obj.has_stamp(&e.stamp))
            .and_then(|e| e.wall_touches.get(&face).cloned());
        let prep = held.unwrap_or_else(|| {
            #[cfg(test)]
            count_scan();
            let prep = std::sync::Arc::new(obj.wall_touch_prep(face));
            Self::current(&mut self.lock(), object, obj)
                .wall_touches
                .insert(face, prep.clone());
            prep
        });
        obj.wall_offset_meets_prepared(distance, &prep)
    }
}
