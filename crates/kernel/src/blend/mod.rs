//! The blend engine (true-curves.md §3.4, §4): fillets and chamfers as
//! local surgery on the facet carrier. A blend is planned (pure), then
//! applied through the shared patch primitive on a clone, validated and
//! guarded against obstruction before it is returned.
//!
//! Pipeline: classify each picked edge ([`classify`]), group edges into
//! collinear chains with pass-through stations ([`chain`]), solve each
//! station's 2D section ([`section`]), build one construction per chain end
//! vertex ([`vertex`], with the general convex clip in [`clip`]), assemble a
//! patch and check it ([`plan`]), and find the largest size that fits by
//! bisection on plan validity ([`limit`], decision I-8).

mod chain;
mod classify;
mod clip;
mod derive;
mod edit;
mod error;
mod limit;
mod pick;
mod plan;
mod plane_end;
mod profile;
mod query;
mod record;
mod restore;
mod section;
mod station;
mod swept;
mod vertex;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use edit::{
    BlendFeature, NeighborPushError, blend_feature_scans_for_test, blend_put_back_forms_for_test,
    blend_verifications_for_test, locate_work_for_test, same_geometry_for_test,
};
pub use error::{BlendError, LimitFeature};
pub use limit::{limit_attempts_for_test, limit_probes_for_test, limit_searches_for_test};
pub use swept::{BallAt, Bridge, StationRecord};

/// Runs `f` with every facet-walk round's stations checked, as its strip is
/// built, for a rail point that is not the station's own contact on its
/// foot (to `tol::POINT_MERGE`), and returns what the check found. Test
/// support only.
#[doc(hidden)]
pub fn swept_rail_check_for_test<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    swept::with_rail_check(f)
}

/// [`swept_rail_check_for_test`], also returning every closed facet-walk
/// round's balls (center, radius, the section's turn per segment), station
/// by station. Test support only.
#[doc(hidden)]
pub fn swept_balls_for_test<T>(f: impl FnOnce() -> T) -> (T, swept::StationRecord) {
    swept::with_station_record(f)
}
pub use profile::{ProfileSample, bundled};
pub use query::{PickCandidate, adjacency_builds_for_test, chain_query_work_for_test};
pub use record::{BlendRecord, LoopEdit, StoredFace, StoredMark, StoredPick, StoredSpec};

use crate::ids::{EdgeId, FaceId};
use crate::tol;
use crate::topo::{BlendId, Object};

thread_local! {
    /// Whether the blend is a preview (a Fillet tool following the pointer).
    static PREVIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The id the next blend takes instead of a fresh one: a blend put back
    /// after a restoration keeps the id it had.
    static FORCED_ID: std::cell::Cell<Option<BlendId>> = const { std::cell::Cell::new(None) };
    /// Ids a fresh blend must stay clear of: those of blends taken off
    /// that will be put back under their own ids once the edit is made.
    static RESERVED_IDS: std::cell::RefCell<Vec<BlendId>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Whether a preview records its blends anyway: an edit that puts later
    /// blends back may restore the blend it just made, which replays its
    /// record (without one, a stopped blend cannot be restored).
    static RECORD_IN_PREVIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether an attempt takes the facet planners alone, without the swept
    /// retry (test support: the catalog's own refusal).
    static CATALOG_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether a blend with a pick is put back as today, from its recorded
    /// edges alone (a Push/Pull builds so), rather than by the forms of
    /// [`Object::put_back_by_pick`].
    static PICK_FORMS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with every put-back built from its recorded edges, as before
/// picks were stored: the Push/Pull paths (D9 of the picked-edges design).
pub(crate) fn without_pick_forms<T>(f: impl FnOnce() -> T) -> T {
    let before = PICK_FORMS_OFF.with(|c| c.replace(true));
    let out = f();
    PICK_FORMS_OFF.with(|c| c.set(before));
    out
}

/// Runs `f` with put-backs built by their picks again (a verification
/// inside a Push/Pull decides "intact" as everywhere else).
pub(crate) fn with_pick_forms<T>(f: impl FnOnce() -> T) -> T {
    let before = PICK_FORMS_OFF.with(|c| c.replace(false));
    let out = f();
    PICK_FORMS_OFF.with(|c| c.set(before));
    out
}

/// Whether a put-back tries the forms of its pick.
pub(crate) fn pick_forms_on() -> bool {
    !PICK_FORMS_OFF.with(std::cell::Cell::get)
}

/// Runs `f` with blends recorded even in a preview (see `RECORD_IN_PREVIEW`).
pub(crate) fn with_records<T>(f: impl FnOnce() -> T) -> T {
    let before = RECORD_IN_PREVIEW.with(|c| c.replace(true));
    let out = f();
    RECORD_IN_PREVIEW.with(|c| c.set(before));
    out
}

/// Keeps `ids` reserved for as long as it lives (nested reservations
/// stack): a fresh blend id is one past them as well as past the ids on
/// the object.
pub(crate) struct ReservedBlendIds {
    count: usize,
}

impl ReservedBlendIds {
    pub(crate) fn new(ids: impl IntoIterator<Item = BlendId>) -> Self {
        let mut count = 0;
        RESERVED_IDS.with(|r| {
            for id in ids {
                r.borrow_mut().push(id);
                count += 1;
            }
        });
        ReservedBlendIds { count }
    }
}

impl Drop for ReservedBlendIds {
    fn drop(&mut self) {
        RESERVED_IDS.with(|r| {
            let mut v = r.borrow_mut();
            let keep = v.len().saturating_sub(self.count);
            v.truncate(keep);
        });
    }
}

/// Whether a preview is being built (see [`as_preview`]).
/// Whether attempts take the facet planners alone (test support).
pub(crate) fn is_catalog_only() -> bool {
    CATALOG_ONLY.with(std::cell::Cell::get)
}

pub(crate) fn is_preview() -> bool {
    PREVIEW.with(|p| p.get())
}

/// The id forced on the next blend, if any.
pub(crate) fn forced_blend_id() -> Option<BlendId> {
    FORCED_ID.with(|c| c.get())
}

/// Runs `f` with `id` as the id the next blend takes (`None`: a fresh one),
/// and restores whatever was forced before.
pub(crate) fn with_forced_blend_id<T>(id: Option<BlendId>, f: impl FnOnce() -> T) -> T {
    let before = FORCED_ID.with(|c| c.replace(id));
    let out = f();
    FORCED_ID.with(|c| c.set(before));
    out
}

/// The blends of `before` listed as extended by a command that left
/// `after` (D7 of the picked-edges design): a blend whose record before
/// has a pick with `exact` segments, still on `after` (`now`), in neither
/// `removed` nor `converted`, whose record after holds an edge lying along
/// none of the edges its record before held.
pub(crate) fn extended_blends(
    before: &Object,
    after: &Object,
    now: &std::collections::BTreeSet<BlendId>,
    removed: &[BlendId],
    converted: &[BlendId],
) -> Vec<BlendId> {
    before
        .blend_records()
        .iter()
        .filter(|(id, rec)| {
            rec.spec.pick.as_ref().is_some_and(|p| !p.exact.is_empty())
                && now.contains(id)
                && !removed.contains(id)
                && !converted.contains(id)
        })
        .filter(|(id, rec)| {
            after.blend_records().get(id).is_some_and(|later| {
                later.spec.edges.iter().any(|&(p, q)| {
                    !rec.spec
                        .edges
                        .iter()
                        .any(|&seg| edit::segment_holds(seg, p, q))
                })
            })
        })
        .map(|(&id, _)| id)
        .collect()
}

impl Object {
    /// The id a blend being built takes: the forced one (a blend put back
    /// after a restoration, or the second pass of a two-pass corner), else
    /// one past the largest id present on the object's faces, in its
    /// records, or reserved for a blend about to be put back.
    pub(crate) fn new_blend_id(&self) -> BlendId {
        if let Some(id) = forced_blend_id() {
            return id;
        }
        let past = |m: Option<u32>| m.map_or(1, |m| m.saturating_add(1));
        let faces = self.next_blend_id().0;
        let records = past(self.blend_records().keys().map(|id| id.0).max());
        let reserved = RESERVED_IDS.with(|r| past(r.borrow().iter().map(|id| id.0).max()));
        BlendId(faces.max(records).max(reserved))
    }
}

/// Runs `f` as a preview: an imported mesh's refusal does not search for
/// the size that rolls, and a swept chain's surface solve takes one round,
/// so a size that does not fit answers about as fast as one that does (a
/// commit searches; a preview is asked again on every pointer move).
pub(crate) fn as_preview<T>(f: impl FnOnce() -> T) -> T {
    as_preview_with_rounds(1, f)
}

/// [`as_preview`] for a typed size (D-119): the swept blend takes the
/// commit's rounds, so a typed size previews exactly as it commits; only
/// the size searches stay a commit's.
pub(crate) fn as_typed_preview<T>(f: impl FnOnce() -> T) -> T {
    as_preview_with_rounds(swept::AVOID_ROUNDS, f)
}

/// Runs `f` as a commit runs it, even inside a preview: blends recorded
/// and the swept solve's full rounds. A preview that must show a commit's
/// own judgment (which blends stay intact) makes it this way, so the two
/// cannot disagree.
pub(crate) fn as_commit<T>(f: impl FnOnce() -> T) -> T {
    let before = PREVIEW.with(|p| p.replace(false));
    let out = swept::with_avoid_rounds(swept::AVOID_ROUNDS, f);
    PREVIEW.with(|p| p.set(before));
    out
}

fn as_preview_with_rounds<T>(rounds: usize, f: impl FnOnce() -> T) -> T {
    let before = PREVIEW.with(|p| p.replace(true));
    let out = swept::with_avoid_rounds(rounds, f);
    PREVIEW.with(|p| p.set(before));
    out
}

/// How close [`Object::largest_that_rolls`], and the limit search's scan
/// under a refusal on an imported mesh, bring their limit, as a fraction of
/// the size.
const SWEPT_LIMIT_PRECISION: f64 = 0.1;

/// How close [`Object::largest_that_rolls`] brings its limit on a drawn or
/// generated wall, as a fraction of the size. The bisection stops with a
/// size `lo` that rolls and one `hi` that does not, `hi - lo <= p·hi`, so
/// `lo >= (1 - p)·hi`. Then `lo·1.01 > hi` (the named size grown by 1% is
/// past the first size that fails) needs `1 / (1 - p) < 1.01`, that is
/// `p < 0.0099`; and where the sizes that roll run up to one boundary `b`
/// (`lo <= b <= hi`), every ask names a size in `[(1 - p)·b, b]`, so any
/// two agree within 1% for `p <= 0.01`. Half a percent meets both with
/// room. Its attempts take milliseconds there, so the bisections this
/// costs over [`SWEPT_LIMIT_PRECISION`] are cheap.
const DRAWN_LIMIT_PRECISION: f64 = 0.005;

/// The refusal a round just past a found largest size answers instead of
/// naming that size: a hard one (a corner it cannot turn). A refusal for its
/// size or an obstruction is the size limit the search found, and a round
/// that builds there names it too.
fn hard_past_the_limit(past: Result<(), plan::PlanFail>) -> Option<BlendError> {
    match past {
        Err(plan::PlanFail::Hard(e)) => Some(e),
        _ => None,
    }
}

/// One blend request: the edges and the profile. Ids are kernel handles
/// valid against the object the spec is applied to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlendSpec {
    /// Kernel edges to blend, already expanded by the caller (logical edge /
    /// tangent chain). The kernel blends exactly these; order is irrelevant.
    #[serde(with = "crate::ids::serde_ffi_vec")]
    pub edges: Vec<EdgeId>,
    /// The cross-section.
    pub profile: BlendProfile,
    /// The face to take as side A (an asymmetric chamfer's `setback_a`, a
    /// custom profile's first side; stops and radius handles are measured
    /// along side A's winding). Where it borders any edge of a chain, it is
    /// side A along that whole chain. A chain it does not reach, and every
    /// chain with `None`, takes side A from its lowest-numbered edge: the
    /// face of that edge's `half_edge`, or, for an edge along a faceted
    /// cylinder, the flat face. A blend made again from its stored record
    /// does not read this to choose sides: the record and the geometry name
    /// side A of every edge.
    #[serde(default, with = "crate::ids::serde_ffi_opt")]
    pub primary: Option<FaceId>,
    /// How three-way corners are built.
    #[serde(default)]
    pub corners: CornerStyle,
    /// Stopped blends: distances from each chain end.
    #[serde(default)]
    pub stops: Option<BlendStops>,
    /// Variable radius handles.
    #[serde(default)]
    pub handles: Vec<RadiusHandle>,
    /// The edges the person picked, split by whether they were picked with
    /// following on. `None` for a blend with no pick. Ids are valid only
    /// against the object the spec is applied to, and are read once, where
    /// the spec first meets that object: the blend's record stores the pick
    /// as segments ([`StoredPick`]), and a blend put back after a neighbor
    /// is resized or removed starts again from it, following its `follow`
    /// edges on the shape it is put back on. Only edges also in `edges`
    /// count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<BlendPick>,
}

