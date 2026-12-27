//! Editing blends (WP08 §1–3, decision I-10): what blends an object has,
//! restoring the sharp geometry under one, and removing or resizing it. A
//! blend made since records exist replays what it recorded
//! ([`super::record`]); one without a record re-derives the sharp corner
//! from the planes around the blend, accepted only when re-blending the
//! restored edges reproduces the blend exactly.

use crate::trig;
use std::collections::{BTreeMap, BTreeSet};

use super::plan::PlanFail;
use super::{BlendError, BlendProfile, BlendReport, BlendSpec, CornerStyle};
use crate::ids::{EdgeId, FaceId};
use crate::math::{Plane, Point3, Vec3};
use crate::patch::PVert;
use crate::surface::EdgeSmoothness;
use crate::tol;
use crate::topo::{BlendId, BlendKind, BlendRole, Object, SurfaceRef};

thread_local! {
    /// How many times [`Object::blend_features`] has run on this thread
    /// (test support).
    static FEATURE_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many blends [`Object::blend_features`] and
    /// [`Object::blend_feature`] have verified on this thread (test
    /// support).
    static FEATURE_VERIFICATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many put-backs each form (1 to 4, at index form - 1) has built
    /// on this thread (test support, and how a rewind tells whether a
    /// put-back went back by its pick).
    static PUT_BACK_FORMS: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([0; 4]) };
}

/// How many times each put-back form built on the calling thread, form 1 at
/// index 0 through form 4 at index 3. Test support, and read by a rewind
/// ([`Object::rewind_blends`]).
#[doc(hidden)]
pub fn blend_put_back_forms_for_test() -> [usize; 4] {
    PUT_BACK_FORMS.with(std::cell::Cell::get)
}

/// Records that put-back form `form` (1 to 4) built.
pub(crate) fn note_blend_put_back_form(form: u8) {
    PUT_BACK_FORMS.with(|c| {
        let mut counts = c.get();
        if let Some(n) = counts.get_mut(usize::from(form).wrapping_sub(1)) {
            *n += 1;
        }
        c.set(counts);
    });
}

/// How many times [`Object::blend_features`] has run on the calling thread:
/// a [`crate::Document::blend_features`] answered from memory does not run
/// it. Test support only.
#[doc(hidden)]
pub fn blend_feature_scans_for_test() -> usize {
    FEATURE_SCANS.with(std::cell::Cell::get)
}

/// How many blends have been verified (restored to check that they are
/// intact) on the calling thread, by a full list or a single query: a list
/// verifies every blend on the object, [`Object::blend_feature`] one. Test
/// support only.
#[doc(hidden)]
pub fn blend_verifications_for_test() -> usize {
    FEATURE_VERIFICATIONS.with(std::cell::Cell::get)
}

/// One blend on an object, as derived from its tagged faces.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendFeature {
    /// The blend's id.
    pub id: BlendId,
    /// Its kind.
    pub kind: BlendKind,
    /// Its faces, in slot order.
    pub faces: Vec<FaceId>,
    /// The size read back (radius, setback A, or profile width); `None`
    /// when it cannot be derived.
    pub size: Option<f64>,
    /// Whether restoration and its verification succeed: the blend can be
    /// removed or resized.
    pub intact: bool,
}

/// A verified restoration.
pub(crate) struct Restored {
    /// The blend taken off.
    pub id: BlendId,
    pub object: Object,
    /// The verified re-blend: restored edges, profile, stops and handles.
    pub spec: super::Sided,
    /// Faces of `self` re-added by the restoration → their new ids.
    pub face_map: BTreeMap<FaceId, FaceId>,
    /// The restored sharp edges, in the restored object.
    pub edges: Vec<EdgeId>,
    /// The size read back (radius, setback A, profile width).
    pub size: f64,
    /// Later blends taken off ahead of this one, to put back with
    /// [`Object::rewind_blends`] once the edit is made.
    pub dependents: Vec<super::record::Dependent>,
    /// The record's segments, as stored; empty for a derived restoration.
    pub segments: Vec<Segment>,
}

impl Restored {
    /// Blends the restored edges as `spec` (a resize: the restored spec at
    /// a new size or profile) under blend `id`, the restored blend's, and
    /// puts the later blends back: the resize, Push/Pull on a blend face,
    /// and the resize preview at any size. The blend is made as a fresh
    /// fillet of those edges would be ([`Object::blend_edges`]): where they
    /// run into other blends, the corner is solved again with them, larger
    /// sizes first, so editing a size gives what removing the blend and
    /// filleting again at the new size gives. The blend's edges are the
    /// edges it was made with, tangent propagation at the re-solve included,
    /// so a fillet that wrapped a larger neighbour's end arc resizes as that
    /// whole run and merges with the neighbour at its size.
    pub(crate) fn reblend(
        &self,
        id: BlendId,
        spec: &super::Sided,
    ) -> Result<(Object, BlendReport), BlendError> {
        self.reblend_with(id, spec, false)
    }

    /// [`Restored::reblend`] that, where a later blend goes back neither
    /// on the result nor re-solved with it, leaves that blend off, removed
    /// ([`Object::rewind_blends_dropping`]): the edit refuses only where
    /// the blend's own re-blend does.
    pub(crate) fn reblend_dropping(
        &self,
        id: BlendId,
        spec: &super::Sided,
    ) -> Result<(Object, BlendReport), BlendError> {
        self.reblend_with(id, spec, true)
    }

    fn reblend_with(
        &self,
        id: BlendId,
        spec: &super::Sided,
        drop_failed: bool,
    ) -> Result<(Object, BlendReport), BlendError> {
        // The resized blend keeps its id (unless the re-solve merges it with
        // an equal neighbour, into one blend under a fresh id, as a fresh
        // fillet does); blends it is put back under keep theirs, so a fresh
        // id stays clear of them.
        let _reserved = super::ReservedBlendIds::new(self.dependents.iter().map(|d| d.id));
        let go = || {
            let (after, report) =
                super::with_forced_blend_id(Some(id), || self.object.put_back_by_pick(spec))?;
            let put_back = after.rewind_report(report.clone(), &self.dependents);
            if put_back.is_ok() {
                return put_back;
            }
            let dropping = || {
                let object = after.rewind_blends_dropping(&self.dependents, &[]);
                let report = after.report_after_rewind(&object, report.clone(), &self.dependents);
                (object, report)
            };
            // A later blend that cannot go back on the corner as rebuilt
            // without it is re-solved with it instead, as the command that
            // made the corner solved them all together: built alone, the
            // corner can come out in another order than it was made in.
            let joint = || {
                CornerResolve::prepare_with(&self.object, spec, &self.dependents)
                    .and_then(|corners| corners.run(spec, |o, s| o.blend_pass(s)).ok())
            };
            match super::with_forced_blend_id(Some(id), joint) {
                Some((after, mut report)) => {
                    // The later blends keep their ids and are not this edit's.
                    report
                        .blends
                        .retain(|b| self.dependents.iter().all(|d| d.id != *b));
                    report.new_faces = after
                        .faces()
                        .iter()
                        .filter(|(_, f)| f.blend.is_some_and(|t| report.blends.contains(&t.id)))
                        .map(|(fid, _)| fid)
                        .collect();
                    Ok((after, report))
                }
                None if drop_failed => Ok(dropping()),
                None => put_back,
            }
        };
        if self.dependents.is_empty() {
            go()
        } else {
            // Putting a later blend back can restore the blends just made,
            // which replays their records: a preview takes them too.
            super::with_records(go)
        }
    }

    /// The object with the later blends put back and this blend left off
    /// ([`Object::rewind_blends`]): none of them spreads onto its edges.
    /// This blend is gone, so a blend the put-back merges takes a fresh id,
    /// never this one's: the removed blend is not listed again, whichever
    /// command removed it.
    pub(crate) fn rewind(&self) -> Result<Object, BlendError> {
        let _reserved = super::ReservedBlendIds::new([self.id]);
        self.object.rewind_blends(&self.dependents, &self.off())
    }

    /// [`Restored::rewind`] that leaves off, removed, each later blend that
    /// cannot be put back ([`Object::rewind_blends_dropping`]).
    pub(crate) fn rewind_dropping(&self) -> Object {
        let _reserved = super::ReservedBlendIds::new([self.id]);
        self.object
            .rewind_blends_dropping(&self.dependents, &self.off())
    }

    /// This blend's restored edges as segments.
    fn off(&self) -> Vec<Segment> {
        self.edges
            .iter()
            .filter_map(|&e| self.object.edge_endpoints(e))
            .collect()
    }

    /// The spec a resize to `profile` re-blends: the restored edges with
    /// the new cross-section, the stops and the primary face kept, and the
    /// radius handles scaled with the size when the kind stays (a round's
    /// handles mean nothing to a chamfer). The resize preview uses the same
    /// spec, so it shows what the commit makes. The resolved sides stay.
    pub(crate) fn resized_spec(&self, profile: &BlendProfile) -> super::Sided {
        let same_kind =
            std::mem::discriminant(profile) == std::mem::discriminant(&self.spec.profile);
        let ratio = match (profile.size(), self.spec.profile.size()) {
            (Some(n), Some(o)) if same_kind && o > 0.0 => n / o,
            _ => 1.0,
        };
        let mut out = self.spec.with_spec(BlendSpec {
            pick: None,
            edges: self.edges.clone(),
            profile: profile.clone(),
            primary: self.spec.primary,
            corners: self.spec.corners,
            stops: self.spec.stops,
            handles: if same_kind {
                self.spec
                    .handles
                    .iter()
                    .map(|h| super::RadiusHandle {
                        at: h.at,
                        radius: h.radius * ratio,
                    })
                    .collect()
            } else {
                Vec::new()
            },
        });
        // A profile alike on both sides resized to one with two distinct
        // sides: side A of every edge as a record of this blend reads it
        // ([`super::record::resolve_sides`]), its primary plane kept. A
        // derived restoration has no segments; its edges in an order read
        // from the geometry stand in for them.
        if out.sides.is_empty() && super::record::StoredSpec::profile_has_sides(profile) {
            let segments = if self.segments.is_empty() {
                super::record::canonical_segments(&self.object, &self.edges)
            } else {
                self.segments.clone()
            };
            let plane = self
                .spec
                .primary
                .and_then(|f| self.object.faces().get(f))
                .map(|f| f.plane);
            if let Ok((sides, primary)) = super::record::resolve_sides(
                &self.object,
                &self.edges,
                &segments,
                &super::Sides::default(),
                plane,
                profile,
                true,
            ) {
                out.sides = sides;
                out.primary = primary;
                // Handles, and the stops of a blend not put back from its
                // record (which are measured along its recorded segments,
                // [`super::Sided::ways`]), are measured from the chain's
                // start. Where the side A just resolved runs the chain the
                // other way from the blend as built, they turn with it, so
                // they stay at the same physical end.
                let stops_follow_chain = out.stops.is_some() && out.ways.is_empty();
                if (stops_follow_chain || !out.handles.is_empty())
                    && self.chain_turns(&out) == Some(true)
                {
                    out.stops = out.stops.map(|s| super::BlendStops {
                        start: s.end,
                        end: s.start,
                    });
                    let len = chain_length(&self.object, &self.edges);
                    for h in &mut out.handles {
                        h.at = (len - h.at).max(0.0);
                    }
                }
            }
        }
        out
    }

    /// Whether `spec` builds this blend's restored edges as one open chain
    /// run the other way from the chain this blend's own spec builds there;
    /// `None` where either does not classify or chain as one open chain.
    fn chain_turns(&self, spec: &super::Sided) -> Option<bool> {
        let obj = &self.object;
        let ends = |s: &super::Sided| {
            let infos = super::classify::classify(obj, s).ok()?;
            let chains = super::chain::build_chains(
                obj,
                &infos,
                &obj.vertex_edges(),
                &s.profile,
                &s.sides,
                s.primary,
            )
            .ok()?;
            let [c] = chains.as_slice() else { return None };
            if c.closed {
                return None;
            }
            Some((*c.verts.first()?, *c.verts.last()?))
        };
        let built = self.spec.with_spec(BlendSpec {
            edges: self.edges.clone(),
            ..self.spec.spec.clone()
        });
        let (a0, a1) = ends(&built)?;
        let (b0, b1) = ends(spec)?;
        if (a0, a1) == (b0, b1) {
            Some(false)
        } else if (a0, a1) == (b1, b0) {
            Some(true)
        } else {
            None
        }
    }
}

/// Test hook for [`same_geometry`].
#[doc(hidden)]
pub fn same_geometry_for_test(x: &Object, y: &Object, tolerance: f64) -> bool {
    same_geometry(x, y, tolerance)
}

/// Same faces, as cyclically matching rings of positions within `tol`
/// (winding kept), in any order.
pub(crate) fn same_geometry(x: &Object, y: &Object, tolerance: f64) -> bool {
    let rings = |o: &Object| -> Vec<(Vec<Vec<Point3>>, Point3)> {
        o.faces()
            .values()
            .map(|f| {
                let loops: Vec<Vec<Point3>> = std::iter::once(f.outer_loop)
                    .chain(f.inner_loops.iter().copied())
                    .map(|l| o.loop_positions(l).collect())
                    .collect();
                let c = loops[0]
                    .iter()
                    .fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + p.to_vec())
                    / loops[0].len() as f64;
                (loops, Point3::new(c.x, c.y, c.z))
            })
            .collect()
    };
    let cyclic = |a: &[Point3], b: &[Point3]| {
        a.len() == b.len()
            && (0..b.len()).any(|s| {
                a.iter()
                    .enumerate()
                    .all(|(i, p)| p.approx_eq(b[(i + s) % b.len()], tolerance))
            })
    };
    let same_face = |a: &[Vec<Point3>], b: &[Vec<Point3>]| {
        a.len() == b.len()
            && cyclic(&a[0], &b[0])
            && a[1..].iter().all(|h| b[1..].iter().any(|g| cyclic(h, g)))
    };
    let xs = rings(x);
    let ys = rings(y);
    if xs.len() != ys.len() {
        return false;
    }
    // Faces by centroid in a grid of cells wider than the tolerance, so a
    // match is in the same or a neighboring cell (a scan has 400k faces).
    let grid = CentroidGrid::new(ys.iter().map(|(_, c)| *c), tolerance);
    let mut used = vec![false; ys.len()];
    for (loops, c) in xs {
        let Some(i) = grid
            .near(c)
            .find(|&i| !used[i] && c.approx_eq(ys[i].1, tolerance) && same_face(&loops, &ys[i].0))
        else {
            return false;
        };
        used[i] = true;
    }
    same_marks(x, y, tolerance)
}

/// The same soft and crease edges away from blends, matched by midpoint
/// within `tol`. A blend's own edges (its seams, its rails) are rebuilt
/// with it, so a mark on one is not the restore's to keep.
fn same_marks(x: &Object, y: &Object, tolerance: f64) -> bool {
    let marked = |o: &Object, crease: bool| -> Vec<Point3> {
        let on_blend = |e: &crate::topo::Edge| {
            std::iter::once(e.half_edge)
                .chain(e.twin_half_edge)
                .any(|h| {
                    o.faces()[o.loops()[o.half_edges()[h].loop_id].face]
                        .blend
                        .is_some()
                })
        };
        o.edges()
            .iter()
            .filter(|(_, e)| (if crease { e.crease } else { e.soft }) && !on_blend(e))
            .filter_map(|(id, _)| o.edge_endpoints(id))
            .map(|(a, b)| a + (b - a) * 0.5)
            .collect()
    };
    [false, true].into_iter().all(|crease| {
        let (xs, ys) = (marked(x, crease), marked(y, crease));
        if xs.len() != ys.len() {
            return false;
        }
        let grid = CentroidGrid::new(ys.iter().copied(), tolerance);
        let mut used = vec![false; ys.len()];
        xs.into_iter().all(|m| {
            let Some(i) = grid
                .near(m)
                .find(|&i| !used[i] && m.approx_eq(ys[i], tolerance))
            else {
                return false;
            };
            used[i] = true;
            true
        })
    })
}

/// Points bucketed in cubic cells four tolerances wide.
pub(crate) struct CentroidGrid {
    cell: f64,
    cells: BTreeMap<[i64; 3], Vec<usize>>,
}

impl CentroidGrid {
    pub(crate) fn new(points: impl Iterator<Item = Point3>, tolerance: f64) -> Self {
        let cell = 4.0 * tolerance.max(tol::POINT_MERGE);
        let mut cells: BTreeMap<[i64; 3], Vec<usize>> = BTreeMap::new();
        for (i, p) in points.enumerate() {
            cells.entry(Self::key(cell, p)).or_default().push(i);
        }
        Self { cell, cells }
    }

    fn key(cell: f64, p: Point3) -> [i64; 3] {
        [
            (p.x / cell).floor() as i64,
            (p.y / cell).floor() as i64,
            (p.z / cell).floor() as i64,
        ]
    }

    /// Indices in the cell of `p` and its 26 neighbors, in index order.
    pub(crate) fn near(&self, p: Point3) -> impl Iterator<Item = usize> + '_ {
        let k = Self::key(self.cell, p);
        let mut out: Vec<usize> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(v) = self.cells.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                        out.extend(v);
                    }
                }
            }
        }
        out.sort_unstable();
        out.into_iter()
    }
}

impl Object {
    /// Whether a blend face borders `face` (across one of its edges).
    pub fn face_borders_blend(&self, face: FaceId) -> bool {
        self.faces().get(face).is_some()
            && self.face_loops(face).into_iter().any(|l| {
                self.loop_half_edges(l).any(|h| {
                    self.half_edges()[h].twin.is_some_and(|t| {
                        let g = self.loops()[self.half_edges()[t].loop_id].face;
                        self.blend_of_face(g).is_some()
                    })
                })
            })
    }

    /// The blend id of a tagged face.
    pub fn blend_of_face(&self, face: FaceId) -> Option<BlendId> {
        self.faces().get(face).and_then(|f| f.blend).map(|t| t.id)
    }

    /// Every blend on the object, ascending id, each verified (pure; its
    /// cost grows with the blend count, so callers cache it).
    pub fn blend_features(&self) -> Vec<BlendFeature> {
        FEATURE_SCANS.with(|c| c.set(c.get() + 1));
        let mut by_id: BTreeMap<BlendId, (BlendKind, Vec<FaceId>)> = BTreeMap::new();
        for (fid, f) in self.faces() {
            if let Some(t) = f.blend {
                by_id
                    .entry(t.id)
                    .or_insert((t.kind, Vec::new()))
                    .1
                    .push(fid);
            }
        }
        by_id
            .into_iter()
            .map(|(id, (kind, faces))| self.verified_feature(id, kind, faces))
            .collect()
    }

    /// Blend `id` alone, verified: exactly the row [`Object::blend_features`]
    /// lists for it, at the cost of verifying this blend only (the later
    /// blends its restoration takes off and puts back are part of that
    /// verification, as they are in the list). `None` when no face carries
    /// the id.
    pub fn blend_feature(&self, id: BlendId) -> Option<BlendFeature> {
        let mut kind = None;
        let mut faces = Vec::new();
        for (fid, f) in self.faces() {
            if let Some(t) = f.blend
                && t.id == id
            {
                // The list keeps the kind of the first face in slot order.
                kind.get_or_insert(t.kind);
                faces.push(fid);
            }
        }
        kind.map(|kind| self.verified_feature(id, kind, faces))
    }

    /// One row of [`Object::blend_features`]: blend `id` (its kind and its
    /// faces in slot order, as gathered by the caller) verified by restoring
    /// it.
    fn verified_feature(&self, id: BlendId, kind: BlendKind, faces: Vec<FaceId>) -> BlendFeature {
        FEATURE_VERIFICATIONS.with(|c| c.set(c.get() + 1));
        // Intact means the whole edit works: the restoration and, with
        // later blends taken off ahead of it, putting them back, each by
        // its pick as a Resize or Remove puts it back (also inside a
        // Push/Pull, which builds its own put-backs as before picks).
        let restored = super::with_pick_forms(|| {
            self.restore_blend(id).and_then(|r| {
                if r.dependents.is_empty() {
                    Ok(r)
                } else {
                    r.rewind().map(|_| r)
                }
            })
        });
        let size = match &restored {
            Ok(r) => Some(r.size),
            Err(_) => faces.iter().find_map(|&f| match self.faces()[f].surface {
                Some(SurfaceRef::Cylinder { radius, .. }) => Some(radius),
                Some(SurfaceRef::Torus { minor_radius, .. }) => Some(minor_radius),
                Some(SurfaceRef::Sphere { radius, .. }) => Some(radius),
                _ => None,
            }),
        };
        BlendFeature {
            id,
            kind,
            faces,
            size,
            intact: restored.is_ok(),
        }
    }

    /// Restores the sharp geometry under blend `id` (WP08 §2): by its
    /// record when it has one (taking later blends in the way off ahead of
    /// it, see [`Object::unwind_blend`]), else by derivation verified by
    /// re-blending the restored edges with the derived profile. A record
    /// that does not fit falls back to the derivation, accepted only when
    /// it finds the recorded kind at the recorded size (the kind alone for
    /// a round with radius handles, whose `radius` is not a size).
    ///
    /// # Errors
    /// `UnknownBlend` for an id no face carries; `BlendModified` when the
    /// restoration is undefined or does not reproduce the blend (with a
    /// record, whatever the derivation's own refusal).
    pub(crate) fn restore_blend(&self, id: BlendId) -> Result<Restored, BlendError> {
        if self.has_blend_record(id) {
            match self.unwind_blend(id) {
                Ok(u) => {
                    let region: BTreeSet<FaceId> = self
                        .faces()
                        .iter()
                        .filter(|(_, f)| f.blend.is_some_and(|t| t.id == id))
                        .map(|(fid, _)| fid)
                        .collect();
                    let size = match &u.spec.profile {
                        BlendProfile::Bullnose { .. } => self
                            .bullnose_radius(&region)
                            .ok_or(BlendError::BlendModified)?,
                        p => p.size().ok_or(BlendError::BlendModified)?,
                    };
                    return Ok(Restored {
                        id,
                        segments: self.blend_records()[&id].spec.edges.clone(),
                        edges: u.spec.edges.clone(),
                        spec: u.spec,
                        face_map: u.face_map,
                        object: u.object,
                        size,
                        dependents: u.dependents,
                    });
                }
                Err(BlendError::UnknownBlend) => return Err(BlendError::UnknownBlend),
                Err(_) => {
                    // The record no longer fits: the derivation stands in
                    // only when it finds the blend the record describes, of
                    // its kind and size. Another reading of what is left (a
                    // chamfer across a different corner) is not this blend,
                    // and a blend the derivation cannot restore at all has
                    // been changed, whatever the derivation's own reason.
                    let recorded = self.blend_records()[&id].spec.profile.clone();
                    let derived = self
                        .restore_blend_derived(id)
                        .map_err(|_| BlendError::BlendModified)?;
                    return if same_profile_size(
                        &recorded,
                        &derived.spec.profile,
                        !derived.spec.handles.is_empty(),
                    ) {
                        Ok(derived)
                    } else {
                        Err(BlendError::BlendModified)
                    };
                }
            }
        }
        self.restore_blend_derived(id)
    }

    /// [`Object::restore_blend`] by derivation alone.
    fn restore_blend_derived(&self, id: BlendId) -> Result<Restored, BlendError> {
        let modified = BlendError::BlendModified;
        let region: BTreeSet<FaceId> = self
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| t.id == id))
            .map(|(fid, _)| fid)
            .collect();
        if region.is_empty() {
            return Err(BlendError::UnknownBlend);
        }
        let kind = self.faces()[*region.iter().next().expect("non-empty")]
            .blend
            .expect("tagged")
            .kind;
        let plan = super::restore::restoration(self, &region)?;
        let applied = self.apply_patch(&plan.patch).map_err(|_| modified)?;
        let origin: BTreeMap<FaceId, FaceId> = applied
            .faces
            .iter()
            .copied()
            .zip(plan.neighbours.iter().copied())
            .collect();
        let restored = applied.object;
        // The restored sharp edges: both ends restored corners.
        let restored_positions: Vec<Point3> = plan
            .restored_pts
            .iter()
            .filter_map(|&i| match plan.patch.verts[i] {
                PVert::New(p) => Some(p),
                PVert::Existing(_) => None,
            })
            .collect();
        let is_restored = |p: Point3| {
            restored_positions
                .iter()
                .any(|q| q.approx_eq(p, tol::POINT_MERGE))
        };
        let sides: Option<[FaceId; 2]> = plan.sides.and_then(|(a, b)| {
            let back = |f: FaceId| origin.iter().find(|(_, o)| **o == f).map(|(n, _)| *n);
            Some([back(a)?, back(b)?])
        });
        let must_touch: Option<FaceId> = match plan.touching {
            Some(super::restore::Key::Face(f)) => {
                origin.iter().find(|(_, o)| **o == f).map(|(n, _)| *n)
            }
            Some(super::restore::Key::Virt(i)) => {
                applied.faces.get(plan.neighbours.len() + i).copied()
            }
            None => None,
        };
        let continued = |e: EdgeId| {
            restored.edge_faces(e).is_some_and(|(x, y)| {
                let (Some(&ox), Some(&oy)) = (origin.get(&x), origin.get(&y)) else {
                    return false;
                };
                plan.continued.contains(&(ox.min(oy), ox.max(oy)))
            })
        };
        // A restored edge has strip facets running along it, against one of
        // its faces (an unpicked edge between two restored corners has not).
        let strips: Vec<FaceId> = region
            .iter()
            .copied()
            .filter(|&f| {
                self.faces()[f]
                    .blend
                    .is_some_and(|t| t.role == BlendRole::Strip)
            })
            .collect();
        let along_strip = |e: EdgeId| -> bool {
            let (Some((p, q)), Some((x, y))) = (restored.edge_endpoints(e), restored.edge_faces(e))
            else {
                return false;
            };
            let Ok(d) = (q - p).normalized() else {
                return false;
            };
            // A rail: a strip facet's edge against `side` parallel to the
            // candidate — exactly for flat strips and rims (homothetic
            // chords), within a taper's half-angle on a cone; the arc chords
            // where a strip meets an end face never are.
            let tapered = strips
                .iter()
                .any(|&f| matches!(self.faces()[f].surface, Some(SurfaceRef::Cone { .. })));
            let parallel = if tapered {
                tol::BLEND_RAIL_PARALLEL_TAPERED
            } else {
                1.0 - tol::BLEND_RAIL_PARALLEL_DEFECT
            };
            let rail_on = |side: FaceId| {
                strips.iter().any(|&s| {
                    self.loop_half_edges(self.faces()[s].outer_loop).any(|h| {
                        let he = self.half_edges()[h];
                        let a = self.vertices()[he.origin].position;
                        let b = self.vertices()[self.half_edges()[he.next].origin].position;
                        he.twin.is_some_and(|t| {
                            self.loops()[self.half_edges()[t].loop_id].face == side
                        }) && (b - a)
                            .normalized()
                            .is_ok_and(|u| u.dot(d).abs() >= parallel)
                    })
                })
            };
            [x, y]
                .iter()
                .all(|f| origin.get(f).is_some_and(|&o| rail_on(o)))
        };
        let edges: Vec<EdgeId> = restored
            .edges()
            .keys()
            .filter(|&e| {
                (plan.consumed != super::restore::Consumed::None || along_strip(e)) &&
                (continued(e)
                    || restored
                        .edge_endpoints(e)
                        .is_some_and(|(a, b)| is_restored(a) && is_restored(b)))
                    && restored.edge_convexity(e).is_some()
                    // A bullnose's edges lie against its two sides.
                    && must_touch.is_none_or(|m| {
                        restored.edge_faces(e).is_some_and(|(x, y)| x == m || y == m)
                    })
                    && sides.is_none_or(|ss| {
                        restored
                            .edge_faces(e)
                            .is_some_and(|(x, y)| ss.contains(&x) || ss.contains(&y))
                    })
            })
            .collect();
        if edges.is_empty() {
            return Err(modified);
        }
        // Measured on the edges in an order read from the geometry (each
        // edge's midpoint first in x, then y, then z), the first that
        // measures, so no edge number decides what is read.
        let mut by_place = edges.clone();
        by_place.sort_by_key(|&e| {
            restored
                .edge_endpoints(e)
                .map(|(p, q)| super::chain::lex_key(p + (q - p) * 0.5))
        });
        let profile = (0..by_place.len())
            .find_map(|k| {
                self.measured_profile(
                    &restored,
                    &origin,
                    &region,
                    kind,
                    &by_place[k..],
                    plan.consumed,
                )
                .ok()
            })
            .ok_or(modified)?;
        let (profile, sides) = self.derived_sides(
            id,
            &restored,
            &origin,
            &region,
            &edges,
            plan.consumed,
            profile,
        );

        // Verification: re-blending reproduces the blend. A stopped or
        // tapered fillet's stops and end radii are read back too.
        let mut candidates: Vec<BlendSpec> = Vec::new();
        let base = BlendSpec {
            pick: None,
            edges: edges.clone(),
            profile: profile.clone(),
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        let ends = chain_ends(&restored, &edges);
        let has_runout = region.iter().any(|&f| {
            self.faces()[f]
                .blend
                .is_some_and(|t| t.role == BlendRole::Runout)
        });
        let tapered = region
            .iter()
            .any(|&f| matches!(self.faces()[f].surface, Some(SurfaceRef::Cone { .. })))
            && kind == BlendKind::Fillet;
        if let (true, Some((a, b, _))) = (has_runout, ends) {
            let (da, db) = (self.stop_at(&region, a, b), self.stop_at(&region, b, a));
            for (start, end) in [(da, db), (db, da)] {
                candidates.push(BlendSpec {
                    stops: Some(super::BlendStops { start, end }),
                    ..base.clone()
                });
            }
        } else if let (true, Some((a, b, len))) = (tapered, ends) {
            let theta = restored.edge_dihedral(edges[0]).ok_or(modified)?;
            let (ra, rb) = (
                self.end_radius(&region, a, b, theta).ok_or(modified)?,
                self.end_radius(&region, b, a, theta).ok_or(modified)?,
            );
            for (r0, r1) in [(ra, rb), (rb, ra)] {
                candidates.push(BlendSpec {
                    profile: match &profile {
                        BlendProfile::Round { segments, .. } => BlendProfile::Round {
                            radius: r0,
                            segments: *segments,
                        },
                        p => p.clone(),
                    },
                    handles: vec![
                        super::RadiusHandle {
                            at: 0.0,
                            radius: r0,
                        },
                        super::RadiusHandle {
                            at: len,
                            radius: r1,
                        },
                    ],
                    ..base.clone()
                });
            }
        } else {
            candidates.push(base);
        }
        let verified = candidates
            .into_iter()
            .map(|spec| super::Sided {
                sides: sides.clone(),
                ..super::Sided::from(spec)
            })
            .find(|spec| {
                restored
                    .blend_edges_plain(spec)
                    .is_ok_and(|(again, _)| same_geometry(self, &again, tol::BLEND_VERIFY))
            });
        let Some(spec) = verified else {
            return Err(modified);
        };
        let profile = spec.profile.clone();
        let size = match &profile {
            BlendProfile::Bullnose { .. } => self.bullnose_radius(&region).ok_or(modified)?,
            p => p.size().ok_or(modified)?,
        };
        let face_map: BTreeMap<FaceId, FaceId> = origin.iter().map(|(n, o)| (*o, *n)).collect();
        Ok(Restored {
            id,
            spec: spec.clone(),
            face_map,
            object: restored,
            edges,
            size,
            dependents: Vec::new(),
            segments: Vec::new(),
        })
    }

    /// The naming of a derived chamfer's sides, which must not follow edge
    /// numbers: side A is the side whose measured setback equals the
    /// record's first setback, where blend `id` has a record whose profile
    /// the measurements match, else the side with the smaller setback.
    /// Each run of `edges` is measured on its own and named the same way
    /// along it. Returns the profile so named, and side A of every edge;
    /// any other profile, an even chamfer, or a run that cannot be measured
    /// leaves the profile as measured and names no side.
    #[allow(clippy::too_many_arguments)]
    fn derived_sides(
        &self,
        id: BlendId,
        restored: &Object,
        origin: &BTreeMap<FaceId, FaceId>,
        region: &BTreeSet<FaceId>,
        edges: &[EdgeId],
        consumed: super::restore::Consumed,
        profile: BlendProfile,
    ) -> (BlendProfile, super::Sides) {
        let none = |p: BlendProfile| (p, super::Sides::default());
        let BlendProfile::Chamfer {
            setback_a: a,
            setback_b: b,
        } = profile
        else {
            return none(profile);
        };
        if !super::record::has_sides(&profile) {
            return none(profile);
        }
        let near = |x: f64, y: f64| (x - y).abs() <= tol::BLEND_VERIFY;
        let first = match self.blend_records().get(&id).map(|r| &r.spec.profile) {
            Some(&BlendProfile::Chamfer {
                setback_a: ra,
                setback_b: rb,
            }) if (near(a, ra) && near(b, rb)) || (near(a, rb) && near(b, ra)) => ra,
            _ => a.min(b),
        };
        let (first, second) = if near(a, first) { (a, b) } else { (b, a) };
        let named = BlendProfile::Chamfer {
            setback_a: first,
            setback_b: second,
        };
        let mut out = Vec::new();
        for run in super::record::edge_runs(restored, edges, &profile) {
            // Measured on the run's edge first in x, then y, then z.
            let Some(i) = run.iter().min_by_key(|i| {
                restored
                    .edge_endpoints(i.edge)
                    .map(|(p, q)| super::chain::lex_key(p + (q - p) * 0.5))
            }) else {
                continue;
            };
            let Some((x, sx)) = self.measured_side_a(restored, origin, region, i.edge, consumed)
            else {
                return none(profile);
            };
            // `x` carries setback `sx`; side A is the face whose setback is
            // the first one.
            let side_a = if (sx - first).abs() <= (sx - second).abs() {
                x
            } else if x == i.a {
                i.b
            } else {
                i.a
            };
            out.extend(super::record::run_sides(restored, &run, side_a == i.b));
        }
        let n = out.len();
        (named, super::Sides::of_segments(&out, &vec![true; n]))
    }

    /// Face A of `edge` as [`Object::measured_profile`] measures a chamfer
    /// on it alone, with the setback measured on that face.
    fn measured_side_a(
        &self,
        restored: &Object,
        origin: &BTreeMap<FaceId, FaceId>,
        region: &BTreeSet<FaceId>,
        edge: EdgeId,
        consumed: super::restore::Consumed,
    ) -> Option<(FaceId, f64)> {
        let (fa, fb) = restored.edge_faces(edge)?;
        let fa = match (origin.get(&fa), origin.get(&fb)) {
            (None, Some(_)) => fb,
            _ => fa,
        };
        match self
            .measured_profile(
                restored,
                origin,
                region,
                BlendKind::Chamfer,
                &[edge],
                consumed,
            )
            .ok()?
        {
            BlendProfile::Chamfer { setback_a, .. } => Some((fa, setback_a)),
            _ => None,
        }
    }

    /// A stopped end's distance (WP07 §5.1) at chain end `a` (the other end
    /// `b`): from `a` to the station where the strip starts, read from the
    /// run-out fan whose apex lies on the edge nearest `a`; 0 without one.
    fn stop_at(&self, region: &BTreeSet<FaceId>, a: Point3, b: Point3) -> f64 {
        let Ok(d) = (b - a).normalized() else {
            return 0.0;
        };
        let on_line = |p: Point3| ((p - a) - d * (p - a).dot(d)).length() <= tol::BLEND_VERIFY;
        region
            .iter()
            .filter(|&&f| {
                self.faces()[f]
                    .blend
                    .is_some_and(|t| t.role == BlendRole::Runout)
            })
            .filter_map(|&f| {
                let ring: Vec<Point3> = self.loop_positions(self.faces()[f].outer_loop).collect();
                let apex = ring.iter().copied().find(|&p| on_line(p))?;
                let other = ring.iter().copied().find(|&p| !on_line(p))?;
                Some(((apex - a).dot(d), (other - a).dot(d)))
            })
            .filter(|&(t_apex, _)| t_apex < (b - a).length() / 2.0)
            .map(|(_, t_station)| t_station)
            .next()
            .unwrap_or(0.0)
    }

    /// A taper's radius at chain end `a` (the other end `b`): the rail on
    /// one face at that end, `r = d·tan(θ/2)` from its setback `d`.
    fn end_radius(
        &self,
        region: &BTreeSet<FaceId>,
        a: Point3,
        b: Point3,
        theta: f64,
    ) -> Option<f64> {
        let d = (b - a).normalized().ok()?;
        // The strip vertices nearest `a` along the edge: the end station.
        let mut best: Option<(f64, f64)> = None;
        for &f in region {
            for p in self.loop_positions(self.faces()[f].outer_loop) {
                let t = (p - a).dot(d);
                let off = ((p - a) - d * t).length();
                if off <= tol::BLEND_VERIFY {
                    continue;
                }
                // At the end station, the rails lie farthest from the edge.
                if best.is_none_or(|(bt, bo)| {
                    t < bt - tol::BLEND_VERIFY || (t <= bt + tol::BLEND_VERIFY && off > bo)
                }) {
                    best = Some((t, off));
                }
            }
        }
        best.map(|(_, off)| off * trig::tan(theta / 2.0))
    }

    /// A bullnose strip's radius.
    fn bullnose_radius(&self, region: &BTreeSet<FaceId>) -> Option<f64> {
        region.iter().find_map(|&f| match self.faces()[f].surface {
            Some(SurfaceRef::Cylinder { radius, .. }) => Some(radius),
            _ => None,
        })
    }

    /// The profile that re-creates blend `region` on the restored `edges`
    /// (WP08 §2.4): the radius of a round or cove from the strip claims, a
    /// chamfer's setbacks from its rail points.
    fn measured_profile(
        &self,
        restored: &Object,
        origin: &BTreeMap<FaceId, FaceId>,
        region: &BTreeSet<FaceId>,
        kind: BlendKind,
        edges: &[EdgeId],
        consumed: super::restore::Consumed,
    ) -> Result<BlendProfile, BlendError> {
        let modified = BlendError::BlendModified;
        let strips: Vec<FaceId> = region
            .iter()
            .copied()
            .filter(|&f| {
                self.faces()[f]
                    .blend
                    .is_some_and(|t| t.role == BlendRole::Strip)
            })
            .collect();
        // Facets across: strip faces touching one rail face (side A of the
        // first restored edge) count the segments.
        let e0 = edges[0];
        let (fa, fb) = restored.edge_faces(e0).ok_or(modified)?;
        let touches = |f: FaceId, g: FaceId| {
            self.face_loops(f).into_iter().any(|l| {
                self.loop_half_edges(l).any(|h| {
                    self.half_edges()[h]
                        .twin
                        .is_some_and(|t| self.loops()[self.half_edges()[t].loop_id].face == g)
                })
            })
        };
        // A side the restoration re-created has no face in `self`: walk from
        // the other side to the facets' dead end (a hemisphere's pole).
        let (fa, fb) = match (origin.get(&fa), origin.get(&fb)) {
            (None, Some(_)) => (fb, fa),
            _ => (fa, fb),
        };
        let fa_orig = *origin.get(&fa).ok_or(modified)?;
        let fb_orig = origin.get(&fb).copied();
        let (p0, p1) = restored.edge_endpoints(e0).ok_or(modified)?;
        let d = (p1 - p0).normalized().map_err(|_| modified)?;
        let mid = p0 + (p1 - p0) * 0.5;
        // Facets across one section: from the strip facet on face A nearest
        // the restored edge, across rulings along it, to face B.
        let centroid = |f: FaceId| {
            let ps: Vec<Point3> = self.loop_positions(self.faces()[f].outer_loop).collect();
            let c = ps
                .iter()
                .fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + p.to_vec())
                / ps.len() as f64;
            Point3::new(c.x, c.y, c.z)
        };
        let mut cur = strips
            .iter()
            .copied()
            .filter(|&s| touches(s, fa_orig))
            .min_by(|&x, &y| {
                (centroid(x) - mid)
                    .length()
                    .total_cmp(&(centroid(y) - mid).length())
            })
            .ok_or(modified)?;
        let mut n = 1usize;
        let mut seen = BTreeSet::from([cur]);
        let mut walk = vec![cur];
        while fb_orig.is_none_or(|g| !touches(cur, g)) {
            let next = self.face_loops(cur).into_iter().find_map(|l| {
                self.loop_half_edges(l).find_map(|h| {
                    let he = self.half_edges()[h];
                    let g = self.loops()[self.half_edges()[he.twin?].loop_id].face;
                    let a = self.vertices()[he.origin].position;
                    let b = self.vertices()[self.half_edges()[he.next].origin].position;
                    // Rulings run along the restored edge (exactly for flat
                    // strips and rims, within a taper's half-angle for a
                    // cone); a miter edge runs well off it.
                    let along = (b - a).normalized().ok()?.dot(d).abs() >= 0.99;
                    (along && strips.contains(&g) && !seen.contains(&g)).then_some(g)
                })
            });
            let Some(g) = next else {
                if fb_orig.is_none() {
                    break;
                }
                return Err(modified);
            };
            seen.insert(g);
            walk.push(g);
            cur = g;
            n += 1;
        }
        let line_dist = |p: Point3| ((p - p0) - d * (p - p0).dot(d)).length();
        match kind {
            BlendKind::Chamfer => {
                // Rail points: the vertices of this segment's chamfer facet on
                // faces A and B.
                let rail = |side: FaceId| -> Option<f64> {
                    walk.iter().find_map(|&s| {
                        self.loop_positions(self.faces()[s].outer_loop)
                            .filter(|&p| {
                                restored.faces()[side].plane.signed_distance(p).abs()
                                    <= tol::SWEPT_PLANE_SLACK
                            })
                            .map(line_dist)
                            .min_by(f64::total_cmp)
                    })
                };
                let (a, b) = (rail(fa).ok_or(modified)?, rail(fb).ok_or(modified)?);
                Ok(BlendProfile::Chamfer {
                    setback_a: a,
                    setback_b: b,
                })
            }
            BlendKind::Fillet => {
                let claim = strips
                    .iter()
                    .find_map(|&s| self.faces()[s].surface)
                    .ok_or(modified)?;
                let (r, axis_dist) = match claim {
                    SurfaceRef::Cylinder {
                        axis_point, radius, ..
                    } => (radius, line_dist(axis_point)),
                    SurfaceRef::Torus { minor_radius, .. } => (minor_radius, f64::INFINITY),
                    SurfaceRef::Sphere { radius, .. } => (radius, f64::INFINITY),
                    // A linear taper: its end radii are read back with the
                    // verification's handles.
                    SurfaceRef::Cone { .. } => (0.0, f64::INFINITY),
                };
                let segments = u32::try_from(n).map_err(|_| modified)?;
                if consumed == super::restore::Consumed::Bullnose {
                    return Ok(BlendProfile::Bullnose { segments });
                }
                // A cove's arc is centered on the edge itself.
                if axis_dist <= tol::BLEND_VERIFY {
                    Ok(BlendProfile::Cove {
                        radius: r,
                        segments,
                    })
                } else {
                    Ok(BlendProfile::Round {
                        radius: r,
                        segments,
                    })
                }
            }
            BlendKind::Profile => {
                let frame = restored.edge_frame(e0, fa).ok_or(modified)?;
                self.measured_custom(
                    &walk,
                    fa_orig,
                    fb_orig.ok_or(modified)?,
                    p0,
                    d,
                    frame.t_a,
                    frame.t_b,
                )
            }
        }
    }

    /// A router profile read back from one section of its strip (WP08
    /// §2.4): the ruling points across the facets `walk` (face A to face B)
    /// in the restored edge's frame, normalized by the width; facets on one
    /// claimed arc become one arc segment, and the arc subdivision is the
    /// one that reproduces the facet count (straight lines otherwise).
    #[allow(clippy::too_many_arguments)]
    fn measured_custom(
        &self,
        walk: &[FaceId],
        fa: FaceId,
        fb: FaceId,
        p0: Point3,
        d: Vec3,
        ta: Vec3,
        tb: Vec3,
    ) -> Result<BlendProfile, BlendError> {
        let modified = BlendError::BlendModified;
        let shared = |f: FaceId, g: FaceId| -> Option<Point3> {
            self.face_loops(f).into_iter().find_map(|l| {
                self.loop_half_edges(l).find_map(|h| {
                    let he = self.half_edges()[h];
                    let t = he.twin?;
                    (self.loops()[self.half_edges()[t].loop_id].face == g)
                        .then(|| self.vertices()[he.origin].position)
                })
            })
        };
        let mut pts3: Vec<Point3> = vec![shared(walk[0], fa).ok_or(modified)?];
        for w in walk.windows(2) {
            pts3.push(shared(w[0], w[1]).ok_or(modified)?);
        }
        pts3.push(shared(*walk.last().ok_or(modified)?, fb).ok_or(modified)?);
        let (aa, ab, bb) = (ta.dot(ta), ta.dot(tb), tb.dot(tb));
        let det = aa * bb - ab * ab;
        if det.abs() <= tol::NORMALIZE_MIN_LENGTH {
            return Err(modified);
        }
        let uv = |p: Point3| -> [f64; 2] {
            let o = (p - p0) - d * (p - p0).dot(d);
            let (x, y) = (o.dot(ta), o.dot(tb));
            [(x * bb - y * ab) / det, (aa * y - ab * x) / det]
        };
        let raw: Vec<[f64; 2]> = pts3.iter().map(|&p| uv(p)).collect();
        let width = raw[0][0];
        if width <= tol::POINT_MERGE {
            return Err(modified);
        }
        let norm: Vec<[f64; 2]> = raw.iter().map(|p| [p[0] / width, p[1] / width]).collect();
        let n = norm.len() - 1;
        let b = norm[n][1];
        // Arc hints per facet from claims.
        let arc_of = |f: FaceId| -> Option<([f64; 2], SurfaceRef)> {
            match self.faces()[f].surface {
                Some(c @ SurfaceRef::Cylinder { axis_point, .. }) => {
                    let q = uv(axis_point);
                    Some(([q[0] / width, q[1] / width], c))
                }
                _ => None,
            }
        };
        let cross = |o: [f64; 2], a: [f64; 2], c: [f64; 2]| {
            (a[0] - o[0]) * (c[1] - o[1]) - (a[1] - o[1]) * (c[0] - o[0])
        };
        let mut segs: Vec<super::ProfileSeg> = Vec::new();
        let mut k = 0;
        while k < n {
            match arc_of(walk[k]) {
                Some((center, claim)) => {
                    let mut j = k + 1;
                    while j < n && arc_of(walk[j]).is_some_and(|(_, c)| c.same_surface(&claim)) {
                        j += 1;
                    }
                    segs.push(super::ProfileSeg::Arc {
                        to: norm[j],
                        center,
                        ccw: cross(center, norm[k], norm[k + 1]) > 0.0,
                    });
                    k = j;
                }
                None => {
                    segs.push(super::ProfileSeg::Line { to: norm[k + 1] });
                    k += 1;
                }
            }
        }
        let shape = super::ProfileShape { b, segs };
        if let Some(arc_segments) =
            (1..=96u32).find(|&a| shape.sample(a).is_ok_and(|p| p.len() == n + 1))
        {
            return Ok(BlendProfile::Custom {
                shape,
                width,
                arc_segments,
            });
        }
        let lines = super::ProfileShape {
            b,
            segs: norm[1..]
                .iter()
                .map(|&to| super::ProfileSeg::Line { to })
                .collect(),
        };
        Ok(BlendProfile::Custom {
            shape: lines,
            width,
            arc_segments: 1,
        })
    }

    /// Test hook for [`Object::remove_blend`].
    #[doc(hidden)]
    pub fn remove_blend_for_test(&self, id: BlendId) -> Result<(Object, Vec<EdgeId>), BlendError> {
        self.remove_blend(id)
    }

    /// Removes blend `id`, restoring its sharp edges; later blends that ran
    /// into it are put back on the restored geometry.
    pub(crate) fn remove_blend(&self, id: BlendId) -> Result<(Object, Vec<EdgeId>), BlendError> {
        let r = self.restore_blend(id)?;
        let object = r.rewind()?;
        Ok(Self::restored_edges(r, object))
    }

    /// Removes blend `id` as the Remove command does: as
    /// [`Object::remove_blend`], but a later blend that cannot be put back
    /// is left off, removed ([`Restored::rewind_dropping`]), so the removal
    /// refuses only where its own restoration does.
    pub(crate) fn remove_blend_dropping(
        &self,
        id: BlendId,
    ) -> Result<(Object, Vec<EdgeId>), BlendError> {
        let r = self.restore_blend(id)?;
        let object = r.rewind_dropping();
        Ok(Self::restored_edges(r, object))
    }

    /// `r`'s restored edges that `object` still has, with `object`.
    fn restored_edges(r: Restored, object: Object) -> (Object, Vec<EdgeId>) {
        let edges: Vec<EdgeId> = r
            .edges
            .into_iter()
            .filter(|e| object.edges().contains_key(*e))
            .collect();
        (object, edges)
    }

    /// Puts back the blend `located` (its record located on `self`) by
    /// its pick, D5 of the picked-edges design: the first of these forms
    /// that builds, each as [`Object::blend_edges_sided`] builds it unless
    /// said otherwise. (1) The located `follow` edges, each with its
    /// tangent run on `self` (stopping before the segments `located` keeps
    /// off), and the located `exact` edges, whose run does not propagate.
    /// (2) Where there are `exact` segments: as (1) with them followed too.
    /// (3) The located picked edges alone, unexpanded, built plainly on
    /// `self` as it stands (no corner re-solve): a mitered end. (4) The
    /// record's edges, as every put-back was built before picks.
    ///
    /// A record without a pick, one with stops or radius handles (measured
    /// along the chain as recorded), one whose pick locates no edge, and
    /// any put-back inside a Push/Pull use form 4 alone.
    ///
    /// # Errors
    /// Form 4's refusal when every form fails.
    pub(crate) fn put_back_by_pick(
        &self,
        located: &super::Sided,
    ) -> Result<(Object, BlendReport), BlendError> {
        let today = || {
            let out = self.blend_edges_sided(located);
            if out.is_ok() {
                note_blend_put_back_form(4);
            }
            out
        };
        let Some(pick) = located.pick.as_ref().filter(|_| {
            super::pick_forms_on() && located.stops.is_none() && located.handles.is_empty()
        }) else {
            return today();
        };
        let (follow, exact) = pick.locate(self);
        if follow.is_empty() && exact.is_empty() {
            return today();
        }
        let built = |form: u8, out: Result<(Object, BlendReport), BlendError>| {
            let out = out.ok();
            if out.is_some() {
                note_blend_put_back_form(form);
            }
            out
        };
        if let Some(out) = built(1, self.by_pick(located, &follow, &exact, false)) {
            return Ok(out);
        }
        if !exact.is_empty()
            && let Some(out) = built(2, self.by_pick(located, &follow, &exact, true))
        {
            return Ok(out);
        }
        let picked: Vec<EdgeId> = follow.iter().chain(&exact).copied().collect();
        let plain = located.with_spec(BlendSpec {
            edges: picked,
            ..located.spec.clone()
        });
        if let Some(out) = built(3, self.blend_edges_plain(&plain)) {
            return Ok(out);
        }
        today()
    }

    /// Form 1 (or with `all_follow`, form 2) of [`Object::put_back_by_pick`].
    /// Where the picked edges meet another blend, the corner is solved
    /// again with it ([`CornerResolve`]) from the picked edges, which
    /// follow their tangent runs there as every put-back's edges do, on the
    /// object with that blend taken off, short of the edges of the blends
    /// in the re-solve and of those kept off; an `exact` one only along its
    /// own run unless `all_follow`. No plain build is tried there: that is
    /// form 3. Elsewhere, the picked edges, each followed one with its
    /// tangent run on `self` short of the edges kept off, are built as
    /// [`Object::blend_edges_sided`] builds them.
    fn by_pick(
        &self,
        located: &super::Sided,
        follow: &[EdgeId],
        exact: &[EdgeId],
        all_follow: bool,
    ) -> Result<(Object, BlendReport), BlendError> {
        let pick = located.pick.as_ref().expect("a put-back by its pick");
        let mut picked = located.with_spec(BlendSpec {
            edges: follow.iter().chain(exact).copied().collect(),
            ..located.spec.clone()
        });
        if !all_follow {
            picked.no_follow.clone_from(&pick.exact);
        }
        if let Some(corners) = CornerResolve::prepare(self, &picked) {
            return corners
                .run(&picked, |o, s| o.blend_pass(s))
                .map_err(|f| match f {
                    PlanFail::Hard(e) => e,
                    PlanFail::Size(limited_by) => BlendError::RadiusTooLarge {
                        max: 0.0,
                        limited_by,
                    },
                    PlanFail::Obstructed(at) => BlendError::Obstructed { at },
                });
        }
        self.blend_edges_sided(&self.pick_form(located, follow, exact, all_follow))
    }

    /// `located` on the located picked edges `follow` and `exact`, each
    /// followed one along its tangent run on `self` short of the segments
    /// `located` keeps off (an `exact` one too where `all_follow`).
    fn pick_form(
        &self,
        located: &super::Sided,
        follow: &[EdgeId],
        exact: &[EdgeId],
        all_follow: bool,
    ) -> super::Sided {
        let pick = located.pick.as_ref().expect("a put-back by its pick");
        let own: Vec<SegmentTest> = pick
            .follow
            .iter()
            .chain(&pick.exact)
            .filter_map(|&x| SegmentTest::new(x))
            .collect();
        let fences: Vec<SegmentTest> = located
            .keep_off
            .iter()
            .flatten()
            .filter_map(|&x| SegmentTest::new(x))
            .collect();
        let stop = |x: EdgeId| {
            !fences.is_empty()
                && self.edge_endpoints(x).is_some_and(|(p, q)| {
                    fences.iter().any(|t| t.holds(p, q)) && !own.iter().any(|t| t.holds(p, q))
                })
        };
        let mut edges: Vec<EdgeId> = Vec::new();
        let mut query = super::query::ChainQuery::new(self);
        let seeds = follow
            .iter()
            .map(|&e| (e, true))
            .chain(exact.iter().map(|&e| (e, all_follow)));
        for (e, propagate) in seeds {
            for x in query.logical_edge_short_of(e, propagate, &stop) {
                if !edges.contains(&x) {
                    edges.push(x);
                }
            }
        }
        let mut out = located.with_spec(BlendSpec {
            edges,
            ..located.spec.clone()
        });
        if !all_follow {
            out.no_follow.clone_from(&pick.exact);
        }
        out
    }

    /// Test hook for [`Object::resize_blend`].
    #[doc(hidden)]
    pub fn resize_blend_for_test(
        &self,
        id: BlendId,
        profile: &BlendProfile,
    ) -> Result<(Object, BlendReport), BlendError> {
        self.resize_blend(id, profile)
    }

    /// Resizes (or changes the profile of) blend `id`: restore, then blend
    /// the restored edges with `profile` as a fresh fillet would (the corner
    /// re-solve included); later blends that ran into it are put back on
    /// the result.
    pub(crate) fn resize_blend(
        &self,
        id: BlendId,
        profile: &BlendProfile,
    ) -> Result<(Object, BlendReport), BlendError> {
        let r = self.restore_blend(id)?;
        r.reblend(id, &r.resized_spec(profile))
    }

    /// Resizes blend `id` as the Resize command does: as
    /// [`Object::resize_blend`], but a later blend that cannot be put back
    /// is left off, removed ([`Restored::reblend_dropping`]).
    pub(crate) fn resize_blend_dropping(
        &self,
        id: BlendId,
        profile: &BlendProfile,
    ) -> Result<(Object, BlendReport), BlendError> {
        let r = self.restore_blend(id)?;
        r.reblend_dropping(id, &r.resized_spec(profile))
    }

    /// Puts `dependents` back on `self` and re-reads `report`'s new faces
    /// from the tags (a put-back blend may trim them).
    pub(crate) fn rewind_report(
        &self,
        mut report: BlendReport,
        dependents: &[super::record::Dependent],
    ) -> Result<(Object, BlendReport), BlendError> {
        if dependents.is_empty() {
            return Ok((self.clone(), report));
        }
        let object = self.rewind_blends(dependents, &[])?;
        report = self.report_after_rewind(&object, report, dependents);
        Ok((object, report))
    }

    /// `report`, made on `self`, for `object`, `self` with `dependents` put
    /// back. A put-back can merge a reported blend with its own into one
    /// blend under a fresh id: the report then names the blend that
    /// survives in its place (each fresh blend touching the gone one's
    /// faces) and not the gone one. Its new faces are re-read from the
    /// tags, as a put-back blend may trim them.
    pub(crate) fn report_after_rewind(
        &self,
        object: &Object,
        mut report: BlendReport,
        dependents: &[super::record::Dependent],
    ) -> BlendReport {
        let ids = |o: &Object| -> BTreeSet<BlendId> {
            o.faces()
                .values()
                .filter_map(|f| f.blend.map(|t| t.id))
                .collect()
        };
        let (before, after) = (ids(self), ids(object));
        let fresh: Vec<BlendId> = after
            .iter()
            .copied()
            .filter(|b| !before.contains(b) && dependents.iter().all(|d| d.id != *b))
            .collect();
        let points = |o: &Object, b: BlendId| -> Vec<Point3> {
            o.faces()
                .values()
                .filter(|f| f.blend.is_some_and(|t| t.id == b))
                .flat_map(|f| o.loop_positions(f.outer_loop).collect::<Vec<_>>())
                .collect()
        };
        let mut blends: Vec<BlendId> = Vec::new();
        for &b in &report.blends {
            if after.contains(&b) {
                if !blends.contains(&b) {
                    blends.push(b);
                }
                continue;
            }
            let gone = points(self, b);
            for &f in &fresh {
                let touches = points(object, f)
                    .iter()
                    .any(|p| gone.iter().any(|q| q.approx_eq(*p, tol::POINT_MERGE)));
                if touches && !blends.contains(&f) {
                    blends.push(f);
                }
            }
        }
        report.blends = blends;
        report.new_faces = object
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| report.blends.contains(&t.id)))
            .map(|(id, _)| id)
            .collect();
        report
            .edge_map
            .retain(|_, e| object.edges().contains_key(*e));
        report
    }
}