/// The edges a person picked for one blend: those picked with following on
/// and those picked exactly. Both lists may be empty.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BlendPick {
    /// Edges picked with following on.
    #[serde(default, with = "crate::ids::serde_ffi_vec")]
    pub follow: Vec<EdgeId>,
    /// Edges picked exactly.
    #[serde(default, with = "crate::ids::serde_ffi_vec")]
    pub exact: Vec<EdgeId>,
}

impl BlendSpec {
    /// The spec at primary size `size`: the profile scaled to it and the
    /// radius handles with it, as the limit search tries sizes (unchanged
    /// for a profile with no size).
    pub(crate) fn at_size(&self, size: f64) -> BlendSpec {
        let Some(s0) = self.profile.size().filter(|&s| s > 0.0) else {
            return self.clone();
        };
        let k = size / s0;
        let mut out = self.clone();
        out.profile = self.profile.scaled(k);
        for h in &mut out.handles {
            h.radius *= k;
        }
        out
    }
}

/// Side A of a blend's edges by geometry, where a stored record names it:
/// each segment runs the way side A's boundary runs along the edges lying
/// on it, which holds however those edges are numbered or stored. Empty
/// for a blend asked for afresh, whose sides follow
/// [`BlendSpec::primary`]. The flag is set where a blend asked for afresh
/// joined one put back from its record, so some of its edges no record
/// names.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sides(Vec<(crate::math::Point3, crate::math::Point3)>, bool);

impl Sides {
    /// The sides of segments `edges`, `a[i]` true where side A runs
    /// `edges[i]` from its first point to its second.
    pub(crate) fn of_segments(
        edges: &[(crate::math::Point3, crate::math::Point3)],
        a: &[bool],
    ) -> Sides {
        Sides(
            edges
                .iter()
                .zip(a)
                .map(|(&(p, q), &first)| if first { (p, q) } else { (q, p) })
                .collect(),
            false,
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The face of `edge` that takes side A, or `None` where no segment
    /// lies along the edge.
    pub(crate) fn face_a(&self, obj: &Object, edge: EdgeId) -> Option<FaceId> {
        if self.0.is_empty() {
            return None;
        }
        let (fa, fb) = obj.edge_faces(edge)?;
        // `edge_endpoints` runs along the first face's half-edge.
        let (p, q) = obj.edge_endpoints(edge)?;
        let &(a, b) = self.0.iter().find(|&&seg| edit::segment_holds(seg, p, q))?;
        Some(if (q - p).dot(b - a) >= 0.0 { fa } else { fb })
    }

    /// Both lists, `self`'s first. Where only one of the two is empty (a
    /// blend asked for afresh joining one put back), the result says that
    /// some of its edges are fresh.
    pub(crate) fn joined(&self, other: &Sides) -> Sides {
        Sides(
            self.0.iter().chain(&other.0).copied().collect(),
            self.1 || other.1 || self.0.is_empty() != other.0.is_empty(),
        )
    }

    /// Whether some edges of the blend were asked for afresh beside edges
    /// put back from a record ([`Sides::joined`]).
    pub(crate) fn has_fresh(&self) -> bool {
        self.1
    }
}

/// A [`BlendSpec`] with the sides its stored record names: what the
/// pipeline from [`Object::blend_edges`] down to classification carries, so
/// a blend made again from its record takes the sides it was made with.
/// It reads as its spec.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sided {
    pub spec: BlendSpec,
    pub sides: Sides,
    /// `None` for a blend asked for afresh. For a blend put back from its
    /// record, which owns the edges it was made on and spreads onto no
    /// other blend's: the segments of other blends that are off while it
    /// goes back, beside those of the blends a corner re-solve puts back
    /// with it.
    pub keep_off: Option<Vec<edit::Segment>>,
    /// Of `keep_off`, the segments of blends put back after this one in
    /// the same rewind: their edges are blended again, so a chain may stop
    /// against them. Against any other blend's edge, which stays sharp, a
    /// chain cannot end.
    pub put_back_later: Vec<edit::Segment>,
    /// For a blend put back from its record, the record's segments: each
    /// chain's stops are measured along the first of them that lies along
    /// one of its edges ([`chain::stops_turned`]). Empty for a blend asked
    /// for afresh, whose stops are measured from each chain's start as
    /// built.
    pub ways: Vec<edit::Segment>,
    /// The pick in segment form, in this object's frame (see
    /// [`StoredPick`]): made from the caller's spec where it first meets
    /// its object ([`Sided::fresh`]), read from the record of a blend put
    /// back, and carried into the record the build makes. Never recomputed.
    pub pick: Option<StoredPick>,
    /// Segments of this build whose edges do not propagate along their
    /// tangent run in a corner re-solve: a pick's `exact` segments, in the
    /// first form of a put-back ([`Object::put_back_by_pick`]).
    pub no_follow: Vec<edit::Segment>,
}

impl From<BlendSpec> for Sided {
    fn from(spec: BlendSpec) -> Sided {
        Sided {
            no_follow: Vec::new(),
            pick: None,
            spec,
            sides: Sides::default(),
            keep_off: None,
            put_back_later: Vec::new(),
            ways: Vec::new(),
        }
    }
}

impl std::ops::Deref for Sided {
    type Target = BlendSpec;
    fn deref(&self) -> &BlendSpec {
        &self.spec
    }
}

impl std::ops::DerefMut for Sided {
    fn deref_mut(&mut self) -> &mut BlendSpec {
        &mut self.spec
    }
}

impl Sided {
    /// A caller's `spec` as it first meets `obj`: its pick turned into
    /// segments of `obj` ([`StoredPick::of`]). The only place
    /// [`BlendSpec::pick`] is read.
    pub(crate) fn fresh(obj: &Object, spec: &BlendSpec) -> Sided {
        let mut out = Sided::from(spec.clone());
        out.pick = StoredPick::of(obj, spec);
        out
    }

    /// [`BlendSpec::at_size`], the sides kept.
    pub(crate) fn at_size(&self, size: f64) -> Sided {
        Sided {
            no_follow: self.no_follow.clone(),
            pick: self.pick.clone(),
            spec: self.spec.at_size(size),
            sides: self.sides.clone(),
            keep_off: self.keep_off.clone(),
            put_back_later: self.put_back_later.clone(),
            ways: self.ways.clone(),
        }
    }

    /// `spec` with these sides.
    pub(crate) fn with_spec(&self, spec: BlendSpec) -> Sided {
        Sided {
            no_follow: Vec::new(),
            pick: self.pick.clone(),
            spec,
            sides: self.sides.clone(),
            keep_off: self.keep_off.clone(),
            put_back_later: self.put_back_later.clone(),
            ways: self.ways.clone(),
        }
    }
}

/// A blend cross-section. Sizes are meters; `segments` is the facet count
/// across a round's arc (2..=96).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BlendProfile {
    /// A rolling-ball fillet of `radius`.
    Round {
        /// Ball radius.
        radius: f64,
        /// Facets across the arc.
        segments: u32,
    },
    /// A flat chamfer with a setback on each face.
    Chamfer {
        /// Setback on side A (the primary face).
        setback_a: f64,
        /// Setback on side B.
        setback_b: f64,
    },
    /// A concave quarter-round cut into a convex edge.
    Cove {
        /// Cove radius.
        radius: f64,
        /// Facets across the arc.
        segments: u32,
    },
    /// A full half-round consuming the face between two parallel edges.
    Bullnose {
        /// Facets across the half circle.
        segments: u32,
    },
    /// A router profile registered against the two faces.
    Custom {
        /// The normalized shape.
        shape: ProfileShape,
        /// Width on the bearing face (meters).
        width: f64,
        /// Facets per quarter turn of arc.
        arc_segments: u32,
    },
}

impl BlendProfile {
    /// The profile's primary length, which the size limit scales: the
    /// radius of a round or cove, `setback_a` of a chamfer, the width of a
    /// custom profile. A bullnose has no size (`None`).
    pub fn size(&self) -> Option<f64> {
        match self {
            BlendProfile::Round { radius, .. } | BlendProfile::Cove { radius, .. } => Some(*radius),
            BlendProfile::Chamfer { setback_a, .. } => Some(*setback_a),
            BlendProfile::Custom { width, .. } => Some(*width),
            BlendProfile::Bullnose { .. } => None,
        }
    }

    /// The profile with its size scaled by `k` (a chamfer scales both
    /// setbacks by one factor).
    pub fn scaled(&self, k: f64) -> BlendProfile {
        match self.clone() {
            BlendProfile::Round { radius, segments } => BlendProfile::Round {
                radius: radius * k,
                segments,
            },
            BlendProfile::Cove { radius, segments } => BlendProfile::Cove {
                radius: radius * k,
                segments,
            },
            BlendProfile::Chamfer {
                setback_a,
                setback_b,
            } => BlendProfile::Chamfer {
                setback_a: setback_a * k,
                setback_b: setback_b * k,
            },
            BlendProfile::Custom {
                shape,
                width,
                arc_segments,
            } => BlendProfile::Custom {
                shape,
                width: width * k,
                arc_segments,
            },
            b @ BlendProfile::Bullnose { .. } => b,
        }
    }
}

/// How a three-way corner is built (true-curves.md §4.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerStyle {
    /// Rolled fillet corners, mitered chamfer apexes.
    #[default]
    Default,
    /// Three fillets meet in miter curves.
    Mitered,
    /// Three chamfers meet in one more flat triangle.
    Flat,
}

/// Whether an edge is convex (material inside the dihedral) or concave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Convexity {
    /// The dihedral through the material is under π: a blend removes
    /// material.
    Convex,
    /// The dihedral through the material is over π: a blend adds material.
    Concave,
}

/// A stopped blend's distances from each end of its chain (meters, ≥ 0).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BlendStops {
    /// Distance from the chain's start.
    pub start: f64,
    /// Distance from the chain's end.
    pub end: f64,
}

/// A variable-radius handle: a radius at an arc length along the chain.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RadiusHandle {
    /// Arc length from the chain start (meters).
    pub at: f64,
    /// Radius there (meters).
    pub radius: f64,
}

/// A router-style edge profile in NORMALIZED coordinates: corner at (0,0);
/// face A (the bearing face) is the line v = 0 with material at v ≥ 0; face
/// B is the line u = 0 with material at u ≥ 0. The chain starts at (1, 0) on
/// face A and ends at (0, b) on face B. The region between the corner and
/// the chain is cut away (convex edge) or filled (concave edge). Width = 1
/// unit = the setback on face A.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileShape {
    /// End point on face B is (0, b); b > 0.
    pub b: f64,
    /// The segments from (1, 0) to (0, b).
    pub segs: Vec<ProfileSeg>,
}

/// One segment of a [`ProfileShape`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProfileSeg {
    /// A straight segment from the previous point to `to`.
    Line {
        /// End point.
        to: [f64; 2],
    },
    /// A circular arc from the previous point to `to` about `center`;
    /// `ccw` = counter-clockwise in (u, v).
    Arc {
        /// End point.
        to: [f64; 2],
        /// Arc center.
        center: [f64; 2],
        /// Counter-clockwise in (u, v).
        ccw: bool,
    },
}

/// What a blend produced.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendReport {
    /// One id per pass (two-pass corners give two).
    pub blends: Vec<BlendId>,
    /// The new blend faces, in the result object.
    pub new_faces: Vec<FaceId>,
    /// The sizes actually applied.
    pub profile: BlendProfile,
    /// Picked edges that survived as different `EdgeId`s (two-pass corners,
    /// re-solve).
    pub edge_map: BTreeMap<EdgeId, EdgeId>,
    /// Blends that were intact before the command and are gone after it:
    /// their sharp edges are back. Never the blend the command was given.
    pub removed: Vec<BlendId>,
    /// Blends that were intact before the command and are plain geometry
    /// after it: faces kept, tags and record gone. Includes the blend the
    /// command resized when it was left plain by its own resize.
    pub converted: Vec<BlendId>,
    /// Blends picked exactly (in part) that the command grew onto an edge
    /// lying along none of the edges they had before: their pick could not
    /// be kept to beside a neighbor. Filled for Fillet, Resize and Remove,
    /// never by a Push/Pull; never the blend the command made, nor one
    /// merged under a fresh id.
    pub extended: Vec<BlendId>,
}

/// What a blend command did to the blends it did not make: the lists
/// every report and preview of Fillet, Resize, Remove and Push/Pull
/// carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlendEffects {
    /// As [`BlendReport::removed`].
    pub removed: Vec<BlendId>,
    /// As [`BlendReport::converted`].
    pub converted: Vec<BlendId>,
    /// As [`BlendReport::extended`].
    pub extended: Vec<BlendId>,
}

/// The largest size that fits and what limits it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendLimit {
    /// The largest size (the profile's primary length) that blends.
    pub max: f64,
    /// The feature that stops it growing (`Unknown` when the requested size
    /// already fits).
    pub limited_by: LimitFeature,
}