/// Whether two profiles are one kind at one size, within
/// [`tol::BLEND_VERIFY`]: a round and a cove are not, nor are two chamfers
/// whose setbacks differ (in either order). When `b` is a round with
/// radius handles (`b_handled`, a tapered or variable round) only the kind
/// is compared: its `radius` is not a size.
fn same_profile_size(a: &BlendProfile, b: &BlendProfile, b_handled: bool) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() <= tol::BLEND_VERIFY;
    match (a, b) {
        (BlendProfile::Round { .. }, BlendProfile::Round { .. }) if b_handled => true,
        (
            BlendProfile::Chamfer {
                setback_a: a0,
                setback_b: a1,
            },
            BlendProfile::Chamfer {
                setback_a: b0,
                setback_b: b1,
            },
        ) => (near(*a0, *b0) && near(*a1, *b1)) || (near(*a0, *b1) && near(*a1, *b0)),
        (BlendProfile::Bullnose { .. }, BlendProfile::Bullnose { .. }) => true,
        _ => {
            std::mem::discriminant(a) == std::mem::discriminant(b)
                && a.size().zip(b.size()).is_some_and(|(x, y)| near(x, y))
        }
    }
}

/// The two ends of a straight chain of `edges` and its length, or `None`
/// when they do not form one open chain.
fn chain_ends(obj: &Object, edges: &[EdgeId]) -> Option<(Point3, Point3, f64)> {
    let mut count: Vec<(Point3, usize)> = Vec::new();
    let mut len = 0.0;
    for &e in edges {
        let (a, b) = obj.edge_endpoints(e)?;
        len += (b - a).length();
        for p in [a, b] {
            match count
                .iter_mut()
                .find(|(q, _)| q.approx_eq(p, tol::POINT_MERGE))
            {
                Some(c) => c.1 += 1,
                None => count.push((p, 1)),
            }
        }
    }
    let ends: Vec<Point3> = count
        .iter()
        .filter(|(_, n)| *n == 1)
        .map(|(p, _)| *p)
        .collect();
    match ends.as_slice() {
        [a, b] => Some((*a, *b, len)),
        _ => None,
    }
}

impl Object {
    /// Push/Pull on a face of a blend (WP08 §5.1): moves the blend surface
    /// `distance` along that facet's outward normal, resizing the blend;
    /// pulled so far that less than [`tol::BLEND_KEEP_MIN`] of it would be
    /// left (its radius, a chamfer's shorter setback, a custom shape's
    /// width), it removes it.
    ///
    /// Every other blend intact before that the resized blend would leave
    /// not intact is carried: taken off before the push and made again on
    /// the result; one that cannot go back, or does not read intact there,
    /// is removed (its sharp edges stay), as a push beside blends removes
    /// the blends it cannot put back. A carry that fails returns the push
    /// of the blend alone, so the push refuses only where that one does.
    ///
    /// # Errors
    /// `UnknownBlend` for an untagged face; `BlendModified`; a bullnose
    /// refuses `UnsupportedEdge` (its size is fixed by its face); then
    /// whatever re-blending the pushed blend alone refuses.
    pub(crate) fn push_pull_blend(
        &self,
        face: FaceId,
        distance: f64,
    ) -> Result<Object, BlendError> {
        // A Push/Pull builds every blend as before picks; each keeps its
        // pick in its record.
        super::without_pick_forms(|| self.push_pull_blend_built(face, distance))
    }

    /// The body of [`Object::push_pull_blend`].
    fn push_pull_blend_built(&self, face: FaceId, distance: f64) -> Result<Object, BlendError> {
        let pushed = self.blend_of_face(face).ok_or(BlendError::UnknownBlend)?;
        let first = self.push_pull_blend_alone(face, distance)?;
        let mut lift: BTreeSet<BlendId> = self.blends_broken_by(&first);
        lift.remove(&pushed);
        if lift.is_empty() {
            return Ok(first);
        }
        // A carry that fails anywhere falls back to the push alone: the
        // blends it breaks are left for the commit to turn into ordinary
        // geometry, and the push never refuses where the blend alone moves.
        let mut carried = || -> Result<Object, BlendError> {
            let seq_of = |id: BlendId| {
                self.blend_records()
                    .get(&id)
                    .map(|r| (r.seq, r.spec.clone()))
            };
            // Each pass lifts more; there are no more passes than blends.
            let blends = self.blend_records().len() + 1;
            for _ in 0..blends {
                // Taken off latest first, each with the later blends around it
                // put back.
                let mut order: Vec<(u32, BlendId, super::record::StoredSpec)> = lift
                    .iter()
                    .filter_map(|&id| seq_of(id).map(|(seq, spec)| (seq, id, spec)))
                    .collect();
                order.sort_by_key(|o| std::cmp::Reverse((o.0, o.1)));
                let mut cur = self.clone();
                for (_, id, _) in &order {
                    cur = cur.remove_blend(*id)?.0;
                }
                // The pushed blend, wherever its faces now are.
                let facet = cur
                    .faces()
                    .iter()
                    .find(|(_, f)| f.blend.is_some_and(|t| t.id == pushed))
                    .map(|(f, _)| f)
                    .ok_or(BlendError::DependentBlend)?;
                let mut res = cur.push_pull_blend_alone(facet, distance)?;
                // Put back in the order they were made, each under its own id,
                // and only where it reads intact.
                order.reverse();
                let _reserved = super::ReservedBlendIds::new(order.iter().map(|o| o.1));
                for (_, id, spec) in &order {
                    let Ok(located) = spec.locate(&res) else {
                        continue;
                    };
                    let Ok((next, _)) =
                        super::with_forced_blend_id(Some(*id), || res.blend_edges_sided(&located))
                    else {
                        continue;
                    };
                    if next.blend_feature(*id).is_some_and(|f| f.intact)
                        && self
                            .blends_broken_by(&next)
                            .iter()
                            .all(|b| lift.contains(b) || *b == pushed)
                    {
                        res = next;
                    }
                }
                let mut grew = false;
                for id in self.blends_broken_by(&res) {
                    if id != pushed {
                        grew |= lift.insert(id);
                    }
                }
                if !grew {
                    return Ok(res);
                }
            }
            Err(BlendError::DependentBlend)
        };
        Ok(carried().unwrap_or(first))
    }

    /// [`Object::push_pull_blend`] without carrying the other blends.
    fn push_pull_blend_alone(&self, face: FaceId, distance: f64) -> Result<Object, BlendError> {
        let id = self.blend_of_face(face).ok_or(BlendError::UnknownBlend)?;
        let r = self.restore_blend(id)?;
        let e0 = r.spec.edges[0];
        let theta = r
            .object
            .edge_dihedral(e0)
            .ok_or(BlendError::BlendModified)?;
        let sigma = match r.object.edge_convexity(e0) {
            Some(super::Convexity::Convex) => -1.0,
            _ => 1.0,
        };
        // The blend is removed when the push would leave it smaller than
        // this, in the object's own units; a size that is not a number (a
        // degenerate corner) counts as nothing left.
        let gone = |size: f64| size.is_nan() || size < tol::BLEND_KEEP_MIN;
        let reblend = |profile: BlendProfile| -> Result<Object, BlendError> {
            r.reblend(id, &r.resized_spec(&profile)).map(|(o, _)| o)
        };
        let gap = 1.0 / trig::sin(theta / 2.0) - 1.0;
        match r.spec.profile.clone() {
            BlendProfile::Round { radius, segments } => {
                let m = radius * gap + sigma * distance;
                let size = m / gap;
                if gone(size) {
                    return r.rewind();
                }
                reblend(BlendProfile::Round {
                    radius: size,
                    segments,
                })
            }
            BlendProfile::Cove { radius, segments } => {
                let rr = radius - distance;
                if gone(rr) {
                    return r.rewind();
                }
                reblend(BlendProfile::Cove {
                    radius: rr,
                    segments,
                })
            }
            BlendProfile::Chamfer {
                setback_a,
                setback_b,
            } => {
                // The chamfer line's distance from the corner.
                let chord = (setback_a * setback_a + setback_b * setback_b
                    - 2.0 * setback_a * setback_b * trig::cos(theta))
                .sqrt();
                let h = setback_a * setback_b * trig::sin(theta) / chord;
                let k = (h + sigma * distance) / h;
                if gone(k * setback_a.min(setback_b)) {
                    return r.rewind();
                }
                reblend(BlendProfile::Chamfer {
                    setback_a: setback_a * k,
                    setback_b: setback_b * k,
                })
            }
            BlendProfile::Custom {
                shape,
                width,
                arc_segments,
            } => {
                // The section's farthest point from the corner, in the
                // frame where (u, v) map to u·W·tA + v·W·tB.
                let pts = shape.sample(arc_segments)?;
                let h = pts
                    .iter()
                    .map(|(p, _)| {
                        let (x, y) = (p[0] + p[1] * trig::cos(theta), p[1] * trig::sin(theta));
                        trig::hypot(x, y) * width
                    })
                    .fold(0.0, f64::max);
                let k = (h + sigma * distance) / h;
                if gone(k * width) {
                    return r.rewind();
                }
                reblend(BlendProfile::Custom {
                    shape,
                    width: width * k,
                    arc_segments,
                })
            }
            BlendProfile::Bullnose { .. } => Err(BlendError::UnsupportedEdge),
        }
    }

    /// The first step of a Push/Pull of `face` beside blends: every blend
    /// resting on geometry the push moves taken off (one with a face
    /// touching the pushed face, again after each one taken off, latest
    /// first, with the later blends standing in their way), and the
    /// dependents taken off on the way located on the sharp object. Returns
    /// the sharp object, the pushed face on it, and each blend taken off as
    /// its face pairs there, its spec, its id and its place in the order,
    /// sorted by that place.
    ///
    /// Also returns whether a blend was taken off only because the room the
    /// push sweeps reaches it ([`Object::blends_in_sweep`]), not because it
    /// touches the pushed face.
    fn lift_blends_for_push(
        &self,
        face: FaceId,
        distance: f64,
    ) -> Result<(Object, FaceId, Vec<Kept>, bool), NeighborPushError> {
        self.lift_blends_for_push_with(face, distance, &BTreeSet::new())
    }

    /// [`Object::push_pull_overshoots`] on the solid a push of `face` by
    /// `distance` is judged on: without the blends beside the face or in
    /// reach of the push, where any come off, else this one. What
    /// [`Document::push_pull_check`](crate::Document::push_pull_check) reads
    /// to tell a push in place from a push through.
    pub fn push_pull_judged_overshoots(&self, face: FaceId, distance: f64) -> bool {
        let beside = self.face_borders_blend(face)
            || (!self.is_flat_sub_face(face) && self.push_meets_blend(face, distance));
        match beside
            .then(|| self.sharp_for_push(face, distance))
            .flatten()
        {
            Some((sharp, target)) => sharp.push_pull_overshoots(target, distance),
            None => self.push_pull_overshoots(face, distance),
        }
    }