impl Object {
    /// Blends `spec.edges` with `spec.profile` on a clone of `self` and
    /// returns the validated result and its report; `self` is unchanged.
    ///
    /// Plans the blend (classification, chains, sections, vertex
    /// constructions, checks), applies it with the shared patch primitive,
    /// then refuses `Obstructed` if any new or modified face passes through
    /// other geometry of the object.
    ///
    /// # Errors
    /// [`BlendError`]: `UnknownEdge`, `EmptySpec`, `BlendNeedsSolid`,
    /// `EdgeIsSmooth`, `UnsupportedEdge`, `UnsupportedVertex`,
    /// `BlendFacesFlush` (the edge's faces meet tangentially at a vertex),
    /// `SegmentsOutOfRange`, `RadiusTooLarge { max, limited_by }` (with the
    /// tight maximum from [`Object::max_blend_size`]), `Obstructed`, and
    /// `BlendDegenerate` (a kernel bug channel).
    ///
    /// Where the spec's edges end at an existing blend, that blend is
    /// restored and re-applied with the new one, larger sizes first (corner
    /// re-solve, WP08 §4), so the result does not depend on the order the
    /// blends were made in.
    pub fn blend_edges(&self, spec: &BlendSpec) -> Result<(Object, BlendReport), BlendError> {
        self.blend_edges_sided(&Sided::fresh(self, spec))
    }

    /// [`Object::blend_edges`] with a stored record's sides.
    pub(crate) fn blend_edges_sided(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport), BlendError> {
        self.blend_preview_resolved(spec)
            .map(|(after, report, _)| (after, report))
    }

    /// What [`Object::blend_edges`] produces, with the faces of `self` the
    /// result replaces (for previews): the corner re-solve where the spec's
    /// edges run into existing blends, else (or where the re-solve fails)
    /// the plain blend. Where both fail and the plain planner refuses the
    /// corner outright (`UnsupportedVertex`; any other hard refusal stands)
    /// while the re-solve only ran out of room, and a smaller size builds,
    /// the refusal
    /// is the re-solve's, with the limit [`Object::max_blend_size`] finds
    /// (the same re-solve), so a preview clamps there.
    pub(crate) fn blend_preview_resolved(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport, Vec<FaceId>), BlendError> {
        let resolved = match edit::CornerResolve::prepare(self, spec) {
            None => None,
            Some(corners) => match corners.run(spec, |o, s| o.blend_pass(s)) {
                Ok((after, report)) => {
                    let replaced = self
                        .faces()
                        .keys()
                        .filter(|f| !after.faces().contains_key(*f))
                        .collect();
                    return Ok((after, report, replaced));
                }
                // A put-back the re-solve finds would run on past its
                // chain's end is not built another way either.
                Err(f) if edit::runs_past_its_end(&f) => return Err(BlendError::DependentBlend),
                Err(f) => Some(f),
            },
        };
        match self.blend_attempt(spec) {
            Ok(built) => Ok(self.recorded(built, spec)),
            Err(plain) => Err(self.named_flush(
                spec,
                match (resolved, plain.0) {
                    (
                        Some(f @ (plan::PlanFail::Size(_) | plan::PlanFail::Obstructed(_))),
                        plan::PlanFail::Hard(BlendError::UnsupportedVertex { .. }),
                    ) => self.refusal(spec, f, true).unwrap_or_else(|e| e),
                    _ => self.refuse(spec, plain, true),
                },
            )),
        }
    }

    /// Whether `edge`'s two faces run flush at `at`: both carry a claimed
    /// surface whose normal there is defined, and those normals, each turned
    /// to its face's outward side, agree within [`tol::BLEND_FLUSH_SIN`] and
    /// point the same way.
    pub(crate) fn edge_faces_flush_at(&self, edge: EdgeId, at: crate::math::Point3) -> bool {
        let claimed = |f: FaceId| {
            self.faces()
                .get(f)
                .and_then(|face| face.surface)
                .and_then(|s| s.normal_at(at))
                .is_some()
        };
        let Some((a, b)) = self.edge_faces(edge) else {
            return false;
        };
        if !(claimed(a) && claimed(b)) {
            return false;
        }
        match (self.oriented_normal(a, at), self.oriented_normal(b, at)) {
            (Some(na), Some(nb)) => {
                na.dot(nb) > 0.0 && na.cross(nb).length() <= tol::BLEND_FLUSH_SIN
            }
            _ => false,
        }
    }

    /// `e`, or [`BlendError::BlendFacesFlush`] where `e` refuses a vertex
    /// at which the spec's edges have their two faces tangent (D-234): two
    /// pipes of one radius in a tee meet flush past the branch's sides, so
    /// no ball fits there at any size, and "can't blend this corner" would
    /// send the user hunting for a corner.
    ///
    /// Flush means, for every edge of the spec that ends at the vertex (the
    /// planner's refusal does not name the edge, so one flush edge beside a
    /// refused corner is not enough; D-250): both faces carry a claimed
    /// surface whose normal there is defined, and those normals, each
    /// turned to its face's outward side, agree within
    /// [`tol::BLEND_FLUSH_SIN`] and point the same way. A razor wedge's
    /// walls (normals opposite) and a scan's shallow crease between
    /// unclaimed facets (a Hard crease, not two surfaces running flush)
    /// keep the corner's refusal.
    fn named_flush(&self, spec: &BlendSpec, e: BlendError) -> BlendError {
        let BlendError::UnsupportedVertex { at } = e else {
            return e;
        };
        let tangent = |edge: EdgeId| self.edge_faces_flush_at(edge, at);
        let mut ending_here = spec
            .edges
            .iter()
            .filter(|&&edge| {
                self.edge_endpoints(edge).is_some_and(|(p, q)| {
                    p.approx_eq(at, tol::POINT_MERGE) || q.approx_eq(at, tol::POINT_MERGE)
                })
            })
            .peekable();
        if ending_here.peek().is_some() && ending_here.all(|&edge| tangent(edge)) {
            BlendError::BlendFacesFlush { at }
        } else {
            e
        }
    }

    /// [`Object::blend_edges`] without the corner re-solve.
    pub(crate) fn blend_edges_plain(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport), BlendError> {
        self.blend_preview_parts(spec)
            .map(|(after, report, _)| (after, report))
    }

    /// [`Object::blend_edges_plain`] plus the faces of `self` the result
    /// replaces, for previews.
    pub(crate) fn blend_preview_parts(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport, Vec<FaceId>), BlendError> {
        match self.blend_attempt(spec) {
            Ok(built) => Ok(self.recorded(built, spec)),
            Err(fail) => Err(self.refuse(spec, fail, false)),
        }
    }

    /// One pass of a corner re-solve: [`Object::blend_edges_plain`] with the
    /// failure as it came (the re-solve gives up on any failure, so the
    /// refusal's limit search would be thrown away).
    pub(crate) fn blend_pass(&self, spec: &Sided) -> Result<(Object, BlendReport), plan::PlanFail> {
        self.blend_attempt(spec)
            .map(|built| self.recorded(built, spec))
            .map(|(after, report, _)| (after, report))
            .map_err(|(f, _)| f)
    }

    /// A commit records what each blend replaced (a preview is thrown away
    /// and the commit builds its own).
    fn recorded(
        &self,
        ((after, report, replaced), swept): Built,
        spec: &Sided,
    ) -> (Object, BlendReport, Vec<FaceId>) {
        if is_preview() && !RECORD_IN_PREVIEW.with(std::cell::Cell::get) {
            return (after, report, replaced);
        }
        let mut after = after;
        // The record reads the spec's sides as the pass that built it did:
        // the swept retry takes side A its own way.
        let mut record = || {
            for &id in &report.blends {
                self.record_blend(&mut after, id, spec);
            }
        };
        if swept {
            classify::with_forced_swept(record);
        } else {
            record();
        }
        (after, report, replaced)
    }

    /// The typed refusal for a failed [`Object::blend_attempt`]; a size
    /// names the limit with the corner re-solve when `corners` (the
    /// refusal of [`Object::blend_edges`]), else the plain blend's.
    fn refuse(
        &self,
        spec: &Sided,
        (f, tried): (plan::PlanFail, Tried),
        corners: bool,
    ) -> BlendError {
        let refusal = match tried {
            Tried::Plain => self.refusal(spec, f, corners),
            Tried::Swept => self.swept_refusal(spec, f, corners),
            Tried::SweptTooLarge(catalog) => self.swept_size_refusal(spec, f, catalog, corners),
        };
        refusal.unwrap_or_else(|e| e)
    }