    /// The solid without the blends that a push of `face` by `distance`
    /// is judged on, and the face there: what [`Object::push_pull_with_blends`]
    /// and [`Object::push_through_with_blends`] push first. `None` when no
    /// blend comes off.
    pub(crate) fn sharp_for_push(&self, face: FaceId, distance: f64) -> Option<(Object, FaceId)> {
        self.lift_blends_for_push(face, distance)
            .ok()
            .map(|(sharp, target, _, _)| (sharp, target))
    }

    /// [`Object::lift_blends_for_push`], taking off the blends in `also`
    /// too (after the ones the push meets, in the same way): blends a carry
    /// without them left not intact, which must go back fresh as well.
    fn lift_blends_for_push_with(
        &self,
        face: FaceId,
        distance: f64,
        also: &BTreeSet<BlendId>,
    ) -> Result<(Object, FaceId, Vec<Kept>, bool), NeighborPushError> {
        if self.faces().get(face).is_none() {
            return Err(NeighborPushError::Push(
                crate::ops::PushPullError::UnknownFace,
            ));
        }
        if self.blend_of_face(face).is_some() {
            return Err(BlendError::UnknownBlend.into());
        }
        // Every blend resting on geometry the push moves or removes is taken
        // off: one with a face touching the pushed face, again after each
        // one taken off (an earlier blend under a later one then touches
        // it), latest first, with the later blends standing in their way;
        // then one the room the push sweeps reaches, in the same way. A
        // blend left on there would keep faces and corners the push and the
        // rebuilt blends replace, or be cut by the push.
        let seq_of =
            |o: &Object, id: BlendId| o.blend_records().get(&id).map_or(u32::MAX, |r| r.seq);
        let touching = |o: &Object, f: FaceId| -> BTreeSet<BlendId> {
            let verts: BTreeSet<_> = o
                .face_loops(f)
                .into_iter()
                .flat_map(|l| {
                    o.loop_half_edges(l)
                        .map(|h| o.half_edges()[h].origin)
                        .collect::<Vec<_>>()
                })
                .collect();
            o.faces()
                .iter()
                .filter_map(|(g, fc)| {
                    let t = fc.blend?;
                    o.face_loops(g)
                        .into_iter()
                        .any(|l| {
                            o.loop_half_edges(l)
                                .any(|h| verts.contains(&o.half_edges()[h].origin))
                        })
                        .then_some(t.id)
                })
                .collect()
        };
        let mut cur = self.clone();
        let mut target = face;
        // (face pairs of its edges, spec, id, place in the order) per blend
        // taken off.
        let mut kept: Vec<Kept> = Vec::new();
        let mut dependents: Vec<super::record::Dependent> = Vec::new();
        let mut reached = false;
        let latest = |o: &Object, ids: BTreeSet<BlendId>| {
            ids.into_iter().max_by_key(|&id| (seq_of(o, id), id))
        };
        // A blend already broken (ordinary geometry that no longer reads as
        // the blend) cannot be taken off; the push treats it as the plain
        // geometry it is, as a push of a solid without that blend would.
        let mut broken: BTreeSet<BlendId> = BTreeSet::new();
        loop {
            let pick = |ids: BTreeSet<BlendId>| {
                latest(
                    &cur,
                    ids.into_iter().filter(|id| !broken.contains(id)).collect(),
                )
            };
            let id = match pick(touching(&cur, target)) {
                Some(id) => id,
                None => match pick(cur.blends_in_sweep(target, distance)) {
                    Some(id) => {
                        reached = true;
                        id
                    }
                    None => {
                        let present: BTreeSet<BlendId> = cur
                            .faces()
                            .iter()
                            .filter_map(|(_, f)| f.blend.map(|t| t.id))
                            .filter(|id| also.contains(id))
                            .collect();
                        match pick(present) {
                            Some(id) => id,
                            None => break,
                        }
                    }
                },
            };
            let seq = seq_of(&cur, id);
            // A blend that cannot be restored reads as not intact.
            let Ok(r) = cur.restore_blend(id) else {
                broken.insert(id);
                continue;
            };
            let remap = |f: FaceId| r.face_map.get(&f).copied().unwrap_or(f);
            for (pairs, _, _, _, picks) in &mut kept {
                for p in pairs.iter_mut().chain(
                    picks
                        .iter_mut()
                        .flat_map(|(f, x)| f.iter_mut().chain(x.iter_mut())),
                ) {
                    *p = (remap(p.0), remap(p.1));
                }
            }
            target = remap(target);
            let pairs: Vec<(FaceId, FaceId)> = r
                .spec
                .edges
                .iter()
                .filter_map(|&e| r.object.edge_faces(e))
                .collect();
            let picks = pick_pairs(&r.object, &r.spec);
            kept.push((pairs, r.spec.clone(), id, seq, picks));
            dependents.extend(r.dependents);
            cur = r.object;
        }
        if kept.is_empty() {
            // Only broken blends met: none can be taken off, and the push
            // meets nothing but ordinary geometry.
            return Err(if broken.is_empty() {
                BlendError::UnknownBlend
            } else {
                BlendError::BlendModified
            }
            .into());
        }
        // The later blends taken off on the way go back the same way, their
        // edges found on the sharp object as it now is. One whose edges are
        // not found there cannot go back: it stays off, removed.
        dependents.sort_by_key(|d| d.seq);
        dependents.dedup_by_key(|d| d.id);
        for d in dependents {
            if kept.iter().any(|k| k.2 == d.id) {
                continue;
            }
            let Ok(spec) = d.spec.locate(&cur) else {
                continue;
            };
            let pairs: Vec<(FaceId, FaceId)> = spec
                .edges
                .iter()
                .filter_map(|&e| cur.edge_faces(e))
                .collect();
            let picks = pick_pairs(&cur, &spec);
            kept.push((pairs, spec, d.id, d.seq, picks));
        }
        // An edge of a later blend's chain that ran along an earlier blend's
        // faces (its run-out over that blend) is gone with the earlier blend
        // taken off: the later blend, made again after the earlier one is
        // back, runs out over it again as a fresh blend there does. Only
        // the face pairs standing on the sharp object say where it goes.
        let standing = |&(a, b): &(FaceId, FaceId)| {
            cur.faces().get(a).is_some() && cur.faces().get(b).is_some()
        };
        for (pairs, _, _, _, picks) in &mut kept {
            pairs.retain(standing);
            if let Some((f, x)) = picks {
                f.retain(standing);
                x.retain(standing);
            }
        }
        // All go back in the order they were made.
        kept.sort_by_key(|k| (k.3, k.2));
        Ok((cur, target, kept, reached))
    }

    /// Whether a Push/Pull of `face` by `distance` must carry blends: a
    /// blend touches the face, or the room the push sweeps reaches one.
    /// A blend the push reaches that cannot be taken off counts as met (the
    /// push must not go on as if it were not there), except one already
    /// broken, which is ordinary geometry. `distance` is in this object's own
    /// units, and nothing is changed. The wasm boundary asks it to keep
    /// refusing a push beside or into a round through an unevenly scaled
    /// instance.
    pub fn push_meets_blend(&self, face: FaceId, distance: f64) -> bool {
        self.faces().get(face).is_some()
            && (self.face_borders_blend(face)
                || match self.lift_blends_for_push(face, distance) {
                    Ok(_) => true,
                    Err(NeighborPushError::Blend(
                        BlendError::UnknownBlend | BlendError::BlendModified,
                    )) => false,
                    Err(_) => true,
                })
    }

    /// The blends intact here that `after`, the result of a push of this
    /// object, still has but no longer reads intact. Only the blends not
    /// intact afterwards are verified here.
    fn blends_broken_by(&self, after: &Object) -> BTreeSet<BlendId> {
        let mut ids: BTreeSet<BlendId> = BTreeSet::new();
        for (_, f) in self.faces() {
            if let Some(t) = f.blend {
                ids.insert(t.id);
            }
        }
        ids.into_iter()
            .filter(|&id| {
                let now = after.blend_feature(id).is_none_or(|f| f.intact);
                !now && self.blend_feature(id).is_some_and(|f| f.intact)
            })
            .collect()
    }

    /// Turns every blend that does not read intact into ordinary geometry,
    /// except those in `keep`: its faces lose their tag and its record goes;
    /// soft edges stay soft. A record no face carries goes too. Whether
    /// anything changed.
    pub(crate) fn forget_broken_blends(&mut self, keep: &BTreeSet<BlendId>) -> bool {
        let mut changed = false;
        // Forgetting one blend can leave another that leaned on it not
        // intact; repeat until every blend left reads intact.
        loop {
            let broken: BTreeSet<BlendId> = self
                .blend_features()
                .into_iter()
                .filter(|f| !f.intact && !keep.contains(&f.id))
                .map(|f| f.id)
                .collect();
            if broken.is_empty() {
                break;
            }
            changed = true;
            for (_, f) in self.faces.iter_mut() {
                if f.blend.is_some_and(|t| broken.contains(&t.id)) {
                    f.blend = None;
                }
            }
            for id in broken {
                self.blend_records.remove(&id);
            }
        }
        let tagged: BTreeSet<BlendId> = self
            .faces()
            .iter()
            .filter_map(|(_, f)| f.blend.map(|t| t.id))
            .collect();
        let orphans: Vec<BlendId> = self
            .blend_records
            .keys()
            .filter(|id| !tagged.contains(id))
            .copied()
            .collect();
        for id in orphans {
            changed = true;
            self.blend_records.remove(&id);
        }
        changed
    }

    /// The blends with a face meeting the room a Push/Pull of `face` by
    /// `distance` sweeps: the prism of the face's outline from where it is
    /// to where it goes, off the face's own plane (a blend only touching
    /// the face's rim is not in it).
    fn blends_in_sweep(&self, face: FaceId, distance: f64) -> BTreeSet<BlendId> {
        let mut out = BTreeSet::new();
        let Some(f) = self.faces().get(face) else {
            return out;
        };
        if !distance.is_finite() || distance.abs() < tol::POINT_MERGE {
            return out;
        }
        let eps = tol::POINT_MERGE;
        let n = f.plane.normal();
        let loops: Vec<Vec<Point3>> = self
            .face_loops(face)
            .into_iter()
            .map(|l| self.loop_positions(l).collect())
            .collect();
        let Some(&origin) = loops.first().and_then(|l| l.first()) else {
            return out;
        };
        let (lo, hi) = if distance < 0.0 {
            (distance, 0.0)
        } else {
            (0.0, distance)
        };
        let height = |p: Point3| (p - origin).dot(n);
        let in_range = |h: f64| h > lo - eps && h < hi + eps && h.abs() > eps;
        let flat = |p: Point3| p - n * height(p);
        // Whether `p`, dropped onto the face's plane, is in its outline.
        let in_outline = |p: Point3| {
            let q = flat(p);
            let rim = loops.iter().any(|l| {
                (0..l.len())
                    .any(|i| crate::geom2d::point_near_segment(q, l[i], l[(i + 1) % l.len()], eps))
            });
            rim || (crate::geom2d::point_inside_polygon(q, &loops[0], n)
                && !loops[1..]
                    .iter()
                    .any(|h| crate::geom2d::point_inside_polygon(q, h, n)))
        };
        // Whether segment `a`-`b`, cut to the swept heights, meets the
        // outline dropped onto the plane.
        let segment_meets = |a: Point3, b: Point3| {
            let (ha, hb) = (height(a), height(b));
            let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
            let (lo, hi) = (lo - eps, hi + eps);
            if (hb - ha).abs() < 1e-15 {
                if !in_range(ha) {
                    return false;
                }
            } else {
                let (s0, s1) = ((lo - ha) / (hb - ha), (hi - ha) / (hb - ha));
                t0 = t0.max(s0.min(s1));
                t1 = t1.min(s0.max(s1));
                if t0 > t1 {
                    return false;
                }
            }
            let at = |t: f64| a + (b - a) * t;
            // Off the face's own plane: the part on the side of the move.
            let (p, q) = (at(t0), at(t1));
            let (p, q) = match (height(p).abs() > eps, height(q).abs() > eps) {
                (true, true) => (p, q),
                (false, false) => return false,
                (false, true) => {
                    let s = (eps.copysign(height(q)) - height(p)) / (height(q) - height(p));
                    (p + (q - p) * s, q)
                }
                (true, false) => {
                    let s = (eps.copysign(height(p)) - height(q)) / (height(p) - height(q));
                    (p, q + (p - q) * s)
                }
            };
            if in_outline(p) || in_outline(q) {
                return true;
            }
            let (fp, fq) = (flat(p), flat(q));
            loops.iter().any(|l| {
                (0..l.len())
                    .any(|i| crate::geom2d::segments_intersect(fp, fq, l[i], l[(i + 1) % l.len()]))
            })
        };
        for (g, gf) in self.faces().iter() {
            let Some(tag) = gf.blend else {
                continue;
            };
            if g == face || out.contains(&tag.id) {
                continue;
            }
            let rings: Vec<Vec<Point3>> = self
                .face_loops(g)
                .into_iter()
                .map(|l| self.loop_positions(l).collect())
                .collect();
            let edge_hit = rings
                .iter()
                .any(|r| (0..r.len()).any(|i| segment_meets(r[i], r[(i + 1) % r.len()])));
            // An edge of the swept prism through the blend face.
            let m = gf.plane.normal();
            let pierced = || {
                let Some(&q0) = rings.first().and_then(|r| r.first()) else {
                    return false;
                };
                let d = n.dot(m);
                if d.abs() < 1e-12 {
                    return false;
                }
                loops.iter().flatten().any(|&v| {
                    let t = (q0 - v).dot(m) / d;
                    if !in_range(t) {
                        return false;
                    }
                    let p = v + n * t;
                    let rim = rings.iter().any(|r| {
                        (0..r.len()).any(|i| {
                            crate::geom2d::point_near_segment(p, r[i], r[(i + 1) % r.len()], eps)
                        })
                    });
                    rim || (crate::geom2d::point_inside_polygon(p, &rings[0], m)
                        && !rings[1..]
                            .iter()
                            .any(|h| crate::geom2d::point_inside_polygon(p, h, m)))
                })
            };
            if edge_hit || pierced() {
                out.insert(tag.id);
            }
        }
        out
    }

    /// Blend-aware Push/Pull of a face beside blends (WP08 §5.2): take off
    /// every blend resting on geometry the push moves, with the later blends
    /// in their way; push/pull the face; and make each again, in the order
    /// they were made, as a fresh blend on the pushed sharp object: on the
    /// same face pairs, extended across the walls the push raised where a
    /// blend ran along a face the push stepped, at a corner the blend ran
    /// through (never at an end of its chain). A blend whose edges the push
    /// took away, or that cannot be put back (its edges are not carried
    /// whole, or the fresh blend there refuses or does not read intact), is
    /// removed: its tags and record are gone, and its faces are the pushed
    /// sharp object's. So the result is the push of the solid without the
    /// blends, with every blend that can go back made fresh on it.
    ///
    /// # Errors
    /// `Push(UnknownFace)` for a stale `face`; `Blend(UnknownBlend)` when
    /// no blend is beside `face`; `Blend(BlendModified)` when every blend
    /// met was already broken; `Push(..)` with the push's own refusal.
    pub(crate) fn push_pull_with_blends(
        &self,
        face: FaceId,
        distance: f64,
    ) -> Result<Object, NeighborPushError> {
        // A Push/Pull builds every blend as before picks (D9 of the
        // picked-edges design).
        super::without_pick_forms(|| {
            self.carry_until_intact(|also, drop| {
                self.push_pull_with_blends_lifting(face, distance, also, drop)
                    .map(|(o, lifted)| Some((o, lifted, ())))
            })
        })
        .map(|o| o.expect("a carry always gives an object").0)
    }

    /// Runs a carry until no blend intact before it comes out not intact.
    /// `run` takes off the blends the push meets and those in `also`, puts
    /// back every one it can except those in `drop`, and returns the result,
    /// the blends it took off and anything else it reports (or `None` where
    /// it does not apply). A blend left on that comes out not intact (its
    /// record reads geometry the push changed) is taken off too, and one put
    /// back that does not read intact is not put back; the carry then runs
    /// again. A blend broken before the push stays the ordinary geometry it
    /// is, with its tags and record as they were.
    fn carry_until_intact<T>(
        &self,
        run: impl Fn(
            &BTreeSet<BlendId>,
            &BTreeSet<BlendId>,
        ) -> Result<Option<(Object, BTreeSet<BlendId>, T)>, NeighborPushError>,
    ) -> Result<Option<(Object, T)>, NeighborPushError> {
        let mut also: BTreeSet<BlendId> = BTreeSet::new();
        let mut drop: BTreeSet<BlendId> = BTreeSet::new();
        loop {
            let Some((mut cur, lifted, extra)) = run(&also, &drop)? else {
                return Ok(None);
            };
            let mut grew = false;
            for id in self.blends_broken_by(&cur) {
                grew |= if lifted.contains(&id) {
                    drop.insert(id)
                } else {
                    also.insert(id)
                };
            }
            if !grew {
                // Only blends this carry broke go; one broken before it is
                // left as it was.
                let before_broken: BTreeSet<BlendId> = cur
                    .blend_features()
                    .into_iter()
                    .filter(|f| !f.intact && self.blend_feature(f.id).is_some_and(|b| !b.intact))
                    .map(|f| f.id)
                    .collect();
                cur.forget_broken_blends(&before_broken);
                return Ok(Some((cur, extra)));
            }
        }
    }

    /// One carry of [`Object::push_pull_with_blends`], taking off the blends
    /// in `also` as well as those the push meets, and putting back none of
    /// those in `drop`. Returns the result and the blends taken off.
    fn push_pull_with_blends_lifting(
        &self,
        face: FaceId,
        distance: f64,
        also: &BTreeSet<BlendId>,
        drop: &BTreeSet<BlendId>,
    ) -> Result<(Object, BTreeSet<BlendId>), NeighborPushError> {
        let (mut cur, target, mut kept, _) =
            self.lift_blends_for_push_with(face, distance, also)?;
        let lifted: BTreeSet<BlendId> = kept.iter().map(|k| k.2).collect();
        // The faces each blend runs along through a corner of its chain: a
        // face that two of its edges share (the cap a rim goes round).
        let runs: Vec<BTreeSet<FaceId>> = kept
            .iter()
            .map(|(pairs, _, _, _, _)| {
                let mut count: BTreeMap<FaceId, usize> = BTreeMap::new();
                for &(a, b) in pairs {
                    *count.entry(a).or_default() += 1;
                    *count.entry(b).or_default() += 1;
                }
                count
                    .into_iter()
                    .filter(|&(_, n)| n >= 2)
                    .map(|(f, _)| f)
                    .collect()
            })
            .collect();
        // The corners of each blend's chain before the push, with how many
        // of its edges meet there: two where it ran through, one at an end.
        let corners: Vec<Vec<(Point3, usize)>> = kept
            .iter()
            .map(|(pairs, _, _, _, _)| {
                let mut count: Vec<(Point3, usize)> = Vec::new();
                let chain = cur.edges().keys().filter(|&e| {
                    cur.edge_faces(e).is_some_and(|(x, y)| {
                        pairs
                            .iter()
                            .any(|&(a, b)| (a == x && b == y) || (a == y && b == x))
                    })
                });
                for e in chain {
                    let Some((a, b)) = cur.edge_endpoints(e) else {
                        continue;
                    };
                    for p in [a, b] {
                        match count
                            .iter_mut()
                            .find(|(q, _)| q.approx_eq(p, tol::POINT_MERGE))
                        {
                            Some(c) => c.1 += 1,
                            None => count.push((p, 1)),
                        }
                    }
                }
                count
            })
            .collect();
        // A corner on the pushed face moves with it, along its normal: it is
        // found after the push where it went, and a corner the chain ran
        // through also where it was (where a raised wall still meets the
        // chain). An end on the pushed face is kept where it went only.
        let ring: Vec<Point3> = cur
            .face_loops(target)
            .into_iter()
            .flat_map(|l| cur.loop_positions(l).collect::<Vec<_>>())
            .collect();
        let shift = cur.faces()[target].plane.normal() * distance;
        let on_ring = |p: Point3| ring.iter().any(|q| q.approx_eq(p, tol::POINT_MERGE));
        // (corners run through, ends that moved), per blend.
        let corners: Vec<(Vec<Point3>, Vec<Point3>)> = corners
            .into_iter()
            .map(|cs| {
                let mut through = Vec::new();
                let mut moved_ends = Vec::new();
                for (p, n) in cs {
                    if n >= 2 {
                        through.push(p);
                        if on_ring(p) {
                            through.push(p + shift);
                        }
                    } else if on_ring(p) {
                        moved_ends.push(p + shift);
                    }
                }
                (through, moved_ends)
            })
            .collect();
        // Where each face pair's edges were, and where an end on the pushed
        // face went: a step stands in for a pair whose edge is gone only
        // where it meets one of these.
        let pair_points: Vec<Vec<Vec<Point3>>> = kept
            .iter()
            .map(|(pairs, _, _, _, _)| {
                pairs
                    .iter()
                    .map(|&(a, b)| {
                        let mut pts = Vec::new();
                        for e in cur.edges().keys() {
                            let Some((x, y)) = cur.edge_faces(e) else {
                                continue;
                            };
                            if !((a == x && b == y) || (a == y && b == x)) {
                                continue;
                            }
                            let Some((p, q)) = cur.edge_endpoints(e) else {
                                continue;
                            };
                            for p in [p, q] {
                                pts.push(p);
                                if on_ring(p) {
                                    pts.push(p + shift);
                                }
                            }
                        }
                        pts
                    })
                    .collect()
            })
            .collect();
        let report = cur
            .push_pull(target, distance)
            .map_err(NeighborPushError::Push)?;
        if report.face != target {
            for (pairs, _, _, _, picks) in &mut kept {
                for p in pairs.iter_mut().chain(
                    picks
                        .iter_mut()
                        .flat_map(|(f, x)| f.iter_mut().chain(x.iter_mut())),
                ) {
                    for f in [&mut p.0, &mut p.1] {
                        if *f == target {
                            *f = report.face;
                        }
                    }
                }
            }
        }
        let walls: BTreeSet<FaceId> = report.created_faces.iter().copied().collect();
        let near = |p: Point3, q: Point3| p.approx_eq(q, tol::POINT_MERGE);
        let seg_of = |o: &Object, e: EdgeId| o.edge_endpoints(e);
        // What each blend goes back on, read off the pushed sharp object as
        // a fresh blend there would pick it, and held as segments: every
        // blend put back replaces faces and shortens edges, so the edges of
        // those still waiting are found again along their segments.
        struct Plan {
            spec: super::Sided,
            pick: Option<super::StoredPick>,
            id: BlendId,
            edges: Vec<Segment>,
            end_steps: Vec<Segment>,
            went_ends: Vec<Point3>,
            candidates: Vec<Segment>,
        }
        let mut plans: Vec<Plan> = Vec::new();
        for ((((pairs, spec, id, _, picks), run), (through, moved_ends)), pair_points) in
            kept.into_iter().zip(runs).zip(corners).zip(pair_points)
        {
            if drop.contains(&id) {
                continue;
            }
            let mut edges: Vec<EdgeId> = cur
                .edges()
                .keys()
                .filter(|&e| {
                    cur.edge_faces(e).is_some_and(|(x, y)| {
                        pairs
                            .iter()
                            .any(|&(a, b)| (a == x && b == y) || (a == y && b == x))
                    })
                })
                .collect();
            if edges.is_empty() {
                // The push took the blend's edges away (the faces either
                // side now meet flush, or one of them is gone, or was
                // replaced): the blend cannot go back, and is removed.
                continue;
            }
            // The push raised walls where the face met slanted neighbors,
            // stepping the outline of a face the blend runs along: the
            // wall's edges on that face carry the run across the step, so a
            // closed rim stays closed. Only edges joined to the chain at a
            // corner it ran through are taken: at an end of an open chain
            // the blend stopped, and it stops there still.
            let mut step: Vec<EdgeId> = Vec::new();
            let ends = |e: EdgeId| {
                let he = cur.half_edges()[cur.edges()[e].half_edge];
                [he.origin, cur.half_edges()[he.next].origin]
            };
            let at_any = |edges: &[EdgeId], points: &[Point3]| -> BTreeSet<_> {
                edges
                    .iter()
                    .flat_map(|&e| ends(e))
                    .filter(|&v| {
                        let p = cur.vertices()[v].position;
                        points.iter().any(|q| q.approx_eq(p, tol::POINT_MERGE))
                    })
                    .collect()
            };
            // Takes the step edges joined (in turn) to `at`.
            let follow = |step: &mut Vec<EdgeId>, mut at: BTreeSet<_>| {
                let mut taken = Vec::new();
                loop {
                    let before = step.len();
                    step.retain(|&e| {
                        let joined = ends(e).iter().any(|v| at.contains(v));
                        if joined {
                            taken.push(e);
                            at.extend(ends(e));
                        }
                        !joined
                    });
                    if step.len() == before {
                        break;
                    }
                }
                taken
            };
            if !walls.is_empty() && !run.is_empty() {
                step = cur
                    .edges()
                    .keys()
                    .filter(|&e| {
                        cur.edge_faces(e).is_some_and(|(x, y)| {
                            (walls.contains(&x) && run.contains(&y))
                                || (walls.contains(&y) && run.contains(&x))
                        })
                    })
                    .filter(|e| !edges.contains(e))
                    .collect();
                let at = at_any(&edges, &through);
                let taken = follow(&mut step, at);
                edges.extend(taken);
            }
            // An end of the chain on the pushed face went with it; the one
            // step from there straight back to where the end was is tried
            // when the blend cannot end where the end went without cutting
            // into a wall standing across it there: with it, the blend ends
            // where it ended before. Nothing past that step is ever taken.
            // Only an end the chain still has: a chain edge on the pushed
            // face ends where the end went.
            let chain_ends: Vec<Point3> = edges
                .iter()
                .filter_map(|&e| cur.edge_endpoints(e))
                .flat_map(|(p, q)| [p, q])
                .collect();
            let (end_steps, went_ends): (Vec<EdgeId>, Vec<Point3>) = moved_ends
                .iter()
                .filter(|&&went| chain_ends.iter().any(|&p| near(p, went)))
                .filter_map(|&went| {
                    let was = went - shift;
                    step.iter()
                        .copied()
                        .find(|&e| {
                            cur.edge_endpoints(e).is_some_and(|(p, q)| {
                                (near(p, went) && near(q, was)) || (near(p, was) && near(q, went))
                            })
                        })
                        .map(|e| (e, went))
                })
                .unzip();
            // Nothing of the blend is dropped on the way: each of its edges
            // came through, or its edge is gone and a step taken on one of
            // its faces, at a corner of that edge (where it was or went),
            // carries the blend on in its place. Otherwise the carry would
            // be a smaller blend, which is not this one: it is removed.
            let carried_on = |i: usize, edges: &[EdgeId]| {
                let (a, b) = pairs[i];
                edges.iter().any(|&e| {
                    cur.edge_faces(e)
                        .is_some_and(|(x, y)| (a == x && b == y) || (a == y && b == x))
                }) || edges.iter().any(|&e| {
                    let beside = cur.edge_faces(e).is_some_and(|(x, y)| {
                        (walls.contains(&x) && (y == a || y == b))
                            || (walls.contains(&y) && (x == a || x == b))
                    });
                    beside
                        && cur.edge_endpoints(e).is_some_and(|(p, q)| {
                            pair_points[i].iter().any(|&r| near(r, p) || near(r, q))
                        })
                })
            };
            if !(0..pairs.len()).all(|i| carried_on(i, &edges)) {
                continue;
            }
            let segs = |es: &[EdgeId]| es.iter().filter_map(|&e| seg_of(&cur, e)).collect();
            // The pick goes with the blend to where the push moved its
            // edges: those of its edges whose faces are a picked edge's.
            let pick = picks
                .as_ref()
                .and_then(|picks| pick_from_pairs(&cur, &edges, picks));
            plans.push(Plan {
                spec,
                pick,
                id,
                edges: segs(&edges),
                end_steps: segs(&end_steps),
                went_ends,
                // A step not asked for; what the built blend must leave sharp.
                candidates: segs(&step),
            });
        }
        // Every blend goes back under its own id.
        let _reserved = super::ReservedBlendIds::new(plans.iter().map(|p| p.id));
        for plan in plans {
            let Plan {
                spec,
                pick,
                id,
                edges: edge_segs,
                end_steps,
                went_ends,
                candidates,
            } = plan;
            let find = |segs: &[Segment]| {
                let mut out: Vec<EdgeId> = Vec::new();
                for &s in segs {
                    for e in edges_on(&cur, s) {
                        if !out.contains(&e) {
                            out.push(e);
                        }
                    }
                }
                out
            };
            let edges = find(&edge_segs);
            if edges.is_empty() {
                continue;
            }
            // Made as a fresh blend on these edges is made, the corner
            // re-solved with the blends already back where they run in.
            let build = |edges: Vec<EdgeId>,
                         asked: &[Segment]|
             -> Result<(Object, BlendReport), BlendError> {
                let mut asked_spec = spec.with_spec(BlendSpec {
                    edges: edges.clone(),
                    ..spec.spec.clone()
                });
                if spec.pick.is_some() {
                    asked_spec.pick.clone_from(&pick);
                }
                let built =
                    super::with_forced_blend_id(Some(id), || cur.blend_edges_sided(&asked_spec))?;
                // The built blend took exactly the edges asked: each of them
                // is gone from the result, and every step not asked for is
                // still there (perhaps shortened where the blend ends on it).
                let sharp = |e: EdgeId| {
                    cur.edge_endpoints(e).is_some_and(|(p, q)| {
                        built.0.edges().keys().any(|f| {
                            built.0.edge_endpoints(f).is_some_and(|(x, y)| {
                                (near(x, p) && near(y, q)) || (near(x, q) && near(y, p))
                            })
                        })
                    })
                };
                let exact = edges.iter().all(|&e| !sharp(e))
                    && candidates
                        .iter()
                        .filter(|s| !asked.contains(s))
                        .all(|&s| !edges_on(&built.0, s).is_empty());
                if exact {
                    Ok(built)
                } else {
                    Err(BlendError::BlendModified)
                }
            };
            let retry = (!end_steps.is_empty()).then_some(|| {
                let mut with = edges.clone();
                for e in find(&end_steps) {
                    if !with.contains(&e) {
                        with.push(e);
                    }
                }
                build(with, &end_steps)
            });
            // Whether `built` ends where an end went by growing the wall
            // across it there: that wall's step then reaches past the end.
            // A chamfer ending so is kept as it is.
            let grew_wall = |built: &Object| {
                !matches!(spec.profile, BlendProfile::Chamfer { .. })
                    && end_steps.iter().zip(&went_ends).any(|(&seg, &went)| {
                        let back = -shift;
                        edges_on(built, seg).iter().any(|&f| {
                            built.edge_endpoints(f).is_some_and(|(p, q)| {
                                [p, q]
                                    .iter()
                                    .any(|&x| (x - went).dot(back) < -tol::POINT_MERGE)
                            })
                        })
                    })
            };
            // A build that grows a wall is the last resort. A blend that
            // builds no way cannot go back, and is removed.
            let built = match (build(edges.clone(), &[]), retry) {
                (Ok(t), Some(again)) if grew_wall(&t.0) => Ok(again().unwrap_or(t)),
                (first, retry) => first_or_retry(first, retry),
            };
            if let Ok((next, _)) = built {
                cur = next;
            }
        }
        Ok((cur, lifted))
    }

    /// Push/Pull of a face beside blends as a cut or growth through the
    /// solid, for when the plain push of the sharp object refused: the
    /// blends resting on geometry the push moves are taken off as for
    /// [`Object::push_pull_with_blends`], and when the sharp object's push
    /// reaches past its other material ([`Object::push_pull_overshoots`] on
    /// the sharp object), it is pushed through ([`Object::push_through`]).
    /// Each blend taken off whose edges all still lie where they were, or
    /// where the push carried them (an edge with an end on the pushed
    /// face moves with it), is made again there, in the order the blends
    /// were made, under its own id; one of constant size (no stops, no
    /// radius handles) with only some of its edges left is made again on
    /// what is left of them. Every other blend taken off is removed: one
    /// whose edges are all gone, one with stops or radius handles that lost
    /// part of its run, and one whose fresh blend refuses or does not read
    /// intact. A blend left on that comes out of the cut not intact is
    /// taken off too, as the carry does. The result is one object, possibly
    /// of several shells. `Ok(None)` when the sharp object does not push
    /// through. `tidy` gains what the boolean's tidy merged, on success
    /// only.
    ///
    /// # Errors
    /// `Push(..)` with the through push's own refusal; `Blend(..)` when the
    /// blends cannot be taken off at all.
    pub(crate) fn push_through_with_blends(
        &self,
        face: FaceId,
        distance: f64,
        tidy: &mut crate::BooleanTidy,
    ) -> Result<Option<Object>, NeighborPushError> {
        let Some((out, local)) = super::without_pick_forms(|| {
            self.carry_until_intact(|also, drop| {
                self.push_through_with_blends_lifting(face, distance, also, drop)
            })
        })?
        else {
            return Ok(None);
        };
        tidy.absorb(&local, &crate::Transform::IDENTITY);
        Ok(Some(out))
    }

    /// One cut of [`Object::push_through_with_blends`], taking off the
    /// blends in `also` as well as those the push meets, and putting back
    /// none of those in `drop`. Returns the result, the blends taken off and
    /// what the boolean's tidy merged.
    fn push_through_with_blends_lifting(
        &self,
        face: FaceId,
        distance: f64,
        also: &BTreeSet<BlendId>,
        drop: &BTreeSet<BlendId>,
    ) -> Result<Option<(Object, BTreeSet<BlendId>, crate::BooleanTidy)>, NeighborPushError> {
        let (cur, target, kept, _) = self.lift_blends_for_push_with(face, distance, also)?;
        let lifted: BTreeSet<BlendId> = kept.iter().map(|k| k.2).collect();
        if !cur.push_pull_overshoots(target, distance) {
            return Ok(None);
        }
        // Each blend's edges as segments on the sharp object before the cut,
        // each with where the push carries it: an edge of the pushed face's
        // outer boundary moves with the face along its normal (where the
        // face survives the cut, that edge stands there). Any other edge
        // is carried nowhere: a neighbor's edge ending on the face is only
        // shortened or lengthened where it was, and a hole's rim stands on
        // what the face surrounds, which the push does not move.
        let shift = cur.faces()[target].plane.normal() * distance;
        let outer = cur.faces()[target].outer_loop;
        let segments: Vec<Vec<(Segment, Segment)>> = kept
            .iter()
            .map(|(pairs, _, _, _, _)| {
                cur.edges()
                    .keys()
                    .filter_map(|e| {
                        let (x, y) = cur.edge_faces(e)?;
                        if !pairs
                            .iter()
                            .any(|&(a, b)| (a == x && b == y) || (a == y && b == x))
                        {
                            return None;
                        }
                        let (p, q) = cur.edge_endpoints(e)?;
                        let he = cur.edges()[e].half_edge;
                        let on_outer = [Some(he), cur.half_edges()[he].twin]
                            .into_iter()
                            .flatten()
                            .any(|h| cur.half_edges()[h].loop_id == outer);
                        Some(if on_outer {
                            ((p, q), (p + shift, q + shift))
                        } else {
                            ((p, q), (p, q))
                        })
                    })
                    .collect()
            })
            .collect();
        // The same of each picked edge, followed and exact.
        let carried = |pairs: &[(FaceId, FaceId)]| -> Vec<Segment> {
            cur.edges()
                .keys()
                .filter_map(|e| {
                    let (x, y) = cur.edge_faces(e)?;
                    if !pairs
                        .iter()
                        .any(|&(a, b)| (a == x && b == y) || (a == y && b == x))
                    {
                        return None;
                    }
                    let (p, q) = cur.edge_endpoints(e)?;
                    let he = cur.edges()[e].half_edge;
                    let on_outer = [Some(he), cur.half_edges()[he].twin]
                        .into_iter()
                        .flatten()
                        .any(|h| cur.half_edges()[h].loop_id == outer);
                    Some(if on_outer {
                        vec![(p, q), (p + shift, q + shift)]
                    } else {
                        vec![(p, q)]
                    })
                })
                .flatten()
                .collect()
        };
        let pick_segments: Vec<Option<(Vec<Segment>, Vec<Segment>)>> = kept
            .iter()
            .map(|(_, _, _, _, picks)| picks.as_ref().map(|(f, x)| (carried(f), carried(x))))
            .collect();
        let mut local = crate::BooleanTidy::default();
        let mut out = cur
            .push_through_reported(target, distance, &mut local)
            .map_err(NeighborPushError::Push)?;
        // Which blends go back: all of whose edges still stand whole, where
        // they were or where the push carried them (as creases), go back on
        // them; none of whose edges stands anywhere there is dropped. One of
        // constant size with only some of its edges left goes back on what
        // is left of them (an edge the cut shortened at its new length), as
        // a fresh blend there is made; one with stops or radius handles
        // cannot be measured out on part of its run, and is removed.
        type Back = (
            super::Sided,
            BlendId,
            Vec<Segment>,
            bool,
            Option<(Vec<Segment>, Vec<Segment>)>,
        );
        let mut back: Vec<Back> = Vec::new();
        for (((_, spec, id, _, _), pairs), picked) in
            kept.into_iter().zip(segments).zip(pick_segments)
        {
            if drop.contains(&id) {
                continue;
            }
            let whole: Vec<Segment> = pairs
                .iter()
                .filter_map(|&(was, went)| {
                    [went, was].into_iter().find(|&s| crease_covers(&out, s))
                })
                .collect();
            let mut segs: Vec<Segment> = Vec::new();
            for &(was, went) in &pairs {
                segs.push(was);
                if went != was {
                    segs.push(went);
                }
            }
            if whole.len() == pairs.len() && !pairs.is_empty() {
                back.push((spec, id, whole, true, picked));
            } else if segs
                .iter()
                .all(|&s| !edges_on(&out, s).into_iter().any(|e| is_crease(&out, e)))
            {
                continue;
            } else if spec.stops.is_none() && spec.handles.is_empty() {
                back.push((spec, id, segs, false, picked));
            }
        }
        let _reserved = super::ReservedBlendIds::new(back.iter().map(|b| b.1));
        for (spec, id, segs, whole, picked) in back {
            let mut edges: Vec<EdgeId> = Vec::new();
            for &s in &segs {
                for e in edges_on(&out, s) {
                    if !edges.contains(&e) && (whole || is_crease(&out, e)) {
                        edges.push(e);
                    }
                }
            }
            // The pick goes with the blend: the edges built along where a
            // picked edge was or where the push carried it.
            let mut asked = spec.with_spec(BlendSpec {
                edges,
                ..spec.spec.clone()
            });
            if let Some((f, x)) = &picked {
                let along = |segs: &[Segment]| -> Vec<Segment> {
                    asked
                        .edges
                        .iter()
                        .filter_map(|&e| out.edge_endpoints(e))
                        .filter(|&(p, q)| segs.iter().any(|&s| segment_holds(s, p, q)))
                        .collect()
                };
                let pick = super::StoredPick {
                    follow: along(f),
                    exact: along(x),
                };
                asked.pick = (!pick.follow.is_empty() || !pick.exact.is_empty()).then_some(pick);
            }
            // A fresh blend that refuses there cannot go back: removed.
            if let Ok((next, _)) =
                super::with_forced_blend_id(Some(id), || out.blend_edges_sided(&asked))
            {
                out = next;
            }
        }
        Ok(Some((out, lifted, local)))
    }
}

/// Whether edge `e` of `obj` is a crease: its two faces do not lie in one
/// plane.
fn is_crease(obj: &Object, e: EdgeId) -> bool {
    obj.edge_faces(e).is_some_and(|(x, y)| {
        let (n, m) = (obj.faces()[x].plane.normal(), obj.faces()[y].plane.normal());
        n.dot(m) < 1.0 - tol::NORMAL_DIRECTION
    })
}

/// Whether creases of `obj` along `seg` cover the whole of it.
fn crease_covers(obj: &Object, seg: Segment) -> bool {
    let (a, b) = seg;
    let Ok(d) = (b - a).normalized() else {
        return false;
    };
    let len = (b - a).length();
    let mut spans: Vec<(f64, f64)> = edges_on(obj, seg)
        .into_iter()
        .filter(|&e| is_crease(obj, e))
        .filter_map(|e| obj.edge_endpoints(e))
        .map(|(p, q)| {
            let (s, t) = ((p - a).dot(d), (q - a).dot(d));
            (s.min(t).max(0.0), s.max(t).min(len))
        })
        .collect();
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut reach = 0.0;
    for (s, t) in spans {
        if s > reach + tol::POINT_MERGE {
            return false;
        }
        reach = f64::max(reach, t);
    }
    reach >= len - tol::POINT_MERGE
}

/// The first build's result, or, when it failed and there is a second
/// way to build, that one's result; when both fail, the first's error
/// (the one that names what stood in the way of the blend as asked).
fn first_or_retry<T>(
    first: Result<T, BlendError>,
    retry: Option<impl FnOnce() -> Result<T, BlendError>>,
) -> Result<T, BlendError> {
    match (first, retry) {
        (Ok(t), _) => Ok(t),
        (Err(e), Some(again)) => again().map_err(|_| e),
        (Err(e), None) => Err(e),
    }
}

/// A blend taken off ahead of a Push/Pull beside it: the face pairs of its
/// edges on the sharp object, its spec, its id, its place in the order, and
/// the face pairs of its picked edges there ([`pick_pairs`]).
type Kept = (
    Vec<(FaceId, FaceId)>,
    super::Sided,
    BlendId,
    u32,
    Option<PickPairs>,
);

/// The face pairs of a pick's followed and exact edges.
type PickPairs = (Vec<(FaceId, FaceId)>, Vec<(FaceId, FaceId)>);

/// The face pairs on `obj` of the edges `spec`'s pick locates there, its
/// followed edges' and its exact edges' apart; `None` without a pick. A
/// push moves the picked edges, so the pick is followed by its faces, as
/// the blend's own edges are (D9 of the picked-edges design).
fn pick_pairs(obj: &Object, spec: &super::Sided) -> Option<PickPairs> {
    let (follow, exact) = spec.pick.as_ref()?.locate(obj);
    let pairs = |es: &[EdgeId]| es.iter().filter_map(|&e| obj.edge_faces(e)).collect();
    Some((pairs(&follow), pairs(&exact)))
}

/// The pick of a blend made again on `edges` of `obj` after a push: those
/// of its edges whose two faces are a pair in `picks`, as segments, apart
/// as `picks` holds them. `None` where none is.
fn pick_from_pairs(obj: &Object, edges: &[EdgeId], picks: &PickPairs) -> Option<super::StoredPick> {
    let along = |pairs: &[(FaceId, FaceId)]| -> Vec<Segment> {
        edges
            .iter()
            .filter(|&&e| {
                obj.edge_faces(e).is_some_and(|(x, y)| {
                    pairs
                        .iter()
                        .any(|&(a, b)| (a == x && b == y) || (a == y && b == x))
                })
            })
            .filter_map(|&e| obj.edge_endpoints(e))
            .collect()
    };
    let pick = super::StoredPick {
        follow: along(&picks.0),
        exact: along(&picks.1),
    };
    (!pick.follow.is_empty() || !pick.exact.is_empty()).then_some(pick)
}

/// Why a Push/Pull of a face beside blends failed: a blend that could not
/// be restored or rebuilt, or the push of the face itself.
#[derive(Debug, Clone, PartialEq)]
pub enum NeighborPushError {
    /// A blend could not be taken off or put back.
    Blend(BlendError),
    /// The plain push of the face refused.
    Push(crate::ops::PushPullError),
}

impl From<BlendError> for NeighborPushError {
    fn from(e: BlendError) -> NeighborPushError {
        NeighborPushError::Blend(e)
    }
}

/// An edge as its two end positions, to follow it through restorations.
pub(crate) type Segment = (Point3, Point3);

/// The refusal of a put-back whose chain stops, beside another blend's
/// edge, where that edge carries it on tangentially and stays sharp, and
/// whose built end cuts into that edge: no other attempt may build it
/// either.
pub(crate) const RUNS_PAST_ITS_END: PlanFail = PlanFail::Hard(BlendError::DependentBlend);

/// Whether `f` is [`RUNS_PAST_ITS_END`].
pub(crate) fn runs_past_its_end(f: &PlanFail) -> bool {
    matches!(f, PlanFail::Hard(BlendError::DependentBlend))
}

/// The edges of `obj` lying along `seg` and overlapping it.
pub(crate) fn edges_on(obj: &Object, seg: Segment) -> Vec<EdgeId> {
    let Some(test) = SegmentTest::new(seg) else {
        return Vec::new();
    };
    add_locate_work(obj.edges().len());
    obj.edges()
        .keys()
        .filter(|&e| obj.edge_endpoints(e).is_some_and(|(p, q)| test.holds(p, q)))
        .collect()
}

/// Whether the edge from `p` to `q` lies along `seg` and overlaps it, as
/// [`edges_on`] decides.
pub(crate) fn segment_holds(seg: Segment, p: Point3, q: Point3) -> bool {
    SegmentTest::new(seg).is_some_and(|t| t.holds(p, q))
}

/// Whether an edge lies along a segment and overlaps it: both ends within
/// [`tol::BLEND_VERIFY`] of the segment's line, and the stretch between
/// them reaching more than [`tol::POINT_MERGE`] past each end of the
/// segment toward the other.
struct SegmentTest {
    a: Point3,
    d: Vec3,
    len: f64,
}

impl SegmentTest {
    /// `None` for a segment too short to have a direction.
    fn new((a, b): Segment) -> Option<SegmentTest> {
        let d = (b - a).normalized().ok()?;
        Some(SegmentTest {
            a,
            d,
            len: (b - a).length(),
        })
    }