    /// The plain blend before the record is taken, failing with why and
    /// whether the swept blend was tried too (its refusal then names the
    /// size that rolls).
    pub(crate) fn blend_attempt(&self, spec: &Sided) -> Result<Built, (plan::PlanFail, Tried)> {
        let catalog_only = CATALOG_ONLY.with(std::cell::Cell::get);
        let swept =
            || classify::with_forced_swept(|| self.blend_once(spec)).map(|parts| (parts, true));
        match self.blend_once(spec) {
            Ok(r) => Ok((r, false)),
            Err(f) if catalog_only => Err((f, Tried::Plain)),
            // Faceted chains the catalogue planners cannot turn (imported or
            // unstamped facets) retry as one swept blend; when that fails
            // too, the catalogue's refusal stands (D-41), unless the swept
            // blend found a round too large for a side: that is the answer,
            // and names the side. (Any other profile keeps the catalogue's
            // refusal, as it always has.)
            Err(
                f @ plan::PlanFail::Hard(
                    BlendError::UnsupportedVertex { .. } | BlendError::UnsupportedEdge,
                ),
            ) => swept().map_err(|g| match g {
                plan::PlanFail::Size(_) if matches!(spec.profile, BlendProfile::Round { .. }) => {
                    (g, Tried::SweptTooLarge(f))
                }
                _ => (f, Tried::Swept),
            }),
            // So do rounds the facets are too small for where the facets are
            // no edges anyone drew (D-119): an imported mesh, or a chain met
            // by smooth seams (a generated wall such as a Loft's), and a
            // ball rolls across them.
            Err(f @ plan::PlanFail::Size(_))
                if self.facets_roll(spec) && matches!(spec.profile, BlendProfile::Round { .. }) =>
            {
                swept().map_err(|_| (f, Tried::Swept))
            }
            Err(f) => Err((f, Tried::Plain)),
        }
    }

    /// The refusal where the catalogue refused a chain outright
    /// (`catalog`) and the swept blend found the round `f` too large for a
    /// side: the largest size that builds as [`Object::blend_attempt`] makes
    /// it, by the swept limit search, limited by what `f` names where the
    /// search names nothing. On an imported mesh that size is one that
    /// fits, not shown to be the largest ([`LimitFeature::KnownFit`]). As
    /// [`Object::swept_refusal`] answers instead (the catalogue's refusal,
    /// as before the swept blend could name a size): a preview on an
    /// imported mesh (the search takes minutes on a scan, and a preview asks
    /// on every pointer move), and a search where no size builds (as the
    /// corner re-solve answers in [`Object::blend_edges`]).
    fn swept_size_refusal(
        &self,
        spec: &Sided,
        f: plan::PlanFail,
        catalog: plan::PlanFail,
        corners: bool,
    ) -> Result<BlendError, BlendError> {
        let import = self.planarity_tol > crate::tol::PLANE_DIST;
        let (plan::PlanFail::Size(feature), false) =
            (f, PREVIEW.with(std::cell::Cell::get) && import)
        else {
            return self.swept_refusal(spec, catalog, corners);
        };
        let Ok(limit) = self.max_size_by(spec, None, true, |probe| {
            self.blend_attempt(probe).map(|_| ()).map_err(|(f, _)| f)
        }) else {
            return self.swept_refusal(spec, catalog, corners);
        };
        // A largest size is a size limit only where the round just past it
        // is refused as too large, or runs into other geometry (the search
        // counts an obstruction as a size limit too); refused there for a
        // hard reason (a corner it cannot turn), that refusal is the answer,
        // and no size is named.
        if !import
            && let Some(e) = hard_past_the_limit(
                self.blend_attempt(&spec.at_size(limit.max * (1.0 + DRAWN_LIMIT_PRECISION)))
                    .map(|_| ())
                    .map_err(|(f, _)| f),
            )
        {
            return Ok(e);
        }
        Ok(BlendError::RadiusTooLarge {
            max: limit.max,
            limited_by: if import {
                LimitFeature::KnownFit
            } else if limit.limited_by == LimitFeature::Unknown {
                feature
            } else {
                limit.limited_by
            },
        })
    }

    /// Whether `spec`'s facets are no edges anyone drew, so a round the
    /// facet planners limit by their size rolls across them as a swept
    /// blend (D-74, D-119): an imported mesh, or a chain that a smooth
    /// (soft) seam between unclaimed, unblended faces meets at one of its
    /// vertices (a generated wall such as a Loft's, one smooth surface by
    /// D-47). A drawn solid has no such seam at its rims, and a fillet's
    /// strip or an extruded circle's wall claims its surface, so their
    /// exact planners' limits stand.
    fn facets_roll(&self, spec: &Sided) -> bool {
        if self.planarity_tol > crate::tol::PLANE_DIST {
            return true;
        }
        let plain = |f: FaceId| {
            self.faces()
                .get(f)
                .is_some_and(|x| x.surface.is_none() && x.blend.is_none())
        };
        let generated_seam = |x: EdgeId| {
            self.edges().get(x).is_some_and(|edge| edge.soft)
                && self
                    .edge_faces(x)
                    .is_some_and(|(a, b)| plain(a) && plain(b))
        };
        let ve = self.vertex_edges();
        spec.edges.iter().any(|&e| {
            self.edge_vertex_ids(e).is_some_and(|(a, b)| {
                [a, b]
                    .iter()
                    .any(|v| ve.get(v).into_iter().flatten().any(|&x| generated_seam(x)))
            })
        })
    }

    /// [`Object::blend_edges`] with the facet planners alone (no swept
    /// retry, no search for a size that rolls), optionally as a preview.
    /// Test support only.
    #[doc(hidden)]
    pub fn blend_edges_catalog_only_for_test(
        &self,
        spec: &BlendSpec,
        preview: bool,
    ) -> Result<(Object, BlendReport), BlendError> {
        let before = CATALOG_ONLY.with(|c| c.replace(true));
        let out = if preview {
            as_preview(|| self.blend_edges(spec))
        } else {
            self.blend_edges(spec)
        };
        CATALOG_ONLY.with(|c| c.set(before));
        out
    }

    /// [`Object::blend_edges`] as a preview makes it (one round of the
    /// swept blend's station removal, no swept limit search). Test support
    /// only.
    #[doc(hidden)]
    pub fn blend_edges_as_preview_for_test(
        &self,
        spec: &BlendSpec,
    ) -> Result<(Object, BlendReport), BlendError> {
        as_preview(|| self.blend_edges(spec))
    }

    /// One swept attempt, for a spec's diagnosis. Test support only.
    #[doc(hidden)]
    pub fn blend_swept_once_for_test(&self, spec: &BlendSpec) -> bool {
        let spec = Sided::from(spec.clone());
        classify::with_forced_swept(|| self.blend_once(&spec)).is_ok()
    }