    fn holds(&self, p: Point3, q: Point3) -> bool {
        let (a, d) = (self.a, self.d);
        let on_line = |x: Point3| ((x - a) - d * (x - a).dot(d)).length() <= tol::BLEND_VERIFY;
        if !(on_line(p) && on_line(q)) {
            return false;
        }
        let (tp, tq) = ((p - a).dot(d), (q - a).dot(d));
        tp.max(tq) > tol::POINT_MERGE && tp.min(tq) < self.len - tol::POINT_MERGE
    }
}

/// The edges of one object near a set of segments, by the cells of a grid
/// they pass through, so the edges along each of many segments
/// ([`StoredSpec::locate`]) are found among the few near the segment rather
/// than by testing every edge of the object for every segment.
/// [`EdgeCells::edges_on`] answers exactly as [`edges_on`]: the same edges
/// in the same (slot) order.
///
/// The grid covers the box of the segments it is built for, grown by twice
/// `BLEND_VERIFY` (the reach) and one cell more. Each edge is cut to that
/// box and entered in the cell of each of a row of points along the piece,
/// at most a cell apart and including both ends. Why no edge is missed: an
/// edge [`SegmentTest`] accepts has both ends within `BLEND_VERIFY` of the
/// segment's line, so every point of it is (the distance to a line is
/// convex along a straight edge), and it overlaps the segment along the
/// line, so one of its points lies within `BLEND_VERIFY` of a point of the
/// segment: inside the segment's box grown by the reach, so inside the
/// piece. A sample lies within half a cell of that point, so in a cell at
/// most one step from the box's cells on each axis, and the query reads
/// those cells and one more each way. The reach is twice what the test
/// allows and the cut box a cell larger, so rounding has no say.
///
/// Everything the grid cannot answer cheaply goes to the full scan: a
/// segment whose grown box leaves the grid's box or spans too many cells,
/// and every segment once the grid would take more samples than
/// [`EdgeCells::budget`] allows (tiny segments spread over a large box: a
/// damaged record). An edge piece that would take too many samples is kept
/// in a list every query reads.
///
/// [`StoredSpec::locate`]: super::record::StoredSpec
pub(crate) struct EdgeCells<'a> {
    obj: &'a Object,
    cell: f64,
    /// The segments' box grown by the reach: queries inside it read the
    /// grid. `None` when there is no grid (no segments, or abandoned).
    inside: Option<(Point3, Point3)>,
    cells: BTreeMap<[i64; 3], Vec<EdgeId>>,
    /// Edges too long for the grid, read by every query.
    wide: Vec<EdgeId>,
    /// The grid went over its budget: every query scans.
    abandoned: bool,
}

/// The most points an edge is sampled at; a longer piece goes to
/// [`EdgeCells::wide`].
const EDGE_SAMPLES_MAX: f64 = 4096.0;
/// The most cells a query reads; a larger segment scans every edge.
const QUERY_CELLS_MAX: i64 = 4096;
/// The samples a grid may take, per edge of the object and in all
/// ([`EdgeCells::budget`]).
const GRID_SAMPLES_PER_EDGE: usize = 32;
const GRID_SAMPLES_BASE: usize = 65_536;

/// The box of `pts` grown by `grow`; `None` for no points.
fn grown_box(pts: impl Iterator<Item = Point3>, grow: f64) -> Option<(Point3, Point3)> {
    let mut out: Option<(Point3, Point3)> = None;
    for p in pts {
        out = Some(match out {
            None => (p, p),
            Some((lo, hi)) => (
                Point3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
                Point3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
            ),
        });
    }
    out.map(|(lo, hi)| {
        (
            Point3::new(lo.x - grow, lo.y - grow, lo.z - grow),
            Point3::new(hi.x + grow, hi.y + grow, hi.z + grow),
        )
    })
}

/// The part of the edge `p`–`q` inside the box (Liang–Barsky), as its end
/// parameters; `None` when it misses the box.
fn clip(p: Point3, q: Point3, (lo, hi): (Point3, Point3)) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (a, b, l, h) in [
        (p.x, q.x, lo.x, hi.x),
        (p.y, q.y, lo.y, hi.y),
        (p.z, q.z, lo.z, hi.z),
    ] {
        let d = b - a;
        if d == 0.0 {
            if a < l || a > h {
                return None;
            }
            continue;
        }
        let (u, v) = ((l - a) / d, (h - a) / d);
        let (u, v) = (u.min(v), u.max(v));
        t0 = t0.max(u);
        t1 = t1.min(v);
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, t1))
}

fn contains_box((lo, hi): (Point3, Point3), (a, b): (Point3, Point3)) -> bool {
    lo.x <= a.x && lo.y <= a.y && lo.z <= a.z && b.x <= hi.x && b.y <= hi.y && b.z <= hi.z
}

impl<'a> EdgeCells<'a> {
    /// The grid for `obj` about `segs` (the segments it will be asked
    /// about), its cell their mean length, so a query reads a few cells.
    pub(crate) fn new(obj: &'a Object, segs: &[Segment]) -> EdgeCells<'a> {
        let total: f64 = segs.iter().map(|(a, b)| (*b - *a).length()).sum();
        let mean = total / segs.len().max(1) as f64;
        let cell = mean.max(4.0 * tol::BLEND_VERIFY);
        let reach = 2.0 * tol::BLEND_VERIFY;
        let mut inside = grown_box(segs.iter().flat_map(|&(a, b)| [a, b]), reach);
        let mut cells: BTreeMap<[i64; 3], Vec<EdgeId>> = BTreeMap::new();
        let mut wide = Vec::new();
        let mut abandoned = false;
        if let Some(bx) = inside {
            let cut = grown_box([bx.0, bx.1].into_iter(), cell).expect("two points");
            let mut left = Self::budget(obj);
            'edges: for e in obj.edges().keys() {
                add_locate_work(1);
                let Some((p, q)) = obj.edge_endpoints(e) else {
                    continue;
                };
                let Some((t0, t1)) = clip(p, q, cut) else {
                    continue;
                };
                let (a, b) = (p + (q - p) * t0, p + (q - p) * t1);
                let steps = ((b - a).length() / cell).ceil();
                if steps.is_nan() || steps > EDGE_SAMPLES_MAX {
                    wide.push(e);
                    continue;
                }
                let steps = steps.max(1.0) as usize;
                let mut last: Option<[i64; 3]> = None;
                for i in 0..=steps {
                    if left == 0 {
                        abandoned = true;
                        break 'edges;
                    }
                    left -= 1;
                    add_locate_work(1);
                    let k = cell_key(cell, a + (b - a) * (i as f64 / steps as f64));
                    if last != Some(k) {
                        let list = cells.entry(k).or_default();
                        if list.last() != Some(&e) {
                            list.push(e);
                        }
                        last = Some(k);
                    }
                }
            }
        }
        if abandoned {
            inside = None;
            cells.clear();
            wide.clear();
        }
        EdgeCells {
            obj,
            cell,
            inside,
            cells,
            wide,
            abandoned,
        }
    }

    /// The most samples the grid of `obj` may take before it is abandoned:
    /// [`GRID_SAMPLES_PER_EDGE`] per edge and [`GRID_SAMPLES_BASE`] more.
    /// A filleted rim's grid takes under two per edge of the object.
    fn budget(obj: &Object) -> usize {
        GRID_SAMPLES_PER_EDGE
            .saturating_mul(obj.edges().len())
            .saturating_add(GRID_SAMPLES_BASE)
    }

    /// [`edges_on`]`(obj, seg)`.
    pub(crate) fn edges_on(&self, seg: Segment) -> Vec<EdgeId> {
        let Some(test) = SegmentTest::new(seg) else {
            return Vec::new();
        };
        let reach = 2.0 * tol::BLEND_VERIFY;
        let query = grown_box([seg.0, seg.1].into_iter(), reach).expect("two points");
        if !self.inside.is_some_and(|b| contains_box(b, query)) {
            note_path(if self.abandoned {
                Path::Abandoned
            } else {
                Path::Outside
            });
            return edges_on(self.obj, seg);
        }
        let lo = cell_key(self.cell, query.0).map(|k| k.saturating_sub(1));
        let hi = cell_key(self.cell, query.1).map(|k| k.saturating_add(1));
        let count = (0..3).fold(1i64, |n, i| {
            n.saturating_mul(hi[i].saturating_sub(lo[i]).saturating_add(1))
        });
        if count > QUERY_CELLS_MAX {
            note_path(Path::TooManyCells);
            return edges_on(self.obj, seg);
        }
        note_path(if self.wide.is_empty() {
            Path::Grid
        } else {
            Path::GridWithWide
        });
        add_locate_work(usize::try_from(count).unwrap_or(usize::MAX));
        let mut near: Vec<EdgeId> = self.wide.clone();
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(es) = self.cells.get(&[x, y, z]) {
                        near.extend(es);
                    }
                }
            }
        }
        near.sort_unstable();
        near.dedup();
        add_locate_work(near.len());
        near.retain(|&e| {
            self.obj
                .edge_endpoints(e)
                .is_some_and(|(p, q)| test.holds(p, q))
        });
        near
    }
}

/// The grid cell of `p`.
fn cell_key(cell: f64, p: Point3) -> [i64; 3] {
    [
        (p.x / cell).floor() as i64,
        (p.y / cell).floor() as i64,
        (p.z / cell).floor() as i64,
    ]
}

/// The way an [`EdgeCells::edges_on`] query was answered (test support).
#[derive(Clone, Copy)]
enum Path {
    /// The grid, with no wide edges.
    Grid,
    /// The grid and its wide edges.
    GridWithWide,
    /// The scan: the segment leaves the grid's box.
    Outside,
    /// The scan: the segment spans too many cells.
    TooManyCells,
    /// The scan: the grid went over its budget.
    Abandoned,
}

#[cfg(test)]
thread_local! {
    /// The queries answered each [`Path`] on this thread.
    static PATHS: std::cell::Cell<[usize; 5]> = const { std::cell::Cell::new([0; 5]) };
}

#[inline]
fn note_path(path: Path) {
    #[cfg(test)]
    PATHS.with(|c| {
        let mut n = c.get();
        n[path as usize] += 1;
        c.set(n);
    });
    #[cfg(not(test))]
    let _ = path;
}

thread_local! {
    /// The locate work done on this thread (test support): see
    /// [`locate_work_for_test`].
    static LOCATE_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts locate work in a build with debug assertions, where the specs
/// that read it run.
#[inline]
fn add_locate_work(n: usize) {
    if cfg!(debug_assertions) {
        LOCATE_WORK.with(|c| c.set(c.get().saturating_add(n)));
    }
}

/// The work finding edges along segments has done on the calling thread:
/// for [`edges_on`], every edge tested; for [`EdgeCells`], every edge its
/// build visits and every sample it takes, and per query the cells read
/// and the edges tested. Always zero in a build without debug assertions.
/// Test support only.
#[doc(hidden)]
pub fn locate_work_for_test() -> usize {
    LOCATE_WORK.with(std::cell::Cell::get)
}

/// Whether two blends of a corner re-solve have one profile, size and
/// shape both: only those merge into one blend.
fn same_profile(a: &BlendProfile, b: &BlendProfile) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() <= tol::POINT_MERGE;
    match (a, b) {
        (
            BlendProfile::Round {
                radius: r1,
                segments: s1,
            },
            BlendProfile::Round {
                radius: r2,
                segments: s2,
            },
        )
        | (
            BlendProfile::Cove {
                radius: r1,
                segments: s1,
            },
            BlendProfile::Cove {
                radius: r2,
                segments: s2,
            },
        ) => near(*r1, *r2) && s1 == s2,
        (
            BlendProfile::Chamfer {
                setback_a: a1,
                setback_b: b1,
            },
            BlendProfile::Chamfer {
                setback_a: a2,
                setback_b: b2,
            },
        ) => near(*a1, *a2) && near(*b1, *b2),
        (
            BlendProfile::Custom {
                shape: x,
                width: w1,
                arc_segments: s1,
            },
            BlendProfile::Custom {
                shape: y,
                width: w2,
                arc_segments: s2,
            },
        ) => x == y && near(*w1, *w2) && s1 == s2,
        (BlendProfile::Bullnose { segments: s1 }, BlendProfile::Bullnose { segments: s2 }) => {
            s1 == s2
        }
        _ => false,
    }
}

/// Where a chain over `edges` starts and which way it runs: from the origin
/// of its first edge's side-A half-edge (side A the primary face where it
/// borders that edge), to the farthest end the edges reach back along it.
pub(crate) fn chain_start(
    obj: &Object,
    edges: &[EdgeId],
    primary: Option<FaceId>,
) -> Option<(Point3, Vec3)> {
    let e0 = *edges.first()?;
    let (fa, fb) = obj.edge_faces(e0)?;
    let side = if primary == Some(fb) { fb } else { fa };
    let mut h = obj.edges().get(e0)?.half_edge;
    if obj.loops()[obj.half_edges()[h].loop_id].face != side {
        h = obj.half_edges()[h].twin?;
    }
    let he = obj.half_edges()[h];
    let pos = |v| obj.vertices()[v].position;
    let u = (pos(obj.half_edges()[he.next].origin) - pos(he.origin))
        .normalized()
        .ok()?;
    edges
        .iter()
        .filter_map(|&e| obj.edge_endpoints(e))
        .flat_map(|(a, b)| [a, b])
        .min_by(|a, b| a.to_vec().dot(u).total_cmp(&b.to_vec().dot(u)))
        .map(|p| (p, u))
}

/// The length of the chain over `edges`.
pub(crate) fn chain_length(obj: &Object, edges: &[EdgeId]) -> f64 {
    edges
        .iter()
        .filter_map(|&e| obj.edge_endpoints(e))
        .map(|(a, b)| (b - a).length())
        .sum()
}

/// Radius handles measured along a chain that started at `from` (point and
/// direction) and was `len0` long, carried onto the chain over `edges` in
/// `cur`: each handle keeps its place in space. Where the chain grew or
/// shrank, a straight two-handle law at the old chain's two ends (a taper)
/// is carried on to the new chain's ends, so it keeps one linear law along
/// the wall.
pub(crate) fn carried_handles(
    cur: &Object,
    edges: &[EdgeId],
    primary: Option<FaceId>,
    (p0, u0, len0): (Point3, Vec3, f64),
    handles: &[super::RadiusHandle],
) -> Vec<super::RadiusHandle> {
    let Some((p1, u1)) = chain_start(cur, edges, primary) else {
        return handles.to_vec();
    };
    let moved: Vec<super::RadiusHandle> = handles
        .iter()
        .map(|h| super::RadiusHandle {
            at: (p0 + u0 * h.at - p1).dot(u1),
            radius: h.radius,
        })
        .collect();
    let len = chain_length(cur, edges);
    // Only handles standing at the old chain's two ends make a taper; points
    // inside the chain keep their place, and the chain's ends keep the
    // profile's radius as they would on a fresh build.
    let at_end = |x: f64, end: f64| (x - end).abs() <= tol::FEATURE_MIN;
    let taper = match handles {
        [h0, h1] => {
            (at_end(h0.at, 0.0) && at_end(h1.at, len0))
                || (at_end(h1.at, 0.0) && at_end(h0.at, len0))
        }
        _ => false,
    };
    match moved.as_slice() {
        [a, b]
            if taper
                && (len - len0).abs() > tol::POINT_MERGE
                && (b.at - a.at).abs() > tol::POINT_MERGE =>
        {
            let r = |x: f64| a.radius + (b.radius - a.radius) * (x - a.at) / (b.at - a.at);
            vec![
                super::RadiusHandle {
                    at: 0.0,
                    radius: r(0.0),
                },
                super::RadiusHandle {
                    at: len,
                    radius: r(len),
                },
            ]
        }
        _ => moved,
    }
}

/// (segments, spec, id, may merge): one blend of a corner re-solve, its
/// edges as segments to follow them through the passes before it. The
/// blends the new edges run into may merge with it at equal size (that is
/// the corner); later blends taken off ahead of one of them do not run into
/// the new edges and stay features of their own.
type Group = (Vec<Segment>, super::Sided, Option<BlendId>, bool);

/// A corner re-solve (WP08 §4) made ready: the blends the spec's edges run
/// into restored, and the blends to put back. The restorations do not
/// depend on the new blend's size, so a limit search prepares once and
/// runs the passes at each size it tries.
pub(crate) struct CornerResolve {
    /// The object with those blends restored.
    restored: Object,
    /// The new blend first, then the restored blends.
    groups: Vec<Group>,
    /// Whether the new blend is a convex chain riding on a restored concave
    /// blend's geometry (a vertical edge picked with the outline of a base
    /// round's flat end): some of its edges are not on the restored
    /// object, so the blends it rides on are rebuilt first and it goes
    /// last, never merged.
    rides: bool,
    /// Whether the new blend's edges are concave and stop short of the
    /// tangent chain they lie on (picked without propagation where it
    /// would carry on round a rounded corner). On the restored object such
    /// an edge can stand for a longer one, so the new blend never merges
    /// with a restored blend of its size.
    stops_short: bool,
    /// The plane of each group's primary face, by the group's segments: a
    /// face id names a face of the object the spec was made on, and every
    /// restoration and pass replaces the faces it touches.
    primaries: Vec<(Vec<Segment>, Plane)>,
    /// Where each group with radius handles has its chain start and which
    /// way the chain runs and how long it is, by the group's segments, on
    /// the object its handles are measured on.
    starts: Vec<(Vec<Segment>, Point3, Vec3, f64)>,
}

impl CornerResolve {
    /// `None` when nothing needs re-solving or a restoration fails (the
    /// caller then plans normally). Nor is anything re-solved for a spec
    /// naming an edge that is not sharp, which planning refuses: a rail of
    /// an existing blend is gone once that blend is restored, so re-solving
    /// would drop it and put the blend back unchanged.
    pub(crate) fn prepare(obj: &Object, spec: &super::Sided) -> Option<CornerResolve> {
        Self::prepare_with(obj, spec, &[])
    }

    /// [`CornerResolve::prepare`] with `later`, blends already taken off
    /// `obj` that ran into the spec's edges, joining as groups of their own
    /// (found again on the object with the neighbours restored).
    pub(crate) fn prepare_with(
        obj: &Object,
        spec: &super::Sided,
        later: &[super::record::Dependent],
    ) -> Option<CornerResolve> {
        if spec
            .edges
            .iter()
            .any(|&e| obj.edge_smoothness(e) != EdgeSmoothness::Hard)
        {
            return None;
        }
        let ve = obj.vertex_edges();
        let mut ids: BTreeSet<BlendId> = BTreeSet::new();
        for &e in &spec.edges {
            let (a, b) = obj.edge_vertex_ids(e)?;
            for v in [a, b] {
                for &x in ve.get(&v).into_iter().flatten() {
                    if let Some((f, g)) = obj.edge_faces(x) {
                        ids.extend(obj.blend_of_face(f));
                        ids.extend(obj.blend_of_face(g));
                    }
                }
            }
        }
        if ids.is_empty() && later.is_empty() {
            return None;
        }
        // The new edges as segments. Each group keeps the id its blend had
        // (the new spec's: the id forced on it, if any), and later blends
        // taken off ahead of a restored one join as groups of their own.
        let seg = |o: &Object, e: EdgeId| o.edge_endpoints(e);
        let mut groups: Vec<Group> = vec![(
            spec.edges.iter().filter_map(|&e| seg(obj, e)).collect(),
            spec.clone(),
            super::forced_blend_id(),
            true,
        )];
        let plane_of =
            |o: &Object, f: Option<FaceId>| f.and_then(|f| o.faces().get(f)).map(|f| f.plane);
        let mut primaries: Vec<(Vec<Segment>, Plane)> = Vec::new();
        if let Some(p) = plane_of(obj, spec.primary) {
            primaries.push((groups[0].0.clone(), p));
        }
        let mut starts: Vec<(Vec<Segment>, Point3, Vec3, f64)> = Vec::new();
        let mut start_of = |o: &Object, segs: &[Segment], s: &BlendSpec| {
            if !s.handles.is_empty()
                && let Some((p, u)) = chain_start(o, &s.edges, s.primary)
            {
                starts.push((segs.to_vec(), p, u, chain_length(o, &s.edges)));
            }
        };
        start_of(obj, &groups[0].0, spec);
        let mut cur = obj.clone();
        let mut concave_restored = false;
        for id in &ids {
            let id = *id;
            if !cur
                .faces()
                .values()
                .any(|f| f.blend.is_some_and(|t| t.id == id))
            {
                // Already off, as a later blend of one restored before it.
                continue;
            }
            let r = cur.restore_blend(id).ok()?;
            concave_restored |= r
                .spec
                .edges
                .iter()
                .any(|&e| r.object.edge_convexity(e) == Some(super::Convexity::Concave));
            let segs: Vec<Segment> = r
                .spec
                .edges
                .iter()
                .filter_map(|&e| seg(&r.object, e))
                .collect();
            if let Some(p) = plane_of(&r.object, r.spec.primary) {
                primaries.push((segs.clone(), p));
            }
            start_of(&r.object, &segs, &r.spec);
            groups.push((segs, r.spec.clone(), Some(id), true));
            for d in &r.dependents {
                let located = d.spec.locate(&r.object).ok()?;
                if let Some(p) = plane_of(&r.object, located.primary) {
                    primaries.push((d.spec.edges.clone(), p));
                }
                start_of(&r.object, &d.spec.edges, &located);
                // A later blend taken off ahead of this one that also
                // runs into the new edges (the blend at the new edge's
                // other end) is one of the corner's blends: it may merge.
                let merge = ids.contains(&d.id);
                groups.push((d.spec.edges.clone(), located, Some(d.id), merge));
            }
            cur = r.object;
        }
        for d in later {
            let located = d.spec.locate(&cur).ok()?;
            if let Some(p) = plane_of(&cur, located.primary) {
                primaries.push((d.spec.edges.clone(), p));
            }
            start_of(&cur, &d.spec.edges, &located);
            groups.push((d.spec.edges.clone(), located, Some(d.id), true));
        }
        // A convex pick also rides where it was made short of its tangent
        // chain over that geometry: a vertical round put back alone after
        // the round under it was rebuilt goes on over the new round's end.
        // And where it was made on an edge a restored blend other than a
        // round had shortened (an upright over a base chamfer's flat end):
        // built first, its restored edge would carry that blend round its
        // foot, so it goes last and ends on that blend's face again. A
        // round under it keeps the order by size (the corner rolls), also
        // where it runs through the foot beside such a blend.
        let near = |p: Point3, q: Point3| p.approx_eq(q, tol::POINT_MERGE);
        let longer = |sg: Segment| {
            edges_on(&cur, sg).iter().any(|&e| {
                cur.edge_endpoints(e).is_some_and(|(p, q)| {
                    if (q - p).length() <= (sg.1 - sg.0).length() + tol::POINT_MERGE {
                        return false;
                    }
                    let foot = [p, q]
                        .into_iter()
                        .filter(|&x| !near(x, sg.0) && !near(x, sg.1));
                    foot.into_iter().any(|x| {
                        // The restored groups whose edges pass through the
                        // foot (a round's run may go on past it).
                        let through = |segs: &[Segment]| {
                            segs.iter().any(|&(a, b)| {
                                let d = b - a;
                                let t = ((x - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
                                near(a + d * t, x)
                            })
                        };
                        let round = |s: &BlendSpec| matches!(s.profile, BlendProfile::Round { .. });
                        let under = || groups[1..].iter().filter(|(segs, _, _, _)| through(segs));
                        under().any(|(_, s, _, _)| !round(s))
                            && !under().any(|(_, s, _, _)| round(s))
                    })
                })
            })
        };
        let rides = concave_restored
            && (groups[0]
                .0
                .iter()
                .any(|&sg| edges_on(&cur, sg).is_empty() || longer(sg))
                || spec.edges.iter().any(|&e| {
                    obj.logical_edge(e, true)
                        .iter()
                        .any(|x| !spec.edges.contains(x))
                }))
            && spec
                .edges
                .iter()
                .all(|&e| obj.edge_convexity(e) == Some(super::Convexity::Convex));
        // A concave pick stops short where its tangent chain goes on, past
        // a rounded corner, to an edge of plain faces it left out. (A blend
        // put back from its segments leaves out only the edges along the
        // corner, which follow it.)
        let plain = |e: EdgeId| {
            obj.edge_faces(e).is_some_and(|(f, g)| {
                obj.blend_of_face(f).is_none() && obj.blend_of_face(g).is_none()
            })
        };
        let stops_short = spec.edges.iter().any(|&e| {
            obj.edge_convexity(e) == Some(super::Convexity::Concave)
                && obj
                    .logical_edge(e, true)
                    .iter()
                    .any(|&x| !spec.edges.contains(&x) && plain(x))
        });
        Some(CornerResolve {
            restored: cur,
            groups,
            rides,
            stops_short,
            primaries,
            starts,
        })
    }

    /// The face of `cur` bordering the edges along `segs` in the plane of
    /// their group's primary face.
    fn primary_on(&self, cur: &Object, segs: &[Segment]) -> Option<FaceId> {
        let (_, plane) = self
            .primaries
            .iter()
            .find(|(g, _)| g.iter().any(|x| segs.contains(x)))?;
        segs.iter()
            .flat_map(|&sg| edges_on(cur, sg))
            .filter_map(|e| cur.edge_faces(e))
            .flat_map(|(a, b)| [a, b])
            .find(|&f| {
                let p = cur.faces()[f].plane;
                p.normal().dot(plane.normal()) >= 1.0 - tol::NORMAL_DIRECTION
                    && p.signed_distance(plane.point()).abs() <= tol::BLEND_VERIFY
            })
    }

    /// Whether two groups with the same profile put its sides the same way
    /// round, so they may merge into one blend: always for a profile alike
    /// on both sides. For an uneven one put back from records, which name
    /// side A of every edge, when side A of all their edges lies in one
    /// plane; for a blend asked for afresh beside one put back, when every
    /// side A of the put-back lies in the fresh one's primary plane; for two
    /// fresh ones, when neither names a primary face or both name the same
    /// plane. Merged, one group's sides would otherwise mirror the other's
    /// blend.
    fn same_side(&self, a: (&[Segment], &super::Sided), b: (&[Segment], &super::Sided)) -> bool {
        let sided = match &a.1.profile {
            BlendProfile::Chamfer {
                setback_a,
                setback_b,
            } => (setback_a - setback_b).abs() > tol::POINT_MERGE,
            BlendProfile::Custom { .. } => true,
            _ => false,
        };
        if !sided {
            return true;
        }
        let coplanar = |p: &Plane, q: &Plane| {
            p.normal().dot(q.normal()) >= 1.0 - tol::NORMAL_DIRECTION
                && p.signed_distance(q.point()).abs() <= tol::BLEND_VERIFY
        };
        // The planes of side A of a put-back group's edges.
        let obj = &self.restored;
        let side_planes = |(segs, s): (&[Segment], &super::Sided)| -> Option<Vec<Plane>> {
            let mut out = Vec::new();
            for &sg in segs {
                for e in edges_on(obj, sg) {
                    out.push(obj.faces().get(s.sides.face_a(obj, e)?)?.plane);
                }
            }
            Some(out)
        };
        let plane = |(segs, s): (&[Segment], &super::Sided)| {
            s.primary?;
            self.primaries
                .iter()
                .find(|(g, _)| g.iter().any(|x| segs.contains(x)))
                .map(|&(_, p)| p)
        };
        match (a.1.sides.is_empty(), b.1.sides.is_empty()) {
            (false, false) => match (side_planes(a), side_planes(b)) {
                (Some(x), Some(y)) => {
                    let all: Vec<&Plane> = x.iter().chain(&y).collect();
                    all.first()
                        .is_some_and(|p0| all.iter().all(|p| coplanar(p0, p)))
                }
                _ => false,
            },
            (true, false) | (false, true) => {
                let (fresh, back) = if a.1.sides.is_empty() { (a, b) } else { (b, a) };
                match (plane(fresh), side_planes(back)) {
                    (Some(p), Some(x)) => !x.is_empty() && x.iter().all(|q| coplanar(&p, q)),
                    _ => false,
                }
            }
            (true, true) => match (a.1.primary, b.1.primary) {
                (None, None) => true,
                (Some(_), Some(_)) => match (plane(a), plane(b)) {
                    (Some(p), Some(q)) => coplanar(&p, &q),
                    _ => false,
                },
                _ => false,
            },
        }
    }

    /// The sizes of the blends the re-solve puts back (the new blend's
    /// neighbours at the corner and the blends taken off ahead of them).
    pub(crate) fn neighbour_sizes(&self) -> Vec<f64> {
        self.groups[1..]
            .iter()
            .filter_map(|(_, s, _, _)| s.profile.size())
            .collect()
    }

    /// Moves ahead of the size order a convex blend that must be built
    /// before its concave neighbours: at a vertex of the restored object
    /// with three edges, all in groups of this re-solve, exactly one of
    /// them convex and that one square to the face the two concave edges
    /// share (a vertical boss edge over a base loop), the group holding the
    /// convex edge goes ahead of the groups holding the concave ones,
    /// whatever the sizes, when every edge of that group is convex. A
    /// concave loop built first would leave the convex round nothing to
    /// end on at its corner. The rest keep their order. Returns the new
    /// order of `groups` by index, `None` where it does not change.
    fn square_convex_order(&self, groups: &[Group]) -> Option<Vec<usize>> {
        let obj = &self.restored;
        let mut group_of: BTreeMap<EdgeId, usize> = BTreeMap::new();
        for (gi, (segs, _, _, _)) in groups.iter().enumerate() {
            for &sg in segs {
                for e in edges_on(obj, sg) {
                    group_of.entry(e).or_insert(gi);
                }
            }
        }
        if group_of.is_empty() {
            return None;
        }
        let convex = |e: EdgeId| -> Option<bool> {
            let (a, _) = obj.edge_faces(e)?;
            let info = super::classify::info_for(obj, e, a).ok()?;
            Some(info.convexity == super::Convexity::Convex)
        };
        let all_convex = |gi: usize| {
            group_of
                .iter()
                .filter(|&(_, &g)| g == gi)
                .all(|(&e, _)| convex(e) == Some(true))
        };
        // (convex group, the two concave groups) at each such vertex.
        let mut ahead: Vec<(usize, [usize; 2])> = Vec::new();
        for es in obj.vertex_edges().values() {
            if es.len() != 3 || !es.iter().all(|e| group_of.contains_key(e)) {
                continue;
            }
            let Some(cv) = es.iter().map(|&e| convex(e)).collect::<Option<Vec<bool>>>() else {
                continue;
            };
            if cv.iter().filter(|&&c| c).count() != 1 {
                continue;
            }
            let o = es[cv.iter().position(|&c| c).expect("one convex edge")];
            let rest: Vec<EdgeId> = es.iter().copied().filter(|&e| e != o).collect();
            let (Some((a1, b1)), Some((a2, b2))) =
                (obj.edge_faces(rest[0]), obj.edge_faces(rest[1]))
            else {
                continue;
            };
            let Some(t) = [a1, b1].into_iter().find(|f| *f == a2 || *f == b2) else {
                continue;
            };
            let Some(d) = obj
                .edge_endpoints(o)
                .and_then(|(p, q)| (q - p).normalized().ok())
            else {
                continue;
            };
            if d.dot(obj.faces()[t].plane.normal()).abs() < 1.0 - tol::NORMAL_DIRECTION {
                continue;
            }
            let go = group_of[&o];
            let concave = [group_of[&rest[0]], group_of[&rest[1]]];
            if concave.contains(&go) || !all_convex(go) {
                continue;
            }
            ahead.push((go, concave));
        }
        if ahead.is_empty() {
            return None;
        }
        // Each convex group moves to just ahead of the first of its concave
        // groups, where it is not ahead of both already.
        let mut order: Vec<usize> = (0..groups.len()).collect();
        for (go, concave) in ahead {
            let at =
                |g: usize, order: &[usize]| order.iter().position(|&x| x == g).expect("a group");
            let first = at(concave[0], &order).min(at(concave[1], &order));
            let from = at(go, &order);
            if from > first {
                order.remove(from);
                order.insert(first, go);
            }
        }
        Some(order)
    }

    /// The form each group starts in (D5 of the picked-edges design): a
    /// restored blend whose record has a pick that locates an edge on the
    /// restored object, and that has no stops or radius handles (measured
    /// along the chain as recorded), is built from its pick (form 1); the
    /// new blend asked for afresh with `exact` picked segments keeps them
    /// from propagating (form 1); everything else as before picks (form 4).
    /// Inside a Push/Pull every group is in form 4.
    fn initial_forms(&self, spec: &super::Sided) -> Vec<u8> {
        let on = super::pick_forms_on();
        self.groups
            .iter()
            .enumerate()
            .map(|(i, (_, s, _, _))| {
                let picked = if i == 0 {
                    spec.keep_off.is_none()
                        && spec.pick.as_ref().is_some_and(|p| !p.exact.is_empty())
                } else {
                    s.stops.is_none()
                        && s.handles.is_empty()
                        && s.pick.as_ref().is_some_and(|p| {
                            p.follow
                                .iter()
                                .chain(&p.exact)
                                .any(|&sg| !edges_on(&self.restored, sg).is_empty())
                        })
                };
                if on && picked { 1 } else { 4 }
            })
            .collect()
    }

    /// The form group `i` moves to after its pass failed in `form`: a
    /// restored blend's pick with `exact` segments is tried again with
    /// every picked segment followed (form 2), then as before picks (form
    /// 4). The new blend has no form 2: without its `exact` segments held
    /// it is as before picks.
    fn next_form(&self, i: usize, form: u8) -> u8 {
        let exact = self.groups[i]
            .1
            .pick
            .as_ref()
            .is_some_and(|p| !p.exact.is_empty());
        match form {
            1 if i > 0 && exact => 2,
            _ => 4,
        }
    }

    /// Re-applies everything with the new blend as `spec` (the prepared
    /// spec, or the same edges at another size), each blend by `pass`, in
    /// passes of descending size. Fails with the first pass's failure; a
    /// pass whose edges a larger one took entirely fails as too large.
    ///
    /// A blend with a pick goes through the forms of D5 of the
    /// picked-edges design: where the pass of a group not yet in form 4
    /// fails, that group moves to its next form and the whole run is made
    /// again. A failure of a pass whose groups are all in form 4, while
    /// some other group is not, moves every group to form 4 and makes the
    /// run once more: that run is the run before picks, and its failure is
    /// the run's failure.
    pub(crate) fn run(
        &self,
        spec: &super::Sided,
        mut pass: impl FnMut(&Object, &super::Sided) -> Result<(Object, BlendReport), PlanFail>,
    ) -> Result<(Object, BlendReport), PlanFail> {
        let mut forms = self.initial_forms(spec);
        loop {
            match self.run_in(spec, &mut pass, &forms) {
                Ok(out) => {
                    for (i, &form) in forms.iter().enumerate() {
                        if i > 0 && self.groups[i].1.pick.is_some() && super::pick_forms_on() {
                            note_blend_put_back_form(form);
                        }
                    }
                    return Ok(out);
                }
                Err((_, Some(g))) if forms[g] < 4 => forms[g] = self.next_form(g, forms[g]),
                Err(_) if forms.iter().any(|&f| f < 4) => forms.fill(4),
                Err((f, _)) => return Err(f),
            }
        }
    }

    /// One run of [`CornerResolve::run`] with each group in `forms[i]`.
    /// A failure names the first group of the failing pass that is not
    /// yet in form 4, `None` where all its groups are.
    fn run_in(
        &self,
        spec: &super::Sided,
        pass: &mut impl FnMut(&Object, &super::Sided) -> Result<(Object, BlendReport), PlanFail>,
        forms: &[u8],
    ) -> Result<(Object, BlendReport), (PlanFail, Option<usize>)> {
        let mut groups = self.groups.clone();
        groups[0].1 = spec.clone();
        if self.stops_short {
            groups[0].3 = false;
        }
        // What each group is built from in its form, and which of those
        // segments hold edges that do not propagate: the recorded edges
        // (form 4), or the picked segments (forms 1 and 2, a restored
        // blend). A new blend's `exact` segments keep its edges along them
        // from propagating (its form 1).
        let builds: Vec<(Vec<Segment>, Vec<Segment>)> = groups
            .iter()
            .enumerate()
            .map(|(i, (segs, s, _, _))| {
                let exact = || s.pick.as_ref().map(|p| p.exact.clone()).unwrap_or_default();
                match (i, forms[i]) {
                    (0, 1) => {
                        let mut nf = s.no_follow.clone();
                        nf.extend(exact());
                        (segs.clone(), nf)
                    }
                    (0, _) | (_, 4) => (segs.clone(), s.no_follow.clone()),
                    (_, form) => {
                        let p = s.pick.as_ref().expect("a group in a pick form has a pick");
                        let build: Vec<Segment> =
                            p.follow.iter().chain(&p.exact).copied().collect();
                        (build, if form == 1 { exact() } else { Vec::new() })
                    }
                }
            })
            .collect();
        // Every blend put back owns the edges it was made on: its edges
        // spread over edges no blend holds (a neighbour's end arc) but not
        // onto a segment of another group, nor of a blend that is off while
        // it goes back. A blend asked for afresh spreads as a pick does.
        let fresh: Vec<Segment> = if spec.keep_off.is_none() {
            groups[0].0.clone()
        } else {
            Vec::new()
        };
        let mut held: Vec<Segment> = groups.iter().flat_map(|g| g.0.iter().copied()).collect();
        held.extend(spec.keep_off.iter().flatten().copied());
        // A new blend picked short of where its edges carry on smoothly
        // keeps to its edges: they follow the edges earlier passes split
        // but do not propagate past them (an edge picked alone beside a
        // rounded corner stays alone). Every other group's edges propagate,
        // so a loop follows a corner rounded first, except those along a
        // segment picked exactly.
        let picked_as_made: Vec<Segment> = if self.stops_short {
            groups[0].0.clone()
        } else {
            Vec::new()
        };
        // Passes by descending size; equal sizes of one profile kind merge
        // (into one blend under a fresh id). Each group keeps its index.
        let size = |s: &BlendSpec| s.profile.size().unwrap_or(0.0);
        let mut indexed: Vec<(usize, Group)> = groups.into_iter().enumerate().collect();
        // A concave pick stopped short beside a rounded corner also goes
        // last: the corner is built first and the pick ends against it, as
        // it was picked, rather than the corner being rebuilt over the
        // pick's flat end.
        let riding = (self.rides || self.stops_short).then(|| {
            let mut g = indexed.remove(0);
            g.1.3 = false;
            g
        });
        indexed.sort_by(|x, y| size(&y.1.1).total_cmp(&size(&x.1.1)));
        let order = self.square_convex_order(
            &indexed
                .iter()
                .map(|(_, g)| g.clone())
                .collect::<Vec<Group>>(),
        );
        if let Some(order) = order {
            let mut taken: Vec<Option<(usize, Group)>> = indexed.drain(..).map(Some).collect();
            indexed.extend(
                order
                    .into_iter()
                    .map(|i| taken[i].take().expect("each once")),
            );
        }
        indexed.extend(riding);
        // (group, built from, no follow, members) per pass.
        type Pass = (Group, Vec<Segment>, Vec<Segment>, Vec<usize>);
        let mut passes: Vec<Pass> = Vec::new();
        for (gi, (segs, s, id, merge)) in indexed {
            let (build, no_follow) = builds[gi].clone();
            match passes.last_mut() {
                Some(((psegs, ps, pid, pmerge), pbuild, pnf, members))
                    if merge
                        && *pmerge
                        && same_profile(&ps.profile, &s.profile)
                        && self.same_side((&psegs[..], &*ps), (&segs, &s))
                        && ps.stops.is_none()
                        && s.stops.is_none()
                        && ps.handles.is_empty()
                        && s.handles.is_empty() =>
                {
                    psegs.extend(segs);
                    pbuild.extend(build);
                    pnf.extend(no_follow);
                    members.push(gi);
                    ps.sides = ps.sides.joined(&s.sides);
                    // The merged pick is made once the pass's edges are
                    // known ([`merged_pick`]).
                    // A fresh blend merged with one put back: chains of
                    // its edges, which no record names, follow its
                    // primary face (the same plane as every side A of the
                    // other, [`CornerResolve::same_side`]).
                    if ps.primary.is_none() {
                        ps.primary = s.primary;
                    }
                    *pid = None;
                }
                _ => passes.push(((segs, s, id, merge), build, no_follow, vec![gi])),
            }
        }
        let blame = |members: &[usize]| members.iter().copied().find(|&g| forms[g] < 4);
        let picks: Vec<Option<super::StoredPick>> = self
            .groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                if i == 0 {
                    spec.pick.clone()
                } else {
                    g.1.pick.clone()
                }
            })
            .collect();
        let mut blends = Vec::new();
        // A merged pass takes a fresh id clear of every id a later pass
        // puts back.
        let _reserved =
            super::ReservedBlendIds::new(passes.iter().filter_map(|((_, _, id, _), _, _, _)| *id));
        let mut cur = self.restored.clone();
        // The segments blended after each pass: by a later pass, or by a
        // blend the same rewind puts back after this one.
        let blended_after: Vec<Vec<SegmentTest>> = (0..passes.len())
            .map(|i| {
                passes[i + 1..]
                    .iter()
                    .flat_map(|p| p.0.0.iter().copied())
                    .chain(spec.put_back_later.iter().copied())
                    .filter_map(SegmentTest::new)
                    .collect()
            })
            .collect();
        for (i, ((segs, mut s, id, _), build, no_follow, members)) in passes.into_iter().enumerate()
        {
            let fail = |f: PlanFail| (f, blame(&members));
            let mut edges: Vec<EdgeId> = Vec::new();
            let primary = s.primary.and_then(|_| self.primary_on(&cur, &segs));
            let start = self
                .starts
                .iter()
                .find(|(g, _, _, _)| g.iter().any(|x| segs.contains(x)))
                .map(|&(_, p, u, len)| (p, u, len));
            let fenced = !segs.iter().any(|x| fresh.contains(x));
            let others: Vec<SegmentTest> = held
                .iter()
                .filter(|x| fenced && !segs.contains(x))
                .filter_map(|&x| SegmentTest::new(x))
                .collect();
            let own: Vec<SegmentTest> = segs
                .iter()
                .chain(build.iter().filter(|x| !segs.contains(x)))
                .filter_map(|&x| SegmentTest::new(x))
                .collect();
            let held_exact: Vec<SegmentTest> = no_follow
                .iter()
                .filter_map(|&x| SegmentTest::new(x))
                .collect();
            // The edges a walk stopped short of: each carries the chain on
            // past the vertex where it ends.
            let stopped: std::cell::RefCell<Vec<Segment>> = std::cell::RefCell::new(Vec::new());
            // (group, edge): the edges of `edges` each member's segments
            // reached.
            let mut given: Vec<(usize, EdgeId)> = Vec::new();
            let stop = |x: EdgeId| {
                let held_off = !others.is_empty()
                    && cur.edge_endpoints(x).is_some_and(|(p, q)| {
                        others.iter().any(|t| t.holds(p, q)) && !own.iter().any(|t| t.holds(p, q))
                    });
                if held_off && let Some(pq) = cur.edge_endpoints(x) {
                    stopped.borrow_mut().push(pq);
                }
                held_off
            };
            {
                let mut query = super::query::ChainQuery::new(&cur);
                // Edges kept from propagating for lying along a segment
                // picked exactly.
                let mut pinned: Vec<EdgeId> = Vec::new();
                // The group each segment of `build` comes from, and the
                // edges each group's segments reach.
                let owner: Vec<usize> = members
                    .iter()
                    .flat_map(|&g| std::iter::repeat_n(g, builds[g].0.len()))
                    .collect();
                for (k, sg) in build.into_iter().enumerate() {
                    let propagate = !picked_as_made.contains(&sg);
                    for e in edges_on(&cur, sg) {
                        let pin = propagate
                            && !held_exact.is_empty()
                            && cur
                                .edge_endpoints(e)
                                .is_some_and(|(p, q)| held_exact.iter().any(|t| t.holds(p, q)));
                        if pin {
                            pinned.push(e);
                        }
                        for x in query.logical_edge_short_of(e, propagate && !pin, &stop) {
                            if !edges.contains(&x) {
                                edges.push(x);
                            }
                            if let Some(&g) = owner.get(k) {
                                given.push((g, x));
                            }
                        }
                    }
                }
                // A chain held to such an edge ends where its tangent run
                // carries on, as one stopped at a fence does.
                for e in pinned {
                    for x in query.logical_edge_short_of(e, true, &stop) {
                        if let Some(pq) = cur.edge_endpoints(x) {
                            stopped.borrow_mut().push(pq);
                        }
                    }
                }
            }
            if edges.is_empty() {
                return Err(fail(PlanFail::Size(super::LimitFeature::Unknown)));
            }
            if members.len() > 1 {
                s.pick = merged_pick(&cur, &edges, &members, &picks, &given);
            }
            // Each edge a chain stopped short of that stays sharp (no later
            // pass or put-back blends it), with the chain's end vertex on it.
            // An edge of the chain itself, or one that does not reach it, is
            // no such edge.
            let ends: Vec<(SegmentTest, Point3)> = stopped
                .borrow()
                .iter()
                .filter(|&&(p, q)| !blended_after[i].iter().any(|t| t.holds(p, q)))
                .filter_map(|&(p, q)| {
                    let same = |a: Point3, b: Point3| a.approx_eq(b, tol::POINT_MERGE);
                    let chain = || edges.iter().filter_map(|&e| cur.edge_endpoints(e));
                    if chain()
                        .any(|(a, b)| (same(a, p) && same(b, q)) || (same(a, q) && same(b, p)))
                    {
                        return None;
                    }
                    let on_chain = |x: Point3| chain().any(|(a, b)| same(a, x) || same(b, x));
                    let end = [p, q].into_iter().find(|&x| on_chain(x))?;
                    Some((SegmentTest::new((p, q))?, end))
                })
                .collect();
            let handles = match start {
                Some(from) => carried_handles(&cur, &edges, primary, from, &s.handles),
                None => s.handles.clone(),
            };
            let (next, report) = super::with_forced_blend_id(id, || {
                pass(
                    &cur,
                    &super::Sided {
                        no_follow,
                        pick: s.pick,
                        spec: BlendSpec {
                            edges,
                            primary,
                            handles,
                            ..s.spec
                        },
                        sides: s.sides,
                        keep_off: s.keep_off,
                        put_back_later: s.put_back_later,
                        ways: s.ways,
                    },
                )
            })
            .map_err(fail)?;
            // The planner has no end for a chain stopped where such an edge
            // carries it on: where the end it builds does not land on the end
            // vertex, the rail ran on and cut into the edge, which belongs to
            // another blend. Such a put-back is refused rather than built
            // wrong; one whose end lands on the vertex stands.
            let intact_from_end = |(t, end): &(SegmentTest, Point3)| {
                next.edges().keys().any(|e| {
                    next.edge_endpoints(e).is_some_and(|(a, b)| {
                        t.holds(a, b)
                            && (a.approx_eq(*end, tol::POINT_MERGE)
                                || b.approx_eq(*end, tol::POINT_MERGE))
                    })
                })
            };
            if !ends.iter().all(intact_from_end) {
                return Err(fail(RUNS_PAST_ITS_END));
            }
            blends.extend(report.blends);
            cur = next;
        }
        let new_faces: Vec<FaceId> = cur
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| blends.contains(&t.id)))
            .map(|(id, _)| id)
            .collect();
        Ok((
            cur,
            BlendReport {
                extended: Vec::new(),
                blends,
                new_faces,
                profile: spec.profile.clone(),
                edge_map: BTreeMap::new(),
                removed: Vec::new(),
                converted: Vec::new(),
            },
        ))
    }
}