    /// The deepest any point of `after`'s strip facets (their corners, edge
    /// midpoints and centroids) lies inside `self` (the solid before the
    /// blend), measured against each face of `self` whose polygon the point
    /// projects into and whose plane it lies behind by no more than
    /// `reach`; with where. Zero or less where nothing lies inside. A
    /// measure for a concave chain's round, whose strip adds material and
    /// lies outside the solid it was cut from; a convex round's strip lies
    /// inside that solid by design, so this reads it as deep as its radius.
    /// Test support only.
    #[doc(hidden)]
    pub fn blend_strip_penetration_for_test(
        &self,
        after: &Object,
        reach: f64,
    ) -> (f64, crate::math::Point3) {
        use crate::math::{Point3, Vec3};
        let mut worst = (f64::NEG_INFINITY, Point3::new(0.0, 0.0, 0.0));
        for (_, face) in after.faces() {
            if !face
                .blend
                .is_some_and(|t| t.role == crate::topo::BlendRole::Strip)
            {
                continue;
            }
            let ring: Vec<Point3> = after.loop_positions(face.outer_loop).collect();
            let k = ring.len();
            if k < 3 {
                continue;
            }
            let mut samples = ring.clone();
            for i in 0..k {
                samples.push(ring[i] + (ring[(i + 1) % k] - ring[i]) * 0.5);
            }
            let g = ring
                .iter()
                .fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + p.to_vec())
                / k as f64;
            samples.push(Point3::new(g.x, g.y, g.z));
            for x in samples {
                for (f, of) in self.faces() {
                    let sd = of.plane.signed_distance(x);
                    if sd < 0.0
                        && -sd <= reach
                        && swept::in_face_for_test(self, f, x - of.plane.normal() * sd)
                        && -sd > worst.0
                    {
                        worst = (-sd, x);
                    }
                }
            }
        }
        worst
    }

    /// Why one swept attempt refuses, `None` where it builds. Test support
    /// only.
    #[doc(hidden)]
    pub fn blend_swept_refusal_for_test(&self, spec: &BlendSpec) -> Option<BlendError> {
        let spec = Sided::from(spec.clone());
        match classify::with_forced_swept(|| self.blend_once(&spec)) {
            Ok(_) => None,
            Err(plan::PlanFail::Hard(e)) => Some(e),
            Err(plan::PlanFail::Size(limited_by)) => Some(BlendError::RadiusTooLarge {
                max: 0.0,
                limited_by,
            }),
            Err(plan::PlanFail::Obstructed(at)) => Some(BlendError::Obstructed { at }),
        }
    }

    /// The result of one swept attempt, `None` where it refuses. Test
    /// support only.
    #[doc(hidden)]
    pub fn blend_swept_result_for_test(&self, spec: &BlendSpec) -> Option<Object> {
        let spec = Sided::from(spec.clone());
        classify::with_forced_swept(|| self.blend_once(&spec))
            .ok()
            .map(|(o, _, _)| o)
    }

    /// The refusal for a round on an imported mesh or a generated wall that
    /// neither the catalog nor the swept blend makes: where a smaller ball
    /// rolls, the size is too large and the largest that rolls is the limit
    /// ([`Object::largest_that_rolls`], to within [`DRAWN_LIMIT_PRECISION`]),
    /// limited by the shape of the model, or on an imported mesh (to within
    /// [`SWEPT_LIMIT_PRECISION`]) a size that fits
    /// ([`LimitFeature::KnownFit`]); otherwise [`Object::refusal`]'s. A
    /// user reads a refusal with no size as the tool failing for no reason.
    fn swept_refusal(
        &self,
        spec: &Sided,
        f: plan::PlanFail,
        corners: bool,
    ) -> Result<BlendError, BlendError> {
        // An import's preview skips the search (minutes on a scan); a
        // generated wall's is bounded, so its preview names what the commit
        // names.
        let (true, false, BlendProfile::Round { .. }) = (
            self.facets_roll(spec),
            PREVIEW.with(std::cell::Cell::get) && self.planarity_tol > crate::tol::PLANE_DIST,
            &spec.profile,
        ) else {
            return self.refusal(spec, f, corners);
        };
        // A size refusal: its limit is widened to the largest size that
        // rolls (`Object::with_rolling`).
        if matches!(f, plan::PlanFail::Size(_)) {
            return self.refusal(spec, f, corners);
        }
        // A corner or edge the planners refuse outright: the largest size
        // that rolls where one does, or the planners' own limit where it is
        // larger, else the refusal.
        let base = self.refusal(spec, f, corners)?;
        Ok(match (base, self.largest_that_rolls(spec, true)) {
            (e @ BlendError::RadiusTooLarge { max, .. }, Some(m)) if max >= m => e,
            (_, Some(m)) => BlendError::RadiusTooLarge {
                max: m,
                limited_by: if self.planarity_tol > crate::tol::PLANE_DIST {
                    LimitFeature::KnownFit
                } else {
                    LimitFeature::Unknown
                },
            },
            (e, None) => e,
        })
    }

    /// The typed refusal for a failed attempt at `spec`: a size failure
    /// carries the tight maximum ([`Object::max_blend_size`] when
    /// `corners`, else the plain blend's).
    fn refusal(
        &self,
        spec: &Sided,
        f: plan::PlanFail,
        corners: bool,
    ) -> Result<BlendError, BlendError> {
        Ok(match f {
            // The facet planners refuse a corner outright at some sizes that
            // build smaller (a corner whose run-out reaches the next vertex):
            // where a smaller size builds, it is a size refusal naming that
            // limit, so a preview clamps (D-119). Where none does, the
            // corner's refusal stands. Native solids only: an import's
            // limit is its own search (D-74).
            plan::PlanFail::Hard(e @ BlendError::UnsupportedVertex { .. })
                if spec.profile.size().is_some()
                    && self.planarity_tol <= crate::tol::PLANE_DIST =>
            {
                match self.hard_corner_limit(spec) {
                    Some(limit) => match spec.profile {
                        BlendProfile::Custom { width, .. } => BlendError::ProfileTooWide {
                            needed: width,
                            available: limit.max,
                        },
                        _ => BlendError::RadiusTooLarge {
                            max: limit.max,
                            limited_by: limit.limited_by,
                        },
                    },
                    None => e,
                }
            }
            plan::PlanFail::Hard(e) => e,
            plan::PlanFail::Size(feature) => {
                let facets = if corners {
                    self.max_blend_size_facets(spec)
                } else {
                    self.max_blend_size_plain(spec)
                };
                let (limit, rolled) = self.with_rolling(spec, facets, true);
                let limit = limit?;
                if rolled {
                    return Ok(BlendError::RadiusTooLarge {
                        max: limit.max,
                        limited_by: limit.limited_by,
                    });
                }
                if let BlendProfile::Custom { width, .. } = spec.profile {
                    return Ok(BlendError::ProfileTooWide {
                        needed: width,
                        available: limit.max,
                    });
                }
                BlendError::RadiusTooLarge {
                    max: limit.max,
                    limited_by: if limit.limited_by == LimitFeature::Unknown {
                        feature
                    } else {
                        limit.limited_by
                    },
                }
            }
            plan::PlanFail::Obstructed(at) => BlendError::Obstructed { at },
        })
    }

    /// [`Object::blend_edges`] with a swept chain's solve against the side
    /// surfaces turned off: the facet walk alone. Test support only.
    #[doc(hidden)]
    pub fn blend_edges_walk_only_for_test(
        &self,
        spec: &BlendSpec,
    ) -> Result<(Object, BlendReport), BlendError> {
        swept::without_surface_fallback(|| self.blend_edges(spec))
    }

    /// One attempt at `spec` (plan, apply, guard) with every swept chain run as
    /// attempt `attempt` of the geometric starts and directions it offers
    /// (an open chain: 0 from its end first in x, then y, then z order, 1
    /// from the other end), no other attempt tried after it and no limit
    /// searched. A size refusal reads as `RadiusTooLarge` with `max` 0 and
    /// the feature that limits it. Test support only.
    #[doc(hidden)]
    pub fn blend_swept_attempt_for_test(
        &self,
        spec: &BlendSpec,
        attempt: usize,
    ) -> Result<(), BlendError> {
        let spec = Sided::from(spec.clone());
        let (out, _) = chain::with_swept_attempt(attempt, || self.blend_single_way(&spec));
        match out {
            Ok(_) => Ok(()),
            Err(plan::PlanFail::Hard(e)) => Err(e),
            Err(plan::PlanFail::Size(limited_by)) => Err(BlendError::RadiusTooLarge {
                max: 0.0,
                limited_by,
            }),
            Err(plan::PlanFail::Obstructed(at)) => Err(BlendError::Obstructed { at }),
        }
    }

    /// Whether `spec` plans (checks C1–C5 pass), without applying it. Test
    /// support only.
    #[doc(hidden)]
    pub fn blend_plans_for_test(&self, spec: &BlendSpec) -> bool {
        self.plan_blend(&Sided::from(spec.clone())).is_ok()
    }

    /// One attempt at `spec`'s exact size (see
    /// [`Object::blend_once_as_claimed`]).
    pub(crate) fn blend_once(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport, Vec<FaceId>), plan::PlanFail> {
        // A rim beside an unclaimed faceted cone (a coaxial Loft's end) is
        // tried as the coaxial rim it is first (D-118); where that does not
        // build, the facets as they are.
        if !classify::is_forced_swept()
            && let Some((work, claims)) = self.with_rim_claims(spec)
            && let Ok((mut after, report, replaced)) = work.blend_once_as_claimed(spec)
        {
            derive::drop_rim_claims(self, &mut after, &claims);
            return Ok((after, report, replaced));
        }
        self.blend_once_as_claimed(spec)
    }

    /// [`Object::blend_once`] with the claims as they are. A mixed-convexity
    /// corner where one odd edge stands square to the face the other two
    /// share is built in two passes (WP06 §7): the odd edges first, then
    /// the rest on that result, their survivors extended along the run-out
    /// arcs pass one left.
    fn blend_once_as_claimed(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport, Vec<FaceId>), plan::PlanFail> {
        let infos = classify::classify(self, spec)?;
        let Some((first, second)) = two_pass_split(self, &infos)? else {
            return self.blend_single(spec);
        };
        let mut s1 = spec.clone();
        s1.edges = first;
        let (o1, r1, replaced) = self.blend_single(&s1)?;
        let mut edge_map = BTreeMap::new();
        let mut edges: Vec<EdgeId> = Vec::new();
        for e in second {
            let s =
                survivor(self, &o1, e).ok_or(plan::PlanFail::Hard(BlendError::BlendDegenerate))?;
            if s != e {
                edge_map.insert(e, s);
            }
            for x in o1.logical_edge(s, true) {
                if !edges.contains(&x) {
                    edges.push(x);
                }
            }
        }
        let mut s2 = spec.clone();
        s2.edges = edges;
        // The second pass is the same blend: its faces take the first
        // pass's id, so the two are one feature to remove or resize.
        let (o2, _, _) = with_forced_blend_id(Some(r1.blends[0]), || o1.blend_single(&s2))?;
        let blends = vec![r1.blends[0]];
        let new_faces: Vec<FaceId> = o2
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| blends.contains(&t.id)))
            .map(|(id, _)| id)
            .collect();
        Ok((
            o2,
            BlendReport {
                extended: Vec::new(),
                blends,
                new_faces,
                profile: spec.profile.clone(),
                edge_map,
                removed: Vec::new(),
                converted: Vec::new(),
            },
            replaced,
        ))
    }

    /// One pass: plan, apply, guard. Swept chains take the starts and
    /// directions [`chain::canonical_swept`] offers in turn until one
    /// builds (D-228): every one is read off the geometry alone, so a blend
    /// and its resize on a restored object build the same, and the swept
    /// solve's dependence on where the ball starts rolling costs a refusal
    /// only where none builds. The first attempt's refusal is the one
    /// returned. The attempts are tried in step for every swept chain of
    /// the pass (attempt k for all), not in every combination: a spec with
    /// two swept chains that would build only with different attempts per
    /// chain refuses, typed, as a single chain that builds no way does
    /// (review F3; bounded at four passes, where combinations would be
    /// four to the number of chains).
    pub(crate) fn blend_single(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport, Vec<FaceId>), plan::PlanFail> {
        let (first, offered) = chain::with_swept_attempt(0, || self.blend_single_way(spec));
        let Err(refused) = first else {
            return first;
        };
        // A refusal no start or direction can change (the spec, the
        // profile, a stop or a bullnose on a swept chain, the station cap)
        // is final: retrying would only repeat it (review F12).
        let start_free = matches!(
            refused,
            plan::PlanFail::Hard(
                BlendError::UnknownEdge
                    | BlendError::EmptySpec
                    | BlendError::BlendNeedsSolid
                    | BlendError::EdgeIsSmooth
                    | BlendError::UnsupportedEdge
                    | BlendError::ProfileNeedsConvexEdge
                    | BlendError::BullnoseNeedsParallelSides
                    | BlendError::InvalidProfile
                    | BlendError::StopOutOfRange
                    | BlendError::SegmentsOutOfRange { .. }
                    | BlendError::NonUniformInstance
            )
        );
        if start_free {
            return Err(refused);
        }
        for k in 1..offered {
            if let (Ok(done), _) = chain::with_swept_attempt(k, || self.blend_single_way(spec)) {
                return Ok(done);
            }
        }
        Err(refused)
    }

    /// [`Object::blend_single`] with swept chains as one attempt takes them.
    fn blend_single_way(
        &self,
        spec: &Sided,
    ) -> Result<(Object, BlendReport, Vec<FaceId>), plan::PlanFail> {
        swept::avoid_clear();
        let mut rounds = 0;
        loop {
            match self.blend_single_once(spec)? {
                Ok(done) => return Ok(done),
                // The surface solve's result failed a check at a point: the
                // stations near it go, a few rounds; then the walk's refusal
                // stands.
                Err((refused, at)) => {
                    rounds += 1;
                    if rounds > swept::avoid_rounds() {
                        return Err(refused);
                    }
                    swept::avoid_near(at);
                }
            }
        }
    }

    /// One plan, apply and guard. A swept chain's surface solve whose result
    /// fails a check answers the walk's refusal and where it failed. The
    /// swept station record (test support) describes the attempt that
    /// built.
    #[allow(clippy::type_complexity)]
    fn blend_single_once(
        &self,
        spec: &Sided,
    ) -> Result<
        Result<(Object, BlendReport, Vec<FaceId>), (plan::PlanFail, crate::math::Point3)>,
        plan::PlanFail,
    > {
        swept::record_attempt_begin();
        let built = self.blend_single_try(spec);
        if matches!(built, Ok(Ok(_))) {
            swept::record_attempt_commit();
        }
        built
    }

    /// [`Object::blend_single_once`], its record aside.
    #[allow(clippy::type_complexity)]
    fn blend_single_try(
        &self,
        spec: &Sided,
    ) -> Result<
        Result<(Object, BlendReport, Vec<FaceId>), (plan::PlanFail, crate::math::Point3)>,
        plan::PlanFail,
    > {
        let planned = self.plan_blend(spec)?;
        let centroid = |o: &Object, f: FaceId| {
            let (s, n) = o.loop_positions(o.faces()[f].outer_loop).fold(
                (crate::math::Vec3::new(0.0, 0.0, 0.0), 0usize),
                |(s, n), p| (s + p.to_vec(), n + 1),
            );
            let c = s / n.max(1) as f64;
            crate::math::Point3::new(c.x, c.y, c.z)
        };
        let applied = match self.apply_patch(&planned.patch) {
            Ok(a) => a,
            Err(er) => {
                // Where the result does not stitch: the point of the edge it
                // names.
                let at = match er {
                    crate::error::TopologyError::NonManifoldEdge { from, .. } => {
                        planned.patch.verts.get(from).map(|v| match *v {
                            crate::patch::PVert::Existing(id) => self.vertices()[id].position,
                            crate::patch::PVert::New(p) => p,
                        })
                    }
                    _ => None,
                };
                return match (planned.fallback, at) {
                    (Some(refused), Some(at)) => Ok(Err((refused, at))),
                    (Some(refused), None) => Err(refused),
                    (None, _) => Err(plan::PlanFail::Hard(BlendError::BlendDegenerate)),
                };
            }
        };
        let new_faces: Vec<FaceId> = applied.faces[planned.new_face_range.clone()].to_vec();
        let candidates: Vec<FaceId> = applied.faces.clone();
        if let Some((f, g)) = crate::patch::improper_contact(&applied.object, &candidates) {
            let at = centroid(&applied.object, f);
            if let Some(refused) = planned.fallback {
                // Between the two faces that cross.
                let mid = at + (centroid(&applied.object, g) - at) * 0.5;
                return Ok(Err((refused, mid)));
            }
            return Err(plan::PlanFail::Obstructed(at));
        }
        Ok(Ok((
            applied.object,
            BlendReport {
                extended: Vec::new(),
                blends: vec![planned.blend],
                new_faces,
                profile: spec.profile.clone(),
                edge_map: BTreeMap::new(),
                removed: Vec::new(),
                converted: Vec::new(),
            },
            planned.replaced,
        )))
    }
}

/// The odd edges and the rest, when a corner needs two passes.
type Passes = Option<(Vec<EdgeId>, Vec<EdgeId>)>;

/// The two passes of WP06 §7, or `None` when no picked corner mixes
/// convexity.
fn two_pass_split(obj: &Object, infos: &[classify::EdgeInfo]) -> Result<Passes, plan::PlanFail> {
    let by_edge: BTreeMap<EdgeId, &classify::EdgeInfo> =
        infos.iter().map(|i| (i.edge, i)).collect();
    let ve = obj.vertex_edges();
    let mut odd: std::collections::BTreeSet<EdgeId> = std::collections::BTreeSet::new();
    let mut majority: std::collections::BTreeSet<EdgeId> = std::collections::BTreeSet::new();
    for (&v, es) in &ve {
        if es.len() != 3 || !es.iter().all(|e| by_edge.contains_key(e)) {
            continue;
        }
        let convex: Vec<bool> = es
            .iter()
            .map(|e| by_edge[e].convexity == Convexity::Convex)
            .collect();
        let n_convex = convex.iter().filter(|&&c| c).count();
        if n_convex == 0 || n_convex == 3 {
            continue;
        }
        let at = obj.vertices()[v].position;
        let unsupported = plan::PlanFail::Hard(BlendError::UnsupportedVertex { at });
        let minority_convex = n_convex == 1;
        let (oi, _) = convex
            .iter()
            .enumerate()
            .find(|(_, c)| **c == minority_convex)
            .expect("one minority edge");
        let o = es[oi];
        let rest: Vec<EdgeId> = es.iter().copied().filter(|&e| e != o).collect();
        // The face the two majority edges share.
        let (a1, b1) = obj.edge_faces(rest[0]).ok_or(unsupported)?;
        let (a2, b2) = obj.edge_faces(rest[1]).ok_or(unsupported)?;
        let t = [a1, b1]
            .into_iter()
            .find(|f| *f == a2 || *f == b2)
            .ok_or(unsupported)?;
        let (p, q) = obj.edge_endpoints(o).ok_or(unsupported)?;
        let d = (q - p).normalized().map_err(|_| unsupported)?;
        if d.dot(obj.faces()[t].plane.normal()).abs() < 1.0 - crate::tol::NORMAL_DIRECTION {
            return Err(unsupported);
        }
        odd.insert(o);
        majority.extend(rest);
    }
    if odd.is_empty() {
        return Ok(None);
    }
    if odd.iter().any(|e| majority.contains(e)) {
        let e = *odd.iter().find(|e| majority.contains(e)).expect("checked");
        let at = obj
            .edge_endpoints(e)
            .map(|(a, _)| a)
            .unwrap_or(crate::math::Point3::new(0.0, 0.0, 0.0));
        return Err(plan::PlanFail::Hard(BlendError::UnsupportedVertex { at }));
    }
    let first: Vec<EdgeId> = odd.into_iter().collect();
    let second: Vec<EdgeId> = infos
        .iter()
        .map(|i| i.edge)
        .filter(|e| !first.contains(e))
        .collect();
    Ok(Some((first, second)))
}