/// The pick of a blend a corner re-solve merges from the groups `members`
/// (D4b of the picked-edges design), built on `edges` of `cur`, the object
/// without the merging groups and with every other blend as it stands in
/// that pass. Each group gives its pick, plus as `follow` every edge of
/// `given` it reached that following from its pick on `cur` does not reach:
/// an edge it reached through another of the merging groups (whose end arc
/// is not on `cur`). A group without a pick gives all its edges so. Every
/// segment is stated as the edge of `edges` it lies along, as the merged
/// record states its edges; one along none is kept as it is. `None` only
/// where no group has a pick.
fn merged_pick(
    cur: &Object,
    edges: &[EdgeId],
    members: &[usize],
    picks: &[Option<super::StoredPick>],
    given: &[(usize, EdgeId)],
) -> Option<super::StoredPick> {
    if members.iter().all(|&g| picks[g].is_none()) {
        return None;
    }
    let restate = |segs: &[Segment]| -> Vec<Segment> {
        let mut out = Vec::new();
        for &sg in segs {
            let along: Vec<Segment> = edges
                .iter()
                .filter_map(|&e| cur.edge_endpoints(e))
                .filter(|&(p, q)| segment_holds(sg, p, q))
                .collect();
            if along.is_empty() {
                out.push(sg);
            } else {
                out.extend(along);
            }
        }
        out
    };
    let mut out: Option<super::StoredPick> = None;
    for &g in members {
        let pick = picks[g].clone().unwrap_or(super::StoredPick {
            follow: Vec::new(),
            exact: Vec::new(),
        });
        let mut reached: BTreeSet<EdgeId> = BTreeSet::new();
        for &sg in &pick.follow {
            for e in edges_on(cur, sg) {
                reached.extend(cur.logical_edge(e, true));
            }
        }
        for &sg in &pick.exact {
            reached.extend(edges_on(cur, sg));
        }
        let mut follow = restate(&pick.follow);
        follow.extend(
            given
                .iter()
                .filter(|&&(h, e)| h == g && !reached.contains(&e))
                .filter_map(|&(_, e)| cur.edge_endpoints(e)),
        );
        let part = super::StoredPick {
            follow,
            exact: restate(&pick.exact),
        };
        out = super::StoredPick::union(out.as_ref(), Some(&part));
    }
    // `union` keeps the first of two equal segments; one side may repeat
    // its own.
    out.map(|mut p| {
        dedup_segments(&mut p.follow);
        dedup_segments(&mut p.exact);
        p
    })
}

/// `segs` without a segment equal (either way round) to one before it.
fn dedup_segments(segs: &mut Vec<Segment>) {
    let same = |p: &Segment, q: &Segment| {
        (p.0.approx_eq(q.0, tol::POINT_MERGE) && p.1.approx_eq(q.1, tol::POINT_MERGE))
            || (p.0.approx_eq(q.1, tol::POINT_MERGE) && p.1.approx_eq(q.0, tol::POINT_MERGE))
    };
    let mut out: Vec<Segment> = Vec::new();
    for s in segs.drain(..) {
        if !out.iter().any(|t| same(&s, t)) {
            out.push(s);
        }
    }
    *segs = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Plane;
    use proptest::prelude::*;

    #[test]
    fn a_retry_is_taken_only_after_a_failure_and_the_first_error_stands() {
        let ok = |n: u8| -> Result<u8, BlendError> { Ok(n) };
        let radius = BlendError::RadiusTooLarge {
            max: 0.0,
            limited_by: super::super::LimitFeature::Unknown,
        };
        let never = || -> Result<u8, BlendError> { panic!("no retry after a success") };
        assert_eq!(first_or_retry(ok(1), Some(never)), Ok(1));
        assert_eq!(first_or_retry(Err(radius), Some(|| ok(2))), Ok(2));
        // Both fail: the first build's error, not the retry's.
        assert_eq!(
            first_or_retry(
                Err(radius),
                Some(|| Err::<u8, _>(BlendError::Obstructed {
                    at: Point3::new(0.0, 0.0, 0.0),
                }))
            ),
            Err(radius)
        );
        assert_eq!(
            first_or_retry(
                Err(BlendError::BlendModified),
                Some(|| Err::<u8, _>(radius))
            ),
            Err(BlendError::BlendModified)
        );
        assert_eq!(
            first_or_retry(Err(radius), None::<fn() -> Result<u8, BlendError>>),
            Err(radius)
        );
    }

    /// A convex solid from its polygons, each turned to face away from
    /// the vertex centroid.
    fn convex(points: &[Point3], faces: &[Vec<usize>]) -> Object {
        let c = points
            .iter()
            .fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + p.to_vec())
            / points.len() as f64;
        let oriented: Vec<Vec<usize>> = faces
            .iter()
            .map(|f| {
                let ring: Vec<Point3> = f.iter().map(|&i| points[i]).collect();
                let n = Plane::from_polygon(&ring).unwrap().normal();
                let fc = ring
                    .iter()
                    .fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + p.to_vec())
                    / ring.len() as f64;
                if n.dot(fc - c) < 0.0 {
                    f.iter().rev().copied().collect()
                } else {
                    f.clone()
                }
            })
            .collect();
        Object::from_polygons(points, &oriented).unwrap()
    }

    fn unit_box() -> Object {
        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        convex(
            &[
                p(0.0, 0.0, 0.0),
                p(1.0, 0.0, 0.0),
                p(1.0, 1.0, 0.0),
                p(0.0, 1.0, 0.0),
                p(0.0, 0.0, 1.0),
                p(1.0, 0.0, 1.0),
                p(1.0, 1.0, 1.0),
                p(0.0, 1.0, 1.0),
            ],
            &[
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ],
        )
    }

    /// A cylinder of radius 0.1 and height 0.1 with `n` wall facets that
    /// claim it.
    fn cylinder(n: usize) -> Object {
        let ring = |z: f64| {
            (0..n).map(move |i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                Point3::new(0.1 * trig::cos(a), 0.1 * trig::sin(a), z)
            })
        };
        let points: Vec<Point3> = ring(0.0).chain(ring(0.1)).collect();
        let mut faces: Vec<Vec<usize>> = vec![(0..n).collect(), (n..2 * n).collect()];
        for i in 0..n {
            let j = (i + 1) % n;
            faces.push(vec![i, j, n + j, n + i]);
        }
        let mut obj = convex(&points, &faces);
        let walls: Vec<FaceId> = obj
            .faces()
            .iter()
            .filter(|(_, f)| f.plane.normal().z.abs() < 0.5)
            .map(|(id, _)| id)
            .collect();
        for w in walls {
            obj.set_face_surface_for_test(
                w,
                Some(SurfaceRef::Cylinder {
                    axis_point: Point3::new(0.0, 0.0, 0.0),
                    axis: Vec3::new(0.0, 0.0, 1.0),
                    radius: 0.1,
                }),
            );
        }
        obj
    }

    fn round(edges: Vec<EdgeId>, radius: f64) -> BlendSpec {
        BlendSpec {
            pick: None,
            edges,
            profile: BlendProfile::Round {
                radius,
                segments: 4,
            },
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        }
    }

    fn edges_at_height(obj: &Object, z: f64) -> Vec<EdgeId> {
        obj.edges()
            .keys()
            .filter(|&e| {
                obj.edge_endpoints(e).is_some_and(|(p, q)| {
                    (p.z - z).abs() <= tol::POINT_MERGE && (q.z - z).abs() <= tol::POINT_MERGE
                })
            })
            .collect()
    }

    /// Objects with the blends and restorations the record replay locates
    /// segments on, and the segments their records hold.
    fn corpus() -> Vec<(Object, Vec<Segment>)> {
        let mut objs: Vec<Object> = Vec::new();
        let b = unit_box();
        let top = edges_at_height(&b, 1.0);
        let (one, _) = b.blend_edges(&round(vec![top[0]], 0.1)).unwrap();
        let (rim, _) = b.blend_edges(&round(top.clone(), 0.1)).unwrap();
        let c = cylinder(48);
        let (crim, _) = c
            .blend_edges(&round(edges_at_height(&c, 0.1), 0.01))
            .unwrap();
        let (both, _) = crim
            .blend_edges(&round(edges_at_height(&crim, 0.0), 0.01))
            .unwrap();
        objs.extend([b, one, rim, c, crim, both]);
        let mut out = Vec::new();
        for o in &objs {
            let mut stored: Vec<Segment> = Vec::new();
            for (&id, rec) in o.blend_records() {
                stored.extend(rec.spec.edges.iter().copied());
                if let Ok(r) = o.restore_blend(id) {
                    out.push((r.object, rec.spec.edges.clone()));
                }
            }
            out.push((o.clone(), stored));
        }
        out
    }

    /// A segment `len` long along every edge of `obj`, off its middle.
    fn pieces(obj: &Object, len: f64) -> Vec<Segment> {
        obj.edges()
            .keys()
            .filter_map(|e| {
                let (p, q) = obj.edge_endpoints(e)?;
                let u = (q - p).normalized().ok()?;
                let m = p + (q - p) * 0.37;
                Some((m, m + u * len))
            })
            .collect()
    }

    /// A segment a micrometer long along every edge of `obj`.
    fn micro(obj: &Object) -> Vec<Segment> {
        pieces(obj, 1e-6)
    }

    /// Micrometer segments along every edge of `obj` at 19 places from end
    /// to end, so some fall near every kind of cell boundary.
    fn micro_along(obj: &Object) -> Vec<Segment> {
        let mut out = Vec::new();
        for e in obj.edges().keys() {
            let Some((p, q)) = obj.edge_endpoints(e) else {
                continue;
            };
            let Ok(u) = (q - p).normalized() else {
                continue;
            };
            for k in 1..20 {
                let m = p + (q - p) * (k as f64 / 20.0);
                out.push((m, m + u * 1e-6));
            }
        }
        out
    }

    /// Segments about every edge of `obj`: the edge, reversed, its middle,
    /// grown past both ends, one end only, beside it within and past
    /// `BLEND_VERIFY`, along its line beyond it, and micrometers of it.
    fn probes(obj: &Object) -> Vec<Segment> {
        let mut out = Vec::new();
        for e in obj.edges().keys() {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let side = {
                let n = d.cross(Vec3::new(0.3, 0.5, 0.8));
                n.normalized().unwrap_or(Vec3::new(1.0, 0.0, 0.0))
            };
            let at = |t: f64| p + d * t;
            out.extend([
                (p, q),
                (q, p),
                (at(0.25), at(0.75)),
                (at(-1.0), at(2.0)),
                (at(0.5), at(3.0)),
                (at(1.0), at(2.0)),
                (at(1.5), at(2.5)),
                (
                    p + side * (0.5 * tol::BLEND_VERIFY),
                    q + side * (0.5 * tol::BLEND_VERIFY),
                ),
                (
                    p + side * (3.0 * tol::BLEND_VERIFY),
                    q + side * (3.0 * tol::BLEND_VERIFY),
                ),
                (p, p),
            ]);
        }
        out.extend(micro(obj));
        out.extend(micro_along(obj));
        out
    }

    /// The queries answered each [`Path`] and the locate work done while
    /// `f` ran.
    fn traced<R>(f: impl FnOnce() -> R) -> ([usize; 5], usize, R) {
        let (p0, w0) = (PATHS.with(std::cell::Cell::get), locate_work_for_test());
        let out = f();
        let p1 = PATHS.with(std::cell::Cell::get);
        let mut d = [0; 5];
        for i in 0..5 {
            d[i] = p1[i] - p0[i];
        }
        (d, locate_work_for_test() - w0, out)
    }

    const GRID: usize = Path::Grid as usize;
    const WIDE: usize = Path::GridWithWide as usize;
    const OUTSIDE: usize = Path::Outside as usize;
    const TOO_MANY: usize = Path::TooManyCells as usize;
    const ABANDONED: usize = Path::Abandoned as usize;

    /// [`EdgeCells::edges_on`] answers as [`edges_on`], the scan of every
    /// edge kept as its reference, for every segment the records hold and
    /// every probe about every edge, with the grid built for the stored
    /// segments, for all of them, for micrometer segments along every edge
    /// (cells so small the long edges go to the wide list), for one short
    /// and one long segment elsewhere (queries outside the grid), and for
    /// millimeter segments along every edge (cells small enough that edges
    /// take many samples, so the micrometer probes all along them test their
    /// spacing). Each sizing is held to the way it must answer: built for
    /// all the segments, the grid answers most of them at under a quarter of
    /// the scan's work (measured: about an eighth, the long probes reading
    /// many cells); the micrometer grid of a box reads its wide edges and
    /// sends whole edges to the scan as too many cells; a grid elsewhere
    /// sends them out.
    #[test]
    fn edge_cells_answer_as_the_scan() {
        let mut checked = 0;
        let mut by_sizing = [[0usize; 5]; 6];
        // Over the objects of 300 edges or more, built for all segments: the
        // grid's work on the queries it answers, and the scan's for them.
        let (mut grid_work, mut scan_work) = (0usize, 0usize);
        for (obj, stored) in corpus() {
            let mut segs = stored.clone();
            segs.extend(probes(&obj));
            let sizes: [Vec<Segment>; 6] = [
                stored.clone(),
                segs.clone(),
                micro(&obj),
                vec![(Point3::new(0.0, 0.0, 0.0), Point3::new(1e-6, 0.0, 0.0))],
                vec![(Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 0.0, 0.0))],
                pieces(&obj, 1e-3),
            ];
            for (i, sized) in sizes.iter().enumerate() {
                let cells = EdgeCells::new(&obj, sized);
                // Micrometer cells over a filleted rim go over the budget.
                assert!(i == 2 || !cells.abandoned, "sizing {i}: within the budget");
                if i == 2 && !cells.abandoned {
                    assert!(
                        !cells.wide.is_empty(),
                        "micrometer cells leave long edges wide"
                    );
                }
                for &s in &segs {
                    let (paths, work, got) = traced(|| cells.edges_on(s));
                    assert_eq!(got, edges_on(&obj, s), "sizing {i}, segment {s:?}");
                    for k in 0..5 {
                        by_sizing[i][k] += paths[k];
                    }
                    if i == 1 && obj.edges().len() >= 300 && paths[GRID] + paths[WIDE] == 1 {
                        grid_work += work;
                        scan_work += obj.edges().len();
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 10_000, "{checked}");
        let all = |n: [usize; 5]| n.iter().sum::<usize>();
        let on_grid = |n: [usize; 5]| n[GRID] + n[WIDE];
        assert!(
            on_grid(by_sizing[1]) * 10 >= all(by_sizing[1]) * 8,
            "built for all segments, the grid answers most: {:?}",
            by_sizing[1]
        );
        assert!(
            scan_work > 0 && grid_work * 4 <= scan_work,
            "grid work {grid_work} against the scan's {scan_work}"
        );
        assert!(
            by_sizing[2][WIDE] > 0,
            "the wide list is read: {:?}",
            by_sizing[2]
        );
        assert!(
            on_grid(by_sizing[5]) * 2 >= all(by_sizing[5]),
            "millimeter cells answer on the grid: {:?}",
            by_sizing[5]
        );
        assert!(
            by_sizing[2][TOO_MANY] > 0,
            "too many cells scan: {:?}",
            by_sizing[2]
        );
        assert!(
            by_sizing[3][OUTSIDE] == all(by_sizing[3]) - by_sizing[3][TOO_MANY]
                && by_sizing[3][OUTSIDE] > 0,
            "a grid elsewhere sends queries out: {:?}",
            by_sizing[3]
        );
        assert!(
            by_sizing
                .iter()
                .enumerate()
                .all(|(i, n)| i == 2 || n[ABANDONED] == 0)
        );
    }

    /// A record of micrometer segments spread over a large box (a damaged
    /// file) would sample every edge thousands of times: past its budget
    /// the grid is abandoned and every query takes the scan, answering as
    /// it does.
    #[test]
    fn a_grid_over_its_budget_is_abandoned_for_the_scan() {
        let c = cylinder(48);
        let (obj, _) = c
            .blend_edges(&round(edges_at_height(&c, 0.1), 0.01))
            .unwrap();
        // Two micrometer segments at opposite corners well outside the
        // object: one box over all of it, cells a micrometer wide.
        let far = |x: f64| (Point3::new(x, x, x), Point3::new(x + 1e-6, x, x));
        let sized = vec![far(-1.0), far(1.0)];
        let (_, work, cells) = traced(|| EdgeCells::new(&obj, &sized));
        assert!(cells.abandoned);
        assert!(cells.cells.is_empty() && cells.wide.is_empty());
        assert!(
            work <= EdgeCells::budget(&obj) + obj.edges().len() + 1,
            "the build stops at its budget: {work}"
        );
        let mut segs = probes(&obj);
        segs.extend(sized);
        let mut paths = [0usize; 5];
        for &s in &segs {
            let (p, _, got) = traced(|| cells.edges_on(s));
            assert_eq!(got, edges_on(&obj, s), "segment {s:?}");
            for k in 0..5 {
                paths[k] += p[k];
            }
        }
        assert_eq!(paths[ABANDONED], paths.iter().sum::<usize>(), "{paths:?}");
    }

    /// Random segments about random edges of a filleted cylinder and a
    /// filleted box: stretches along an edge's line, nudged off it by up to
    /// about twice `BLEND_VERIFY`, one in three a micrometer long. The grid
    /// is built about the segments themselves, about them with cells of a
    /// millimeter or of a tenth of one (the box's long edges go wide), or
    /// about them and the object's whole diagonal, so every query falls
    /// inside it. At least one answer in 20
    /// must find edges (measured: one in ten), half the queries must be
    /// answered by the grid (measured: three in four; the rest span too many
    /// tenth-of-a-millimeter cells), and some must read the wide list.
    #[test]
    fn edge_cells_answer_as_the_scan_for_random_segments() {
        use proptest::test_runner::{Config, TestRunner};
        let objects: Vec<Object> = {
            let c = cylinder(24);
            let b = unit_box();
            let top = edges_at_height(&b, 1.0);
            vec![
                c.blend_edges(&round(edges_at_height(&c, 0.1), 0.01))
                    .unwrap()
                    .0,
                b.blend_edges(&round(top, 0.1)).unwrap().0,
            ]
        };
        let strategy = (
            proptest::collection::vec(
                (
                    0usize..10_000,
                    -1.5f64..2.5,
                    -1.5f64..2.5,
                    -1.5f64..1.5,
                    -1.5f64..1.5,
                ),
                1..40,
            ),
            0usize..4,
            0usize..2,
        );
        let tally = std::cell::Cell::new((0usize, 0usize, 0usize, 0usize));
        let mut runner = TestRunner::new(Config {
            cases: 96,
            failure_persistence: None,
            ..Config::default()
        });
        runner
            .run(&strategy, |(picks, sizing, which)| {
                let obj = &objects[which];
                let edges: Vec<EdgeId> = obj.edges().keys().collect();
                let segs: Vec<Segment> = picks
                    .iter()
                    .map(|&(k, t0, t1, u, v)| {
                        let (p, q) = obj.edge_endpoints(edges[k % edges.len()]).unwrap();
                        let d = q - p;
                        let off = Vec3::new(u, v, 0.5 * u - v) * tol::BLEND_VERIFY;
                        let a = p + d * t0 + off;
                        // One pick in three is a micrometer piece of the
                        // edge's line from `a`.
                        let b = match (k / 7) % 3 {
                            0 => a + d.normalized().unwrap() * (1e-6 * (1.0 + t1.abs())),
                            _ => p + d * t1 + off,
                        };
                        (a, b)
                    })
                    .collect();
                let mut sized = segs.clone();
                match sizing {
                    0 => {}
                    1 | 2 => {
                        // Enough short segments to bring the mean, so the
                        // cell, down to a millimeter (every edge sampled many
                        // times) or a tenth of one (the box's long edges go
                        // wide).
                        let len = if sizing == 1 { 1e-3 } else { 1e-4 };
                        let total: f64 = segs.iter().map(|(a, b)| (*b - *a).length()).sum();
                        let n = (total / len).ceil() as usize;
                        let a = segs[0].0;
                        sized.extend(std::iter::repeat_n((a, a + Vec3::new(len, 0.0, 0.0)), n));
                    }
                    _ => {
                        let bx =
                            grown_box(obj.vertices().values().map(|v| v.position), 0.0).unwrap();
                        sized.push(bx);
                    }
                }
                let cells = EdgeCells::new(obj, &sized);
                let (mut n, mut found, mut grid, mut wide) = tally.get();
                for &s in &segs {
                    let (paths, _, got) = traced(|| cells.edges_on(s));
                    prop_assert_eq!(&got, &edges_on(obj, s), "segment {:?}", s);
                    n += 1;
                    found += usize::from(!got.is_empty());
                    grid += paths[GRID] + paths[WIDE];
                    wide += paths[WIDE];
                }
                tally.set((n, found, grid, wide));
                Ok(())
            })
            .unwrap();
        let (n, found, grid, wide) = tally.get();
        assert!(found * 20 >= n, "{found} of {n} queries find an edge");
        assert!(grid * 2 >= n, "{grid} of {n} queries on the grid");
        assert!(wide > 0, "no query read the wide list");
    }
}