/// The edge of `after` that is what remains of `e` of `before`: `e` itself
/// if unchanged, else the edge from one of its original endpoints along
/// its original line.
fn survivor(before: &Object, after: &Object, e: EdgeId) -> Option<EdgeId> {
    let (va, vb) = before.edge_vertex_ids(e)?;
    if after
        .edge_vertex_ids(e)
        .is_some_and(|(x, y)| (x, y) == (va, vb) || (y, x) == (va, vb))
    {
        return Some(e);
    }
    let (pa, pb) = (
        before.vertices()[va].position,
        before.vertices()[vb].position,
    );
    let len = (pb - pa).length();
    let dir = (pb - pa) / len;
    let on_segment = |p: crate::math::Point3| {
        let s = (p - pa).dot(dir);
        s >= -crate::tol::POINT_MERGE
            && s <= len + crate::tol::POINT_MERGE
            && ((p - pa) - dir * s).length() <= crate::tol::POINT_MERGE
    };
    after.edges().keys().find(|&x| {
        after.edge_vertex_ids(x).is_some_and(|(p, q)| {
            (p == va || p == vb || q == va || q == vb)
                && on_segment(after.vertices()[p].position)
                && on_segment(after.vertices()[q].position)
        })
    })
}

/// What [`Object::blend_attempt`] built, and whether the swept retry built
/// it.
pub(crate) type Built = ((Object, BlendReport, Vec<FaceId>), bool);

/// What [`Object::blend_attempt`] tried before it failed, which decides how
/// its refusal is named.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Tried {
    /// The planners alone.
    Plain,
    /// The swept blend too; the planners' refusal stands.
    Swept,
    /// The swept blend too, which found a round too large for a side; with
    /// the catalogue's refusal, which stands where no size is searched.
    SweptTooLarge(plan::PlanFail),
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_hard_refusal_past_a_found_limit_replaces_it() {
        let at = Point3::new(0.0, 0.0, 0.0);
        assert_eq!(
            hard_past_the_limit(Err(plan::PlanFail::Hard(BlendError::UnsupportedVertex {
                at
            }))),
            Some(BlendError::UnsupportedVertex { at })
        );
        assert_eq!(
            hard_past_the_limit(Err(plan::PlanFail::Obstructed(at))),
            None
        );
        assert_eq!(
            hard_past_the_limit(Err(plan::PlanFail::Size(LimitFeature::AdjacentFace))),
            None
        );
        assert_eq!(hard_past_the_limit(Ok(())), None);
    }

    use super::*;
    use crate::SurfaceRef;
    use crate::loft::{LoftProfile, LoftSpec};
    use crate::math::{Point3, Vec3};
    use crate::trig;

    /// A prism of the `xy` loop, from z 0 to z 1, its walls unclaimed.
    fn prism(pts: &[(f64, f64)]) -> Object {
        let prof = |z: f64| LoftProfile {
            points: pts.iter().map(|&(x, y)| Point3::new(x, y, z)).collect(),
            curves: Vec::new(),
            smooth: Vec::new(),
            through: Vec::new(),
            start_offset: 0,
        };
        Object::from_loft(&LoftSpec {
            profiles: vec![prof(0.0), prof(1.0)],
            apex: None,
            rails: Vec::new(),
            stations: None,
        })
        .unwrap()
    }

    /// The wall edge of `obj` from `(x, y, 0)` to `(x, y, 1)`.
    fn wall_edge(obj: &Object, x: f64, y: f64) -> EdgeId {
        let at = |p: Point3, z: f64| p.approx_eq(Point3::new(x, y, z), crate::tol::POINT_MERGE);
        obj.edges()
            .keys()
            .find(|&e| {
                obj.edge_endpoints(e)
                    .is_some_and(|(p, q)| (at(p, 0.0) && at(q, 1.0)) || (at(q, 0.0) && at(p, 1.0)))
            })
            .expect("the wall edge")
    }

    /// The edge of `obj` from `p` to `q`.
    fn obj_edge(obj: &Object, p: Point3, q: Point3) -> EdgeId {
        let m = crate::tol::POINT_MERGE;
        obj.edges()
            .keys()
            .find(|&e| {
                obj.edge_endpoints(e).is_some_and(|(a, b)| {
                    (a.approx_eq(p, m) && b.approx_eq(q, m))
                        || (a.approx_eq(q, m) && b.approx_eq(p, m))
                })
            })
            .expect("the edge")
    }

    fn round(edges: Vec<EdgeId>) -> BlendSpec {
        BlendSpec {
            pick: None,
            edges,
            profile: BlendProfile::Round {
                radius: 0.01,
                segments: 4,
            },
            primary: None,
            corners: CornerStyle::default(),
            stops: None,
            handles: Vec::new(),
        }
    }

    /// A refusal at `at` that `named_flush` must leave as it is.
    fn stays_unsupported(obj: &Object, edge: EdgeId, at: Point3) {
        let e = BlendError::UnsupportedVertex { at };
        assert_eq!(obj.named_flush(&round(vec![edge]), e), e);
    }

    /// Claims on the two faces of `edge` whose normals at `at` are the
    /// faces' own plane normals: a cylinder about z whose axis stands back
    /// from `at` along the normal.
    fn claim_walls(obj: &mut Object, edge: EdgeId, at: Point3) {
        let (a, b) = obj.edge_faces(edge).unwrap();
        for f in [a, b] {
            let n = obj.faces[f].plane.normal();
            obj.faces[f].surface = Some(SurfaceRef::Cylinder {
                axis_point: at - n * 2.0,
                axis: Vec3::new(0.0, 0.0, 1.0),
                radius: 2.0,
            });
        }
    }

    /// Review F6: a razor wedge (a 1° fin) has its two walls' normals
    /// nearly opposite. They are not tangent, claimed or not: the faces
    /// fold back on each other, they do not run flush.
    #[test]
    fn a_razor_wedge_is_not_flush() {
        let h = trig::tan(0.5_f64.to_radians());
        let mut wedge = prism(&[(0.0, 0.0), (1.0, -h), (1.0, h)]);
        let fin = wall_edge(&wedge, 0.0, 0.0);
        let apex = Point3::new(0.0, 0.0, 0.0);
        stays_unsupported(&wedge, fin, apex);
        // Claimed as smooth surfaces, the walls still face apart.
        claim_walls(&mut wedge, fin, apex);
        stays_unsupported(&wedge, fin, apex);
    }

    /// Review F10: a scan's facets meeting at a 1.5° crease carry no claim:
    /// a Hard crease, not two surfaces running flush, so the refusal stays
    /// the corner's.
    #[test]
    fn a_shallow_unclaimed_crease_is_not_flush() {
        let t = trig::tan(1.5_f64.to_radians());
        let scan = prism(&[(0.0, 0.0), (1.0, 0.0), (2.0, t), (2.0, 1.0), (0.0, 1.0)]);
        let crease = wall_edge(&scan, 1.0, 0.0);
        stays_unsupported(&scan, crease, Point3::new(1.0, 0.0, 0.0));
    }

    /// Two claimed surfaces tangent where the refusal stands are flush, but
    /// only when every edge of the spec ending there is flush (review F7):
    /// the planner's refusal does not say which edge it was.
    #[test]
    fn claimed_tangent_faces_are_flush_only_at_their_own_edge() {
        let t = trig::tan(1.5_f64.to_radians());
        let mut scan = prism(&[(0.0, 0.0), (1.0, 0.0), (2.0, t), (2.0, 1.0), (0.0, 1.0)]);
        let crease = wall_edge(&scan, 1.0, 0.0);
        let at = Point3::new(1.0, 0.0, 0.0);
        let (a, b) = scan.edge_faces(crease).unwrap();
        for f in [a, b] {
            scan.faces[f].surface = Some(SurfaceRef::Cylinder {
                axis_point: Point3::new(1.0, 2.0, 0.0),
                axis: Vec3::new(0.0, 0.0, 1.0),
                radius: 2.0,
            });
        }
        let e = BlendError::UnsupportedVertex { at };
        assert_eq!(
            scan.named_flush(&round(vec![crease]), e),
            BlendError::BlendFacesFlush { at }
        );
        // A second edge of the spec ends there too, its faces at a right
        // angle: the refusal may be that edge's, so it stays the corner's.
        let rim = obj_edge(&scan, at, Point3::new(2.0, t, 0.0));
        assert_eq!(scan.named_flush(&round(vec![crease, rim]), e), e);
    }
}
