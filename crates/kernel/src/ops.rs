//! Solid operations: birth (extrusion), modification (push/pull, sticky face
//! split/merge), and explicit combination (booleans).
//!
//! The executable contract (property tests) lives in
//! `crates/kernel/tests/op_specs.rs`. Every mutation follows the pattern in
//! `validate.rs`: do the work, then `check_invariants()` as the last step
//! before returning `Ok`.
//!
//! # Watertightness transitions (the state machine)
//!
//! | Operation        | Requires            | On success                    |
//! |------------------|---------------------|-------------------------------|
//! | `from_extrusion` | valid `Profile`     | always `Watertight`           |
//! | `push_pull`      | `Watertight`        | stays `Watertight`            |
//! | `split_face`     | any state           | state unchanged               |
//! | `merge_faces`    | any state           | state unchanged               |
//! | `boolean`        | both `Watertight`   | always `Watertight`           |
//!
//! No operation in this module can *produce* an `Open` object from a
//! `Watertight` one: anything that would open the shell is a typed error
//! instead (docs/dev/DEVELOPMENT.md: "operations that would open a shell are prevented").
//! `Open` objects exist only via construction from open soup
//! (`Object::from_polygons`) or import, and the only ops valid on them are
//! the surface-local sticky ones (`split_face`/`merge_faces`).
//!
//! # Transactionality
//!
//! Every `&mut self` operation gives the **strong guarantee**: on `Err`, the
//! object is exactly as it was before the call. First implementations may
//! get this the blunt way (clone, mutate the clone, swap on success);
//! optimize later, never weaken.
//!
//! # No dangling edges (design decision)
//!
//! SketchUp lets a half-drawn edge dangle across a face until a later stroke
//! closes a cut. A half-edge *solid* cannot represent a dangling edge without
//! breaking the manifold invariants, so the kernel only accepts **complete
//! cuts**: `split_face` takes the whole path, boundary to boundary. Partial
//! strokes are tool-layer state (the UI buffers the polyline and commits when
//! it closes). This keeps every committed state a valid solid.

use crate::attr::AttrDict;
use crate::boolean::Diagonals;
use crate::geom2d::{
    boundaries_contact, boundaries_contact_away_from_shared, hole_leaves_outer,
    interior_point_of_loops, point_inside_polygon, point_near_segment, polygon_is_simple,
    segments_intersect, signed_area_on_plane,
};
use crate::ids::{EdgeId, FaceId, HalfEdgeId, LoopId, MaterialId, VertexId};
use crate::math::{Plane, Point3, Vec3};
use crate::sketch::Profile;
use crate::surface::kept_claim;
use crate::tol;
use crate::topo::{
    AttrSlot, BlendId, Edge, Face, HalfEdge, Loop, LoopKind, Object, SurfaceRef, Vertex,
    WatertightState,
};
use crate::transform::{Transform, TransformError};
use crate::trig;

/// The explicit combination modes (ARCHITECTURE.md: combining Objects is always a
/// deliberate user action; nothing ever welds implicitly).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BooleanOp {
    /// Material in `a`, `b`, or both.
    Union,
    /// Material in `a` but not `b`.
    Subtract,
    /// Material in both `a` and `b`.
    Intersect,
}

/// Which operand of a boolean an error refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    /// The first operand (`a`).
    A,
    /// The second operand (`b`).
    B,
    /// The operand at this 1-based place in a combine of more than two
    /// (the third and later).
    Nth(u32),
}

impl Operand {
    /// The operand at 0-based `index` of a combine: the first, the second,
    /// or its place.
    pub fn at(index: usize) -> Operand {
        match index {
            0 => Operand::A,
            1 => Operand::B,
            n => Operand::Nth(n as u32 + 1),
        }
    }

    /// The operand's place in words: "first", "second", "third", "4th",
    /// "21st".
    pub fn ordinal(self) -> String {
        match self {
            Operand::A => "first".to_string(),
            Operand::B => "second".to_string(),
            Operand::Nth(3) => "third".to_string(),
            Operand::Nth(n) => {
                let suffix = match (n % 10, n % 100) {
                    (_, 11..=13) => "th",
                    (1, _) => "st",
                    (2, _) => "nd",
                    (3, _) => "rd",
                    _ => "th",
                };
                format!("{n}{suffix}")
            }
        }
    }
}

/// What `push_pull` changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushPullReport {
    /// The moved face in its new position. May differ from the input handle
    /// if the operation had to rebuild it.
    pub face: FaceId,
    /// Faces created (typically side walls).
    pub created_faces: Vec<FaceId>,
    /// Now-dead handles of faces consumed by merging or subtraction. Safe to
    /// hold (generational), useless to dereference.
    pub removed_faces: Vec<FaceId>,
    /// True iff the push erected a wall along a SLANTED (non-coplanar)
    /// neighbor, whose removal a plain `push_pull(-d)` cannot re-detect
    /// (`find_collapse_plans` matches only coplanar-far-face walls). The
    /// [`History`](crate::History) layer reads this to record the exact
    /// [`Object::unbuild_push_pull`] inverse instead. A pure translate (box)
    /// or a pure coplanar step (whose `-d` inverse still works) leaves it
    /// false. Not exposed across the WASM boundary.
    pub requires_unbuild_inverse: bool,
}

/// How a closed loop drawn on a face imprints against that face's own
/// outer boundary — see [`Object::plan_loop_imprint`].
#[derive(Debug, Clone, PartialEq)]
pub enum LoopImprintPlan {
    /// Clear of the boundary: a sub-face inside a new hole
    /// ([`Object::split_face_inner`]).
    Inner(Vec<Point3>),
    /// Runs along part of the boundary: each path is a boundary-to-boundary
    /// chord for [`Object::split_face`], applied in order.
    Chords(Vec<Vec<Point3>>),
    /// The loop coincides with the boundary itself; nothing to cut.
    Nothing,
}

/// What `split_face` changed. (`vertex_ends` carries f64 positions, so
/// this is `PartialEq` but not `Eq`.)
#[derive(Debug, Clone, PartialEq)]
pub struct FaceSplitReport {
    /// The two faces replacing the input face. A cut with both ends on one
    /// hole loop keeps the input face's handle as `new_faces[0]` (its
    /// outer loop is unchanged) and puts the region between the cut and
    /// the hole in `new_faces[1]`; otherwise no order is guaranteed and
    /// either may reuse the input's handle.
    pub new_faces: [FaceId; 2],
    /// The edges of the cut path, in path order. Passing any of these to
    /// `merge_faces` undoes the split.
    pub new_edges: Vec<EdgeId>,
    /// Pre-existing boundary edges split by the path endpoints: the now-dead
    /// handle and its two fragments.
    pub split_boundary_edges: Vec<(EdgeId, [EdgeId; 2])>,
    /// The path's ends that met a vertex already there (not a point split
    /// into a boundary edge), each once. The undo merge keeps them: such a
    /// vertex may have been the joint of a straight run before the split,
    /// and healing it away would not give that run back.
    pub vertex_ends: Vec<Point3>,
}

/// What `split_face_inner` changed: a closed loop imprinted strictly inside a
/// face, splitting it into a new coplanar sub-face plus the parent (now holed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceSplitInnerReport {
    /// The new coplanar sub-face (the loop interior).
    pub sub_face: FaceId,
    /// The parent face, now carrying the loop as a hole. Handle unchanged.
    pub parent: FaceId,
    /// The loop's new edges (each shared by `sub_face` and the parent's hole).
    pub new_edges: Vec<EdgeId>,
    /// Holes of the parent the loop fully enclosed — shapes, bosses, recesses,
    /// or holes drawn earlier — now holes of the new sub-face (a shape drawn
    /// around another adopts it). Empty for a loop drawn clear of them.
    pub adopted_holes: Vec<LoopId>,
}

/// A face's restorable attribute state pinned to a point strictly inside
/// that face's pre-merge material. The merge reports snapshot one per
/// dissolved face; the split ops' restore path re-applies each to whichever
/// result face contains the point — geometric matching, so the restoration
/// is correct regardless of which fragment ends up on which handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceAttrsAt {
    /// A point strictly inside the face the attributes belonged to.
    pub point: Point3,
    /// The face's attribute state at snapshot time.
    pub attrs: crate::topo::FaceAttrs,
}

/// What `merge_faces` changed. (`prior_attrs` carries f64 positions, so this
/// is `PartialEq` but not `Eq`.)
#[derive(Debug, Clone, PartialEq)]
pub struct FaceMergeReport {
    /// The single face left where the two were: one of the two inputs,
    /// keeping its handle (across a hole boundary, always the face holding
    /// the hole); the other input's handle is dead.
    pub merged_face: FaceId,
    /// Now-dead handles of the dissolved shared-boundary edges.
    pub removed_edges: Vec<EdgeId>,
    /// Pre-merge attribute snapshots of the two input faces, each pinned to
    /// an interior point, so undoing the merge restores exactly the
    /// attributes each side had — never a copy of the survivor's. BEST
    /// EFFORT per face: a face too degenerate to pin an interior point in
    /// (a sub-[`tol::POINT_MERGE`]-width sliver, reachable only through
    /// imported polygon soup) snapshots as `None`, the merge proceeds
    /// unchanged, and undo falls back to inheriting the survivor's
    /// attributes for that face only — attribute fidelity degrades before
    /// forward behavior ever does.
    pub prior_attrs: [Option<FaceAttrsAt>; 2],
}

/// What `merge_inner_face` changed: a sub-face dissolved back into its parent.
/// (`loop_path` carries f64 positions, so this is `PartialEq` but not `Eq`.)
#[derive(Debug, Clone, PartialEq)]
pub struct FaceMergeInnerReport {
    /// The parent face, now hole-free again. Handle unchanged.
    pub parent: FaceId,
    /// The dissolved loop's positions (parent-relative), in order — re-imprinting
    /// them on `parent` restores the sub-face.
    pub loop_path: Vec<Point3>,
    /// The dissolved sub-face's attribute state at merge time, so undoing
    /// the merge restores exactly what the sub-face carried — never a fresh
    /// copy inherited from the current parent, which would resurrect an
    /// analytic claim the sub-face had legitimately lost (or lose its own
    /// paint).
    pub sub_face_attrs: crate::topo::FaceAttrs,
    /// The analytic circle each dissolved loop edge was a chord facet of
    /// ([`Edge::curve`](crate::topo::Edge::curve)), in `loop_path` edge order
    /// (`curves[k]` is the edge `loop_path[k]` → `loop_path[k+1]`); `None`
    /// per plain edge. Undo re-imprints with them, so deleting a drawn circle
    /// or an arc-and-line shape and undoing gives the curve back, not a plain
    /// polygon that would boss into faceted walls.
    pub curves: Vec<Option<crate::sketch::CurveGeom>>,
    /// The attribute dictionary each dissolved loop edge carried, in
    /// `curves` order; empty when none carried one. Undo re-imprints with
    /// them, so the loop's edges come back with their dictionaries.
    pub edge_attrs: Vec<crate::attr::AttrDict>,
}

/// What `transform_sub_face` changed: an imprint slid, turned, scaled, or
/// mirrored on its face in place. (`xf` carries f64s, so `PartialEq` but
/// not `Eq`.)
#[derive(Debug, Clone, PartialEq)]
pub struct TransformSubFaceReport {
    /// The moved sub-face (handle unchanged).
    pub sub_face: FaceId,
    /// Its parent (handle unchanged).
    pub parent: FaceId,
    /// The transform applied.
    pub xf: Transform,
    /// The exact inverse, computed before the move — applying it restores
    /// the prior loop positions up to floating-point round-trip noise
    /// (which undo's rule-9 alignment then erases).
    pub inverse: Transform,
    /// The rings (vertex positions) of the holes the move ADOPTED — shapes,
    /// bosses, recesses, or holes on the parent that the moved shape came to
    /// enclose. The inverse move pins exactly these, so undo slides the
    /// shape back and leaves them where they are.
    pub adopted: Vec<Vec<Point3>>,
}

/// What `collapse_sub_face` changed: a raised sub-face flattened back, its walls
/// removed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollapseSubFaceReport {
    /// The now-flat sub-face (handle unchanged).
    pub sub_face: FaceId,
    /// The height the sub-face was raised by (signed) — re-extruding by this
    /// restores the boss/recess.
    pub distance: f64,
}

/// Typed failures of extrusion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrudeError {
    /// |distance| below [`tol::POINT_MERGE`](crate::tol::POINT_MERGE): the result would be a
    /// zero-thickness shell, which is not a solid.
    DistanceTooSmall,
    /// The sweep produced geometry that is degenerate or fails the topology
    /// validator (e.g. a near-zero-area wall, or a profile shape this version
    /// cannot extrude into a valid solid). Reported instead of panicking so
    /// the caller surfaces a clean error rather than aborting.
    DegenerateGeometry,
}

/// Typed failures of Follow Me — sweeping a closed [`Profile`] along a path
/// ([`Object::from_follow_me`]) and the document-level path resolution that
/// feeds it ([`Document::follow_me`](crate::Document::follow_me)). Every
/// variant leaves the document untouched (the follow-me design §5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FollowMeError {
    /// No path edges were given, or the path has no usable segments (fewer
    /// than 2 points open / 3 points closed).
    EmptyPath,
    /// A path edge handle is stale or belongs to another sketch.
    UnknownPathEdge,
    /// A path vertex is incident to more than two of the selected edges —
    /// the selection branches instead of forming one chain.
    PathBranches,
    /// The selected edges form more than one connected chain.
    PathDisconnected,
    /// Two consecutive path points are within
    /// [`tol::POINT_MERGE`](crate::tol::POINT_MERGE) — no sweep direction
    /// exists for that segment.
    PathSegmentTooShort,
    /// The profile plane is not perpendicular to the path where the sweep
    /// would start: no open-path end segment (and no closed-path segment)
    /// has its direction parallel to the profile plane's normal within
    /// [`tol::NORMAL_DIRECTION`](crate::tol::NORMAL_DIRECTION). Also raised
    /// when a closed sweep's transported ring fails to land back on the
    /// profile ring within [`tol::POINT_MERGE`](crate::tol::POINT_MERGE)
    /// (the seam does not close — the profile was only *nearly*
    /// perpendicular). `Object::from_follow_me`/`from_follow_me_to` catch
    /// exactly this variant and retry once against a rigidly folded copy of
    /// the profile (`from_follow_me_auto`, design §2c) — Follow Me is an
    /// explicit manipulation, not a silent geometry repair (rule 4 governs
    /// the kernel inventing or nudging geometry to paper over an invalid
    /// result, not orienting an input the caller handed it), so this variant
    /// now surfaces only when the fold cannot help (a degenerate path) or a
    /// second, unrelated failure follows it.
    ProfileNotPerpendicular,
    /// Perpendicularity holds but the profile plane cannot be attached to
    /// the path. An open path never raises this: a detached open path is
    /// carried rigidly to the profile instead (design §2a). A closed path
    /// raises it when the profile plane neither crosses a perpendicular
    /// segment strictly between its endpoints nor passes through one of
    /// its endpoints (a corner — a legal seam since design §2b; a
    /// straddling corner profile refuses as the fold it is, via
    /// [`FollowMeError::PathTooTight`]).
    PathDetachedFromProfile,
    /// Adjacent path segments double back on each other — exactly
    /// (directions summing below
    /// [`tol::NORMALIZE_MIN_LENGTH`](crate::tol::NORMALIZE_MIN_LENGTH), so
    /// no miter plane exists) or effectively (the joint's miter ratio
    /// `1 / cos(θ/2)` exceeds
    /// [`tol::FOLLOW_ME_MITER_LIMIT`](crate::tol::FOLLOW_ME_MITER_LIMIT),
    /// so the mitered ring would stretch without useful bound — a
    /// near-reversal is the same configuration approached in the limit).
    PathReverses,
    /// The path bends tighter than the profile is wide: a ring vertex fails
    /// to advance along its segment (the sweep would locally fold into
    /// itself). Also raised for a lathe profile touching its own axis of
    /// revolution on a NON-circular path — the on-axis vertex never advances.
    PathTooTight,
    /// A closed path's corner profile hanging inside the loop (a rebate
    /// drawn on a board's end face at a corner of the face it runs around,
    /// design §2b) is too wide to sit inside the corner: it reaches half the
    /// length of a side it runs along or more (a side runs between real
    /// corners; a vertex where the path runs straight on does not end
    /// one), so the sweeps along the
    /// shorter side would fold into each other where they meet. The same
    /// fold [`FollowMeError::PathTooTight`] names, told apart so the person
    /// hears where the profile has to go. Draw it at a corner of the path,
    /// square to the edge it starts along, and narrower than half the
    /// shortest side.
    ProfileTooWideForCorner,
    /// The profile CROSSES the revolution axis of a drawn-circle path in a way
    /// that cannot be revolved into one faithful solid (design §9.2): only an
    /// analytic circle centered on the axis (the sphere) splits losslessly.
    /// An asymmetric silhouette would silently drop the geometry drawn on the
    /// discarded side; a multi-lobe crossing would sever into disjoint shells.
    /// Refused rather than split — revolve a one-sided profile instead.
    ProfileCrossesAxis {
        /// The profile points farthest from the axis, one on each side of
        /// it. `None` where the failure is in splitting a circle.
        points: Option<[Point3; 2]>,
    },
    /// A partial sweep (a stop length) was asked of a pole-closing lathe —
    /// a profile touching its revolution axis. The poles exist only in the
    /// closed revolution; cutting it open would leave an uncloseable rim
    /// through the pole. Sweep the full revolution, or move the profile
    /// off the axis.
    PartialSweepOnPole,
    /// The built solid's faces make improper contact away from their
    /// legitimately shared elements (e.g. a U-shaped sweep whose legs
    /// interpenetrate). Refused whole; nothing is committed.
    SweepSelfIntersects,
    /// The sweep produced geometry that is degenerate or fails the topology
    /// validator. Reported instead of panicking, mirroring
    /// [`ExtrudeError::DegenerateGeometry`]. Also raised for invalid
    /// [`SweepOptions`] and for a twisted or scaled sweep through a pole.
    SweepDegenerate,
    /// Twist and end scale were asked of a closed path: a twist around a
    /// loop cannot close its seam (true-curves.md §5.2).
    TwistNeedsOpenPath,
}

impl Eq for FollowMeError {}

/// Twist and end scale for Follow Me (true-curves.md §5.2, decision I-18).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SweepOptions {
    /// Total twist over the swept length, radians (right-hand rule about
    /// the path direction).
    pub twist: f64,
    /// Scale of the end profile relative to the start (1.0 = none), > 0.
    pub end_scale: f64,
    /// Stations per path segment (≥ 1); `None` places one every 15° of
    /// twist (one per segment for a scale-only sweep).
    pub stations: Option<u32>,
}

impl Default for SweepOptions {
    fn default() -> Self {
        SweepOptions {
            twist: 0.0,
            end_scale: 1.0,
            stations: None,
        }
    }
}

impl SweepOptions {
    /// No twist, no scale, automatic stations: plain Follow Me.
    pub fn is_default(&self) -> bool {
        self.twist == 0.0 && self.end_scale == 1.0 && self.stations.is_none()
    }
}

/// Typed failures of push/pull.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushPullError {
    /// The face handle is stale or from another Object.
    UnknownFace,
    /// Push/pull is only defined on watertight solids; thickening open
    /// shells is a different (future) operation.
    ObjectNotSolid,
    /// |distance| below [`tol::POINT_MERGE`](crate::tol::POINT_MERGE); commit nothing instead of a
    /// no-op the user can't see.
    DistanceTooSmall,
    /// Pushing inward by at least the solid's extent would remove all
    /// material. The kernel refuses; deleting the Object is the document's
    /// decision, not a geometric side effect.
    WouldVanish,
    /// The built side walls would intersect other geometry of this Object in
    /// a way that has no manifold result. Fail loudly; never produce
    /// near-correct geometry.
    ///
    /// This is what bounds an inward flat-face push: the moment the rigidly
    /// translated moved face (or a wall built along one of its edges) would
    /// cross the fixed structure it is pushed into, [`validate_sweep_result`]
    /// refuses here, byte-identical — a wedge's slant face cannot be pushed in
    /// at all. An outward pull erects a prism of material and, on a
    /// convex-enough solid, does not reach this — but a pull whose new walls
    /// would ram a distant part of the SAME solid (a non-convex reach) still
    /// refuses here too.
    NonManifoldResult,
    /// `extrude_sub_face`/`collapse_sub_face` on a face that is not the expected
    /// kind (a flat imprinted sub-face, or a raised one with generated walls).
    NotASubFace,
    /// Whole-wall push/pull on an attributed cylinder wall
    /// (the true-curves design §4.6): the offset would shrink the wall's
    /// radius to or below [`tol::POINT_MERGE`](crate::tol::POINT_MERGE) — the
    /// cylinder would vanish into its own axis. Refused; the object is
    /// untouched.
    RadiusVanishes,
    /// A face touching the moved face would be bent off any single plane
    /// by the move. Two cases: whole-wall push/pull on an attributed
    /// cylinder wall whose radial offset carries some of a neighbor's
    /// vertices and not others (a stepped or bossed wall touching the
    /// cylinder's seam); and a flat push whose boundary corner is shared
    /// with a face that meets the moved face at that vertex only (no
    /// common edge, so it is not a side wall) and whose plane does not
    /// contain the sweep, as the planarized fans of a Deformed or imported
    /// solid leave at a corner. Refused rather than folded — neighbors may
    /// translate, stretch, or pivot with the move, but never cease to be
    /// planar.
    WallNeighborNonPlanar,
    /// The verdict of [`crate::Document::push_pull_check`], never returned
    /// by a push itself: a push all the way through the solid whose
    /// boolean has no manifold result because the new tunnel's wall would
    /// meet an existing wall along a line (one edge shared by four faces,
    /// which the half-edge model cannot hold). The real push refuses the
    /// same distance with [`PushPullError::NonManifoldResult`]; a shallower
    /// push or a pull of the same face is not affected.
    TouchingHolesThrough,
}

/// How an operation treats its best-effort obstruction heuristics
/// (DEVELOPMENT.md rule 9 / ARCHITECTURE.md §5.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardMode {
    /// A forward user op: every heuristic guard is enforced.
    Enforced,
    /// A history replay (recorded inverse or redo): the obstruction
    /// heuristics are skipped, because the replay re-enters a previously
    /// accepted state and the [`History`](crate::history::History) verifies
    /// the result against that state's recorded fingerprint instead.
    /// Structural checks and validation are NOT affected by this mode.
    Replay,
}

/// The parts of [`Object::push_pull_overshoots`] for one face and one
/// sign of the distance that do not depend on the distance
/// ([`Object::overshoot_prep`]). Valid only for the object state it was
/// taken from.
#[derive(Debug, Clone)]
pub(crate) struct OvershootPrep {
    /// An attributed cylinder wall: never overshoots.
    cylinder: bool,
    /// A ring vertex pinned by a face sharing no edge: always overshoots.
    pinned: bool,
    /// [`Object::flat_translation_prep`].
    flat: Option<FlatTranslationPrep>,
    /// The nearer of the opposing and co-facing walls on this side.
    depth: Option<f64>,
    /// The slanted walls beside the face, which a push may leave a film of or
    /// run outside of ([`Object::film_walls`]). Empty for a pull.
    films: Vec<FilmWall>,
}

/// A wall beside a pushed face, measured against the side the push sweeps
/// from the edge the two share: [`Object::film_walls`].
#[derive(Debug, Clone)]
struct FilmWall {
    /// The pushed face's half-edge the wall shares.
    edge: HalfEdgeId,
    /// What the wall is measured in.
    frame: FilmFrame,
    /// The wall's plane leaves the direction of travel by more than the
    /// flat path takes for square ([`BoundaryEdgeKind::Slanted`]).
    slanted: bool,
    /// The wall beside the pushed edge, as the boolean will see it: its
    /// outline, or its flat triangles when it is bent.
    pieces: Vec<Vec<FilmPoint>>,
    /// The triangles of a bent wall whole, past the ends of the pushed edge
    /// too. Empty for a wall that is not bent.
    triangles: Vec<Vec<FilmPoint>>,
    /// How many corners the wall's outline has.
    corners: usize,
}

impl FilmWall {
    /// The farthest the wall gets outside the swept side, and inside it,
    /// over a push of `depth`. Both at least zero.
    fn drift(&self, depth: f64) -> (f64, f64) {
        let (mut rise, mut fall) = (0.0_f64, 0.0_f64);
        let mut see = |p: FilmPoint| {
            rise = rise.max(p.out);
            fall = fall.max(-p.out);
        };
        for piece in &self.pieces {
            for (i, &a) in piece.iter().enumerate() {
                let b = piece[(i + 1) % piece.len()];
                if a.depth <= depth {
                    see(a);
                }
                if (a.depth <= depth) != (b.depth <= depth) {
                    see(a.toward(b, (depth - a.depth) / (b.depth - a.depth)));
                }
            }
        }
        (rise, fall)
    }

    /// How far the wall rises outside the swept side over a push of `depth`,
    /// when what the push would leave between the two is a film: nowhere
    /// thicker than [`tol::MAKING`]. `None` when it is thicker, when the
    /// wall is square and follows the swept side exactly, or when it only
    /// slants away into the swept side (a wedge's), which leaves nothing.
    fn film(&self, depth: f64) -> Option<f64> {
        let (rise, fall) = self.drift(depth);
        let limit = tol::MAKING + tol::PLANE_DIST;
        let film = rise > tol::PLANE_DIST && rise <= limit;
        let close =
            rise <= tol::PLANE_DIST && fall <= limit && (self.slanted || fall > tol::PLANE_DIST);
        (film || close).then_some(rise)
    }

    /// Whether a push of `depth` has to go through the boolean because of
    /// this wall: it would leave a film along it ([`FilmWall::film`]), or
    /// the wall falls inside the swept side by more than one. The flat path
    /// stands a new wall on the swept side, and past a wall that falls
    /// inside it that is outside the solid, so it can only refuse; the
    /// boolean takes what material there is.
    fn needs_boolean(&self, depth: f64) -> bool {
        self.film(depth).is_some()
            || (self.slanted && self.drift(depth).1 > tol::MAKING + tol::PLANE_DIST)
    }

    /// Whether the wall is bent and rises outside the swept side by more
    /// than a film over a push of `depth`: what stays there is material of
    /// the solid, but the flat path measures the wall by one plane, and may
    /// refuse for the bend alone.
    fn bends_outside(&self, depth: f64) -> bool {
        self.pieces.len() > 1 && self.drift(depth).0 > tol::MAKING + tol::PLANE_DIST
    }

    /// How far the wall is from flat over the side a push of `depth` sweeps:
    /// the thickness, measured out of that side, of the thinnest flat slab
    /// along the pushed edge that holds the part of the wall there. Zero for
    /// a wall that is not bent, however it slopes. Only the wall over the cut
    /// counts, whatever the shape of the triangle at the pushed edge, so a
    /// corner off by so much gives no more than that, or than twice that
    /// where it ends the pushed edge and tilts the swept side as well. "Over
    /// the cut" is as wide as for [`FilmWall::bend_covers`].
    fn bend(&self, depth: f64) -> f64 {
        let clip = |poly: &Vec<FilmPoint>| {
            let poly = clip_film(poly, |p| p.depth + tol::MAKING);
            let poly = clip_film(&poly, |p| depth + tol::MAKING - p.depth);
            let poly = clip_film(&poly, |p| p.along + tol::MAKING);
            clip_film(&poly, |p| self.frame.length + tol::MAKING - p.along)
        };
        let mut seen: Vec<FilmPoint> = self.triangles.iter().flat_map(clip).collect();
        seen.sort_by(|a, b| a.depth.total_cmp(&b.depth).then(a.out.total_cmp(&b.out)));
        // Seen along the edge the wall is a set of points, and the slab is
        // as thick as the hull of that set at its thickest: the outer chain
        // over the inner one, at a corner of either.
        let chain = |side: f64| {
            let mut chain: Vec<(f64, f64)> = Vec::new();
            for p in &seen {
                let p = (p.depth, side * p.out);
                while let [.., a, b] = chain[..] {
                    if (b.0 - a.0) * (p.1 - a.1) < (b.1 - a.1) * (p.0 - a.0) {
                        break;
                    }
                    chain.pop();
                }
                chain.push(p);
            }
            chain
        };
        let at = |chain: &[(f64, f64)], depth: f64| {
            let mut most = f64::NEG_INFINITY;
            for (i, &a) in chain.iter().enumerate() {
                if a.0 == depth {
                    most = most.max(a.1);
                }
                if let Some(&b) = chain.get(i + 1)
                    && a.0 < depth
                    && depth < b.0
                {
                    most = most.max(a.1 + (b.1 - a.1) * (depth - a.0) / (b.0 - a.0));
                }
            }
            most
        };
        let (outer, inner) = (chain(1.0), chain(-1.0));
        outer
            .iter()
            .chain(&inner)
            .map(|&(depth, _)| at(&outer, depth) + at(&inner, depth))
            .fold(0.0, f64::max)
    }

    /// Whether `p` lies over the side a push of `depth` sweeps, no farther
    /// outside it than `bend`, the wall's own ([`FilmWall::bend`]). `p` may
    /// be off the swept side's own bounds by [`tol::MAKING`], as far as a
    /// push moves a side to clear a film.
    fn bend_covers(&self, p: FilmPoint, bend: f64, length: f64, depth: f64) -> bool {
        let within = |v: f64, max: f64| v >= -tol::MAKING && v <= max + tol::MAKING;
        within(p.depth, depth)
            && within(p.along, length)
            && p.out >= -tol::MAKING
            && p.out <= bend + tol::PLANE_DIST
    }
}

/// The frame a [`FilmWall`] is measured in: a pushed edge, the direction of
/// the push and the direction out of the swept side.
#[derive(Debug, Clone, Copy)]
struct FilmFrame {
    from: Point3,
    length: f64,
    dir: Vec3,
    normal: Vec3,
    out: Vec3,
}

impl FilmFrame {
    fn see(&self, p: Point3) -> FilmPoint {
        let d = p - self.from;
        FilmPoint {
            depth: -d.dot(self.normal),
            along: d.dot(self.dir),
            out: d.dot(self.out),
        }
    }
}

/// Why a push through the boolean refused, and the boolean's own error when
/// that is what refused ([`Object::push_through_with_cause`]).
type PushRefusal = (PushPullError, Option<BooleanError>);

/// The most triangulations of the bent walls beside a face that a push tries
/// before it refuses ([`Object::push_through`]): each costs a boolean.
const MAX_DIAGONAL_CHOICES: usize = 8;

/// Where a side of a push's tool stands beside a bent wall that is not
/// already cleared whole as a film ([`FilmWall::film`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BentWalls {
    /// On the line of the pushed edge.
    Met,
    /// [`tol::PUSH_FILM_CLEARANCE`] outside it, so the part of the wall
    /// that follows the side but for rounding noise goes with the push, and
    /// the rest crosses the side at an angle.
    Cleared,
}

/// A point of a [`FilmWall`], seen from the pushed edge.
#[derive(Debug, Clone, Copy)]
struct FilmPoint {
    /// How far along the push.
    depth: f64,
    /// How far along the pushed edge.
    along: f64,
    /// How far outside the swept side.
    out: f64,
}

impl FilmPoint {
    fn toward(self, other: FilmPoint, t: f64) -> FilmPoint {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        FilmPoint {
            depth: mix(self.depth, other.depth),
            along: mix(self.along, other.along),
            out: mix(self.out, other.out),
        }
    }
}

/// `poly` cut to where `inside` (linear over the polygon) is at least zero.
fn clip_film(poly: &[FilmPoint], inside: impl Fn(FilmPoint) -> f64) -> Vec<FilmPoint> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (da, db) = (inside(a), inside(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(a.toward(b, da / (da - db)));
        }
    }
    out
}

/// [`Object::flat_translation_prep`]'s answer.
#[derive(Debug, Clone)]
struct FlatTranslationPrep {
    boundary_loops: Vec<LoopId>,
    edge_kinds: std::collections::BTreeMap<HalfEdgeId, BoundaryEdgeKind>,
    moved: std::collections::BTreeSet<VertexId>,
    reshaped: Vec<FaceId>,
}

/// How a moved face's boundary half-edge relates to its neighbor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundaryEdgeKind {
    /// Neighbor's normal is ~perpendicular to the sweep — an ordinary
    /// side wall that extends seamlessly as the moved face translates
    /// (no wall is built along this edge).
    Transverse,
    /// Neighbor's normal is neither ~perpendicular nor ~parallel to the
    /// sweep (a wedge/chamfer face, an adjacent facet of an N-gon prism, any
    /// face produced by Slice). Like a coplanar sibling, the shared edge
    /// unwelds and a fresh quad wall is built between the old edge and the
    /// raised one; the neighbor keeps its shape.
    Slanted,
    /// Neighbor's normal is ~parallel to the sweep — a coplanar sibling
    /// (a `split_face` cut edge); a wall is built along the shared edge
    /// instead of translating it.
    Coplanar,
}

/// Typed failures of the sticky surface operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickyError {
    /// The face handle is stale or from another Object.
    UnknownFace,
    /// The edge handle is stale or from another Object.
    UnknownEdge,
    /// A cut path needs at least two points.
    PathTooShort,
    /// Path endpoint not on the face boundary within [`tol::POINT_MERGE`](crate::tol::POINT_MERGE)
    /// (`which` = 0 for first, 1 for last).
    EndpointNotOnBoundary {
        /// 0 = first path point, 1 = last.
        which: usize,
    },
    /// An interior path point is off the face plane (beyond
    /// [`tol::PLANE_DIST`](crate::tol::PLANE_DIST)) or outside the face.
    PointNotOnFace {
        /// Index of the offending point in the path.
        index: usize,
    },
    /// The path crosses itself or touches the boundary between its
    /// endpoints, which would not produce exactly two faces.
    PathNotSimple,
    /// `merge_faces` on an edge whose two faces are not coplanar within
    /// [`tol::PLANE_DIST`](crate::tol::PLANE_DIST) / [`tol::NORMAL_DIRECTION`](crate::tol::NORMAL_DIRECTION).
    FacesNotCoplanar,
    /// `merge_faces` on a boundary edge (only one face).
    BoundaryEdge,
    /// `merge_faces` where both sides are the same face: dissolving the edge
    /// would leave a non-manifold or punctured result.
    SameFaceOnBothSides,
    /// `merge_faces` on faces that share TWO OR MORE disconnected edge
    /// chains (a bridge/dogbone adjacency): dissolving everything shared
    /// would need the merged boundary rebuilt as outer + hole loops, which
    /// the merge does not build yet. Refused, not guessed.
    SharedChainDisconnected,
    /// `merge_faces` where the shared chain covers one face's ENTIRE outer
    /// boundary (a disk filling part of its neighbor's ring): dissolving it
    /// is `merge_inner_face`'s sub-face surgery, not an edge-chain merge.
    /// Refused, not guessed.
    SharedChainCoversBoundary,
    /// `split_face_inner`: a loop vertex is not strictly inside the face (it lies
    /// on/outside the outer boundary or inside a hole). v1 imprints only loops
    /// strictly interior to the face.
    LoopNotStrictlyInside {
        /// Index of the offending loop vertex.
        index: usize,
    },
    /// `split_face_inner`: the loop crosses itself.
    LoopSelfIntersects,
    /// `split_face_inner_with_curve`: the supplied analytic circle claim does
    /// not describe the loop — a degenerate radius, or a loop vertex not
    /// within tolerance of `radius` from `center`. The kernel never fits a
    /// circle to the points (no silent repair, DEVELOPMENT.md rule 4); the
    /// caller must supply the circle the vertices actually lie on.
    CurveClaimOffLoop,
    /// `merge_inner_face`: the face is not an imprinted sub-face (its boundary is
    /// not a single closed loop twinned entirely with one parent's hole loop).
    NotAnInnerFace,
    /// `transform_sub_face`: the transform does not map the parent face's
    /// plane onto itself as a similarity — it tilts or lifts the imprint
    /// off its face, scales or shears it non-uniformly, or is singular. A
    /// map that turns the normal over but keeps the plane (a mirror across
    /// the face's own plane, a point reflection through a point of it) is
    /// accepted: an imprint slides, turns, scales, and mirrors ON the face
    /// it was drawn on.
    NotInPlane,
    /// `transform_sub_face`: a hole of the imprint is not itself a flat
    /// nested imprint (a boss or recess was raised inside it), so the loop
    /// cannot move without dragging solid walls along. Flatten or undo the
    /// boss first.
    NestedNotFlat,
    /// The edge is not a chord: a single connected run of edges between two
    /// coplanar, identically painted faces that covers neither face's whole
    /// boundary. (Kept for the refusal-code contract; the drafting engine
    /// moves drawing on faces without it.)
    NotAChord,
    /// The operation's result failed topology validation. The object is left
    /// exactly as it was (strong guarantee). This is the release-safe backstop:
    /// the debug validator (`check_invariants`) is compiled out of release
    /// builds, so a cut that would corrupt topology (e.g. a near-degenerate
    /// path from a noisy UI snap) is refused here with a typed error rather
    /// than committing invalid geometry that panics on a later access.
    WouldCorrupt,
}

/// Typed failures of boolean combination.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BooleanError {
    /// An operand is not watertight; booleans are volume algebra and need
    /// volumes.
    OperandNotSolid {
        /// Which operand.
        which: Operand,
    },
    /// The exact result is empty (disjoint intersect, total subtract). An
    /// "empty Object" does not exist; the caller decides what emptiness
    /// means.
    EmptyResult,
    /// The frame-mapping transform is singular.
    SingularTransform,
    /// The frame-mapping transform would leave a face of the second
    /// operand off its plane: rounding far from the origin, where a face
    /// flat before the map cannot stay flat after it
    /// ([`crate::TransformError::FaceNotFlat`], whose code and meaning it
    /// shares). Nothing about the solids' contact; moving the operands
    /// nearer the origin clears it. Distinct from
    /// [`BooleanError::OperandFaceNotFlat`], a face that is not flat to
    /// begin with.
    FaceNotFlat,
    /// Operands touch in a way with no manifold result: one solid of it
    /// would hold an edge between four faces. Refused rather than repaired;
    /// nudge or use a merge-group container instead. (A Union of solids that
    /// share only a line has a result, both side by side.)
    DegenerateContact,
    /// A face of an operand is not flat enough to cut, and could not be
    /// split into flat triangles through its own vertices where the cut
    /// reaches it. Imported geometry is flat only to the import tolerance
    /// ([`tol::IMPORT_PLANE_DIST`]); the boolean triangulates such a face
    /// where the other operand comes near it, and refuses, naming the
    /// face, when that fails. Nothing is moved to make the face flat
    /// (DEVELOPMENT.md rule 4).
    OperandFaceNotFlat {
        /// Which operand.
        which: Operand,
        /// The face, in that operand (for `b`, its own face id).
        face: FaceId,
    },
    /// The arrangement could not resolve where the operands meet: a seam
    /// or a face boundary would not imprint, a kept piece had no plane, the
    /// welded pieces did not form valid faces, or a face of the result
    /// would not be flat to the plane it carries. Unlike
    /// [`BooleanError::DegenerateContact`] this is not a verdict about how
    /// the solids touch; moving one slightly usually gives an answer.
    ArrangementFailed,
    /// The result would keep a face too thin to have a plane: narrower than
    /// [`tol::MIN_FACE_WIDTH`] (10 nm) and smaller than the area floor.
    /// The boolean merges pieces of its own cut narrower than
    /// [`tol::FEATURE_MIN`] into their neighbors ([`BooleanTidy`]), so
    /// this is raised only where that tidy could not give a valid solid and
    /// the untidied result is not one either; moving either operand by a
    /// hundredth of a millimeter clears it.
    ResultTooThin,
    /// Subtract removed no volume: the operands are disjoint or only touch
    /// (along a face, an edge, or a corner), so the result would be `a`
    /// unchanged. Refused rather than returned as a no-op that reads like a
    /// cut; move the cutter so it passes through `a`.
    NothingRemoved,
    /// An operand face is not planar within its object's tolerance. `at`:
    /// a point on the offending face.
    NonPlanarInput {
        /// A point on the offending face.
        at: Point3,
    },
    /// An operand face has (near-)zero area or a sub-tolerance edge. Model
    /// Health's "Remove degenerate faces" clears it. `at`: a point on it.
    DegenerateInput {
        /// A point on the offending face.
        at: Point3,
    },
}

/// What a boolean merged out of its own cut (DEVELOPMENT.md rule 4).
///
/// A cut through dense geometry leaves faces far narrower than anything a
/// person can see, print or measure where it passes near a vertex or an
/// edge. When the cut leaves a face narrower than [`tol::FEATURE_MIN`]
/// (0.1 µm), the boolean welds the points of its cut around it, moving
/// none farther than [`tol::TIDY_REACH`] and never changing an operand,
/// and counts what it did here. A tidy that cannot give a valid solid is
/// discarded for the untidied result, whose too-thin faces are counted
/// as `slivers_kept`. All zero (the default) when nothing was too thin.
/// Accumulates: each boolean adds to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BooleanTidy {
    /// Faces under [`tol::FEATURE_MIN`] the weld removed.
    pub slivers_merged: u32,
    /// Faces under [`tol::FEATURE_MIN`] the result still holds: left in
    /// place because the tidy fell back to the untidied result, or because
    /// the weld could not reach them.
    pub slivers_kept: u32,
    /// Distinct points the weld moved.
    pub points_moved: u32,
    /// The farthest any point moved (meters, at most
    /// [`tol::TIDY_REACH`]).
    pub max_move: f64,
    /// Faces split into flat triangles because a moved point left them
    /// bent past the result's planarity tolerance.
    pub faces_split: u32,
    /// One point per place the weld merged something, in the frame of the
    /// boolean's first operand: the first [`BooleanTidy::MAX_SITES`].
    pub sites: Vec<Point3>,
    /// How many such places there were.
    pub sites_total: u32,
    /// What the booleans moved in their second operands to make almost
    /// coplanar faces coplanar. Not part of what is reported: it is here to
    /// reach the callers that clean up after a boolean with segments or
    /// planes of the operands.
    pub(crate) snapped: crate::boolean::Snapped,
}

impl BooleanTidy {
    /// How many sites [`BooleanTidy::sites`] lists.
    pub const MAX_SITES: usize = 16;

    /// Whether anything was merged or kept, so there is something to
    /// report.
    pub fn is_empty(&self) -> bool {
        self.slivers_merged == 0 && self.slivers_kept == 0
    }

    /// Adds `other`'s counts to this one, its sites (moved by `to_frame`)
    /// after these up to [`BooleanTidy::MAX_SITES`].
    pub fn absorb(&mut self, other: &BooleanTidy, to_frame: &Transform) {
        self.slivers_merged += other.slivers_merged;
        self.slivers_kept += other.slivers_kept;
        self.points_moved += other.points_moved;
        self.max_move = self.max_move.max(other.max_move);
        self.faces_split += other.faces_split;
        for &p in &other.sites {
            if self.sites.len() < Self::MAX_SITES {
                self.sites.push(to_frame.apply_point(p));
            }
        }
        self.sites_total += other.sites_total;
        self.snapped.absorb(&other.snapped, to_frame);
    }
}

/// Typed failures of [`Object::slice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceError {
    /// The source object is not a watertight solid; there is no volume to cut.
    NotSolid,
    /// The cutting plane does not pass through the solid's interior (the whole
    /// object lies on one side, or only grazes the plane), so a cut would
    /// produce nothing on one side. Nothing is changed.
    PlaneMissesSolid,
    /// The cut is degenerate or tangent — coincident with an existing face, or
    /// grazing an edge/vertex with no transverse area. Refused, not repaired,
    /// exactly as booleans refuse [`BooleanError::DegenerateContact`].
    Degenerate,
}

/// An analytic surface reference under `transform` (map-or-drop): every
/// class maps under a similarity of scale `scale`
/// ([`SurfaceRef::mapped`](crate::topo::SurfaceRef::mapped)), and drops
/// otherwise.
pub(crate) fn map_surface(
    surface: Option<crate::topo::SurfaceRef>,
    transform: &Transform,
    scale: Option<f64>,
) -> Option<crate::topo::SurfaceRef> {
    match (surface, scale) {
        (Some(s), Some(scale)) => s.mapped(transform, scale),
        _ => None,
    }
}

/// A face's UV frame under `transform`: the frame that gives every moved
/// point the texture coordinate it had before the move, so a texture placed
/// on a face rides with the face (moved, turned, or scaled with it) instead
/// of staying where it was in space. With `transform` as `p -> L p + t`, the
/// mapped frame is `s' = L^-T s`, `u0' = u0 - s'·t` (likewise `t`, `v0`):
/// then `s'·(L p + t) + u0' = s·p + u0`. Exact for every invertible affine
/// map; a singular one (which `transformed_planes` refuses before any
/// caller gets here) leaves the frame as it was. An extreme stretch can
/// map a valid frame to one [`crate::material::UvFrame::is_valid`]
/// rejects; `transformed_planes` refuses that too
/// ([`TransformError::DegenerateTextureFrame`]), so no caller stores one.
fn map_uv_frame(
    frame: Option<crate::material::UvFrame>,
    transform: &Transform,
) -> Option<crate::material::UvFrame> {
    let f = frame?;
    let Ok(inv) = transform.inverse() else {
        return Some(f);
    };
    let m = inv.to_affine();
    // `L^-T g`: column j of `L^-1` dotted with `g`.
    let back = |g: Vec3| {
        Vec3::new(
            m[0] * g.x + m[4] * g.y + m[8] * g.z,
            m[1] * g.x + m[5] * g.y + m[9] * g.z,
            m[2] * g.x + m[6] * g.y + m[10] * g.z,
        )
    };
    let a = transform.to_affine();
    let t = Vec3::new(a[3], a[7], a[11]);
    let (s, tt) = (back(f.s), back(f.t));
    Some(crate::material::UvFrame::new(
        s,
        tt,
        f.u0 - s.dot(t),
        f.v0 - tt.dot(t),
    ))
}

/// A per-edge circle claim under `transform` (map-or-drop): the center maps
/// as a point and the radius scales under a similarity; dropped otherwise.
pub(crate) fn map_curve(
    curve: Option<crate::sketch::CurveGeom>,
    transform: &Transform,
    scale: Option<f64>,
) -> Option<crate::sketch::CurveGeom> {
    match (curve, scale) {
        (Some(crate::sketch::CurveGeom { center, radius }), Some(s)) => {
            Some(crate::sketch::CurveGeom {
                center: transform.apply_point(center),
                radius: radius * s,
            })
        }
        _ => None,
    }
}

/// Whether a curve claim's numbers are all finite. Every "claim must match
/// geometry" gate below is a `>` comparison against a distance, and any
/// comparison involving NaN is `false` — so a NaN or infinite center would
/// pass those gates and be committed as an edge's analytic claim. Checked
/// explicitly before them (the wasm boundary refuses the same input as a
/// request-shape error; this is the kernel's own rule, not a backstop).
pub(crate) fn curve_geom_is_finite(g: &crate::sketch::CurveGeom) -> bool {
    g.center.x.is_finite()
        && g.center.y.is_finite()
        && g.center.z.is_finite()
        && g.radius.is_finite()
}

impl std::fmt::Display for SliceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            SliceError::NotSolid => "slice requires a watertight solid",
            SliceError::PlaneMissesSolid => "cutting plane does not pass through the solid",
            SliceError::Degenerate => "cut is degenerate or tangent to the solid",
        };
        write!(f, "{msg}")
    }
}

impl std::error::Error for SliceError {}

impl std::fmt::Display for ExtrudeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtrudeError::DistanceTooSmall => {
                write!(f, "extrusion distance below tol::POINT_MERGE")
            }
            ExtrudeError::DegenerateGeometry => {
                write!(f, "extrusion produced degenerate or invalid geometry")
            }
        }
    }
}

impl std::error::Error for ExtrudeError {}

impl std::fmt::Display for FollowMeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            FollowMeError::EmptyPath => "follow-me path has no segments",
            FollowMeError::UnknownPathEdge => "a path edge handle is stale or from another sketch",
            FollowMeError::PathBranches => "path edges branch; the path must be a single chain",
            FollowMeError::PathDisconnected => "path edges form more than one chain",
            FollowMeError::PathSegmentTooShort => {
                "consecutive path points are within tol::POINT_MERGE"
            }
            FollowMeError::ProfileNotPerpendicular => {
                "profile plane is not perpendicular to the path where the sweep starts"
            }
            FollowMeError::PathDetachedFromProfile => {
                "path does not start on (or cross) the profile plane"
            }
            FollowMeError::PathReverses => {
                "adjacent path segments double back on each other (at or beyond the miter limit)"
            }
            FollowMeError::PathTooTight => {
                "path bends tighter than the profile is wide; the sweep would fold into itself"
            }
            FollowMeError::ProfileTooWideForCorner => {
                "a corner profile inside the loop reaches half a side it runs along; \
                 the sweep would fold into itself"
            }
            FollowMeError::ProfileCrossesAxis { .. } => {
                "profile crosses the lathe axis and cannot be revolved into one solid; \
                 revolve a one-sided profile instead"
            }
            FollowMeError::PartialSweepOnPole => {
                "a partial sweep cannot cut open a pole-closing lathe; \
                 sweep the full revolution or move the profile off the axis"
            }
            FollowMeError::SweepSelfIntersects => "swept solid would intersect itself",
            FollowMeError::SweepDegenerate => "sweep produced degenerate or invalid geometry",
            FollowMeError::TwistNeedsOpenPath => "twist and end scale need an open path",
        };
        write!(f, "{msg}")
    }
}

impl std::error::Error for FollowMeError {}

impl std::fmt::Display for PushPullError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            PushPullError::UnknownFace => "no such face in this object",
            PushPullError::ObjectNotSolid => "push/pull requires a watertight object",
            PushPullError::DistanceTooSmall => "push/pull distance below tol::POINT_MERGE",
            PushPullError::WouldVanish => "push/pull would remove all material",
            PushPullError::NonManifoldResult => "push/pull sweep has no manifold result",
            PushPullError::NotASubFace => "face is not the expected imprinted sub-face",
            PushPullError::RadiusVanishes => {
                "wall offset would shrink the cylinder radius to nothing"
            }
            PushPullError::WallNeighborNonPlanar => {
                "the move would bend a face touching the moved face off its plane"
            }
            PushPullError::TouchingHolesThrough => {
                "a push through here would make two holes touch along a line"
            }
        };
        write!(f, "{msg}")
    }
}

impl std::error::Error for PushPullError {}

impl std::fmt::Display for StickyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StickyError::UnknownFace => write!(f, "no such face in this object"),
            StickyError::UnknownEdge => write!(f, "no such edge in this object"),
            StickyError::PathTooShort => write!(f, "cut path needs at least two points"),
            StickyError::EndpointNotOnBoundary { which } => {
                write!(f, "path endpoint {which} is not on the face boundary")
            }
            StickyError::PointNotOnFace { index } => {
                write!(f, "path point {index} is not on the face")
            }
            StickyError::PathNotSimple => {
                write!(f, "cut path crosses itself or grazes the boundary")
            }
            StickyError::FacesNotCoplanar => {
                write!(
                    f,
                    "faces are not coplanar; dissolving the edge would bend them"
                )
            }
            StickyError::BoundaryEdge => write!(f, "cannot merge across a boundary edge"),
            StickyError::SameFaceOnBothSides => {
                write!(f, "edge has the same face on both sides")
            }
            StickyError::SharedChainCoversBoundary => {
                write!(
                    f,
                    "faces share an entire outer boundary; dissolve the sub-face instead"
                )
            }
            StickyError::SharedChainDisconnected => {
                write!(
                    f,
                    "faces share more than one separate run of edges; merging them is not supported"
                )
            }
            StickyError::LoopNotStrictlyInside { index } => {
                write!(f, "loop vertex {index} is not strictly inside the face")
            }
            StickyError::LoopSelfIntersects => write!(f, "loop crosses itself"),
            StickyError::CurveClaimOffLoop => {
                write!(f, "analytic circle claim does not match the loop vertices")
            }
            StickyError::NotAnInnerFace => {
                write!(f, "face is not an imprinted sub-face")
            }
            StickyError::NotInPlane => {
                write!(
                    f,
                    "transform is not a similarity that keeps the face's plane \
                     (an in-plane move, turn, scale, or mirror, with the normal \
                     kept or turned over)"
                )
            }
            StickyError::NestedNotFlat => {
                write!(
                    f,
                    "a hole of the imprint holds raised geometry, not a flat imprint"
                )
            }
            StickyError::NotAChord => {
                write!(f, "edge is not a chord between two coplanar faces")
            }
            StickyError::WouldCorrupt => {
                write!(f, "operation would produce invalid topology")
            }
        }
    }
}

impl std::error::Error for StickyError {}

/// Whether two rings hold the same positions up to reordering, each matched
/// within [`tol::POINT_MERGE`] — greedy pairwise, not sort-and-zip, since
/// round-trip noise near a coordinate boundary flips a lexicographic order.
fn same_ring_positions(a: &[Point3], b: &[Point3]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut unmatched: Vec<Point3> = b.to_vec();
    for p in a {
        let Some(i) = unmatched
            .iter()
            .position(|q| p.approx_eq(*q, tol::POINT_MERGE))
        else {
            return false;
        };
        unmatched.swap_remove(i);
    }
    true
}

impl std::fmt::Display for BooleanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BooleanError::OperandNotSolid { which } => {
                write!(
                    f,
                    "the {} boolean operand is not watertight",
                    which.ordinal()
                )
            }
            BooleanError::EmptyResult => write!(f, "boolean result is empty"),
            BooleanError::SingularTransform => {
                write!(f, "operand transform is singular")
            }
            BooleanError::FaceNotFlat => {
                write!(f, "operand transform would leave a face off its plane")
            }
            BooleanError::DegenerateContact => {
                write!(f, "operands touch degenerately; no manifold result exists")
            }
            BooleanError::OperandFaceNotFlat { which, .. } => {
                write!(
                    f,
                    "a face of the {} boolean operand is not flat enough to cut",
                    which.ordinal()
                )
            }
            BooleanError::ArrangementFailed => {
                write!(f, "the boolean could not resolve where the operands meet")
            }
            BooleanError::ResultTooThin => {
                write!(f, "the result would keep a face too thin to have a plane")
            }
            BooleanError::NothingRemoved => {
                write!(
                    f,
                    "subtract removed no volume; the operands are disjoint or only touch"
                )
            }
            BooleanError::NonPlanarInput { at } => {
                write!(f, "an operand face near {at:?} is not planar")
            }
            BooleanError::DegenerateInput { at } => {
                write!(f, "an operand face near {at:?} has no area")
            }
        }
    }
}

impl std::error::Error for BooleanError {}

// `DocumentError` is `Eq`. The positions a refusal carries are finite
// (taken from validated operand geometry), so equality is reflexive on
// every value a refusal holds.
impl Eq for BooleanError {}

impl Object {
    /// Bakes an affine `transform` into this object's geometry: every vertex is
    /// moved by `transform` and every face plane is remapped, in place: a
    /// plane that is its outer ring's refit becomes the mapped ring's refit,
    /// any other is mapped by the inverse-transpose rule
    /// ([`Transform::apply_plane_following_winding`]), and either falls
    /// back to the other when the face would not reopen on it from a file
    /// (a point off it beyond the planarity tolerance, or a plane the
    /// writer would not store).
    ///
    /// Topology is untouched — no element is added or removed — so all handles
    /// stay valid and the watertightness state is preserved. This is what
    /// move/rotate/scale commit, and how a boolean brings an operand into a
    /// shared frame.
    ///
    /// A reflection (determinant < 0, e.g. a negative scale) bakes like any
    /// other map: the geometry is mirrored and then every face is turned
    /// over (see [`Object::reverse_all_faces`]), because a reflection
    /// reverses every loop's winding and mapping vertices alone would leave
    /// an inside-out shell. Twin pairing, handles and per-face attributes
    /// are kept, so the solid stays right side out.
    ///
    /// Validated up front so the mutation is transactional (the strong
    /// guarantee): a singular linear part is [`TransformError::Singular`],
    /// refused before any vertex moves, so
    /// the object is never left half-transformed. A shrink that
    /// would leave some face too small for a saved file to recompute its
    /// plane (twice its area under 1e-12 m² and narrower than
    /// [`tol::MIN_FACE_WIDTH`](crate::tol::MIN_FACE_WIDTH), the
    /// [`crate::math::Plane::from_polygon`] rule) is singular at this
    /// geometry's scale and refused [`TransformError::Singular`] the same way, as is an
    /// invertible but extremely anisotropic map that squashes some face's
    /// plane to no direction when its mapped ring's refit will not do
    /// either. A map that would leave a face's texture frame
    /// degenerate (an extreme stretch) is
    /// [`TransformError::DegenerateTextureFrame`], refused the same way. A
    /// map that leaves some face with no plane it would reopen on, its
    /// points off both its mapped plane and its mapped ring's refit beyond
    /// the planarity tolerance (rounding, for a face far from the origin),
    /// is [`TransformError::FaceNotFlat`], refused the same way, as is one
    /// that leaves a face whose analytic surface maps along with no such
    /// plane that surface also agrees with.
    /// [`Object::check_transform`] answers the same question without
    /// moving anything.
    pub fn apply_transform(&mut self, transform: &Transform) -> Result<(), TransformError> {
        let planes = self.transformed_planes(transform)?;
        // Analytic surface references map under similarities (rotation ×
        // uniform scale — the maps that keep a cylinder a cylinder) and DROP
        // under anything else (map-or-drop, the true-curves design).
        let scale = transform.similarity_scale();
        self.texture_axes = self.texture_axes.moved(transform);
        // A dropped claim leaves soft seams (E1): mark them while the claims
        // that make an edge a seam or a tangent rail still exist.
        if scale.is_none() {
            crate::rederive::soften_before_claim_drop(self);
        }
        for v in self.vertices.values_mut() {
            v.position = transform.apply_point(v.position);
        }
        for (f, plane) in self.faces.values_mut().zip(planes) {
            f.plane = plane;
            f.surface = map_surface(f.surface, transform, scale);
            f.uv_frame = map_uv_frame(f.uv_frame, transform);
            // A blend tag rides with the claims: kept under a similarity,
            // dropped where a non-similarity drops them.
            if scale.is_none() {
                f.blend = None;
            }
        }
        // Per-edge analytic circle claims follow the same map-or-drop rule:
        // a similarity maps the center as a point and scales the radius; any
        // non-similarity drops the claim (an ellipse is not a circle).
        // `map_curve(None)` is `None`, so a mesh with no claimed edge (every
        // scan) leaves the edge table alone — and shared with any undo
        // snapshot of it (crate::shared).
        if self
            .edges
            .values()
            .any(|e| e.curve.is_some() || e.polygon.is_some())
        {
            for e in self.edges.values_mut() {
                e.curve = map_curve(e.curve, transform, scale);
                e.polygon = map_curve(e.polygon, transform, scale);
            }
        }
        // A reflection turns every face over, which the stored rings of a
        // blend record do not follow: the records are dropped then (the
        // blend tags stay, and Remove/Resize restore by derivation, as for
        // a file older than the records).
        let record_scale = scale.filter(|_| transform.determinant() > 0.0);
        self.transform_blend_records(transform, record_scale);
        if transform.determinant() < 0.0 {
            self.turn_faces_over_after_reflection();
        }
        self.check_invariants();
        Ok(())
    }

    /// Turns every face over after a reflection mapped the vertices, so the
    /// loops wind counter-clockwise seen from the outward normal again.
    fn turn_faces_over_after_reflection(&mut self) {
        let all: std::collections::BTreeSet<FaceId> = self.faces.keys().collect();
        self.reverse_faces(&all);
    }

    /// Whether [`Object::apply_transform`] would accept `transform`, without
    /// changing anything: `Ok` exactly when it would succeed, else the error
    /// it would return. Callers that transform several objects as one step
    /// check every one first, so a refusal never leaves some transformed.
    pub fn check_transform(&self, transform: &Transform) -> Result<(), TransformError> {
        self.transformed_planes(transform).map(|_| ())
    }

    /// The validation half of [`Object::apply_transform`]: every face's
    /// plane under `transform`, in face order, or the refusal. A singular
    /// linear part, a face ring too small afterwards
    /// for a saved file to recompute its plane, a texture frame the map
    /// squashes, or a face with no plane it would reopen on (neither its
    /// mapped plane nor its mapped ring's refit:
    /// [`TransformError::Singular`] when the mapped plane has no
    /// direction, else [`TransformError::FaceNotFlat`]) are all refused
    /// here, before any vertex moves. The last three are
    /// checked with the ring, so a session's replay bake skips them as it
    /// skips the ring.
    fn transformed_planes(&self, transform: &Transform) -> Result<Vec<Plane>, TransformError> {
        self.transformed_planes_impl(transform, true)
    }

    /// Every face's plane under `transform`, in face order, as the plane
    /// stored next to its mapped (not yet turned over) loop.
    ///
    /// Each face has two candidates: the refit of its mapped outer ring
    /// ([`crate::serialize::outer_ring_plane`]) and its plane mapped
    /// ([`Transform::apply_plane_following_winding_near`] through its first
    /// outer vertex, so rounding far from the origin stays at the scale of
    /// the face). A face whose plane is its ring's refit (bit for bit)
    /// tries the refit first, so it keeps that property and a file still
    /// omits its plane; any other face (one carrying a plane from
    /// elsewhere, such as a boolean piece on its source face's plane)
    /// tries its mapped plane first. With `reopen_check`, the face takes
    /// the first candidate it would reopen on from a file
    /// ([`crate::serialize::face_plane_reopens`]: every mapped boundary
    /// point within the planarity tolerance, and a plane the writer
    /// stores) and that its mapped analytic surface, if it keeps one,
    /// agrees with ([`crate::surface::validate_face_claim`]); with
    /// neither, the map is refused, [`TransformError::Singular`]
    /// when the mapped plane has no direction and
    /// [`TransformError::FaceNotFlat`] otherwise. Without it (a session's
    /// replay bake) the face takes the first candidate that exists, one
    /// holding every mapped point preferred.
    fn transformed_planes_impl(
        &self,
        transform: &Transform,
        reopen_check: bool,
    ) -> Result<Vec<Plane>, TransformError> {
        // `inverse()` fails when the linear part is singular or any entry of
        // the pose or its inverse is not finite. A negative
        // determinant is accepted: `apply_transform` turns the faces over.
        transform.inverse()?;
        let reflects = transform.determinant() < 0.0;
        let tol = self.planarity_tol;
        // The claims ride along under a similarity (`apply_transform`), and
        // the validator holds each to its face's plane and points.
        let scale = transform.similarity_scale();
        let mut claim_points: Vec<Point3> = Vec::new();
        let mut planes = Vec::with_capacity(self.faces.len());
        let mut old_ring: Vec<Point3> = Vec::new();
        let mut ring: Vec<Point3> = Vec::new();
        let mut holes: Vec<Point3> = Vec::new();
        for face in self.faces.values() {
            old_ring.clear();
            old_ring.extend(self.loop_positions(face.outer_loop));
            ring.clear();
            ring.extend(old_ring.iter().map(|&p| transform.apply_point(p)));
            holes.clear();
            holes.extend(
                face.inner_loops
                    .iter()
                    .flat_map(|&l| self.loop_positions(l))
                    .map(|p| transform.apply_point(p)),
            );
            // The refit a file gives the face once it is turned over (a
            // reflection runs the loop the other way), stated for the loop
            // as mapped: `apply_transform` flips it back exactly.
            let imported = tol > crate::tol::PLANE_DIST;
            let refit = if reflects {
                let reversed: Vec<Point3> = ring.iter().rev().copied().collect();
                crate::serialize::outer_ring_plane(&reversed, imported).map(|p| p.flipped())
            } else {
                crate::serialize::outer_ring_plane(&ring, imported)
            };
            if reopen_check {
                if refit.is_err() {
                    return Err(TransformError::Singular);
                }
                // A valid texture frame must stay valid: the map is
                // refused rather than smearing the face's picture. (A
                // frame already invalid on arrival is not this map's
                // doing and rides along as it is.)
                if let Some(f) = face.uv_frame
                    && f.is_valid()
                    && !map_uv_frame(Some(f), transform).is_some_and(|m| m.is_valid())
                {
                    return Err(TransformError::DegenerateTextureFrame);
                }
            }
            let points = || ring.iter().chain(&holes).copied();
            let derived = crate::serialize::outer_ring_plane(&old_ring, imported)
                .is_ok_and(|p| p.same_bits(&face.plane));
            // Winding-following on purpose: each plane is stored next to
            // its mapped loop, and under a reflection `apply_transform`
            // then turns face, plane and loop over together, which lands
            // the plane on the outward side.
            let mapped = transform.apply_plane_following_winding_near(&face.plane, old_ring[0]);
            // The candidates, best first: a face on its ring's refit stays
            // on the mapped ring's refit, any other keeps its own plane
            // mapped; either falls back to the other.
            let candidates = if derived {
                [refit.as_ref().ok().copied(), mapped.as_ref().ok().copied()]
            } else {
                [mapped.as_ref().ok().copied(), refit.as_ref().ok().copied()]
            };
            // A face's analytic surface, mapped as `apply_transform` maps
            // it, must agree with the plane the face takes: the validator
            // (and a file's reader) hold the claim's axis parallel to that
            // plane. Far from the origin the ring's refit tilts by its
            // vertices' rounding over the width of a narrow facet, past
            // what a cylinder wall allows, while the mapped plane keeps the
            // exact turn of the normal; so a claimed face takes the first
            // candidate its claim also holds on.
            let claim = map_surface(face.surface, transform, scale);
            if claim.is_some() {
                claim_points.clear();
                claim_points.extend(points());
            }
            let claim_holds = |plane: &Plane| {
                claim.is_none_or(|c| {
                    crate::surface::validate_face_claim(&c, plane, &claim_points, tol)
                })
            };
            let plane = if let Ok(refit) = &refit
                && reopen_check
            {
                // The first plane the face reopens on from a file: one the
                // writer stores, holding every mapped point (and the
                // face's mapped claim).
                let reopens =
                    |c: &Plane| crate::serialize::face_plane_reopens(c, refit, points(), tol);
                let found = candidates
                    .into_iter()
                    .flatten()
                    .find(|c| reopens(c) && claim_holds(c));
                match (found, &mapped) {
                    (Some(plane), _) => plane,
                    (None, Err(_)) => return Err(TransformError::Singular),
                    (None, Ok(_)) => return Err(TransformError::FaceNotFlat),
                }
            } else {
                // A replay bake: the first candidate that exists, one that
                // holds the mapped points (and the mapped claim) preferred.
                let holds = |plane: &Plane| points().all(|p| plane.signed_distance(p).abs() <= tol);
                let mut existing = candidates.into_iter().flatten();
                let first = existing.clone().next();
                let both = existing.clone().find(|c| holds(c) && claim_holds(c));
                match both.or_else(|| existing.find(holds)).or(first) {
                    Some(plane) => plane,
                    None => return Err(mapped.err().unwrap_or(TransformError::Singular)),
                }
            };
            planes.push(plane);
        }
        Ok(planes)
    }

    /// Bakes a SIMILARITY (rotation, translation, uniform scale — a
    /// component session's pose) whose forward use was already checked:
    /// [`Object::apply_transform`] without the reopen-limit ring check, so
    /// a replay that re-enters an accepted state, or the "as if closed"
    /// view a mid-session save serializes, never fails on a face at the
    /// limit to the last rounding. The user-facing session open and close
    /// run the full [`Object::check_transform`] first and refuse typed.
    ///
    /// A similarity with a non-singular determinant (at least 1e-12, so a
    /// scale of at least 1e-4) maps every plane to one with a direction, so
    /// this cannot fail for one; a reflecting pose turns every face over as
    /// [`Object::apply_transform`] does. It panics on
    /// anything else (a caller bug — the pose was validated a similarity
    /// when the session opened).
    pub(crate) fn apply_session_pose(&mut self, pose: &Transform) {
        let planes = self
            .transformed_planes_impl(pose, false)
            .expect("a non-singular similarity maps every plane");
        for v in self.vertices.values_mut() {
            v.position = pose.apply_point(v.position);
        }
        let scale = pose.similarity_scale();
        self.texture_axes = self.texture_axes.moved(pose);
        for (f, plane) in self.faces.values_mut().zip(planes) {
            f.plane = plane;
            f.surface = map_surface(f.surface, pose, scale);
            f.uv_frame = map_uv_frame(f.uv_frame, pose);
            if scale.is_none() {
                f.blend = None;
            }
        }
        for e in self.edges.values_mut() {
            e.curve = map_curve(e.curve, pose, scale);
            e.polygon = map_curve(e.polygon, pose, scale);
        }
        // Records drop under a reflection (see `apply_transform`).
        let record_scale = scale.filter(|_| pose.determinant() > 0.0);
        self.transform_blend_records(pose, record_scale);
        if pose.determinant() < 0.0 {
            self.turn_faces_over_after_reflection();
        }
        self.check_invariants();
    }

    /// Whether [`Object::apply_session_pose`] through `pose` drops this
    /// object's blend records: it has some, and `pose` reflects, which the
    /// records do not follow. Baking back through the inverse does not
    /// bring them back, so whoever must restore the object keeps a copy.
    pub(crate) fn session_pose_drops_records(&self, pose: &Transform) -> bool {
        !self.blend_records.is_empty()
            && pose
                .similarity_scale()
                .filter(|_| pose.determinant() > 0.0)
                .is_none()
    }

    /// Rewrites every material reference — each face's own and the
    /// object-level base — through `f`, in place. This is the palette remap
    /// of a cross-document copy (a library insert/extract,
    /// `Document::insert_document` / `Document::extract_item`): the palette
    /// the copy lands in hands out different [`MaterialId`]s than the one it
    /// came from, and a stale generational id from a foreign slotmap must
    /// never survive into this document. Topology and geometry are untouched.
    pub(crate) fn remap_materials(&mut self, f: &dyn Fn(MaterialId) -> MaterialId) {
        for face in self.faces.values_mut() {
            face.material = face.material.map(f);
            face.back_material = face.back_material.map(f);
        }
        self.default_material = self.default_material.map(f);
        // The paint of faces a blend consumed lives in its record until the
        // blend is removed. The record table is copy-on-write: an empty
        // one is not written.
        if self.blend_records.is_empty() {
            return;
        }
        for rec in self.blend_records.values_mut() {
            for face in &mut rec.consumed {
                face.attrs.material = face.attrs.material.map(f);
                face.attrs.back_material = face.attrs.back_material.map(f);
            }
        }
    }

    /// The materials the object's blend records carry (the paint of faces a
    /// blend consumed, which comes back when the blend is removed): part of
    /// what the object references, alongside its faces and default.
    pub(crate) fn blend_record_materials(&self) -> Vec<MaterialId> {
        self.blend_records
            .values()
            .flat_map(|r| r.consumed.iter())
            .flat_map(|f| f.attrs.material.into_iter().chain(f.attrs.back_material))
            .collect()
    }

    /// Forgets material `id` wherever a blend record carries it (the face
    /// comes back unpainted): the slots cleared, as (blend, index into the
    /// record's consumed faces, back paint), so a replay can put them back
    /// with [`Object::set_blend_record_material`].
    pub(crate) fn clear_blend_record_material(
        &mut self,
        id: MaterialId,
    ) -> Vec<(BlendId, usize, bool)> {
        let mut cleared = Vec::new();
        // The record table is copy-on-write: write it only when some record
        // carries `id`.
        let carries = self.blend_records.values().any(|r| {
            r.consumed
                .iter()
                .any(|f| f.attrs.material == Some(id) || f.attrs.back_material == Some(id))
        });
        if !carries {
            return cleared;
        }
        for (&blend, rec) in self.blend_records.iter_mut() {
            for (i, face) in rec.consumed.iter_mut().enumerate() {
                if face.attrs.material == Some(id) {
                    face.attrs.material = None;
                    cleared.push((blend, i, false));
                }
                if face.attrs.back_material == Some(id) {
                    face.attrs.back_material = None;
                    cleared.push((blend, i, true));
                }
            }
        }
        cleared
    }

    /// Sets the paint of one blend-record slot (the replay of
    /// [`Object::clear_blend_record_material`]); a slot that no longer
    /// exists is skipped.
    pub(crate) fn set_blend_record_material(
        &mut self,
        slot: (BlendId, usize, bool),
        material: Option<MaterialId>,
    ) {
        let (blend, i, back) = slot;
        if !self
            .blend_records
            .get(&blend)
            .is_some_and(|r| i < r.consumed.len())
        {
            return;
        }
        if let Some(face) = self
            .blend_records
            .get_mut(&blend)
            .and_then(|r| r.consumed.get_mut(i))
        {
            if back {
                face.attrs.back_material = material;
            } else {
                face.attrs.material = material;
            }
        }
    }

    /// The birth of every solid: sweeps a closed [`Profile`] by `distance`
    /// along its plane normal (negative = against the normal) into a discrete
    /// watertight Object.
    ///
    /// This is what makes the modeler solids-first: the user draws a closed
    /// region and pulls; the kernel answers with a solid, never a face soup.
    ///
    /// Geometry produced: a cap on the profile plane wound to face *against*
    /// the sweep direction, a translated cap facing *along* it, one quad wall
    /// per boundary edge (outer walls face outward, hole walls inward —
    /// holes become tunnels; caps over holed profiles are faces with inner
    /// loops). Result is `Watertight` by construction and validator-checked.
    /// A profile with `h` holes yields a genus-`h` solid; note the caps are
    /// then annuli, not disks, so the plain `V - E + F = 2 - 2h` does NOT
    /// hold — the invariant is Euler–Poincaré with hole loops counted:
    /// `V - E + F - H = 2(S - G)` where `H` = total inner loops across
    /// faces, `S` = shells, `G` = genus sum.
    ///
    /// # Errors
    /// [`ExtrudeError::DistanceTooSmall`] if |`distance`| <
    /// [`tol::POINT_MERGE`](crate::tol::POINT_MERGE). (Profile validity was settled at
    /// [`Profile::new`]; invalid profiles cannot reach this function.)
    pub fn from_extrusion(profile: &Profile, distance: f64) -> Result<Object, ExtrudeError> {
        if distance.abs() < crate::tol::POINT_MERGE {
            return Err(ExtrudeError::DistanceTooSmall);
        }

        let normal = profile.plane().normal();
        let sweep = normal * distance;

        let outer = profile.outer();
        let holes = profile.holes();
        let n_outer = outer.len();

        // Collect hole sizes for index arithmetic.
        let hole_sizes: Vec<usize> = holes.iter().map(|h| h.len()).collect();
        let total_hole_verts: usize = hole_sizes.iter().sum();
        let total_near = n_outer + total_hole_verts;

        // Build the flat positions array:
        //   [0..n_outer)                   near outer vertices
        //   [n_outer..total_near)          near hole vertices (holes concatenated)
        //   [total_near..total_near+n_outer)  far outer vertices
        //   [total_near+n_outer..)         far hole vertices
        let mut positions: Vec<Point3> = Vec::with_capacity(total_near * 2);
        for &p in outer {
            positions.push(p);
        }
        for hole in holes {
            for &p in hole {
                positions.push(p);
            }
        }
        for &p in outer {
            positions.push(p + sweep);
        }
        for hole in holes {
            for &p in hole {
                positions.push(p + sweep);
            }
        }

        // Index helper: start index of hole i in the near layer.
        let hole_near_start: Vec<usize> = {
            let mut starts = Vec::with_capacity(holes.len());
            let mut acc = n_outer;
            for &sz in &hole_sizes {
                starts.push(acc);
                acc += sz;
            }
            starts
        };
        // Far layer starts total_near positions later.

        // We'll collect (outer_loop_indices, inner_loop_index_lists, plane,
        // surface) tuples for from_faces_with_holes. `surface` is the wall's
        // analytic cylinder when its profile edge came from a curve chain
        // with geometry (the true-curves design); caps carry None.
        #[allow(clippy::type_complexity)]
        let mut face_specs: Vec<(
            Vec<usize>,
            Vec<Vec<usize>>,
            Plane,
            Option<crate::topo::SurfaceRef>,
        )> = Vec::new();
        // A wall facet's cylinder: axis = the sweep direction through the
        // profile curve's center, radius = the curve's radius. Each wall
        // keeps it only where its own vertices lie on it (verify-or-drop,
        // as the other cylinder stampers do).
        let wall_surface = |g: crate::sketch::CurveGeom| crate::topo::SurfaceRef::Cylinder {
            axis_point: g.center,
            axis: normal,
            radius: g.radius,
        };

        // ---- near cap -------------------------------------------------------
        // Faces -normal (away from sweep for positive distance).
        // For positive distance, near cap faces -normal so outer loop is the
        // outer profile vertices reversed (making it CCW seen from -normal).
        // Inner loops: hole indices reversed too.
        let near_cap_plane = {
            // Near cap plane: same as profile plane but with inverted normal.
            // Build from the reversed outer boundary.
            let rev_outer: Vec<Point3> = outer.iter().rev().copied().collect();
            crate::serialize::own_ring_plane(
                &rev_outer,
                &positions[n_outer..total_near],
                crate::tol::PLANE_DIST,
            )
            .map_err(|_| ExtrudeError::DegenerateGeometry)?
        };

        let near_outer_reversed: Vec<usize> = (0..n_outer).rev().collect();

        let near_inner_loops: Vec<Vec<usize>> = holes
            .iter()
            .enumerate()
            .map(|(i, hole)| {
                let start = hole_near_start[i];
                // Reverse hole boundary for inner loop on near cap.
                (0..hole.len()).rev().map(|k| start + k).collect()
            })
            .collect();

        face_specs.push((near_outer_reversed, near_inner_loops, near_cap_plane, None));

        // ---- far cap --------------------------------------------------------
        // Faces +normal (along sweep direction).
        // Outer loop same winding as profile outer, translated by sweep.
        let far_outer: Vec<usize> = (0..n_outer).map(|i| total_near + i).collect();

        let far_inner_loops: Vec<Vec<usize>> = holes
            .iter()
            .enumerate()
            .map(|(i, hole)| {
                let start = total_near + hole_near_start[i];
                (0..hole.len()).map(|k| start + k).collect()
            })
            .collect();

        // Far cap plane: same normal as profile, but offset by sweep.
        let far_cap_plane = {
            let far_outer_pts: Vec<Point3> =
                (0..n_outer).map(|i| positions[total_near + i]).collect();
            crate::serialize::own_ring_plane(
                &far_outer_pts,
                &positions[total_near + n_outer..],
                crate::tol::PLANE_DIST,
            )
            .map_err(|_| ExtrudeError::DegenerateGeometry)?
        };

        face_specs.push((far_outer, far_inner_loops, far_cap_plane, None));

        // ---- outer walls ----------------------------------------------------
        // For edge (a, b) in the outer loop (CCW from +normal), the wall quad
        // is [a_near, b_near, b_far, a_far] which faces outward.
        for k in 0..n_outer {
            let a_near = k;
            let b_near = (k + 1) % n_outer;
            let a_far = total_near + a_near;
            let b_far = total_near + b_near;
            let wall_pts = [
                positions[a_near],
                positions[b_near],
                positions[b_far],
                positions[a_far],
            ];
            let wall_plane =
                crate::serialize::own_ring_plane(&wall_pts, &[], crate::tol::PLANE_DIST)
                    .map_err(|_| ExtrudeError::DegenerateGeometry)?;
            face_specs.push((
                vec![a_near, b_near, b_far, a_far],
                vec![],
                wall_plane,
                profile
                    .outer_curve(k)
                    .map(wall_surface)
                    .filter(|s| cylinder_claim_holds(&wall_pts, &wall_plane, s)),
            ));
        }

        // ---- hole walls -----------------------------------------------------
        // For edge (a, b) in a hole loop (CW from +normal), the wall quad
        // [a_near, b_near, b_far, a_far] faces inward (correct for a tunnel).
        for (i, hole) in holes.iter().enumerate() {
            let n_hole = hole.len();
            let near_start = hole_near_start[i];
            let far_start = total_near + near_start;
            for k in 0..n_hole {
                let a_near = near_start + k;
                let b_near = near_start + (k + 1) % n_hole;
                let a_far = far_start + k;
                let b_far = far_start + (k + 1) % n_hole;
                let wall_pts = [
                    positions[a_near],
                    positions[b_near],
                    positions[b_far],
                    positions[a_far],
                ];
                let wall_plane =
                    crate::serialize::own_ring_plane(&wall_pts, &[], crate::tol::PLANE_DIST)
                        .map_err(|_| ExtrudeError::DegenerateGeometry)?;
                face_specs.push((
                    vec![a_near, b_near, b_far, a_far],
                    vec![],
                    wall_plane,
                    profile
                        .hole_curve(i, k)
                        .map(wall_surface)
                        .filter(|s| cylinder_claim_holds(&wall_pts, &wall_plane, s)),
                ));
            }
        }

        // The construction above winds outward for a sweep ALONG the normal.
        // For a negative distance the solid sits on the other side of the
        // profile plane, so every loop must flip or the result is a
        // consistently inside-out shell — twin pairing and the validator
        // cannot see that; the signed-volume specs can.
        if distance < 0.0 {
            face_specs = face_specs
                .into_iter()
                .map(|(outer_idx, inner_lists, _plane, surface)| {
                    let rev_outer: Vec<usize> = outer_idx.into_iter().rev().collect();
                    let rev_inners: Vec<Vec<usize>> = inner_lists
                        .into_iter()
                        .map(|l| l.into_iter().rev().collect())
                        .collect();
                    let pts: Vec<Point3> = rev_outer.iter().map(|&i| positions[i]).collect();
                    let hole_pts: Vec<Point3> =
                        rev_inners.iter().flatten().map(|&i| positions[i]).collect();
                    let plane =
                        crate::serialize::own_ring_plane(&pts, &hole_pts, crate::tol::PLANE_DIST)
                            .map_err(|_| ExtrudeError::DegenerateGeometry)?;
                    Ok((rev_outer, rev_inners, plane, surface))
                })
                .collect::<Result<Vec<_>, ExtrudeError>>()?;
        }

        // Freshly extruded faces take the default material and no UV frame.
        let face_specs: Vec<_> = face_specs
            .into_iter()
            .map(|(outer, inners, plane, surface)| {
                (outer, inners, plane, None, None, surface, AttrDict::new())
            })
            .collect();
        let mut obj = Object::from_faces_with_holes(&positions, &face_specs);
        // E1: the vertical seam between two walls swept from one smooth
        // analytic-less chain (a circle stretched before it was extruded) is
        // soft, so the wall shades as the curve the user drew. A chain with
        // an analytic record needs no mark: its walls share a cylinder.
        let mut soft_pairs: Vec<(usize, usize)> = Vec::new();
        for j in 0..n_outer {
            let prev = (j + n_outer - 1) % n_outer;
            if let (Some(a), Some(b)) = (profile.outer_smooth(prev), profile.outer_smooth(j))
                && a == b
            {
                soft_pairs.push((j, total_near + j));
            }
        }
        for (i, hole) in holes.iter().enumerate() {
            let n_hole = hole.len();
            for k in 0..n_hole {
                let prev = (k + n_hole - 1) % n_hole;
                if let (Some(a), Some(b)) =
                    (profile.hole_smooth(i, prev), profile.hole_smooth(i, k))
                    && a == b
                {
                    let near = hole_near_start[i] + k;
                    soft_pairs.push((near, total_near + near));
                }
            }
        }
        mark_soft_edges(&mut obj, &soft_pairs);
        // Note: extrusion stamps side-wall FACES with `SurfaceRef` (above) but
        // does NOT stamp cap EDGES with the profile's circle. A cap whose
        // outer loop is a circle can only be pushed *through* into the
        // opposing cap of the same prism, which vanishes it; any reachable
        // "push a circular face through" is the imprinted disk sub-face, whose
        // edges the imprint stamps directly. Cap-edge stamping is therefore
        // omitted (it would serve no reachable case and carries a far-cap
        // center trap) — the true-curves design, playtest fix C3.

        // A valid Profile should always yield a valid solid; if the sweep
        // nonetheless produced invalid topology, return a typed error rather
        // than tripping the debug-only validator panic at the WASM boundary.
        obj.validate()
            .map_err(|_| ExtrudeError::DegenerateGeometry)?;
        Ok(obj)
    }

    /// Follow Me — the birth of a *swept* solid (the follow-me design):
    /// carries a closed [`Profile`] along a polyline `path` into a discrete
    /// watertight Object, mitering the profile at every path joint. This is
    /// [`Object::from_extrusion`]'s general sibling: a one-segment path
    /// yields the same prism an extrusion would.
    ///
    /// Geometry produced: the profile ring is stationed on its own plane,
    /// then carried onto each joint's miter plane (bisector normal) by
    /// projecting every ring vertex along the incoming segment direction —
    /// which makes every wall quad planar by construction. One quad wall per
    /// profile boundary edge per path segment (outer walls face outward,
    /// hole walls inward — holes sweep into tunnels). An open path gets two
    /// caps (the profile itself at the start; the projected ring on the
    /// plane perpendicular to the last segment at the end); a `closed` path
    /// gets none — its final walls close onto the station-0 ring's own
    /// vertices, welding the seam with shared vertices, and the transported
    /// ring is verified to land back on the profile within
    /// [`tol::POINT_MERGE`](crate::tol::POINT_MERGE) first.
    ///
    /// Anchoring (design §2): the profile plane must be perpendicular to
    /// the path where the sweep starts — an open path's first (or last —
    /// the path is reversed then) segment; a closed path must have some
    /// segment perpendicular to the profile plane and crossed by it
    /// strictly between its endpoints (the path is rotated to start there,
    /// splitting the segment in two collinear halves). An open path whose
    /// matching end vertex is off the profile plane is not refused: the
    /// path is carried rigidly along its leave direction until that end
    /// lands on the plane (design §2a) — the sweep starts where the
    /// profile is and follows the path's shape, and any lateral offset is
    /// preserved as-is. The profile itself is never re-oriented (rule 4).
    /// A closed path may also seam at a CORNER the profile plane passes
    /// through square to one of its flanks (design §2b): outside the loop,
    /// the corner's wedge closes the seam; wholly inside it (a rebate drawn
    /// on a board's end face at a corner of the face it runs around), the
    /// ring is carried along that flank onto the corner's miter plane and
    /// the loop closes there — the solid the profile makes slid along the
    /// flank to mid-run. A profile on both sides of the corner refuses
    /// [`FollowMeError::PathTooTight`]; an inside one reaching half the
    /// length of a side it runs along refuses
    /// [`FollowMeError::ProfileTooWideForCorner`].
    ///
    /// A path vertex where the path runs straight on (both its segments
    /// plain — a face's rim gets one wherever an imprint ends on it) is no
    /// corner: it stays a station, its walls keeping the joint, unless that
    /// station folds the sweep, and then the sweep is retried once through
    /// the path's real corners only — sides are counted between those, and
    /// a fold that remains refuses as above.
    ///
    /// `path_curves` carries the path's per-segment analytic attribution —
    /// one entry per segment (`path.len() - 1` open, `path.len()` closed
    /// with the wrap segment last), or empty for an unattributed path. For
    /// a segment carrying a [`CurveGeom`](crate::sketch::CurveGeom),
    /// perpendicularity is measured against the DRAWN curve, not the facet
    /// chord: a chord deviates from the true tangent by half a facet angle
    /// (7.5° at the 24-facet floor — orders beyond any tolerance), which
    /// made radially-placed profiles on drawn circles (lathes)
    /// structurally impossible. A closed path accepts a profile plane that
    /// is *radial* to the crossed segment's circle (normal in the curve's
    /// plane, passing through its center), either crossing a facet
    /// mid-run — the station-0 plane then tilts from the chord by up to
    /// half a facet angle, sound because the wrap halves stay collinear so
    /// the seam transport still composes to the identity (design §1) — or
    /// passing through a facet VERTEX shared by two facets of the same
    /// curve, where the tangent is the chord bisector and the profile
    /// plane is exactly that joint's miter plane (the natural lathe seam).
    /// An open path measures its attributed end segment against the
    /// analytic tangent at the end vertex. Unattributed segments keep the
    /// chord rule unchanged.
    ///
    /// True-curves overlay (design §4): a profile edge carrying a
    /// [`CurveGeom`](crate::sketch::CurveGeom) sweeps, along each segment, a
    /// wall lying exactly on a right circular cylinder (axis = the segment
    /// direction through the transported curve center); each such wall is
    /// stamped [`SurfaceRef::Cylinder`](crate::topo::SurfaceRef) after the
    /// claim is verified against the validator's own predicates, and left
    /// unstamped if floating-point transport drifted (map-or-drop). Along a
    /// band of a drawn arc or circle the walls lie on surfaces of revolution
    /// about that arc's axis and are stamped the same way: a straight profile
    /// edge sweeps a cone (or a cylinder), an arc sweeps a torus, or a sphere
    /// when its center sits on the axis — pole triangles included. Walls
    /// swept around a free polyline turn stay honestly faceted. Cap edges
    /// carry no curve claims, matching extrusion.
    ///
    /// The result is validated, must be watertight, and is checked globally
    /// for self-intersection (no two faces contact away from their
    /// legitimately shared vertices/edges). Nothing pre-existing is mutated;
    /// the strong exception guarantee holds trivially.
    ///
    /// # Errors
    /// See [`FollowMeError`] (design §5); every failure returns before any
    /// commit. Path-chain errors (`EmptyPath` aside) are raised by the
    /// document-level resolution, not here.
    pub fn from_follow_me(
        profile: &Profile,
        path: &[Point3],
        closed: bool,
        path_curves: &[Option<crate::sketch::CurveGeom>],
    ) -> Result<Object, FollowMeError> {
        Self::from_follow_me_auto(
            profile,
            path,
            closed,
            path_curves,
            None,
            &SweepOptions::default(),
        )
    }

    /// [`Object::from_follow_me`], stopped after `stop_len` of arc length
    /// measured from the seam along the resolved path (design §10) — the
    /// partial sweep behind dragging a profile part-way along its path.
    /// The anchor rules are exactly `from_follow_me`'s; the sweep is then
    /// truncated where the stop lands (a cut plane perpendicular to the
    /// segment being cut, capped like any open end — a stop within
    /// [`tol::POINT_MERGE`](crate::tol::POINT_MERGE) of a joint truncates
    /// at the joint). A stop at or beyond the full path length is the
    /// full sweep, closed seam and all. A NEGATIVE stop sweeps |stop|
    /// the OTHER way around a closed loop (the drag direction; design
    /// §10a) — an open path has one direction from its seam and refuses,
    /// and a corner seam closes in one direction only and refuses through
    /// the anchor ladder. A stop of nothing at all
    /// (`<= POINT_MERGE`) is [`FollowMeError::EmptyPath`], and a NaN stop
    /// is [`FollowMeError::SweepDegenerate`]. A pole-closing
    /// lathe (a profile touching its revolution axis) cannot be cut open
    /// — the poles exist only in the closed revolution — and refuses
    /// [`FollowMeError::PartialSweepOnPole`].
    pub fn from_follow_me_to(
        profile: &Profile,
        path: &[Point3],
        closed: bool,
        path_curves: &[Option<crate::sketch::CurveGeom>],
        stop_len: f64,
    ) -> Result<Object, FollowMeError> {
        Self::from_follow_me_auto(
            profile,
            path,
            closed,
            path_curves,
            Some(stop_len),
            &SweepOptions::default(),
        )
    }

    /// Follow Me with twist and end scale (true-curves.md §5.2). Default
    /// options give exactly [`Object::from_follow_me`] /
    /// [`Object::from_follow_me_to`] (same bytes, claims included).
    /// Otherwise every placement Follow Me accepts (the anchor ladder,
    /// auto-orientation, stops) still applies, the path gains stations
    /// every 15° of twist (or `opts.stations` per segment), each station
    /// ring is turned by `twist · f` about the path direction and scaled by
    /// `1 + (end_scale − 1) · f` about the transported profile centroid (`f`
    /// the arc-length fraction), and the result is generated: planar caps,
    /// planar or triangulated band faces, soft seams inside the profile's
    /// curves and at inserted stations, no surface claims.
    ///
    /// # Errors
    /// Everything [`Object::from_follow_me`] raises, plus
    /// [`FollowMeError::TwistNeedsOpenPath`] for a closed path and
    /// [`FollowMeError::SweepDegenerate`] for a non-finite twist or scale,
    /// a scale at or under `POINT_MERGE`, `stations == Some(0)`, or a
    /// profile touching a circular path's axis.
    pub fn from_follow_me_with(
        profile: &Profile,
        path: &[Point3],
        closed: bool,
        path_curves: &[Option<crate::sketch::CurveGeom>],
        stop_len: Option<f64>,
        opts: SweepOptions,
    ) -> Result<Object, FollowMeError> {
        Self::from_follow_me_auto(profile, path, closed, path_curves, stop_len, &opts)
    }

    /// Auto-orientation (design §2c): a profile whose plane is nowhere
    /// perpendicular to the path is FOLDED into perpendicularity and the
    /// sweep retried exactly once, instead of refusing. Follow Me is an
    /// explicit manipulation like Rotate or Scale — orienting the swept
    /// copy is expected; the SOURCE profile (sketch region or face) is
    /// never touched. The fold never runs when the pipeline already
    /// succeeds, so every previously-legal placement keeps its
    /// bit-identical result, and a second failure surfaces that failure's
    /// own error untouched (a fold cannot fix a branch, a fold, or a
    /// detached closed path — only non-perpendicularity).
    fn from_follow_me_auto(
        profile: &Profile,
        path: &[Point3],
        closed: bool,
        path_curves: &[Option<crate::sketch::CurveGeom>],
        stop_len: Option<f64>,
        opts: &SweepOptions,
    ) -> Result<Object, FollowMeError> {
        // A vertex where the path runs straight on is no corner (an
        // imprint ending on a face's rim leaves one, #75). It stays a
        // station of the sweep — its walls keep the joint, as they always
        // have — unless that station is what folds the sweep: one sitting
        // inside a corner's miter span, nearer the corner than the profile
        // is wide, reads as a side too short for the profile where the
        // path runs straight on. Then the sweep reads the path through its
        // real corners only — every walk below (anchor candidates, the
        // corner seam and its sides, the fold, the stations, the advance
        // check) — and a real fold still refuses, now counted between
        // true corners.
        match Self::from_follow_me_on(profile, path, closed, path_curves, stop_len, opts) {
            Err(
                e @ (FollowMeError::PathTooTight
                | FollowMeError::ProfileTooWideForCorner
                | FollowMeError::PathReverses),
            ) => {
                let (straight, curves) = drop_straight_path_vertices(path, closed, path_curves);
                if straight.len() == path.len() {
                    return Err(e);
                }
                Self::from_follow_me_on(profile, &straight, closed, &curves, stop_len, opts)
            }
            r => r,
        }
    }

    /// The anchor ladder and auto-orientation of
    /// [`Object::from_follow_me_auto`] on one reading of the path.
    fn from_follow_me_on(
        profile: &Profile,
        path: &[Point3],
        closed: bool,
        path_curves: &[Option<crate::sketch::CurveGeom>],
        stop_len: Option<f64>,
        opts: &SweepOptions,
    ) -> Result<Object, FollowMeError> {
        let rungs = |profile: &Profile, snap: bool| -> Result<Object, FollowMeError> {
            // Anchor retry ladder (design §2d): walk candidates nearest-
            // first, stepping past one whose transport folds — a straddled
            // corner beside the profile must not shadow a clean crossing
            // farther along. The first candidate's own error is what
            // surfaces if every rung refuses.
            let mut first_err = None;
            for skip in 0..64usize {
                // A partial sweep checks only the walk up to its stop, so a
                // farther crossing can pass that check while the profile's
                // ring sits on the far side of a corner the walk never
                // reaches. Past the first rung, a partial sweep is taken only
                // where the same rung's whole sweep also clears the fold
                // checks; otherwise the rung refuses like a folding one.
                if skip > 0
                    && stop_len.is_some()
                    && let Err(
                        e @ (FollowMeError::PathTooTight
                        | FollowMeError::ProfileTooWideForCorner
                        | FollowMeError::PathReverses),
                    ) = Self::from_follow_me_impl(
                        profile,
                        path,
                        closed,
                        path_curves,
                        None,
                        stop_len,
                        skip,
                        opts,
                        snap,
                    )
                {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                    continue;
                }
                match Self::from_follow_me_impl(
                    profile,
                    path,
                    closed,
                    path_curves,
                    stop_len,
                    stop_len,
                    skip,
                    opts,
                    snap,
                ) {
                    Err(
                        e @ (FollowMeError::PathTooTight
                        | FollowMeError::ProfileTooWideForCorner
                        | FollowMeError::PathReverses),
                    ) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                    Err(FollowMeError::PathDetachedFromProfile) if skip > 0 => {
                        return Err(first_err.unwrap_or(FollowMeError::PathDetachedFromProfile));
                    }
                    r => return r,
                }
            }
            Err(first_err.unwrap_or(FollowMeError::PathTooTight))
        };
        // A closed sweep refused from the corner a hair away may still build
        // from where the profile is drawn: the whole ladder is walked again
        // there, so each rung's whole-sweep check above reads the same seam
        // as the rung. Where both refuse, a refusal of the drawn reading that
        // the caller retries on is the one that surfaces, so the retry is
        // never lost to the other reading's error.
        let ladder = |profile: &Profile| {
            rungs(profile, true).or_else(|e| {
                if closed {
                    rungs(profile, false).map_err(|drawn| match drawn {
                        FollowMeError::PathTooTight
                        | FollowMeError::ProfileTooWideForCorner
                        | FollowMeError::PathReverses => drawn,
                        _ => e,
                    })
                } else {
                    Err(e)
                }
            })
        };
        match ladder(profile) {
            Err(FollowMeError::ProfileNotPerpendicular) => {
                let Some(oriented) = orient_profile_to_path(profile, path, closed, path_curves)
                else {
                    return Err(FollowMeError::ProfileNotPerpendicular);
                };
                ladder(&oriented).map_err(|e| name_drawn_points(e, &oriented, profile))
            }
            // A whole closed sweep does not depend on where its seam sits.
            // A profile on a tangent joint whose ring straddles the joint
            // plane folds at either corner seam there; carried along the
            // adjacent straight to the straight's midpoint, the same section
            // seams mid-run and sweeps the same solid.
            Err(
                e @ (FollowMeError::PathTooTight
                | FollowMeError::ProfileTooWideForCorner
                | FollowMeError::PathReverses),
            ) if closed && stop_len.is_none() => {
                match carry_off_tangent_joint(profile, path, path_curves) {
                    Some(carried) => ladder(&carried).map_err(|_| e),
                    None => Err(e),
                }
            }
            r => r,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn from_follow_me_impl(
        profile: &Profile,
        path: &[Point3],
        closed: bool,
        path_curves: &[Option<crate::sketch::CurveGeom>],
        stop_len: Option<f64>,
        // The stop the closed-seam ranking reads (see the tangent-joint
        // preference below). Equal to `stop_len` except for the ladder's
        // whole-sweep check of a partial sweep's rung, which must rank the
        // candidates exactly as the partial sweep itself does.
        rank_stop: Option<f64>,
        skip_anchors: usize,
        opts: &SweepOptions,
        // Whether a profile a hair off a corner may still be carried onto
        // it. Off for the carried profile itself: a profile moves once.
        snap: bool,
    ) -> Result<Object, FollowMeError> {
        // Twist and end scale (true-curves.md §5.2): checked at entry; with
        // default options the plain pipeline runs untouched.
        let generated = !opts.is_default();
        if generated {
            if closed {
                return Err(FollowMeError::TwistNeedsOpenPath);
            }
            if !opts.twist.is_finite()
                || !opts.end_scale.is_finite()
                || opts.end_scale <= tol::POINT_MERGE
                || opts.stations == Some(0)
            {
                return Err(FollowMeError::SweepDegenerate);
            }
        }
        // A NaN stop is no length at all: every comparison the truncation
        // makes is false for it, so it is refused here, like a non-finite
        // twist or scale. Infinite stops keep their documented meaning.
        if stop_len.is_some_and(f64::is_nan) {
            return Err(FollowMeError::SweepDegenerate);
        }
        // A NEGATIVE stop (design §10a) sweeps |stop| the OTHER way from
        // the seam — the closed-loop drag direction. An open path has one
        // direction from its seam end; a reversed stop there is a sweep
        // of nothing.
        let reverse = stop_len.is_some_and(|s| s < 0.0);
        let stop_len = stop_len.map(f64::abs);
        if reverse && !closed {
            return Err(FollowMeError::EmptyPath);
        }
        let plane = profile.plane();
        let n = plane.normal();

        let min_pts = if closed { 3 } else { 2 };
        if path.len() < min_pts {
            return Err(FollowMeError::EmptyPath);
        }
        // Consecutive path points must be distinct (including a closed
        // path's wrap-around pair).
        let raw_segs = if closed { path.len() } else { path.len() - 1 };
        debug_assert!(
            path_curves.is_empty() || path_curves.len() == raw_segs,
            "path_curves must be empty or carry one entry per path segment"
        );
        let seg_curve = |k: usize| -> Option<crate::sketch::CurveGeom> {
            path_curves.get(k).copied().flatten()
        };
        for i in 0..raw_segs {
            if path[i].approx_eq(path[(i + 1) % path.len()], tol::POINT_MERGE) {
                return Err(FollowMeError::PathSegmentTooShort);
            }
        }

        // ---- pole closure (design §9) -----------------------------------
        // When the path is a drawn CIRCLE, transporting a radial profile
        // around it is a revolution about the circle's axis, so a profile
        // vertex that lands on the axis is a POLE — fixed by the revolution —
        // and the sweep closes into a single watertight shell (a sphere, a
        // goblet) rather than firing the historical PathTooTight. A profile
        // that CROSSES the axis is split to the half on one side first, so
        // the revolution single-covers instead of tracing the surface twice.
        // The split runs BEFORE anchoring on purpose: it moves the profile
        // centroid off the axis, which the nearest-anchor rule (§2) needs to
        // seam on the near side. A non-circular path recovers no axis, so its
        // would-be pole is not fixed and still refuses (unchanged).
        let split_owned;
        let (profile, pole_axis): (&Profile, Option<PoleAxis>) =
            match circular_path_axis(path, path_curves, closed) {
                Some(axis) if profile_plane_contains_axis(plane, &axis) => {
                    match split_profile_for_pole(profile, &axis)? {
                        Some(half) => {
                            split_owned = half;
                            (&split_owned, Some(axis))
                        }
                        None => (profile, Some(axis)),
                    }
                }
                _ => (profile, None),
            };

        // ---- anchor: fix station 0 to the profile plane (design §2) -----
        // `pts` is the working path: an open path oriented to leave the
        // profile plane from its matching end; a closed path rotated to
        // start at the profile plane's strict-interior crossing of a
        // perpendicular segment (split in two collinear halves) and
        // reversed if needed so the first segment leaves along +n.
        // A closed corner seam (design §2b) walks the corner twice — as
        // station 0 on the profile plane and as the final station on the
        // corner's own miter plane — with the wedge between them as the
        // wrap band. Set when the chosen anchor is a corner.
        let mut corner_seam = false;
        // `band_curves`: per-BAND analytic attribution of the working
        // path (design §7a) — the anchor arms carry the original
        // per-segment curves through rotation/reversal/split so the wall
        // stamps and soft joints downstream can ask what curve a band
        // belongs to. The corner wedge band is honestly None.
        let (pts, band_curves): (Vec<Point3>, Vec<Option<crate::sketch::CurveGeom>>) = if closed {
            let m = path.len();
            /// Where the seam sits on the rotated path.
            #[derive(Clone, Copy)]
            enum Anchor {
                /// Split segment `k` at this crossing point: the seam sits
                /// mid-run and the two collinear halves share the profile
                /// plane as their joint's station.
                Split(usize, Point3),
                /// Start at path vertex `k` — a facet vertex of a drawn
                /// curve whose tangent (the chord bisector) is the profile
                /// normal, so the profile plane IS that joint's miter
                /// plane and the seam closes exactly (design §1).
                Vertex(usize),
                /// Start at path vertex `vertex` — a genuine CORNER the
                /// profile plane passes through, perpendicular to one of
                /// its two flanks (design §2b). The seam ring sits on the
                /// profile plane; the corner's own miter plane becomes one
                /// extra station, and the dihedral wedge between the two —
                /// transported along the perpendicular flank's direction —
                /// closes the loop exactly (the ε → 0 limit of splitting
                /// that flank ever nearer the corner). `forward` records
                /// whether the perpendicular flank leaves the vertex in
                /// path order (true) or against it (the loop is then
                /// walked reversed).
                Corner { vertex: usize, forward: bool },
            }
            impl Anchor {
                /// The path segment/vertex index this seam sits at — the
                /// stable tiebreak when two candidates are equidistant.
                fn index(&self) -> usize {
                    match self {
                        Anchor::Split(k, _)
                        | Anchor::Vertex(k)
                        | Anchor::Corner { vertex: k, .. } => *k,
                    }
                }
            }
            // The profile's location on its own plane: the mean of its outer
            // ring vertices. The seam is anchored at the crossing NEAREST
            // this point (see the selection below), because the profile sits
            // right at its own seam.
            let profile_centroid = {
                let outer = profile.outer();
                let mut acc = Vec3::ZERO;
                for p in outer {
                    acc = acc + p.to_vec();
                }
                Point3::ORIGIN + acc / outer.len() as f64
            };
            // Every perpendicular/strictly-crossed candidate and its seam
            // point, gathered in path order — the nearest to the profile is
            // chosen after the scan, not the first one found.
            // The flag marks the curve-side corner of a TANGENT joint (an arc
            // meeting a straight square to the profile plane): the straight
            // offers the same seam point from its own scan, so the arc's
            // corner is kept only as a fallback the ladder reaches when the
            // straight's corner folds.
            let mut candidates: Vec<(Anchor, Point3, bool)> = Vec::new();
            let mut any_perp = false;
            // Whether path segment `j` is a straight (no curve attribution)
            // square to the profile plane: such a segment offers its own
            // corner seam at either end.
            let square_straight = |j: usize| -> Result<bool, FollowMeError> {
                if seg_curve(j).is_some() {
                    return Ok(false);
                }
                let d = (path[(j + 1) % m] - path[j])
                    .normalized()
                    .map_err(|_| FollowMeError::PathSegmentTooShort)?;
                Ok(n.dot(d).abs() >= 1.0 - tol::NORMAL_DIRECTION)
            };
            for k in 0..m {
                let a = path[k];
                let b = path[(k + 1) % m];
                let dir = (b - a)
                    .normalized()
                    .map_err(|_| FollowMeError::PathSegmentTooShort)?;
                let sd_a = plane.signed_distance(a);
                let sd_b = plane.signed_distance(b);
                if let Some(g) = seg_curve(k) {
                    // Curve-attributed facet (design §2): perpendicularity
                    // is measured against the DRAWN curve, not this chord —
                    // a chord deviates from the true tangent by half a
                    // facet angle, which made radial profiles (lathes)
                    // structurally impossible. The profile plane is
                    // perpendicular to the circle somewhere iff it is
                    // RADIAL: its normal lies in the curve's plane and it
                    // passes through the center.
                    let Ok(curve_normal) = dir.cross(a - g.center).normalized() else {
                        continue; // degenerate attribution: chord through the center
                    };
                    if n.dot(curve_normal).abs() > tol::NORMAL_DIRECTION
                        || plane.signed_distance(g.center).abs() > tol::PLANE_DIST
                    {
                        continue;
                    }
                    any_perp = true;
                    let on_this_curve = |j: usize| {
                        seg_curve(j).is_some_and(|gj| {
                            gj.center.approx_eq(g.center, tol::POINT_MERGE)
                                && (gj.radius - g.radius).abs() <= tol::POINT_MERGE
                        })
                    };
                    if sd_a.abs() <= tol::POINT_MERGE {
                        // The plane passes through this facet's start
                        // vertex. When the incoming facet belongs to the
                        // same curve, the vertex tangent is the chord
                        // bisector — the joint's miter normal — and the
                        // radial profile plane through the vertex is
                        // exactly that miter plane: a seam that closes
                        // identically. This is the natural lathe seam (the
                        // profile snapped onto a drawn rim vertex).
                        let prev = (k + m - 1) % m;
                        let same_curve = on_this_curve(prev);
                        if !same_curve {
                            // The curve ends here at a genuine corner, and
                            // the profile is square to the curve's tangent:
                            // a corner seam, as for a straight flank. At a
                            // tangent joint (the incoming straight is itself
                            // square to the profile plane and offers this
                            // same seam point from its own scan) it is the
                            // fallback.
                            let tangent = square_straight(prev)?;
                            candidates.push((
                                Anchor::Corner {
                                    vertex: k,
                                    forward: true,
                                },
                                a,
                                tangent,
                            ));
                        } else {
                            let d_prev = (a - path[prev])
                                .normalized()
                                .map_err(|_| FollowMeError::PathSegmentTooShort)?;
                            if let Ok(bisector) = (d_prev + dir).normalized()
                                && n.dot(bisector).abs() >= 1.0 - tol::NORMAL_DIRECTION
                            {
                                candidates.push((Anchor::Vertex(k), a, false));
                            }
                        }
                    } else if sd_b.abs() <= tol::POINT_MERGE {
                        // The plane passes through this facet's end vertex.
                        // Where the curve continues, the next facet's own
                        // start-vertex case above owns the seam; where the
                        // curve ends at a corner, it is a corner seam left
                        // against path order. An outgoing straight square
                        // to the plane makes the joint tangent; that
                        // straight offers the seam itself and this corner
                        // is the fallback.
                        let next = (k + 1) % m;
                        if !on_this_curve(next) {
                            let tangent = square_straight(next)?;
                            candidates.push((
                                Anchor::Corner {
                                    vertex: (k + 1) % m,
                                    forward: false,
                                },
                                b,
                                tangent,
                            ));
                        }
                    } else if sd_a * sd_b < 0.0 {
                        // A radial plane crossing the facet mid-run: split
                        // there. Station 0 tilts from the chord by up to
                        // half a facet angle — sound, because the wrap
                        // halves stay collinear so the seam transport
                        // still composes to the identity (design §1).
                        let t = sd_a / (sd_a - sd_b);
                        let q = a + (b - a) * t;
                        candidates.push((Anchor::Split(k, q), q, false));
                    }
                    continue;
                }
                if n.dot(dir).abs() < 1.0 - tol::NORMAL_DIRECTION {
                    continue;
                }
                any_perp = true;
                // The plane through one of this segment's endpoints is a
                // CORNER start (design §2b): the seam ring stays on the
                // profile plane and the corner's miter plane becomes one
                // extra station, wedged closed. A strict interior crossing
                // splits the segment as before; a plane that touches the
                // path only outside the segment offers nothing here.
                if sd_a.abs() <= tol::POINT_MERGE {
                    candidates.push((
                        Anchor::Corner {
                            vertex: k,
                            forward: true,
                        },
                        a,
                        false,
                    ));
                    continue;
                }
                if sd_b.abs() <= tol::POINT_MERGE {
                    candidates.push((
                        Anchor::Corner {
                            vertex: (k + 1) % m,
                            forward: false,
                        },
                        b,
                        false,
                    ));
                    continue;
                }
                if sd_a * sd_b > 0.0 {
                    continue;
                }
                let t = sd_a / (sd_a - sd_b);
                let q = a + (b - a) * t;
                candidates.push((Anchor::Split(k, q), q, false));
            }
            // Seam at the candidate NEAREST the profile. A radial profile
            // plane through a full circle's center is perpendicular to the
            // drawn curve at TWO antipodal crossings, and the path's vertex
            // numbering (sketch-vertex-id order) is unrelated to where the
            // profile was placed; anchoring at the first-in-path-order
            // crossing therefore seams on the far side of the circle about
            // half the time, whereupon the mitered transport carries the
            // ring from the wrong side and the advance check spuriously
            // refuses `PathTooTight`. Minimizing the distance from the seam
            // point to the profile centroid puts the seam where the profile
            // actually sits (design §2). Equidistant candidates (a profile
            // centered on the axis — which the advance check refuses anyway)
            // break to the lowest path index, keeping the choice
            // deterministic (bit-for-bit reproducibility, §7).
            //
            // A tangent joint offers two corners at one point, one leaving
            // along the straight and one into the arc. Which comes first is
            // the kind priority between distance and index: a whole sweep
            // takes the straight's corner and keeps the arc's as the
            // fallback; a partial sweep takes the one that leaves the way
            // its stop walks (a positive stop along +n, a negative one
            // against it), the way the drag preview walks.
            let leave_sign = |anchor: &Anchor| -> f64 {
                match *anchor {
                    Anchor::Corner { vertex, forward } => {
                        let next = if forward {
                            path[(vertex + 1) % m]
                        } else {
                            path[(vertex + m - 1) % m]
                        };
                        n.dot(next - path[vertex]).signum()
                    }
                    _ => 0.0,
                }
            };
            let paired = |anchor: &Anchor| -> bool {
                match *anchor {
                    Anchor::Corner { vertex, .. } => candidates.iter().any(|(c, _, fallback)| {
                        *fallback && matches!(c, Anchor::Corner { vertex: v, .. } if *v == vertex)
                    }),
                    _ => false,
                }
            };
            let priority = |anchor: &Anchor, fallback: bool| -> u8 {
                match rank_stop {
                    Some(s) if paired(anchor) => {
                        let want = if s < 0.0 { -1.0 } else { 1.0 };
                        u8::from(leave_sign(anchor) != want)
                    }
                    _ => u8::from(fallback),
                }
            };
            let mut ranked: Vec<(Anchor, Point3, bool, bool)> = candidates
                .iter()
                .map(|&(anchor, pt, fallback)| {
                    let pair = paired(&anchor);
                    (anchor, pt, fallback, pair)
                })
                .collect();
            let keyed: Vec<u8> = ranked.iter().map(|(a, _, f, _)| priority(a, *f)).collect();
            let mut order: Vec<usize> = (0..ranked.len()).collect();
            order.sort_by(|&i, &j| {
                let (anchor_a, pt_a, ..) = &ranked[i];
                let (anchor_b, pt_b, ..) = &ranked[j];
                let da = (*pt_a - profile_centroid).length_squared();
                let db = (*pt_b - profile_centroid).length_squared();
                da.partial_cmp(&db)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| keyed[i].cmp(&keyed[j]))
                    .then_with(|| anchor_a.index().cmp(&anchor_b.index()))
            });
            ranked = order.into_iter().map(|i| ranked[i]).collect();
            // A profile a hair (under the making tolerance) off a corner is
            // a profile ON that corner: carry it along its normal onto the
            // corner and seam there, exactly as if it had been drawn there.
            // The scan above stays exact, so a profile already on a corner,
            // or farther off than the tolerance, takes the path below
            // unchanged.
            let mut snapped_refusal = None;
            if let Some(snapped) = {
                let straight: Vec<bool> = (0..m).map(square_straight).collect::<Result<_, _>>()?;
                // The nearest corner within the tolerance that ends a
                // straight square to the profile; a tie goes to the lowest
                // index. A vertex the path runs straight through is no
                // corner, and an arc's own ends stay with the radial rule.
                let mut near: Option<(f64, usize, Vec3)> = None;
                for v in 0..m {
                    let prev = (v + m - 1) % m;
                    let sd = plane.signed_distance(path[v]).abs();
                    if straight[prev] == straight[v] || sd <= tol::POINT_MERGE || sd > tol::MAKING {
                        continue;
                    }
                    let d2 = (path[v] - profile_centroid).length_squared();
                    if near.is_none_or(|(best, ..)| d2 < best) {
                        let along = if straight[v] { (v + 1) % m } else { prev };
                        near = Some((d2, v, path[along] - path[v]));
                    }
                }
                // A profile already on a corner as near as this one stays
                // there, whichever anchor rounding happened to rank first.
                near.filter(|&(d2, ..)| {
                    snap && !ranked.iter().any(|(anchor, q, ..)| {
                        !matches!(anchor, Anchor::Split(..))
                            && (*q - profile_centroid).length() <= d2.sqrt() + tol::MAKING
                    })
                })
                .filter(|&(d2, v, leave)| match ranked.first() {
                    // The corner's own straight, crossed a hair before its
                    // end, is the corner. A partial sweep that walks off
                    // that end keeps the crossing, though: a corner seam
                    // can only leave along the straight.
                    Some((Anchor::Split(..), q, ..)) => {
                        let at_corner = (path[v] - *q).length() <= 2.0 * tol::MAKING;
                        let leaves = rank_stop.is_none_or(|s| s >= 0.0 && n.dot(leave) > 0.0);
                        d2.sqrt() <= (*q - profile_centroid).length() + tol::MAKING
                            && (leaves || !at_corner)
                    }
                    // No anchor, or an exact corner farther off (above).
                    _ => true,
                })
                .and_then(|(_, v, _)| {
                    let shift = n * plane.signed_distance(path[v]);
                    rebuild_profile(profile, n, |p| p + shift).filter(|snapped| {
                        snapped.plane().signed_distance(path[v]).abs() <= tol::POINT_MERGE
                    })
                })
            } {
                let signed_stop = stop_len.map(|s| if reverse { -s } else { s });
                match Self::from_follow_me_impl(
                    &snapped,
                    path,
                    closed,
                    path_curves,
                    signed_stop,
                    rank_stop,
                    skip_anchors,
                    opts,
                    false,
                ) {
                    // Where the corner itself refuses a whole sweep, the
                    // profile as drawn may still build: the hair never
                    // costs a sweep. (A partial one is walked again as
                    // drawn by the caller, `from_follow_me_on`.)
                    Err(e) if rank_stop.is_none() => snapped_refusal = Some(e),
                    r => return r,
                }
            }
            // The (skip_anchors)-nth nearest candidate: the retry ladder
            // (design §2d) walks past a candidate whose transport folds —
            // a straddled corner beside the profile must not shadow a
            // clean crossing farther along. Selection stays deterministic:
            // distance, then path index.
            let Some((anchor, _, _, anchor_paired)) = ranked.into_iter().nth(skip_anchors) else {
                return Err(if let Some(e) = snapped_refusal {
                    e
                } else if skip_anchors > 0 {
                    // Exhausted the ladder: reported to the retry loop,
                    // which surfaces the FIRST candidate's own error.
                    FollowMeError::PathDetachedFromProfile
                } else if any_perp {
                    FollowMeError::PathDetachedFromProfile
                } else {
                    FollowMeError::ProfileNotPerpendicular
                });
            };
            // The FORWARD orientation reference ("leave the seam along +n" —
            // design §1/§2b), computed from the anchor's FORWARD first
            // direction regardless of whether THIS call is building the
            // forward walk or the reversed one. A reversed walk's own raw
            // first direction is NOT reliably the forward direction's exact
            // negation (true by colinearity for a `Split` seam, but NOT for
            // a `Vertex` seam, whose two flanks are two different edges
            // meeting at a real corner) — testing each branch's OWN raw
            // direction independently flips the WRONG one of the pair when
            // the reversed branch's own direction happens to disagree with
            // the forward branch's, which is exactly the case this
            // reference avoids: `rotated_reverse` is always, by
            // construction, the fixed permutation `flip(rotated_forward)`
            // (every element after the first walked in the opposite order —
            // true for `Split` and `Vertex` alike, a pure index identity
            // independent of geometry), so flipping BOTH branches on the
            // SAME shared condition is what keeps "reverse" the genuine
            // opposite of whichever orientation forward settles on.
            let forward_ref_dir: Option<Vec3> = match anchor {
                Anchor::Split(k, q) => Some(path[(k + 1) % m] - q),
                Anchor::Vertex(k) => Some(path[(k + 1) % m] - path[k]),
                Anchor::Corner { .. } => None,
            };
            let (mut rotated, mut bands): (Vec<Point3>, Vec<Option<crate::sketch::CurveGeom>>) =
                match anchor {
                    Anchor::Split(k, q) => {
                        let mut r = Vec::with_capacity(m + 1);
                        r.push(q);
                        if reverse {
                            // Walk the loop the other way: q back through
                            // the split band's first half, then the loop
                            // reversed.
                            for i in 0..m {
                                r.push(path[(k + m - i) % m]);
                            }
                        } else {
                            for i in 1..=m {
                                r.push(path[(k + i) % m]);
                            }
                        }
                        // Both halves of the split band keep its curve.
                        let mut b: Vec<Option<crate::sketch::CurveGeom>> = if reverse {
                            std::iter::once(seg_curve(k))
                                .chain((0..m - 1).map(|i| seg_curve((k + m - 1 - i) % m)))
                                .collect()
                        } else {
                            (0..m).map(|i| seg_curve((k + i) % m)).collect()
                        };
                        b.push(seg_curve(k));
                        (r, b)
                    }
                    Anchor::Vertex(k) => {
                        if reverse {
                            (
                                (0..m).map(|i| path[(k + m - i) % m]).collect(),
                                (0..m).map(|i| seg_curve((k + m - 1 - i) % m)).collect(),
                            )
                        } else {
                            (
                                (0..m).map(|i| path[(k + i) % m]).collect(),
                                (0..m).map(|i| seg_curve((k + i) % m)).collect(),
                            )
                        }
                    }
                    Anchor::Corner { vertex, forward } => {
                        // A corner seam closes in ONE direction only: the
                        // walk must LEAVE along the perpendicular flank
                        // (the wedge closes the far side). A reversed stop
                        // cannot use this anchor — refuse as the fold it
                        // would be and let the ladder try the next
                        // candidate (design §10a).
                        // One of a tangent joint's pair that leaves against
                        // +n IS the reversed walk: it is walked as listed.
                        if reverse && !(anchor_paired && leave_sign(&anchor) < 0.0) {
                            return Err(FollowMeError::PathTooTight);
                        }
                        // The corner appears at BOTH ends of the working path:
                        // pts[0] carries station 0 (the seam ring on the
                        // profile plane), the final entry carries the corner's
                        // miter station, and the zero-length wrap between them
                        // is the wedge (its transport direction is overridden
                        // to the first leg's below). Orientation is forced —
                        // the sweep must leave along the perpendicular flank —
                        // so the generic leave-along-+n flip is skipped.
                        corner_seam = true;
                        if forward {
                            let mut b: Vec<Option<crate::sketch::CurveGeom>> =
                                (0..m).map(|i| seg_curve((vertex + i) % m)).collect();
                            b.push(None); // the wedge band is honestly sharp
                            ((0..=m).map(|i| path[(vertex + i) % m]).collect(), b)
                        } else {
                            let mut b: Vec<Option<crate::sketch::CurveGeom>> = (0..m)
                                .map(|i| seg_curve((vertex + m - 1 - i) % m))
                                .collect();
                            b.push(None);
                            (
                                (0..=m).map(|i| path[(vertex + m - (i % m)) % m]).collect(),
                                b,
                            )
                        }
                    }
                };
            if !corner_seam
                && let Some(fwd_dir) = forward_ref_dir
                && n.dot(fwd_dir) < 0.0
            {
                let tail: Vec<Point3> = rotated[1..].iter().rev().copied().collect();
                rotated.truncate(1);
                rotated.extend(tail);
                bands.reverse();
            }
            (rotated, bands)
        } else if skip_anchors > 0 {
            // An open path has one anchoring; past it the ladder is done.
            return Err(FollowMeError::PathDetachedFromProfile);
        } else {
            let first = (path[1] - path[0])
                .normalized()
                .map_err(|_| FollowMeError::PathSegmentTooShort)?;
            let last = (path[path.len() - 1] - path[path.len() - 2])
                .normalized()
                .map_err(|_| FollowMeError::PathSegmentTooShort)?;
            // An attributed end segment measures perpendicularity against
            // the drawn curve's tangent at the end vertex (the chord's
            // component perpendicular to the radial there), the open-path
            // analogue of the closed-path radial rule above; a plain
            // segment keeps the chord test. Returns the direction the
            // sweep leaves the profile plane by at that end (the tangent
            // for an attributed segment, the chord otherwise), or `None`
            // when the profile plane is not perpendicular to the path
            // there.
            let end_leave =
                |end: Point3, chord: Vec3, g: Option<crate::sketch::CurveGeom>| -> Option<Vec3> {
                    let Some(g) = g else {
                        return (n.dot(chord).abs() >= 1.0 - tol::NORMAL_DIRECTION)
                            .then_some(chord);
                    };
                    let radial = (end - g.center).normalized().ok()?;
                    let tangent = (chord - radial * chord.dot(radial)).normalized().ok()?;
                    (n.dot(tangent).abs() >= 1.0 - tol::NORMAL_DIRECTION).then_some(tangent)
                };
            let leave_first = end_leave(path[0], first, seg_curve(0));
            let leave_last = end_leave(path[path.len() - 1], last, seg_curve(raw_segs - 1));
            let sd_first = plane.signed_distance(path[0]);
            let sd_last = plane.signed_distance(path[path.len() - 1]);
            let fwd_bands = |rev: bool| -> Vec<Option<crate::sketch::CurveGeom>> {
                let mut b: Vec<Option<crate::sketch::CurveGeom>> =
                    (0..raw_segs).map(seg_curve).collect();
                if rev {
                    b.reverse();
                }
                b
            };
            // When both ends qualify equally (both on the plane, or both
            // detached at the same plane distance), the sweep starts at the
            // end nearer the profile, as the closed-path anchor ranking
            // does, so the path's listing order cannot decide it. An exact
            // distance tie still breaks to the path's first end.
            let first_nearer = {
                let outer = profile.outer();
                let mut acc = Vec3::ZERO;
                for p in outer {
                    acc = acc + p.to_vec();
                }
                let centroid = Point3::ORIGIN + acc / outer.len() as f64;
                (path[0] - centroid).length_squared()
                    <= (path[path.len() - 1] - centroid).length_squared()
            };
            let on_first = leave_first.is_some() && sd_first.abs() <= tol::PLANE_DIST;
            let on_last = leave_last.is_some() && sd_last.abs() <= tol::PLANE_DIST;
            if on_first && (!on_last || first_nearer) {
                (path.to_vec(), fwd_bands(false))
            } else if on_last {
                (path.iter().rev().copied().collect(), fwd_bands(true))
            } else if let Some((dir, sd, use_first)) = match (leave_first, leave_last) {
                // Perpendicular but detached: the sweep starts where the
                // PROFILE is (design §2a) — the path's shape is carried to
                // the profile rather than refused. A rigid translation
                // along the leave direction lands the matching end vertex
                // on the profile plane; lateral offset needs no correction
                // at all, because station planes are infinite and the ring
                // sweeps wherever the profile sits. The nearer
                // perpendicular end anchors the carry (a tie goes to the end
                // nearer the profile), keeping the choice deterministic.
                (Some(df), Some(dl)) => Some(
                    if (sd_first.abs() - sd_last.abs()).abs() <= tol::PLANE_DIST {
                        if first_nearer {
                            (df, sd_first, true)
                        } else {
                            (dl, sd_last, false)
                        }
                    } else if sd_first.abs() < sd_last.abs() {
                        (df, sd_first, true)
                    } else {
                        (dl, sd_last, false)
                    },
                ),
                (Some(df), None) => Some((df, sd_first, true)),
                (None, Some(dl)) => Some((dl, sd_last, false)),
                (None, None) => None,
            } {
                let delta = dir * (-sd / n.dot(dir));
                let carried = path.iter().map(|&p| p + delta);
                // Attribution centers ride the same carry (design §2a).
                let mut b: Vec<Option<crate::sketch::CurveGeom>> = (0..raw_segs)
                    .map(|i| {
                        seg_curve(i).map(|g| crate::sketch::CurveGeom {
                            center: g.center + delta,
                            radius: g.radius,
                        })
                    })
                    .collect();
                if use_first {
                    (carried.collect(), b)
                } else {
                    b.reverse();
                    (carried.rev().collect(), b)
                }
            } else {
                return Err(FollowMeError::ProfileNotPerpendicular);
            }
        };

        // ---- partial sweep: truncate at the stop (design §10) -----------
        // Runs AFTER anchoring, so the stop is arc length from the seam —
        // the point the drag starts from. Truncation yields an OPEN path;
        // everything downstream (stations, caps, advance, assembly)
        // already handles it, including a corner seam losing its wedge.
        let mut closed = closed;
        let (pts, band_curves): (Vec<Point3>, Vec<Option<crate::sketch::CurveGeom>>) =
            if let Some(stop) = stop_len {
                if stop <= tol::POINT_MERGE {
                    return Err(FollowMeError::EmptyPath);
                }
                let bands = if closed { pts.len() } else { pts.len() - 1 };
                // A CLOSED path's bands include the wrap-around band back to
                // its own seam (`pts[bands - 1] → pts[0]`), so a stop landing
                // exactly on the full perimeter is found by the per-band scan
                // below as a "cut" whose point IS the seam — building an open
                // sweep with two coincident caps at the same plane/position
                // (caught downstream as `SweepSelfIntersects`, never bad
                // geometry, but not the full closed sweep the stop asked for).
                // Checking the total length first, exactly the same joint-snap
                // tolerance the per-band clamp already uses elsewhere, keeps
                // the documented contract — "a stop at or beyond the full path
                // length is the full sweep, closed seam and all" — true at the
                // boundary instead of only strictly beyond it. Harmless no-op
                // for an open path: its own last band already reproduces `pts`
                // unchanged when `stop` reaches the far end (no wrap-around
                // band to alias against).
                let total: f64 = (0..bands)
                    .map(|i| (pts[(i + 1) % pts.len()] - pts[i]).length())
                    .sum();
                if stop >= total - tol::POINT_MERGE {
                    (pts, band_curves)
                } else {
                    let mut acc = 0.0f64;
                    let mut cut: Option<(usize, Point3)> = None;
                    for i in 0..bands {
                        let a = pts[i];
                        let b = pts[(i + 1) % pts.len()];
                        let len = (b - a).length();
                        if len <= tol::POINT_MERGE {
                            continue; // a corner seam's zero-length wedge wrap
                        }
                        if acc + len >= stop {
                            let remain = stop - acc;
                            // A stop within POINT_MERGE of either joint truncates
                            // at that joint — a parameter clamp, so no sliver
                            // segment is ever built from a continuous drag value.
                            let q = if remain <= tol::POINT_MERGE {
                                a
                            } else if (len - remain).abs() <= tol::POINT_MERGE {
                                b
                            } else {
                                a + (b - a) * (remain / len)
                            };
                            // A stop inside the miter span of the corner it
                            // just passed would leave the square end cap
                            // behind part of the carried ring, which reads
                            // as a fold. The sweep ends at the corner
                            // instead, which builds. The span gets the
                            // making slack: a stop a rounding hair past it
                            // (a typed stop at exactly the span) would
                            // otherwise leave the ring's farthest vertex
                            // unadvanced and refuse over a sub-0.01 mm
                            // difference.
                            //
                            // The span is the ring as the sweep builds it at
                            // the corner: turned and scaled by the twist and
                            // end scale at the corner's arc fraction of the
                            // truncated path (the cut at `q` is its end).
                            let turn = generated.then(|| {
                                let f = acc / (acc + (q - a).length());
                                (
                                    opts.twist * f,
                                    1.0 + (opts.end_scale - 1.0) * f,
                                    crate::station::area_centroid(profile.outer(), n)
                                        .unwrap_or(profile.outer()[0]),
                                )
                            });
                            let q = if i >= 1
                                && !q.approx_eq(a, tol::POINT_MERGE)
                                && !q.approx_eq(b, tol::POINT_MERGE)
                                && (q - a).length()
                                    <= miter_span_at(&pts, i, profile, turn) + tol::MAKING
                            {
                                a
                            } else {
                                q
                            };
                            cut = Some((i, q));
                            break;
                        }
                        acc += len;
                    }
                    match cut {
                        // Unreachable given the total-length check above, but
                        // kept as the honest fallback rather than an unwrap.
                        None => (pts, band_curves),
                        Some((i, q)) => {
                            closed = false;
                            corner_seam = false;
                            let mut kept: Vec<Point3> = pts[..=i].to_vec();
                            let kept_bands: Vec<Option<crate::sketch::CurveGeom>> =
                                if !q.approx_eq(kept[kept.len() - 1], tol::POINT_MERGE) {
                                    kept.push(q);
                                    band_curves[..=i].to_vec()
                                } else {
                                    band_curves[..i].to_vec()
                                };
                            if kept.len() < 2 {
                                return Err(FollowMeError::EmptyPath);
                            }
                            (kept, kept_bands)
                        }
                    }
                }
            } else {
                (pts, band_curves)
            };

        // ---- a corner profile hanging inside the loop (design §2b) ------
        // The corner seam's wedge closes the loop only for a profile on the
        // far side of the corner from its incoming flank (outside the
        // loop): a ring vertex on the near side would have to run backward
        // across the wedge. A profile wholly on the near side — a rebate
        // drawn on a board's end face at a corner of the face it runs
        // around — is the cross-section of the loop's sweep where it leaves
        // the corner: slid along the perpendicular flank to mid-run, it is
        // a split seam whose sweep already closes. So the seam moves onto
        // the corner's own miter plane instead: the ring is carried along
        // that flank onto it (exactly the transport the sweep itself does)
        // and the loop closes there, at the corner vertex, with no wedge.
        // The solid is the mid-run placement's. A profile on both sides of
        // the corner still refuses through the wedge (the fold it is).
        let (pts, band_curves, seam_shift) = {
            let (mut pts, mut band_curves) = (pts, band_curves);
            let mut seam_shift: Option<(Vec3, Plane)> = None;
            if closed && corner_seam && pts.len() >= 4 {
                let last = pts.len() - 1; // pts[last] is the corner again
                let c = pts[0];
                let d_out = (pts[1] - c)
                    .normalized()
                    .map_err(|_| FollowMeError::PathSegmentTooShort)?;
                let d_in = (c - pts[last - 1])
                    .normalized()
                    .map_err(|_| FollowMeError::PathSegmentTooShort)?;
                let ring = profile
                    .outer()
                    .iter()
                    .chain(profile.holes().iter().flatten());
                let sides: Vec<f64> = ring.map(|&p| (p - c).dot(d_in)).collect();
                let inward = sides.iter().all(|&s| s <= tol::POINT_MERGE)
                    && sides.iter().any(|&s| s < -tol::POINT_MERGE);
                if inward {
                    let miter = (d_in + d_out)
                        .normalized()
                        .and_then(|b| Plane::from_point_normal(c, b))
                        .map_err(|_| FollowMeError::PathReverses)?;
                    pts.truncate(last);
                    band_curves.truncate(last);
                    corner_seam = false;
                    seam_shift = Some((d_out, miter));
                }
            }
            (pts, band_curves, seam_shift)
        };
        // Station 0's plane: the profile's own, or the corner's miter plane
        // the ring was carried onto (above).
        let seam_plane = seam_shift.map_or(plane, |(_, miter)| miter);

        // Twist stations (true-curves.md §5.2): split each segment into
        // `k_s` collinear sub-segments so a station step turns at most 15°
        // (a scale-only sweep keeps one: a linear scale between two
        // parallel stations keeps the bands planar). Sub-segments keep
        // their segment's curve; `inserted` marks the new points, whose
        // transverse seams are soft.
        let (pts, band_curves, inserted) = if generated {
            let segs = pts.len() - 1;
            let lens: Vec<f64> = (0..segs).map(|i| (pts[i + 1] - pts[i]).length()).collect();
            let total: f64 = lens.iter().sum();
            let step = std::f64::consts::PI / 12.0;
            let per_segment: Vec<usize> = (0..segs)
                .map(|i| match opts.stations {
                    Some(k) => k as usize,
                    // A whole number of steps (to rounding) is not one more.
                    None => ((opts.twist.abs() * lens[i] / total / step - tol::TWIST_STEP_ROUNDING)
                        .ceil() as usize)
                        .max(1),
                })
                .collect();
            // A huge typed twist or station count refuses instead of
            // building millions of stations (the Deform and Loft caps).
            let stations = per_segment.iter().fold(0usize, |n, &k| n.saturating_add(k));
            let points =
                profile.outer().len() + profile.holes().iter().map(Vec::len).sum::<usize>();
            if stations > crate::deform::MAX_STATIONS
                || stations.saturating_mul(points) > crate::deform::MAX_SKIN_QUADS
            {
                return Err(FollowMeError::SweepDegenerate);
            }
            // Miter spans: a joint's station plane is tilted from a segment's
            // square section, so near the joint it reaches back along the
            // segment by up to (ring offset) × tan(tilt). An inserted station
            // inside that span would put the next plane behind part of its
            // ring, which the advance check reads as a fold. No station is
            // inserted there: the band from the last kept station to the
            // joint is the same planar mitered band an uninserted segment
            // has. Conservative offset: the ring's largest distance from the
            // path start, where it was drawn (or carried onto a miter).
            let seg_dirs: Vec<Option<Vec3>> = (0..segs)
                .map(|i| (pts[i + 1] - pts[i]).normalized().ok())
                .collect();
            let reach = profile
                .outer()
                .iter()
                .chain(profile.holes().iter().flatten())
                .map(|&v| (v - pts[0]).length())
                .fold(0.0f64, f64::max);
            // A growing sweep places a larger ring than it was drawn: each
            // station turns and scales about its carried centroid, up to the
            // end scale, so the offset is bounded by the centroid's own plus
            // the scaled radius about it.
            let reach = if opts.end_scale > 1.0 {
                let c =
                    crate::station::area_centroid(profile.outer(), n).unwrap_or(profile.outer()[0]);
                let radius = profile
                    .outer()
                    .iter()
                    .chain(profile.holes().iter().flatten())
                    .map(|&v| (v - c).length())
                    .fold(0.0f64, f64::max);
                reach.max((c - pts[0]).length() + opts.end_scale * radius)
            } else {
                reach
            };
            let tilt_tan = |d: Vec3, n: Option<Vec3>| -> f64 {
                match n {
                    Some(n) => {
                        let c = d.dot(n).abs();
                        if c <= tol::NORMALIZE_MIN_LENGTH {
                            f64::INFINITY
                        } else {
                            d.cross(n).length() / c
                        }
                    }
                    None => 0.0,
                }
            };
            let bisect =
                |a: Option<Vec3>, b: Option<Vec3>| -> Option<Vec3> { (a? + b?).normalized().ok() };
            // The station-plane normal at joint j (0..=segs), as the station
            // planes below will build it: the seam plane at 0, a bisector
            // inside, and at the far end the wrap bisector (closed), the
            // arc's radial plane (open, on a drawn arc) or the square end.
            let joint_normal = |j: usize| -> Option<Vec3> {
                if j == 0 {
                    Some(seam_plane.normal())
                } else if j < segs {
                    bisect(seg_dirs[j - 1], seg_dirs[j])
                } else if closed {
                    let wrap = if corner_seam {
                        seg_dirs[0]
                    } else {
                        (pts[0] - pts[segs]).normalized().ok().or(seg_dirs[0])
                    };
                    bisect(seg_dirs[segs - 1], wrap)
                } else if let Some(g) = band_curves.get(segs - 1).copied().flatten() {
                    let d = seg_dirs[segs - 1]?;
                    let axis = (pts[segs - 1] - g.center).cross(d).normalized().ok()?;
                    axis.cross(pts[segs] - g.center).normalized().ok()
                } else {
                    seg_dirs[segs - 1]
                }
            };
            let mut out = vec![pts[0]];
            let mut bands = Vec::new();
            let mut inserted = vec![false];
            for i in 0..segs {
                let k = per_segment[i];
                let (span_a, span_b) = match seg_dirs[i] {
                    Some(d) => (
                        reach * tilt_tan(d, joint_normal(i)) + tol::POINT_MERGE,
                        reach * tilt_tan(d, joint_normal(i + 1)) + tol::POINT_MERGE,
                    ),
                    None => (0.0, 0.0),
                };
                for t in 1..=k {
                    if t < k {
                        let at = lens[i] * (t as f64 / k as f64);
                        if at <= span_a || lens[i] - at <= span_b {
                            continue;
                        }
                    }
                    out.push(if t == k {
                        pts[i + 1]
                    } else {
                        pts[i] + (pts[i + 1] - pts[i]) * (t as f64 / k as f64)
                    });
                    bands.push(band_curves.get(i).copied().flatten());
                    inserted.push(t < k);
                }
            }
            (out, bands, inserted)
        } else {
            let n = pts.len();
            (pts, band_curves, vec![false; n])
        };

        let m = pts.len();
        let seg_count = if closed { m } else { m - 1 };
        let mut dirs: Vec<Vec3> = Vec::with_capacity(seg_count);
        for i in 0..seg_count {
            if corner_seam && i == seg_count - 1 {
                // The wedge band: a zero-length wrap at the corner. Its
                // transport direction is the first leg's — the ε → 0 limit
                // of the split anchor (design §2b) — and with it the
                // generic bisector below makes the final station exactly
                // the corner's own miter plane.
                let first = dirs[0];
                dirs.push(first);
                continue;
            }
            dirs.push(
                (pts[(i + 1) % m] - pts[i])
                    .normalized()
                    .map_err(|_| FollowMeError::PathSegmentTooShort)?,
            );
        }

        // Station planes: 0 is the profile plane; interior stations are
        // miter planes (bisector normal); an open path's last station is
        // the end-cap plane perpendicular to the final segment (to the drawn
        // arc's tangent at the end when that segment is a facet of one). (A closed
        // path's wrap joint back to station 0 is between the two collinear
        // halves of the split anchor segment — its miter plane IS the
        // profile plane, already station 0.)
        let mut station_planes: Vec<Plane> = Vec::with_capacity(m);
        station_planes.push(seam_plane);
        for s in 1..m {
            let normal = if closed || s < m - 1 {
                let bisector = (dirs[s - 1] + dirs[s % seg_count])
                    .normalized()
                    .map_err(|_| FollowMeError::PathReverses)?;
                // Miter limit (design §3): the transport onto this plane
                // stretches every displacement by 1 / (dir · bisector) —
                // the classic stroke miter ratio, divergent as the joint
                // approaches a reversal. A near-reversal is the same
                // physical configuration as an exact one; refuse it the
                // same way rather than commit an unbounded miter spike.
                if dirs[s - 1].dot(bisector) < 1.0 / tol::FOLLOW_ME_MITER_LIMIT {
                    return Err(FollowMeError::PathReverses);
                }
                bisector
            } else if let Some(g) = band_curves.get(s - 1).copied().flatten() {
                // An open path ending on a drawn arc ends perpendicular to the
                // ARC, exactly as its start is measured against the arc's
                // tangent: the end cap is the radial plane through the end
                // vertex, so the last band is a turned copy of the others
                // (and keeps its surface stamp) instead of a half-facet tilt.
                let axis = (pts[s - 1] - g.center)
                    .cross(dirs[s - 1])
                    .normalized()
                    .map_err(|_| FollowMeError::PathReverses)?;
                let t = axis
                    .cross(pts[s] - g.center)
                    .normalized()
                    .map_err(|_| FollowMeError::PathReverses)?;
                if t.dot(dirs[s - 1]) < 0.0 { -t } else { t }
            } else {
                dirs[s - 1]
            };
            station_planes.push(
                Plane::from_point_normal(pts[s], normal)
                    .map_err(|_| FollowMeError::PathReverses)?,
            );
        }

        let outer = profile.outer();
        let holes = profile.holes();
        let n_outer = outer.len();
        let ring_size = n_outer + holes.iter().map(Vec::len).sum::<usize>();

        // Carrier layout: the ring (outer vertices, then each hole's, as in
        // from_extrusion) plus one extra carrier per attributed boundary
        // edge — its circle center, transported alongside so per-segment
        // cylinder stamps have their axis points (design §4).
        let mut base: Vec<Point3> = Vec::with_capacity(ring_size);
        base.extend_from_slice(outer);
        for hole in holes {
            base.extend_from_slice(hole);
        }

        // Ring vertices on the revolution axis are POLES (design §9): the
        // revolution fixes them, so they collapse to one shared vertex across
        // every station, their pole-adjacent walls fan to triangles, and a
        // wall whose whole edge is on the axis (the profile's axis boundary)
        // is interior and suppressed. Poles arise only on a circular path.
        let on_axis: Vec<bool> = match &pole_axis {
            Some(axis) => (0..ring_size)
                .map(|j| axis.distance(base[j]) <= tol::POINT_MERGE)
                .collect(),
            None => vec![false; ring_size],
        };
        let has_poles = on_axis.iter().any(|&p| p);
        // A pole exists only in the closed revolution (design §9); a
        // truncated one would leave an uncloseable rim through the pole.
        if has_poles && stop_len.is_some() && !closed {
            return Err(FollowMeError::PartialSweepOnPole);
        }
        // A twisted pole has no defined meaning.
        if generated && has_poles {
            return Err(FollowMeError::SweepDegenerate);
        }

        struct WallEdge {
            a: usize,
            b: usize,
            /// (carrier index of the transported circle center, radius).
            curve: Option<(usize, f64)>,
        }
        let mut wall_edges: Vec<WallEdge> = Vec::with_capacity(ring_size);
        {
            let push_curve = |base: &mut Vec<Point3>, g: Option<crate::sketch::CurveGeom>| {
                g.map(|g| {
                    base.push(g.center);
                    (base.len() - 1, g.radius)
                })
            };
            for k in 0..n_outer {
                wall_edges.push(WallEdge {
                    a: k,
                    b: (k + 1) % n_outer,
                    curve: push_curve(&mut base, profile.outer_curve(k)),
                });
            }
            let mut start = n_outer;
            for (i, hole) in holes.iter().enumerate() {
                for k in 0..hole.len() {
                    wall_edges.push(WallEdge {
                        a: start + k,
                        b: start + (k + 1) % hole.len(),
                        curve: push_curve(&mut base, profile.hole_curve(i, k)),
                    });
                }
                start += hole.len();
            }
        }

        // A seam moved onto a corner's miter plane carries every carrier
        // there along the flank the sweep leaves by (the corner section).
        if let Some((d_out, miter)) = seam_shift {
            let denom = d_out.dot(miter.normal());
            for v in &mut base {
                *v = *v + d_out * (-miter.signed_distance(*v) / denom);
            }
        }

        // The twist pivot (true-curves.md §5.2): the profile's outer-loop
        // area centroid, carried like every other carrier so each station
        // turns and scales about its own transported centroid.
        let pivot = generated.then(|| {
            base.push(crate::station::area_centroid(outer, n).unwrap_or(outer[0]));
            base.len() - 1
        });

        // Transport the carriers station by station: each travels along the
        // incoming segment direction onto the next station plane. Every
        // wall quad is planar by construction — consecutive stations differ
        // by per-vertex multiples of one shared direction.
        let mut stations: Vec<Vec<Point3>> = Vec::with_capacity(m);
        stations.push(base);
        for s in 1..m {
            let dir = dirs[s - 1];
            let target = &station_planes[s];
            let denom = dir.dot(target.normal());
            if denom.abs() < tol::NORMALIZE_MIN_LENGTH {
                return Err(FollowMeError::PathReverses);
            }
            let next: Vec<Point3> = stations[s - 1]
                .iter()
                .map(|&v| v + dir * (-target.signed_distance(v) / denom))
                .collect();
            stations.push(next);
        }

        if closed {
            // The seam must close exactly: transport the last station once
            // more onto the profile plane and require it to land on the
            // station-0 ring. A planar mitered loop returns the ring
            // identically in exact arithmetic (design §1); a profile only
            // *nearly* perpendicular to its segment fails here.
            let dir = dirs[m - 1];
            let denom = dir.dot(seam_plane.normal());
            if denom.abs() < tol::NORMALIZE_MIN_LENGTH {
                return Err(FollowMeError::PathReverses);
            }
            for (j, &v) in stations[m - 1].iter().take(ring_size).enumerate() {
                let landed = v + dir * (-seam_plane.signed_distance(v) / denom);
                if !landed.approx_eq(stations[0][j], tol::POINT_MERGE) {
                    return Err(FollowMeError::ProfileNotPerpendicular);
                }
            }
        }

        // Advance check (local self-intersection, design §3): every ring
        // vertex must move forward along its segment, or the sweep folds
        // into itself at that vertex (a bend tighter than the profile is
        // wide; a lathe profile touching its own axis).
        for s in 0..seg_count {
            let next = &stations[(s + 1) % m];
            let prev = &stations[s];
            let wedge = corner_seam && s == seg_count - 1;
            for j in 0..ring_size {
                // A pole is fixed by the revolution — it legitimately does not
                // advance (design §9); the advance check would otherwise read
                // it as the lathe self-touch it used to refuse.
                if on_axis[j] {
                    continue;
                }
                let adv = (next[j] - prev[j]).dot(dirs[s]);
                // Across the corner wedge, a ring vertex on the seam HINGE
                // (the profile-plane ∩ miter-plane line through the corner)
                // legitimately does not advance: it is welded into one
                // shared vertex by the assembly (design §2b). A vertex on
                // the wedge's folding side still refuses — the profile
                // hangs over the corner's incoming flank, where the sweep
                // provably overlaps itself.
                if wedge && adv.abs() <= tol::POINT_MERGE {
                    continue;
                }
                if adv <= tol::POINT_MERGE {
                    // A corner profile carried onto the corner's miter
                    // plane (inside the loop) folds only by being too wide
                    // for the corner: say so, so the copy says where the
                    // profile has to go (#75).
                    return Err(if seam_shift.is_some() {
                        FollowMeError::ProfileTooWideForCorner
                    } else {
                        FollowMeError::PathTooTight
                    });
                }
            }
        }

        if let Some(pivot) = pivot {
            return Self::assemble_twisted_sweep(
                profile,
                &pts,
                &dirs,
                &station_planes,
                &stations,
                &band_curves,
                &inserted,
                ring_size,
                pivot,
                opts,
            );
        }

        // ---- assemble faces ---------------------------------------------
        #[allow(clippy::type_complexity)]
        let mut face_specs: Vec<(
            Vec<usize>,
            Vec<Vec<usize>>,
            Plane,
            Option<crate::topo::SurfaceRef>,
        )> = Vec::new();

        // ---- joint softening (design §7) --------------------------------
        // Two adjacent bands of one drawn curve meet at a facet seam of a
        // smooth surface, not a real crease: their transverse joint edges
        // are marked SOFT (§7b), and a wall swept by a straight profile
        // edge along an attributed band lies on a true cylinder about the
        // band's own axis — stamped when the claim verifies (§7a). Free
        // polyline elbows and the corner wedge stay hard.
        let same_band_curve = |a: usize, b: usize| -> bool {
            match (
                band_curves.get(a).copied().flatten(),
                band_curves.get(b).copied().flatten(),
            ) {
                (Some(x), Some(y)) => {
                    x.center.approx_eq(y.center, tol::POINT_MERGE)
                        && (x.radius - y.radius).abs() <= tol::POINT_MERGE
                }
                _ => false,
            }
        };
        let band_cylinder =
            |sidx: usize, a: Point3, b: Point3| -> Option<crate::topo::SurfaceRef> {
                let g = band_curves.get(sidx).copied().flatten()?;
                let axis = dirs[sidx].cross(pts[sidx] - g.center).normalized().ok()?;
                let dist = |p: Point3| {
                    let d = p - g.center;
                    (d - axis * d.dot(axis)).length()
                };
                let (ra, rb) = (dist(a), dist(b));
                ((ra - rb).abs() <= tol::POINT_MERGE).then_some(crate::topo::SurfaceRef::Cylinder {
                    axis_point: g.center,
                    axis,
                    radius: ra,
                })
            };
        // Surfaces of revolution (true-curves.md §5.1): along a band of a
        // drawn arc or circle, the ring at each station is the previous one
        // turned about the arc's axis, so a wall swept by a profile edge lies
        // on the surface that edge sweeps: a straight edge sweeps a cone (or
        // a cylinder, or a flat ring), an arc sweeps a torus (a sphere when
        // its center is on the axis). Tried after the cylinder stamps above,
        // on full quads and pole triangles alike, and stamped only when the
        // claim holds on the face's own vertices (map-or-drop).
        let revolution_claim = |sidx: usize,
                                we: &WallEdge,
                                ring_pts: &[Point3],
                                wall_plane: &Plane|
         -> Option<crate::topo::SurfaceRef> {
            let g_path = band_curves.get(sidx).copied().flatten()?;
            let c = g_path.center;
            let a = (pts[sidx] - c).cross(dirs[sidx]).normalized().ok()?;
            let split = |x: Point3| {
                let d = x - c;
                let t = d.dot(a);
                (t, (d - a * t).length())
            };
            let (p, q) = (stations[sidx][we.a], stations[sidx][we.b]);
            let candidate = match we.curve {
                Some((center_idx, radius)) => {
                    let gc = stations[sidx][center_idx];
                    let (tc, rc) = split(gc);
                    if rc <= tol::POINT_MERGE {
                        Some(crate::topo::SurfaceRef::Sphere { center: gc, radius })
                    } else {
                        crate::topo::SurfaceRef::torus_or_sphere(c + a * tc, a, rc, radius)
                    }
                }
                None => {
                    let ((tp, rp), (tq, rq)) = (split(p), split(q));
                    if (rp - rq).abs() <= tol::POINT_MERGE {
                        Some(crate::topo::SurfaceRef::Cylinder {
                            axis_point: c,
                            axis: a,
                            radius: rp,
                        })
                    } else if (tp - tq).abs() <= tol::POINT_MERGE {
                        None // an annular plane ring: already planar
                    } else {
                        let t_apex = tp - rp * (tq - tp) / (rq - rp);
                        let (lo, hi) = (tp.min(tq), tp.max(tq));
                        if t_apex > lo + tol::POINT_MERGE && t_apex < hi - tol::POINT_MERGE {
                            None // the profile edge crosses the axis
                        } else {
                            let toward = if (tp + tq) * 0.5 - t_apex >= 0.0 {
                                a
                            } else {
                                -a
                            };
                            Some(crate::topo::SurfaceRef::Cone {
                                apex: c + a * t_apex,
                                axis: toward,
                                half_angle: trig::atan((rq - rp).abs() / (tq - tp).abs()),
                            })
                        }
                    }
                }
            }?;
            (candidate.holds_on(ring_pts, wall_plane, tol::PLANE_DIST)
                && crate::surface::validate_face_claim(
                    &candidate,
                    wall_plane,
                    ring_pts,
                    tol::PLANE_DIST,
                ))
            .then_some(candidate)
        };
        // Soft transverse joints, as global position-index pairs (the
        // profile-edge ring edge at each station whose two adjacent bands
        // share one curve). Wrap joint included for closed sweeps.
        let mut soft_pairs: Vec<(usize, usize)> = Vec::new();
        // The LONGITUDINAL mirror (design §7c): the joint between two
        // adjacent walls of one band is a facet seam of the PROFILE's own
        // drawn curve — soft when the two profile edges share a CurveGeom.
        // This is what smooths a swept circle's circumference where the
        // walls are toroidal and no cylinder stamp can apply.
        let same_geom =
            |a: Option<crate::sketch::CurveGeom>, b: Option<crate::sketch::CurveGeom>| -> bool {
                match (a, b) {
                    (Some(x), Some(y)) => {
                        x.center.approx_eq(y.center, tol::POINT_MERGE)
                            && (x.radius - y.radius).abs() <= tol::POINT_MERGE
                    }
                    _ => false,
                }
            };
        // E1: two edges of one smooth analytic-less chain (a circle stretched
        // before the sweep) share a smooth key, which joins them exactly as a
        // shared CurveGeom does.
        let same_key =
            |a: Option<u32>, b: Option<u32>| matches!((a, b), (Some(x), Some(y)) if x == y);
        let soft_after: Vec<bool> = {
            let mut v = Vec::with_capacity(wall_edges.len());
            for k in 0..n_outer {
                let next = (k + 1) % n_outer;
                v.push(
                    same_geom(profile.outer_curve(k), profile.outer_curve(next))
                        || same_key(profile.outer_smooth(k), profile.outer_smooth(next)),
                );
            }
            for (i, hole) in holes.iter().enumerate() {
                for k in 0..hole.len() {
                    let next = (k + 1) % hole.len();
                    v.push(
                        same_geom(profile.hole_curve(i, k), profile.hole_curve(i, next))
                            || same_key(profile.hole_smooth(i, k), profile.hole_smooth(i, next)),
                    );
                }
            }
            v
        };

        let positions: Vec<Point3> = if has_poles {
            // Pole-aware closed assembly (design §9). On-axis vertices are
            // one shared position each (station 0's, since a pole is fixed);
            // off-axis vertices keep their per-station copies. A wall quad
            // with an on-axis corner collapses — one shared corner degenerates
            // it to a triangle fanning to the pole, two collapse it away (the
            // profile's axis boundary — interior to the solid). No caps: a
            // closed path never carries them.
            //
            // Each on-axis vertex is classed by how many of its two profile
            // edges lie on the axis. One: a true pole, its single off-axis
            // wall fanning around it. Two: a vertex splitting the axis
            // boundary, which no surviving wall references, so it gets no
            // position. None: both neighboring walls fan around the same
            // point (a pinch); it is built as a pole with one shared
            // position, as before this classing existed. The pinch is a
            // known held defect (audit held items G3 / F21).
            let mut on_axis_edges = vec![0usize; ring_size];
            for we in &wall_edges {
                if on_axis[we.a] && on_axis[we.b] {
                    on_axis_edges[we.a] += 1;
                    on_axis_edges[we.b] += 1;
                }
            }
            let mut positions: Vec<Point3> = Vec::new();
            let mut pole_gid: Vec<Option<usize>> = vec![None; ring_size];
            for j in 0..ring_size {
                if on_axis[j] && on_axis_edges[j] < 2 {
                    pole_gid[j] = Some(positions.len());
                    positions.push(stations[0][j]);
                }
            }
            let mut off_gid: Vec<Vec<Option<usize>>> = vec![vec![None; ring_size]; m];
            for (s, block) in off_gid.iter_mut().enumerate() {
                for (j, slot) in block.iter_mut().enumerate() {
                    if !on_axis[j] {
                        *slot = Some(positions.len());
                        positions.push(stations[s][j]);
                    }
                }
            }
            let gidx = |s: usize, j: usize| -> usize {
                if on_axis[j] {
                    pole_gid[j].expect("every on-axis vertex a wall references is a pole")
                } else {
                    off_gid[s % m][j].expect("every off-axis vertex has a station index")
                }
            };

            for s in 0..seg_count {
                let s_next = (s + 1) % m;
                for (wei, we) in wall_edges.iter().enumerate() {
                    if on_axis[we.a] && on_axis[we.b] {
                        continue; // fully on-axis wall: interior, suppressed.
                    }
                    let quad = [
                        gidx(s, we.a),
                        gidx(s, we.b),
                        gidx(s_next, we.b),
                        gidx(s_next, we.a),
                    ];
                    // Drop corners a collapsed pole duplicated (consecutive and
                    // wrap-around), leaving a quad or a pole-fan triangle.
                    let mut ring: Vec<usize> = Vec::with_capacity(4);
                    for &g in &quad {
                        if ring.last() != Some(&g) {
                            ring.push(g);
                        }
                    }
                    if ring.len() > 1 && ring.first() == ring.last() {
                        ring.pop();
                    }
                    if ring.len() < 3 {
                        continue;
                    }
                    let ring_pts: Vec<Point3> = ring.iter().map(|&g| positions[g]).collect();
                    let wall_plane =
                        crate::serialize::own_ring_plane(&ring_pts, &[], crate::tol::PLANE_DIST)
                            .map_err(|_| FollowMeError::SweepDegenerate)?;
                    // Cylinder stamps apply only to a full, un-collapsed quad.
                    let surface = if ring.len() == 4 {
                        we.curve
                            .and_then(|(center_idx, radius)| {
                                let surface = crate::topo::SurfaceRef::Cylinder {
                                    axis_point: stations[s][center_idx],
                                    axis: dirs[s],
                                    radius,
                                };
                                cylinder_claim_holds(&ring_pts, &wall_plane, &surface)
                                    .then_some(surface)
                            })
                            .or_else(|| {
                                band_cylinder(s, ring_pts[0], ring_pts[1])
                                    .filter(|sr| cylinder_claim_holds(&ring_pts, &wall_plane, sr))
                            })
                    } else {
                        None
                    };
                    let surface =
                        surface.or_else(|| revolution_claim(s, we, &ring_pts, &wall_plane));
                    face_specs.push((ring, vec![], wall_plane, surface));
                    let (ga, gb) = (gidx(s, we.a), gidx(s, we.b));
                    if ga != gb && s > 0 && same_band_curve(s - 1, s) {
                        soft_pairs.push((ga, gb));
                    }
                    if ga != gb && s == 0 && same_band_curve(seg_count - 1, 0) {
                        soft_pairs.push((ga, gb));
                    }
                    if soft_after[wei] {
                        let (la, lb) = (gidx(s, we.b), gidx(s_next, we.b));
                        if la != lb {
                            soft_pairs.push((la, lb));
                        }
                    }
                }
            }
            positions
        } else if corner_seam {
            // Corner-seam closed assembly (design §2b). Ring vertices on
            // the seam HINGE — the profile-plane ∩ miter-plane line through
            // the corner — coincide between the final (miter) station and
            // station 0; each such pair is ONE topological vertex, shared,
            // and a wedge quad with a shared corner collapses to a
            // triangle (or vanishes entirely when its whole profile edge
            // lies on the hinge). Everything else matches the plain closed
            // assembly.
            let last = m - 1;
            let welded: Vec<bool> = (0..ring_size)
                .map(|j| stations[last][j].approx_eq(stations[0][j], tol::POINT_MERGE))
                .collect();
            let mut positions: Vec<Point3> = Vec::new();
            let mut gid: Vec<Vec<usize>> = vec![vec![0; ring_size]; m];
            for s in 0..m {
                for j in 0..ring_size {
                    gid[s][j] = if s == last && welded[j] {
                        gid[0][j]
                    } else {
                        positions.push(stations[s][j]);
                        positions.len() - 1
                    };
                }
            }
            for s in 0..seg_count {
                let s_next = (s + 1) % m;
                for (wei, we) in wall_edges.iter().enumerate() {
                    let quad = [
                        gid[s][we.a],
                        gid[s][we.b],
                        gid[s_next][we.b],
                        gid[s_next][we.a],
                    ];
                    // Drop corners the hinge weld duplicated (consecutive
                    // and wrap-around), leaving a quad, a hinge triangle,
                    // or — for a wall whose profile edge lies wholly on
                    // the hinge — fewer than three vertices.
                    let mut ring: Vec<usize> = Vec::with_capacity(4);
                    for &g in &quad {
                        if ring.last() != Some(&g) {
                            ring.push(g);
                        }
                    }
                    if ring.len() > 1 && ring.first() == ring.last() {
                        ring.pop();
                    }
                    if ring.len() < 3 {
                        continue; // fully hinge-welded wall: nothing to emit.
                    }
                    let ring_pts: Vec<Point3> = ring.iter().map(|&g| positions[g]).collect();
                    let wall_plane =
                        crate::serialize::own_ring_plane(&ring_pts, &[], crate::tol::PLANE_DIST)
                            .map_err(|_| FollowMeError::SweepDegenerate)?;
                    // Cylinder stamps apply only to a full, un-collapsed quad.
                    let surface = if ring.len() == 4 {
                        we.curve
                            .and_then(|(center_idx, radius)| {
                                let surface = crate::topo::SurfaceRef::Cylinder {
                                    axis_point: stations[s][center_idx],
                                    axis: dirs[s],
                                    radius,
                                };
                                cylinder_claim_holds(&ring_pts, &wall_plane, &surface)
                                    .then_some(surface)
                            })
                            .or_else(|| {
                                band_cylinder(s, ring_pts[0], ring_pts[1])
                                    .filter(|sr| cylinder_claim_holds(&ring_pts, &wall_plane, sr))
                            })
                    } else {
                        None
                    };
                    let surface =
                        surface.or_else(|| revolution_claim(s, we, &ring_pts, &wall_plane));
                    face_specs.push((ring, vec![], wall_plane, surface));
                    let (ga, gb) = (gid[s][we.a], gid[s][we.b]);
                    if ga != gb && s > 0 && same_band_curve(s - 1, s) {
                        soft_pairs.push((ga, gb));
                    }
                    if soft_after[wei] {
                        let (la, lb) = (gid[s][we.b], gid[s_next][we.b]);
                        if la != lb {
                            soft_pairs.push((la, lb));
                        }
                    }
                }
            }
            positions
        } else {
            let mut positions: Vec<Point3> = Vec::with_capacity(m * ring_size);
            for st in &stations {
                positions.extend_from_slice(&st[..ring_size]);
            }
            let idx = |s: usize, j: usize| s * ring_size + j;

            if !closed {
                // Caps, from_extrusion's shape: near cap on the profile plane
                // wound to face against the sweep, far cap wound along it.
                let hole_starts: Vec<usize> = {
                    let mut starts = Vec::with_capacity(holes.len());
                    let mut acc = n_outer;
                    for h in holes {
                        starts.push(acc);
                        acc += h.len();
                    }
                    starts
                };
                let near_outer: Vec<usize> = (0..n_outer).rev().collect();
                let near_inners: Vec<Vec<usize>> = holes
                    .iter()
                    .enumerate()
                    .map(|(i, h)| (0..h.len()).rev().map(|k| hole_starts[i] + k).collect())
                    .collect();
                let near_pts: Vec<Point3> = near_outer.iter().map(|&j| positions[j]).collect();
                let near_holes: Vec<Point3> = near_inners
                    .iter()
                    .flatten()
                    .map(|&j| positions[j])
                    .collect();
                let near_plane = crate::serialize::own_ring_plane(
                    &near_pts,
                    &near_holes,
                    crate::tol::PLANE_DIST,
                )
                .map_err(|_| FollowMeError::SweepDegenerate)?;
                face_specs.push((near_outer, near_inners, near_plane, None));

                let far = m - 1;
                let far_outer: Vec<usize> = (0..n_outer).map(|j| idx(far, j)).collect();
                let far_inners: Vec<Vec<usize>> = holes
                    .iter()
                    .enumerate()
                    .map(|(i, h)| (0..h.len()).map(|k| idx(far, hole_starts[i] + k)).collect())
                    .collect();
                let far_pts: Vec<Point3> = far_outer.iter().map(|&j| positions[j]).collect();
                let far_holes: Vec<Point3> =
                    far_inners.iter().flatten().map(|&j| positions[j]).collect();
                let far_plane =
                    crate::serialize::own_ring_plane(&far_pts, &far_holes, crate::tol::PLANE_DIST)
                        .map_err(|_| FollowMeError::SweepDegenerate)?;
                face_specs.push((far_outer, far_inners, far_plane, None));
            }

            for s in 0..seg_count {
                let s_next = (s + 1) % m;
                for (wei, we) in wall_edges.iter().enumerate() {
                    let quad = vec![
                        idx(s, we.a),
                        idx(s, we.b),
                        idx(s_next, we.b),
                        idx(s_next, we.a),
                    ];
                    let quad_pts: Vec<Point3> = quad.iter().map(|&j| positions[j]).collect();
                    let wall_plane =
                        crate::serialize::own_ring_plane(&quad_pts, &[], crate::tol::PLANE_DIST)
                            .map_err(|_| FollowMeError::SweepDegenerate)?;
                    let surface = we
                        .curve
                        .and_then(|(center_idx, radius)| {
                            let surface = crate::topo::SurfaceRef::Cylinder {
                                axis_point: stations[s][center_idx],
                                axis: dirs[s],
                                radius,
                            };
                            cylinder_claim_holds(&quad_pts, &wall_plane, &surface)
                                .then_some(surface)
                        })
                        .or_else(|| {
                            band_cylinder(s, positions[quad[0]], positions[quad[1]])
                                .filter(|sr| cylinder_claim_holds(&quad_pts, &wall_plane, sr))
                        })
                        .or_else(|| revolution_claim(s, we, &quad_pts, &wall_plane));
                    if s > 0 && same_band_curve(s - 1, s) {
                        soft_pairs.push((idx(s, we.a), idx(s, we.b)));
                    }
                    if closed && s == 0 && same_band_curve(seg_count - 1, 0) {
                        soft_pairs.push((idx(0, we.a), idx(0, we.b)));
                    }
                    if soft_after[wei] {
                        soft_pairs.push((idx(s, we.b), idx(s_next, we.b)));
                    }
                    face_specs.push((quad, vec![], wall_plane, surface));
                }
            }
            positions
        };

        // The construction winds outward for a sweep leaving station 0
        // ALONG the profile normal; an open path may leave against it, and
        // so may a closed CORNER seam (its orientation is forced by which
        // flank is perpendicular — design §2b; every other closed anchor
        // was re-oriented above and never triggers this). Flip every loop
        // then, exactly as from_extrusion does for a negative distance.
        // Cylinder stamps survive the flip — the claim is unoriented.
        if n.dot(dirs[0]) < 0.0 {
            face_specs = face_specs
                .into_iter()
                .map(|(outer_idx, inner_lists, _plane, surface)| {
                    let rev_outer: Vec<usize> = outer_idx.into_iter().rev().collect();
                    let rev_inners: Vec<Vec<usize>> = inner_lists
                        .into_iter()
                        .map(|l| l.into_iter().rev().collect())
                        .collect();
                    let pts_rev: Vec<Point3> = rev_outer.iter().map(|&i| positions[i]).collect();
                    let hole_pts: Vec<Point3> =
                        rev_inners.iter().flatten().map(|&i| positions[i]).collect();
                    let plane = crate::serialize::own_ring_plane(
                        &pts_rev,
                        &hole_pts,
                        crate::tol::PLANE_DIST,
                    )
                    .map_err(|_| FollowMeError::SweepDegenerate)?;
                    Ok((rev_outer, rev_inners, plane, surface))
                })
                .collect::<Result<Vec<_>, FollowMeError>>()?;
        }

        let face_specs: Vec<_> = face_specs
            .into_iter()
            .map(|(o, i, p, surf)| (o, i, p, None, None, surf, AttrDict::new()))
            .collect();
        let mut obj = Object::from_faces_with_holes(&positions, &face_specs);
        // Mark the collected soft transverse joints (design §7b) on the
        // freshly built topology. Vertex ids map 1:1 to the positions
        // array by insertion order (the builder inserts them in order and
        // a fresh slotmap iterates insertion-first — the determinism lane).
        mark_soft_edges(&mut obj, &soft_pairs);
        let obj = obj;
        obj.validate().map_err(|_| FollowMeError::SweepDegenerate)?;
        if obj.watertight() != crate::topo::WatertightState::Watertight {
            return Err(FollowMeError::SweepDegenerate);
        }

        // Pole backstop (design §9.4): an Object is one watertight solid, but
        // `validate`/`watertight` only check LOCAL half-edge consistency —
        // they certify two disjoint shells as watertight. Suppressing on-axis
        // walls could, if an up-front check ever missed a case, sever a pole
        // solid into disconnected shells packed into one Object. Refuse that
        // typed rather than emit it (rule 4), independent of the faithful-split
        // gate above. Shells are counted as solids, so a cavity nested in
        // the solid (a slot enclosed against the axis) is one solid and
        // builds.
        if has_poles && obj.split_solids().len() != 1 {
            return Err(FollowMeError::SweepDegenerate);
        }

        // Global self-intersection (design §3): no two faces may contact
        // away from their legitimately shared vertices/edges — the same
        // primitive flat-face push/pull's result check uses, prefiltered by
        // axis-aligned bounds so only near pairs pay the exact test.
        let face_ids: Vec<FaceId> = obj.faces.keys().collect();
        let boxes: Vec<[f64; 6]> = face_ids
            .iter()
            .map(|&f| {
                let mut b = [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ];
                for p in obj.loop_positions(obj.faces[f].outer_loop) {
                    for (i, c) in [p.x, p.y, p.z].into_iter().enumerate() {
                        b[i] = b[i].min(c);
                        b[i + 3] = b[i + 3].max(c);
                    }
                }
                b
            })
            .collect();
        for i in 0..face_ids.len() {
            for j in (i + 1)..face_ids.len() {
                let (a, b) = (&boxes[i], &boxes[j]);
                let apart = (0..3).any(|k| {
                    a[k + 3] + tol::POINT_MERGE < b[k] || b[k + 3] + tol::POINT_MERGE < a[k]
                });
                if apart {
                    continue;
                }
                if faces_improperly_contact(&obj, face_ids[i], face_ids[j]) {
                    return Err(FollowMeError::SweepSelfIntersects);
                }
            }
        }

        Ok(obj)
    }

    /// Twist and end scale's assembly (true-curves.md §5.2): turns and
    /// scales every transported station ring about its pivot carrier, then
    /// builds the skin (planar caps, soft seams inside the profile's curves
    /// and at inserted stations, a hard seam at a sharp path corner).
    #[allow(clippy::too_many_arguments)]
    fn assemble_twisted_sweep(
        profile: &Profile,
        pts: &[Point3],
        dirs: &[Vec3],
        station_planes: &[Plane],
        stations: &[Vec<Point3>],
        band_curves: &[Option<crate::sketch::CurveGeom>],
        inserted: &[bool],
        ring_size: usize,
        pivot: usize,
        opts: &SweepOptions,
    ) -> Result<Object, FollowMeError> {
        let m = pts.len();
        let mut cum = vec![0.0_f64; m];
        for s in 1..m {
            cum[s] = cum[s - 1] + (pts[s] - pts[s - 1]).length();
        }
        let total = cum[m - 1];
        if total <= tol::POINT_MERGE {
            return Err(FollowMeError::SweepDegenerate);
        }
        let outer = profile.outer();
        let holes = profile.holes();
        let mut lens = vec![outer.len()];
        lens.extend(holes.iter().map(Vec::len));
        let mut rings: Vec<Vec<Vec<Point3>>> = Vec::with_capacity(m);
        for s in 0..m {
            let f = cum[s] / total;
            let along = if s == 0 { dirs[0] } else { dirs[s - 1] };
            let mut axis = station_planes[s].normal();
            if axis.dot(along) < 0.0 {
                axis = -axis;
            }
            let c = stations[s][pivot];
            let angle = opts.twist * f;
            let scale = 1.0 + (opts.end_scale - 1.0) * f;
            let along = along.normalized().unwrap_or(axis);
            // A station plane tilted from the path (a corner's miter) holds
            // the profile stretched along the tilt. The turn happens in the
            // section square to the incoming path, and the turned ring is
            // carried back onto the station plane along the path, so the
            // corner ring stays the turned profile, mitered. Only a joint
            // between two path segments is a miter: an end station's plane
            // is the path's own section there (on a curve, square to the
            // analytic tangent rather than to the last chord), and the
            // ring turns within that plane, so the cap stays congruent to
            // the profile.
            let interior = s > 0 && s + 1 < m;
            let tilted = interior && axis.dot(along) < 1.0 - 1e-12;
            let moved: Vec<Point3> = stations[s][..ring_size]
                .iter()
                .map(|&p| {
                    if !tilted {
                        let r = crate::station::rotate_about(p, c, axis, angle);
                        return c + (r - c) * scale;
                    }
                    let square = p - along * (p - c).dot(along);
                    let r = crate::station::rotate_about(square, c, along, angle);
                    let r = c + (r - c) * scale;
                    r - along * ((r - c).dot(axis) / along.dot(axis))
                })
                .collect();
            let mut loops = Vec::with_capacity(lens.len());
            let mut at = 0;
            for &len in &lens {
                loops.push(moved[at..at + len].to_vec());
                at += len;
            }
            rings.push(loops);
        }
        let same_geom = |a: Option<crate::sketch::CurveGeom>,
                         b: Option<crate::sketch::CurveGeom>| match (a, b) {
            (Some(x), Some(y)) => {
                x.center.approx_eq(y.center, tol::POINT_MERGE)
                    && (x.radius - y.radius).abs() <= tol::POINT_MERGE
            }
            _ => false,
        };
        let same_key =
            |a: Option<u32>, b: Option<u32>| matches!((a, b), (Some(x), Some(y)) if x == y);
        // Profile vertex j sits between edges j−1 and j of its loop.
        let mut column_smooth = Vec::with_capacity(lens.len());
        column_smooth.push(
            (0..outer.len())
                .map(|j| {
                    let prev = (j + outer.len() - 1) % outer.len();
                    same_geom(profile.outer_curve(prev), profile.outer_curve(j))
                        || same_key(profile.outer_smooth(prev), profile.outer_smooth(j))
                })
                .collect::<Vec<bool>>(),
        );
        for (i, hole) in holes.iter().enumerate() {
            column_smooth.push(
                (0..hole.len())
                    .map(|j| {
                        let prev = (j + hole.len() - 1) % hole.len();
                        same_geom(profile.hole_curve(i, prev), profile.hole_curve(i, j))
                            || same_key(profile.hole_smooth(i, prev), profile.hole_smooth(i, j))
                    })
                    .collect(),
            );
        }
        let station_smooth: Vec<bool> = (0..m)
            .map(|s| {
                inserted[s]
                    || (s > 0
                        && s + 1 < m
                        && same_geom(
                            band_curves.get(s - 1).copied().flatten(),
                            band_curves.get(s).copied().flatten(),
                        ))
            })
            .collect();
        crate::station::build_skin(&crate::station::SkinSpec {
            stations: rings,
            column_smooth,
            station_smooth,
            cap_start: true,
            cap_end: true,
            claims: None,
            material: None,
            column_fade: None,
        })
        .map_err(|e| match e {
            crate::shape_error::ShapeError::SelfIntersecting { .. } => {
                FollowMeError::SweepSelfIntersects
            }
            _ => FollowMeError::SweepDegenerate,
        })
    }

    /// SketchUp's signature move on any FLAT face: translates `face` rigidly
    /// by `distance` along its outward normal (positive = outward, adding
    /// material; negative = inward, removing it) and rebuilds the side walls.
    /// This is classic translate-and-build — the moved face is a rigid loop, a
    /// wall is erected along each boundary edge whose neighbor does not extend
    /// to follow it, whatever the neighbor's angle.
    ///
    /// (A face carrying an analytic surface — a cylinder/arc wall — is a
    /// different operation: the whole curved wall expands. That lives on the
    /// curves branch. This branch has no surface references, so every facet is
    /// flat and takes the translate-and-build path below. At merge the two are
    /// disjoint by `face.surface` presence — see the flat-face push/pull design.)
    ///
    /// Behavioral contract:
    /// The picked face takes one of two regimes, dispatched on whether it
    /// carries an analytic [`SurfaceRef`](crate::topo::SurfaceRef): a flat
    /// face translates and rebuilds walls; an attributed cylinder wall offsets
    /// its whole logical wall radially.
    ///
    /// **Flat face — translate-and-build:**
    /// - **Transverse neighbor** (perpendicular to the sweep, e.g. a box's
    ///   side wall): the moved edge stays in the neighbor's plane, so the
    ///   neighbor simply extends — the shared ring translates in place, no wall
    ///   is minted. A purely transverse boundary (a box face) keeps the
    ///   bit-identical fast path: pulling a box's top up yields a taller box
    ///   with 6 faces. The fast path refuses typed
    ///   ([`PushPullError::NonManifoldResult`]) only a translation that would
    ///   fold a neighbor's outline over a fixed part of its own boundary (a
    ///   step's low top pulled past the high top); a neighbor vertex merely
    ///   ahead of the face, off to the side, does not limit it.
    ///   [`Object::push_pull_overshoots`] reports such a fold, so callers take
    ///   the boolean path instead.
    /// - **Coplanar neighbor** (a `split_face` sibling sub-face) and **slanted
    ///   neighbor** (a wedge/chamfer face, adjacent facets of an N-gon prism,
    ///   any face produced by Slice) are handled identically: the shared edge
    ///   **unwelds** and a fresh quad wall is erected between the old edge and
    ///   the raised one, so the neighbor keeps its shape and the solid gains a
    ///   facet. Junctions where such an edge meets a transverse one reshape the
    ///   transverse neighbor into a (still planar) stepped polygon — unless the
    ///   junction is a corner of the solid whose neighbor edge runs straight
    ///   along the sweep (a triangle cut corner to corner across a box face):
    ///   there the neighbor's edge simply ends at the raised vertex and the
    ///   step is spliced into the THIRD face across that edge, splitting it
    ///   (see `collinear_step_up`/`collinear_step_down`), since a step in the
    ///   neighbor would double back over its own edge.
    /// - **PULL (outward) is unbounded by neighbor angle:** erecting a prism of
    ///   material on a flat face is always valid however oblique the neighbors,
    ///   so pulls do not refuse on account of the neighbor angles this rework
    ///   is about. (A pull whose new walls would interpenetrate a DISTANT part
    ///   of the same non-convex solid is still refused by the result check
    ///   below — that is a genuine self-intersection, not a neighbor angle.)
    /// - **PUSH (inward) is bounded by validity:** the built result is checked
    ///   for self-intersection ([`validate_sweep_result`]) and refuses typed
    ///   ([`PushPullError::NonManifoldResult`], object byte-identical) the
    ///   moment the moved face would cross the fixed structure it is pushed
    ///   into — for a wedge's slant face that limit is zero (it cannot be
    ///   pushed in at all); pushing far enough to consume the solid refuses as
    ///   [`PushPullError::WouldVanish`].
    /// - Pushing inward through the opposite face is a separate "push through"
    ///   (a boolean subtraction, handled above the kernel op).
    /// - **Inverse:** a pure translate (box) inverts by `push_pull(f', -d)`; a
    ///   wall-building push does NOT — the walls it erects are perpendicular to
    ///   the moved face, so a plain `-d` push cannot re-collapse a slanted
    ///   neighbor's non-coplanar wall. Its exact inverse is the recorded
    ///   [`Object::unbuild_push_pull`], derived and dispatched by
    ///   [`History`](crate::History). (The direct-`push_pull` step-close of a
    ///   *coplanar* sibling still works via `find_collapse_plans`.)
    ///
    /// **Attributed cylinder wall — whole-wall radial**
    /// (the true-curves design §4.6): a face carrying a
    /// [`SurfaceRef::Cylinder`](crate::topo::SurfaceRef) does not translate.
    /// Pushing any facet of a stamped wall acts on the **logical wall**: every
    /// face of this object claiming the same cylinder offsets radially so the
    /// wall's radius changes by exactly `distance` along the picked facet's
    /// outward normal (pulling an outer wall outward grows the radius; pulling
    /// a hole wall toward its axis shrinks the hole). The radial map is affine
    /// in the cross-section plane, so every fully-moved face (wall facets,
    /// full-seam chord walls, caps whose rim is the wall) stays planar by
    /// construction; the surface references map to the new radius (never
    /// dropped — the wall is still exactly that cylinder). Neighbors sharing
    /// vertices with the wall **follow**: they translate (a D-profile's chord
    /// wall), stretch in-plane (caps perpendicular to the axis, radial
    /// pie-slice walls), or pivot (a prism wall tangent to a rounded corner
    /// — two parallel vertical edges always span a plane). A neighbor that
    /// would be bent off any single plane (stepped/bossed walls pinned
    /// elsewhere) refuses with [`PushPullError::WallNeighborNonPlanar`];
    /// every reshaped face must stay simple with holes strictly inside and
    /// mutually disjoint ([`PushPullError::NonManifoldResult`]); an offset
    /// to radius ≤ [`tol::POINT_MERGE`](crate::tol::POINT_MERGE) is
    /// [`PushPullError::RadiusVanishes`]. Inverse property: offsetting by
    /// `distance` then `-distance` on the same facet restores topology and
    /// geometry (within floating-point round-trip tolerance).
    ///
    /// # Errors
    /// See [`PushPullError`]; all leave the object untouched.
    pub fn push_pull(
        &mut self,
        face: FaceId,
        distance: f64,
    ) -> Result<PushPullReport, PushPullError> {
        self.push_pull_impl(face, distance, GuardMode::Enforced)
    }

    /// [`push_pull`](Object::push_pull) in history-replay mode
    /// (DEVELOPMENT.md rule 9): the `WouldVanish` extent check and the
    /// interior-obstruction guard are skipped — the caller is the
    /// [`History`](crate::history::History), which dispatches only recorded
    /// inverses/redos and verifies the result against the recorded state's
    /// fingerprint before committing. Every structural refusal and the
    /// validator backstop still run.
    pub(crate) fn push_pull_replay(
        &mut self,
        face: FaceId,
        distance: f64,
    ) -> Result<PushPullReport, PushPullError> {
        self.push_pull_impl(face, distance, GuardMode::Replay)
    }

    fn push_pull_impl(
        &mut self,
        face: FaceId,
        distance: f64,
        guards: GuardMode,
    ) -> Result<PushPullReport, PushPullError> {
        // --- Step 1: Validate inputs ---
        if self.watertight != crate::topo::WatertightState::Watertight {
            return Err(PushPullError::ObjectNotSolid);
        }
        if !self.faces.contains_key(face) {
            return Err(PushPullError::UnknownFace);
        }
        if !distance.is_finite() || distance.abs() < tol::POINT_MERGE {
            return Err(PushPullError::DistanceTooSmall);
        }

        // Attributed cylinder walls take the whole-wall path: the facet is a
        // chord of a logical wall, and push/pull on it means "offset the
        // wall's radius", never "translate this one facet"
        // (the true-curves design §4.6).
        //
        // Only cylinders take it: a face claiming a sphere, torus or cone
        // with no blend tag is pushed like any planar face, and the moved
        // facet drops its claim below (map-or-drop) — exactly what a Follow
        // Me band always got.
        if matches!(
            self.faces[face].surface,
            Some(crate::topo::SurfaceRef::Cylinder { .. })
        ) {
            return self.offset_cylinder_wall(face, distance, guards);
        }

        let face_normal = self.faces[face].plane.normal();
        let sweep = face_normal * distance;

        let boundary_loops: Vec<LoopId> = std::iter::once(self.faces[face].outer_loop)
            .chain(self.faces[face].inner_loops.iter().copied())
            .collect();

        // Collect all vertex IDs on the moved face (outer + inner loops).
        let moved_vertices: std::collections::BTreeSet<VertexId> = {
            let mut verts = std::collections::BTreeSet::new();
            for &loop_id in &boundary_loops {
                for h in self.loop_half_edges(loop_id) {
                    verts.insert(self.half_edges[h].origin);
                }
            }
            verts
        };

        // Collect neighbor faces: faces that share a boundary edge with the moved face.
        // A boundary edge of the moved face is one where one half-edge is on the moved face
        // and the twin is on a different face.
        let neighbor_faces: Vec<FaceId> = {
            let mut neighbors = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for &loop_id in &boundary_loops {
                for h in self.loop_half_edges(loop_id) {
                    if let Some(twin_h) = self.half_edges[h].twin {
                        let neighbor_loop = self.half_edges[twin_h].loop_id;
                        let neighbor_face = self.loops[neighbor_loop].face;
                        if neighbor_face != face && seen.insert(neighbor_face) {
                            neighbors.push(neighbor_face);
                        }
                    }
                }
            }
            neighbors
        };

        // --- Step 2: Eligibility check ---
        // Classify each boundary half-edge of the moved face by how its
        // neighbor's plane relates to the sweep direction:
        // - dot ~ 0: transverse neighbor (a perpendicular side wall) — translate
        //   the shared vertices in place; the neighbor extends seamlessly.
        // - dot ~ 1: coplanar sibling (a `split_face` cut edge) — unweld and
        //   build a wall along the shared edge.
        // - otherwise: a slanted neighbor — treated identically to a coplanar
        //   one (unweld and build a wall; see the contract above).
        // No twin means an open boundary edge; ObjectNotSolid above should
        // have already refused this, but guard anyway.
        let edge_kinds = self
            .boundary_edge_kinds(face, &boundary_loops)
            .ok_or(PushPullError::NonManifoldResult)?;
        let has_coplanar = edge_kinds
            .values()
            .any(|k| matches!(k, BoundaryEdgeKind::Coplanar));
        let has_slanted = edge_kinds
            .values()
            .any(|k| matches!(k, BoundaryEdgeKind::Slanted));
        // Coplanar siblings (a `split_face` cut edge) and slanted neighbors (a
        // wedge/chamfer/facet wall) are handled by the SAME translate-and-build
        // surgery: unweld the moved face's boundary and erect a fresh quad wall
        // along each such edge (`push_pull_build_walls`). A boundary mixing both
        // is therefore no longer a special case — every non-transverse edge
        // builds a wall, every transverse one extends its neighbor seamlessly.
        let has_wall = has_coplanar || has_slanted;

        // This sweep may exactly close a step built by an earlier
        // coplanar-aware push ( inverse) — detected structurally, the same
        // way `try_collapse_coplanar_step` will apply it below. When it does,
        // the candidate walls' far corners (e.g. an L-shaped wall's original
        // far end) are part of the step machinery being collapsed away, not a
        // genuine fixed obstruction, so the interior-obstruction guard below
        // must not see them as blocking — and indeed must not run for THIS
        // sweep at all: collapsing is the structural inverse of a previously
        // accepted push, so it cannot newly self-intersect.
        // The direct-`push_pull` step-close is reserved for a boundary with no
        // slanted edge: a step weld translates the remaining boundary rigidly,
        // which is wrong for a face that must ALSO build a wall along a slanted
        // edge. Such a push instead routes through translate-and-build and is
        // bounded by result-validation (History still undoes a wall-building
        // push exactly, via the recorded `unbuild_push_pull`).
        let is_collapse = !has_slanted
            && !find_collapse_plans(self, face, &boundary_loops, &edge_kinds, sweep).is_empty();

        // --- Step 3: WouldVanish check (inward push only) ---
        // Heuristic guard: skipped on history replay (rule 9) — a replayed
        // inverse/redo re-enters an accepted state and is verified against
        // its recorded fingerprint by the History instead.
        if distance < 0.0 && !is_collapse && guards == GuardMode::Enforced {
            // Inward push: compute extent = maximum inward signed distance from
            // the moved face's plane over all vertices NOT on the moved face.
            // "Inward" means in the -face_normal direction, so the signed distance
            // from the moved face's plane to each such vertex is positive
            // (they are on the inside of the solid relative to this face).
            // extent is the maximum of those signed distances.
            let moved_face_plane = self.faces[face].plane;
            let mut extent = f64::NEG_INFINITY;
            for (vid, vertex) in &self.vertices {
                if !moved_vertices.contains(&vid) {
                    let sd = moved_face_plane.signed_distance(vertex.position);
                    // For an inward push on a watertight solid, other vertices
                    // should be on the inside (negative sd relative to the outward normal).
                    // The inward signed distance is -sd.
                    let inward_dist = -sd;
                    if inward_dist > extent {
                        extent = inward_dist;
                    }
                }
            }
            // |distance| is the inward push magnitude (distance < 0 so |distance| = -distance).
            if (-distance) >= extent - tol::POINT_MERGE {
                return Err(PushPullError::WouldVanish);
            }
        }

        // Interior-obstruction guard, PURE-TRANSLATE (fast path) only: moving
        // the shared ring in place would fold a neighbor face whose outline
        // the moving ring sweeps across into a self-intersecting shell —
        // every face stays planar and manifold, so the validator cannot see
        // it. Refuse when the region a neighbor's moving boundary sweeps
        // holds a fixed part of that neighbor's boundary
        // ([`Object::translation_folds_a_neighbor`]); a neighbor vertex ahead
        // of the face but off to the side of that region folds nothing (#93,
        // KB-35). [`Object::push_pull_overshoots`] asks the same question, so
        // the app routes such a push to the boolean path first and this is
        // the backstop. Skipped in three cases:
        //   (1) a collapse;
        //   (2) history replay (GuardMode not Enforced, rule 9) — the
        //       recorded-state proof supersedes this best-effort heuristic,
        //       which reads geometry AROUND the sweep and could otherwise
        //       refuse an exact-closure inverse whose pocket walls were
        //       subdivided by adjacent geometry even though the state it
        //       restores was already accepted;
        //   (3) the wall-building path (`has_wall`), which unwelds the
        //       boundary and erects fresh walls rather than translating the
        //       ring in place, so a fixed neighbor vertex ahead is extended
        //       past, never folded — an outward pull is unbounded by neighbor
        //       angle, and both directions are instead bounded by validating
        //       the built result for self-intersection below (which still
        //       catches a distant-geometry collision on a non-convex solid).
        if !is_collapse
            && guards == GuardMode::Enforced
            && !has_wall
            && self.translation_folds_a_neighbor(
                &moved_vertices,
                sweep,
                &self.faces_reshaped_in_plane(face, &moved_vertices),
            )
        {
            return Err(PushPullError::NonManifoldResult);
        }

        // Vertices this sweep translates IN PLACE (every vertex on the fast
        // path; on the wall-building path, those whose every corner in the
        // moved face's loops runs between two transverse edges) drag every
        // face holding them. A face holding one but sharing no edge with the
        // moved face is no neighbor the push refits, and the translation
        // would bend it off its plane: refused typed before any mutation
        // (the app routes such a sweep to the boolean, which grows or cuts
        // the prism instead).
        if !is_collapse {
            let in_place: std::collections::BTreeSet<VertexId> = if has_wall {
                let mut plain: std::collections::BTreeSet<VertexId> =
                    std::collections::BTreeSet::new();
                let mut walled: std::collections::BTreeSet<VertexId> =
                    std::collections::BTreeSet::new();
                for &loop_id in &boundary_loops {
                    let hes: Vec<HalfEdgeId> = self.loop_half_edges(loop_id).collect();
                    let n = hes.len();
                    for k in 0..n {
                        let (h, h_prev) = (hes[k], hes[(k + n - 1) % n]);
                        let v = self.half_edges[h].origin;
                        let wall =
                            |x: &HalfEdgeId| !matches!(edge_kinds[x], BoundaryEdgeKind::Transverse);
                        if wall(&h) || wall(&h_prev) {
                            walled.insert(v);
                        } else {
                            plain.insert(v);
                        }
                    }
                }
                plain.difference(&walled).copied().collect()
            } else {
                moved_vertices.clone()
            };
            let pinned = self.faces_pinned_by_moving(face, &in_place);
            if !pinned.is_empty() {
                // An analytic claim on either side (a cylinder wall facet
                // pushed, or one the touch vertex holds) is the non-manifold
                // case; a plain planar face dragged off its plane by a plain
                // one is named as such.
                let claimed = self.faces[face].surface.is_some()
                    || pinned.iter().any(|&p| self.faces[p].surface.is_some());
                return Err(if claimed {
                    PushPullError::NonManifoldResult
                } else {
                    PushPullError::WallNeighborNonPlanar
                });
            }
        }

        // The moved face's pre-move plane and footprint, for the engulfment
        // guard the wall-build result-validation reuses (captured before the
        // clone is mutated).
        let orig_plane = self.faces[face].plane;
        let old_outer: Vec<Point3> = self.loop_positions(self.faces[face].outer_loop).collect();
        let old_holes: Vec<Vec<Point3>> = self.faces[face]
            .inner_loops
            .iter()
            .map(|&il| self.loop_positions(il).collect())
            .collect();

        // --- Steps 4-6: Clone, mutate, validate, swap ---
        let mut obj = self.clone();
        let mut created_faces: Vec<FaceId> = Vec::new();
        let mut removed_faces: Vec<FaceId> = Vec::new();

        if is_collapse {
            // The sweep exactly closes a coplanar step built by an earlier
            // coplanar-aware push ( inverse): weld the moved face straight
            // back onto the sibling it was raised from, removing the wall and
            // un-stepping the straddling transverse walls, instead of raising
            // a new copy that would immediately coincide with one already
            // there (which `push_pull_build_walls` cannot represent: it
            // always mints a fresh vertex). Checked BEFORE `has_coplanar`:
            // once a step exists, its cut edge classifies as Transverse (the
            // wall built to bridge it is perpendicular to the moved face), so
            // `has_coplanar` alone can no longer detect this case.
            removed_faces =
                try_collapse_coplanar_step(&mut obj, face, &boundary_loops, &edge_kinds, sweep)?
                    .expect("is_collapse implies find_collapse_plans is non-empty");
        } else if has_wall {
            // Translate-and-build (classic SketchUp push/pull): the moved face
            // translates rigidly by `sweep`, every non-transverse boundary edge
            // (a coplanar `split_face` sibling OR a slanted wedge/facet
            // neighbor) unwelds and grows a fresh quad wall, and every
            // transverse neighbor extends seamlessly via spliced junction
            // steps. Topology changes; the walls are recorded for an exact
            // inverse (see `History` / `unbuild_push_pull`).
            created_faces = push_pull_build_walls(
                &mut obj,
                face,
                &boundary_loops,
                &edge_kinds,
                &neighbor_faces,
                sweep,
            )?;
            // Bound the sweep by the built RESULT's validity, reusing the
            // interpenetration / boundary / engulfment checks: an outward pull
            // erects a prism of material and validates for any neighbor angle
            // (bounded only if its walls would ram a distant part of a
            // non-convex solid); an inward push refuses typed the moment the
            // moved face conflicts with the fixed structure it is pushed into.
            validate_sweep_result(
                &obj,
                face,
                orig_plane,
                &old_outer,
                &old_holes,
                &created_faces,
                distance,
            )?;
        } else {
            // Fast path: pure translate mode (all-transverse boundary) —
            // bit-identical to the original box behavior.
            for &vid in &moved_vertices {
                obj.vertices[vid].position = obj.vertices[vid].position + sweep;
            }
            refit_face_plane(&mut obj, face)?;
            for &nf in &neighbor_faces {
                refit_face_plane(&mut obj, nf)?;
            }
        }

        // Walls raised along a drawn circle's rim are chord facets of its
        // cylinder: stamp them so they shade smooth, snap at the circle's
        // center and quadrants, and push as one wall — exactly as a boss
        // raised from the circle itself does.
        if !created_faces.is_empty() {
            stamp_circle_walls(&mut obj, &created_faces, face_normal);
        }
        // The moved face left its plane: an analytic surface claim on it no
        // longer holds (map-or-drop, the true-curves design). Stretched
        // transverse walls keep theirs — their planes are unchanged and they
        // still lie on the same (infinite) cylinder.
        if let Some(f) = obj.faces.get_mut(face) {
            f.surface = None;
            f.blend = None;
        }
        // A stretched neighbour keeps a cylinder claim (its plane and the
        // axis are unchanged), but a sphere, torus or cone facet whose
        // vertices moved along the push is in general no longer a chord facet
        // of its surface: re-check those claims and drop the ones that no
        // longer hold (map-or-drop; never move geometry to keep a claim).
        for &nf in &neighbor_faces {
            let Some(f) = obj.faces.get(nf) else { continue };
            let Some(claim) = f.surface else { continue };
            if matches!(claim, crate::topo::SurfaceRef::Cylinder { .. }) {
                continue;
            }
            let points: Vec<Point3> = std::iter::once(f.outer_loop)
                .chain(f.inner_loops.iter().copied())
                .flat_map(|l| obj.loop_positions(l))
                .collect();
            if !crate::surface::validate_face_claim(&claim, &f.plane, &points, obj.planarity_tol) {
                obj.faces[nf].surface = None;
            }
        }
        // A moved subset of vertices carries an imprinted circle's endpoints
        // off its stored center (a pushed circle's rim, or a hole ring pushed
        // to thicken the solid). Map-or-drop for Edge::curve: an edge the
        // push translated whole (same vertices, moved by the sweep) still is
        // a chord of that circle moved with it, so its claim moves too and the
        // rim keeps its center and quadrant snaps. A rim the wall-building
        // path re-created on fresh vertices got its claim from
        // `stamp_circle_walls` above. Any claim that still no longer holds is
        // dropped so a stale one never trips the validator.
        obj.map_translated_edge_curves(self, &moved_vertices, sweep);
        obj.drop_stale_edge_curves();

        // A face that meets the moved face at a corner only (no shared
        // edge, so Step 2 never classified it: the fans Deform's planarizer
        // and imports leave at a vertex) kept that corner while it moved.
        // When its plane does not contain the sweep it is off its plane
        // now. Refused typed, never folded.
        if face_bent_at_vertices(&obj, &moved_vertices, face).is_some() {
            return Err(PushPullError::WallNeighborNonPlanar);
        }

        // Step 6: Validate (debug) and the always-on release-safe backstop
        //: a near-degenerate sweep that slips past the guards above yet
        // produces invalid topology must be refused, not committed.
        obj.check_invariants();
        obj.validate()
            .map_err(|_| PushPullError::NonManifoldResult)?;
        *self = obj;

        // Step 7: Report. A slanted neighbor's wall is the only case whose
        // removal a plain `push_pull(-d)` cannot re-detect, so only then does
        // the inverse need the recorded un-build. A pure coplanar step still
        // reverses through `find_collapse_plans` and keeps its `-d` inverse.
        let requires_unbuild_inverse = has_slanted && !created_faces.is_empty();
        Ok(PushPullReport {
            face,
            created_faces,
            removed_faces,
            requires_unbuild_inverse,
        })
    }

    /// The exact, recorded inverse of a translate-and-build [`Object::push_pull`]
    /// (the case that erects side walls — a coplanar `split_face` sibling or a
    /// slanted wedge/facet neighbor). Removes the recorded `walls`, welds each
    /// moved-face wall edge back onto the neighbor edge the wall bridged,
    /// un-steps the reshaped transverse neighbors, and returns `face` to where
    /// it began — restoring the pre-push topology exactly.
    ///
    /// This is dispatched only by the [`History`](crate::History) layer as the
    /// derived inverse of a wall-building push; it is not a user gesture. In
    /// the common LIFO case the `walls` a push recorded are still the pristine
    /// quads it built when that push is undone, so their removal is
    /// unambiguous — no re-detection of collapsibility, and no interaction with
    /// [`find_collapse_plans`]' step-close path (which the direct
    /// `push_pull(-d)` inverse of a *coplanar* push still uses). If an
    /// intervening op altered a recorded wall (subdivided it, or appended a
    /// hole via `split_face_inner`), it is no longer a removable pristine quad;
    /// [`find_unbuild_plans`] rejects it and this refuses typed with the object
    /// untouched, in both debug and release — never a validator panic.
    ///
    /// `forward_distance` is the signed distance of the push being inverted;
    /// the inverse sweep is `-forward_distance` along the (unchanged) face
    /// normal. Restores `face`'s original vertex positions to within
    /// floating-point noise.
    ///
    /// # Errors
    /// [`PushPullError::UnknownFace`] for a stale `face`;
    /// [`PushPullError::NonManifoldResult`] if the recorded walls are not all
    /// present as pristine quads this sweep closes, or the result fails
    /// validation (never mutates on `Err` — strong guarantee).
    pub fn unbuild_push_pull(
        &mut self,
        face: FaceId,
        walls: &[FaceId],
        forward_distance: f64,
    ) -> Result<PushPullReport, PushPullError> {
        if !self.faces.contains_key(face) {
            return Err(PushPullError::UnknownFace);
        }
        let normal = self.faces[face].plane.normal();
        // The inverse push travels back along the normal by the forward amount.
        let sweep = normal * (-forward_distance);
        let boundary_loops: Vec<LoopId> = std::iter::once(self.faces[face].outer_loop)
            .chain(self.faces[face].inner_loops.iter().copied())
            .collect();
        let wall_set: std::collections::BTreeSet<FaceId> = walls
            .iter()
            .copied()
            .filter(|&w| self.faces.contains_key(w))
            .collect();

        let moved_vertices: std::collections::BTreeSet<VertexId> = boundary_loops
            .iter()
            .flat_map(|&l| self.loop_half_edges(l))
            .map(|h| self.half_edges[h].origin)
            .collect();

        let mut obj = self.clone();
        let plans = find_unbuild_plans(&obj, &boundary_loops, &wall_set, sweep);
        // Every recorded wall must resolve to exactly one plan; otherwise the
        // recorded inverse cannot faithfully reverse the push, so refuse rather
        // than commit a partial un-build (the object is untouched on Err).
        if plans.len() != wall_set.len() || plans.len() != walls.len() {
            // A recorded wall is no longer a pristine quad (subdivided or
            // consumed by an intervening op that undo did not restore
            // exactly). The exact un-build is impossible: refuse typed,
            // object untouched — the documented "undo fails typed, never
            // corrupts" posture (docs/agents/ROADMAP.md), reached here instead of
            // through `find_collapse_plans`.
            return Err(PushPullError::NonManifoldResult);
        }
        let removed_faces = collapse_plans_surgery(&mut obj, face, &boundary_loops, &plans, sweep)?;

        // Defensive map-or-drop for `Edge::curve` on the recorded-inverse
        // path, mirroring every other push/pull-family mutator
        // (the true-curves design): the inverse translate moves the wall's
        // shared vertices, and any incident edge whose analytic circle claim
        // that move takes off its center must drop, never stay stale (a stale
        // claim panics `check_invariants` in debug / false-refuses in release).
        // `unbuild_push_pull` was authored on the pushpull branch before
        // `Edge::curve` existed and was the one push/pull path missing this.
        // An edge the inverse translated whole carries its claim back with it,
        // exactly as the forward push carried it.
        obj.map_translated_edge_curves(self, &moved_vertices, sweep);
        obj.drop_stale_edge_curves();

        obj.check_invariants();
        obj.validate()
            .map_err(|_| PushPullError::NonManifoldResult)?;
        *self = obj;
        Ok(PushPullReport {
            face,
            created_faces: Vec::new(),
            removed_faces,
            requires_unbuild_inverse: false,
        })
    }

    /// The logical wall of `surface` and the vertices a radial offset of
    /// it moves: every face claiming the same cylinder (slot order,
    /// deterministic), and every vertex on any of them. Disconnected
    /// claimants (stacked bands of one drilled cylinder, boolean fragments)
    /// move together: they all assert the same surface, and moving only
    /// some would leave the rest claiming a radius their neighbors no longer
    /// share.
    fn cylinder_wall_vertices(
        &self,
        surface: &crate::topo::SurfaceRef,
    ) -> (Vec<FaceId>, std::collections::BTreeSet<VertexId>) {
        let wall_faces: Vec<FaceId> = self
            .faces
            .iter()
            .filter(|(_, f)| f.surface.as_ref().is_some_and(|s| s.same_surface(surface)))
            .map(|(fid, _)| fid)
            .collect();
        let moved_vertices = wall_faces
            .iter()
            .flat_map(|&fid| {
                let f = &self.faces[fid];
                std::iter::once(f.outer_loop)
                    .chain(f.inner_loops.iter().copied())
                    .collect::<Vec<_>>()
            })
            .flat_map(|loop_id| self.loop_half_edges(loop_id))
            .map(|h| self.half_edges[h].origin)
            .collect();
        (wall_faces, moved_vertices)
    }

    /// The part of the dry run of a cylinder wall offset's loop-contact
    /// check ([`Object::wall_offset_meets_prepared`]) that does not depend
    /// on the distance: the wall's cylinder and which side of the facet its
    /// axis lies, and the loops of every face the offset reshapes (a face
    /// with a vertex the offset moves), each vertex where it is now and
    /// whether it moves. One scan of the object.
    pub(crate) fn wall_touch_prep(&self, face: FaceId) -> WallTouchPrep {
        let none = WallTouchPrep {
            wall: None,
            faces: Vec::new(),
        };
        let Some(
            surface @ crate::topo::SurfaceRef::Cylinder {
                axis_point,
                axis,
                radius,
            },
        ) = self.faces.get(face).and_then(|f| f.surface)
        else {
            return none;
        };
        let axis_side = self.faces[face].plane.signed_distance(axis_point);
        if axis_side.abs() <= tol::POINT_MERGE {
            return none;
        }
        let sign = if axis_side < 0.0 { 1.0 } else { -1.0 };
        let (_, moved) = self.cylinder_wall_vertices(&surface);
        let faces = self
            .faces
            .keys()
            .map(|fid| face_loop_rings(self, fid, &moved, |v| self.vertices[v].position))
            .filter(|rings| rings.iter().flatten().any(|x| x.2))
            .collect();
        WallTouchPrep {
            wall: Some((axis_point, axis, radius, sign)),
            faces,
        }
    }

    /// Whether offsetting the cylinder wall `prep` was made for by
    /// `distance` would bring two loops of a reshaped face into contact at
    /// a point they do not share ([`rings_touch_apart`]), the refusal
    /// [`Object::push_pull`] answers `NonManifoldResult` for. A read-only
    /// dry run of that one check, for
    /// [`Document::push_pull_check`](crate::Document::push_pull_check): it
    /// moves no vertex, and computes each moved position exactly as the
    /// offset does. `false` for a face that is not a cylinder wall, and for
    /// an offset the push refuses earlier for another reason (a facet
    /// through the axis, a vanishing radius).
    pub(crate) fn wall_offset_meets_prepared(&self, distance: f64, prep: &WallTouchPrep) -> bool {
        let Some((axis_point, axis, radius, sign)) = prep.wall else {
            return false;
        };
        let new_radius = radius + sign * distance;
        if !new_radius.is_finite() || new_radius <= tol::POINT_MERGE {
            return false;
        }
        let scale = new_radius / radius;
        prep.faces.iter().any(|rings| {
            let at: Vec<LoopRing> = rings
                .iter()
                .map(|ring| {
                    ring.iter()
                        .map(|&(v, p, m)| {
                            let p = if m {
                                radial_offset(p, axis_point, axis, scale)
                            } else {
                                p
                            };
                            (v, p, m)
                        })
                        .collect()
                })
                .collect();
            rings_touch_apart(&at)
        })
    }

    /// The whole-wall half of [`Object::push_pull`]
    /// (the true-curves design §4.6): radially offsets the logical
    /// cylinder wall `face` belongs to, changing its radius by `distance`
    /// along `face`'s outward normal.
    ///
    /// Mechanism: every face of this object claiming the same cylinder
    /// ([`SurfaceRef::same_surface`](crate::topo::SurfaceRef::same_surface))
    /// is part of the wall; all their vertices move under the radial map
    /// `p ↦ axis_proj(p) + (p − axis_proj(p)) · r'/r`, which is affine in
    /// the cross-section plane (a uniform 2-D scale about the axis), so any
    /// face **all** of whose vertices move stays planar by construction.
    /// Faces with a mix of moved and fixed vertices stay planar when their
    /// displacement lies in their own plane (caps perpendicular to the
    /// axis, radial pie-slice walls) or when the face pivots as a whole (a
    /// prism wall whose two vertical edges stay parallel); a face that
    /// would genuinely bend refuses with
    /// [`PushPullError::WallNeighborNonPlanar`], and so does a neighbor
    /// claiming a surface of its own (a groove's cylinder) that the move
    /// takes it off. Every reshaped face is
    /// re-fit and re-checked (simple boundary, holes strictly inside,
    /// orientation preserved) and the wall's surface references map to the
    /// new radius — never dropped, the wall is still exactly that cylinder.
    ///
    /// The interpenetration (all-pairs improper contact) and engulfment
    /// (parity ray-cast) sweeps are best-effort obstruction heuristics: they
    /// run only under [`GuardMode::Enforced`] and are SKIPPED on history
    /// replay (rule 9), exactly like [`push_pull`](Object::push_pull)'s
    /// translate-and-build guards and [`extrude_sub_face`]'s obstruction ray.
    /// A replayed inverse/redo re-enters a state the kernel already accepted;
    /// the [`History`](crate::history::History) verifies it against the
    /// recorded fingerprint, so running these heuristics there could refuse
    /// the exact inverse of a push the forward path accepted (they read
    /// geometry around the swept volume, which an intervening edit can make
    /// them misjudge). The structural checks — planarity, hole disjointness,
    /// `refit_face_plane`, and the always-on `validate()` backstop — run in
    /// every mode.
    ///
    /// Strong guarantee: on `Err` the object is untouched (clone, mutate,
    /// validate, swap).
    fn offset_cylinder_wall(
        &mut self,
        face: FaceId,
        distance: f64,
        guards: GuardMode,
    ) -> Result<PushPullReport, PushPullError> {
        let surface = self.faces[face]
            .surface
            .expect("offset_cylinder_wall is only routed to for attributed faces");
        let crate::topo::SurfaceRef::Cylinder {
            axis_point,
            axis,
            radius,
        } = surface
        else {
            unreachable!("offset_cylinder_wall is only routed to for cylinder walls");
        };

        // Radial orientation of the picked facet: a chord plane sits at
        // apothem distance from the axis, on the interior side of an outer
        // wall (outward normal points away from the axis, signed distance of
        // the axis point is negative) and on the exterior side of a hole
        // wall. A plane *through* the axis is not a chord facet of anything;
        // refuse rather than guess a direction.
        let axis_side = self.faces[face].plane.signed_distance(axis_point);
        if axis_side.abs() <= tol::POINT_MERGE {
            return Err(PushPullError::NonManifoldResult);
        }
        let sign = if axis_side < 0.0 { 1.0 } else { -1.0 };
        let new_radius = radius + sign * distance;
        if new_radius <= tol::POINT_MERGE {
            return Err(PushPullError::RadiusVanishes);
        }

        let (wall_faces, moved_vertices) = self.cylinder_wall_vertices(&surface);

        // Clone-mutate-validate-swap (strong guarantee).
        let mut obj = self.clone();
        let scale = new_radius / radius;
        for &vid in &moved_vertices {
            let p = obj.vertices[vid].position;
            obj.vertices[vid].position = radial_offset(p, axis_point, axis, scale);
        }

        // Every face touching a moved vertex is reshaped: re-fit its plane
        // and re-check its boundary. Fully-moved faces are affine images of
        // planar polygons (planar by construction); partially-moved faces
        // must additionally prove they stayed planar or the offset would
        // fold them (WallNeighborNonPlanar, refused — never repaired).
        let affected: Vec<FaceId> = obj
            .faces
            .iter()
            .filter(|(_, f)| {
                std::iter::once(f.outer_loop)
                    .chain(f.inner_loops.iter().copied())
                    .flat_map(|l| obj.loop_half_edges(l))
                    .any(|h| moved_vertices.contains(&obj.half_edges[h].origin))
            })
            .map(|(fid, _)| fid)
            .collect();
        // A face that cannot stay planar is refused as `WallNeighborNonPlanar`,
        // but only after every other reshaped face has been refit: a hole
        // ring that escapes its face, or a boundary that folds, is the more
        // specific refusal, and which of the two faces is visited first (slot
        // order) must not decide the verdict.
        let mut bent = false;
        for &fid in &affected {
            // Planarity first, so a genuinely bent neighbor reports as
            // WallNeighborNonPlanar rather than whatever downstream check a
            // bent loop happens to trip. The Newell fit over the outer loop
            // is the reference plane; every loop vertex must still lie on
            // one plane within the object's planarity tolerance.
            let outer_pts: Vec<Point3> = obj.loop_positions(obj.faces[fid].outer_loop).collect();
            let Ok(fit) = ring_plane(&obj, &outer_pts) else {
                bent = true;
                continue;
            };
            let loops: Vec<LoopId> = std::iter::once(obj.faces[fid].outer_loop)
                .chain(obj.faces[fid].inner_loops.iter().copied())
                .collect();
            let planar = loops.iter().all(|&l| {
                obj.loop_positions(l)
                    .all(|p| fit.signed_distance(p).abs() <= obj.planarity_tol)
            });
            if !planar {
                bent = true;
                continue;
            }
            refit_face_plane(&mut obj, fid)?;
        }
        if bent {
            return Err(PushPullError::WallNeighborNonPlanar);
        }
        // A reshaped neighbor that claims a surface of its own (a groove's
        // cylinder cut into the wall) keeps its plane but not, in general,
        // its claim: its vertices on the wall moved radially about a
        // different axis. Refused as a bent neighbor, never dropped — a
        // claim lost on some facets of a wall would split that wall.
        let bent_off_claim = affected.iter().any(|&fid| {
            let f = &obj.faces[fid];
            f.surface.is_some_and(|claim| {
                !claim.same_surface(&surface) && {
                    let points: Vec<Point3> = std::iter::once(f.outer_loop)
                        .chain(f.inner_loops.iter().copied())
                        .flat_map(|l| obj.loop_positions(l))
                        .collect();
                    !crate::surface::validate_face_claim(
                        &claim,
                        &f.plane,
                        &points,
                        obj.planarity_tol,
                    )
                }
            })
        });
        if bent_off_claim {
            return Err(PushPullError::WallNeighborNonPlanar);
        }

        // Hole loops of a reshaped face must also stay clear of EACH OTHER —
        // growing one tunnel until it swallows a neighboring tunnel keeps
        // every loop simple and inside the outer boundary, which is all
        // `refit_face_plane` checks. Held to the validator's rule (no two
        // holes' interiors overlap, `first_overlapping_holes`) and the loop
        // rule (holes touch only at vertices both hold): two holes drawn
        // touching at one shared vertex are a valid pair, and an offset
        // elsewhere on the face leaves them so.
        for &fid in &affected {
            let holes: Vec<Vec<Point3>> = obj.faces[fid]
                .inner_loops
                .iter()
                .map(|&il| obj.loop_positions(il).collect())
                .collect();
            let normal = obj.faces[fid].plane.normal();
            let touching = (0..holes.len()).any(|i| {
                ((i + 1)..holes.len())
                    .any(|j| boundaries_contact_away_from_shared(&holes[i], &holes[j]))
            });
            if touching || crate::geom2d::first_overlapping_holes(&holes, normal).is_some() {
                return Err(PushPullError::NonManifoldResult);
            }
        }

        // Interpenetration + engulfment guards (DEVELOPMENT.md rule 4;
        // the true-curves design §4.6, review follow-up F2). Best-effort
        // obstruction heuristics: they read geometry AROUND the swept volume,
        // so on history replay (GuardMode not Enforced, rule 9) they are
        // skipped — the recorded-state fingerprint supersedes them, and a
        // whole-wall push's exact inverse (an equal-and-opposite offset that
        // re-enters an accepted state) must never be refused by a guard that
        // reads a shape the forward pass already validated. The structural
        // checks above and the `validate()` backstop below still run.
        if guards == GuardMode::Enforced {
            // Loops of a reshaped face that the offset brings into contact at
            // a point they do not share (a rim vertex on another loop's
            // vertex or edge, a rim edge through another loop's vertex) are
            // refused (`loops_touch_apart`). A contact test like the sweep
            // below, so replay skips it: the exact inverse of an offset that
            // parted such a pair in a damaged file re-enters that file's
            // state and must not be refused.
            for &fid in &affected {
                if loops_touch_apart(&obj, fid, &moved_vertices, |v| obj.vertices[v].position) {
                    return Err(PushPullError::NonManifoldResult);
                }
            }
            // The radial map can move the wall a long way, and everything
            // above only re-validates faces sharing a moved vertex — a grown
            // wall passing straight through geometry it shares nothing with
            // (another shell, or a distant feature of this one) would come out
            // planar, twin-consistent, and invisible to the structural
            // validator. Every reshaped face is therefore tested against every
            // other face of the object — same shell or not — and any contact
            // that is not along elements the two faces legitimately share
            // (common vertices, twin edges) refuses the offset. Mirrors the
            // stretch-mode guard of the generalized push/pull so the two unify
            // at integration.
            let affected_set: std::collections::BTreeSet<FaceId> =
                affected.iter().copied().collect();
            let all_faces: Vec<FaceId> = obj.faces.keys().collect();
            for &t in &affected {
                for &g in &all_faces {
                    if g == t || (affected_set.contains(&g) && g <= t) {
                        continue;
                    }
                    if faces_improperly_contact(&obj, t, g) {
                        return Err(PushPullError::NonManifoldResult);
                    }
                }
            }
            // Engulfment guard: catches a shell the wall sweeps cleanly PAST
            // (afterwards nothing touches, and the entombed/newly-exposed shell
            // still validates) — extracted so both guards share one Enforced
            // gate. Uses `self` (pre-offset geometry, not yet swapped) and
            // `obj` (post-offset).
            self.offset_engulfment_guard(&obj, &affected_set)?;
        }

        // The wall still is exactly that cylinder, one radius over: map the
        // references (map-or-drop — this is the map half). Bitwise-shared
        // value across the group, like extrusion stamps it.
        let new_surface = crate::topo::SurfaceRef::Cylinder {
            axis_point,
            axis,
            radius: new_radius,
        };
        for &fid in &wall_faces {
            obj.faces[fid].surface = Some(new_surface);
        }
        // Neighbors that translate/stretch/pivot under the radial map can carry
        // an imprinted circle's endpoints off its center; drop any per-edge
        // claim that no longer holds (the wall FACES' surface refs mapped above
        // are a separate, still-valid claim).
        obj.drop_stale_edge_curves();

        obj.check_invariants();
        obj.validate()
            .map_err(|_| PushPullError::NonManifoldResult)?;
        *self = obj;

        Ok(PushPullReport {
            face,
            created_faces: Vec::new(),
            removed_faces: Vec::new(),
            // A radial offset inverts exactly by push_pull(-distance) on the
            // same facet; it builds no walls, so no recorded UnbuildPushPull.
            requires_unbuild_inverse: false,
        })
    }

    /// The engulfment half of [`offset_cylinder_wall`](Object::offset_cylinder_wall)'s
    /// obstruction guard (best-effort, GuardMode::Enforced only — see that
    /// method's contract for why replay skips it). Contact detection cannot
    /// see a shell the wall sweeps cleanly PAST — afterwards nothing touches
    /// anything, and the entombed (or newly exposed) shell still validates.
    /// Refuse if any vertex of a non-moving shell changes its point-in-solid
    /// classification against the moving shells' faces between the pre- and
    /// post-offset positions (parity ray-cast, the boolean classifier's
    /// mechanism — exact for every neighbor motion class: radial, translating,
    /// and pivoting alike).
    ///
    /// Why testing VERTICES suffices (completeness): the volume the offset
    /// claims (grow) or vacates (shrink) is bounded by the moving shells' OLD
    /// boundary and their NEW boundary. A non-moving shell that intersects
    /// that volume either
    ///   (a) crosses the OLD boundary — impossible for valid input: those were
    ///       real faces of this object, and the improper face contact that
    ///       crossing implies cannot have been present before the call;
    ///   (b) crosses the NEW boundary — a transversal intersection of two
    ///       planar faces is a line segment whose endpoints cross a boundary
    ///       edge of one face inside the other, exactly what the all-pairs
    ///       sweep in the caller refuses (coplanar overlap is probed per
    ///       boundary-cut interval there too); or
    ///   (c) touches neither boundary — then it lies ENTIRELY inside the swept
    ///       volume, every one of its vertices changed classification, and
    ///       this test sees the change.
    /// A shell therefore cannot straddle the swept volume "between vertices":
    /// straddling means crossing its boundary, which is case (a) or (b).
    /// Same-shell geometry needs no vertex test: anything connected to the
    /// wall either moved with it or is held by the boundary/hole checks in the
    /// caller (e.g. a cap imprint orphaned by a shrink refuses in
    /// `refit_face_plane`).
    ///
    /// `self` holds the pre-offset geometry; `obj` (a clone with coincident
    /// ids) holds the post-offset geometry.
    fn offset_engulfment_guard(
        &self,
        obj: &Object,
        affected_set: &std::collections::BTreeSet<FaceId>,
    ) -> Result<(), PushPullError> {
        let moving_shells: Vec<crate::ids::ShellId> = obj
            .shells
            .iter()
            .filter(|(_, sh)| sh.faces.iter().any(|f| affected_set.contains(f)))
            .map(|(id, _)| id)
            .collect();
        let shell_faces = |o: &Object| -> Vec<ShellFace> {
            moving_shells
                .iter()
                .flat_map(|&sid| o.shells[sid].faces.iter().copied())
                .map(|fid| {
                    let f = &o.faces[fid];
                    (
                        f.plane,
                        o.loop_positions(f.outer_loop).collect(),
                        f.inner_loops
                            .iter()
                            .map(|&il| o.loop_positions(il).collect())
                            .collect(),
                    )
                })
                .collect()
        };
        let old_faces = shell_faces(self);
        let new_faces = shell_faces(obj);
        for (sid, sh) in &obj.shells {
            if moving_shells.contains(&sid) {
                continue;
            }
            let verts: std::collections::BTreeSet<VertexId> = sh
                .faces
                .iter()
                .flat_map(|&fid| {
                    let f = &obj.faces[fid];
                    std::iter::once(f.outer_loop)
                        .chain(f.inner_loops.iter().copied())
                        .collect::<Vec<_>>()
                })
                .flat_map(|lid| obj.loop_half_edges(lid).collect::<Vec<_>>())
                .map(|h| obj.half_edges[h].origin)
                .collect();
            for &vid in &verts {
                // Non-moving shells never move: the position is identical in
                // `self` and `obj`.
                let p = obj.vertices[vid].position;
                if point_in_shell_faces(&old_faces, p) != point_in_shell_faces(&new_faces, p) {
                    return Err(PushPullError::NonManifoldResult);
                }
            }
        }
        Ok(())
    }

    /// Whether `p` lies on `face`'s plane and inside its outer boundary but
    /// outside its holes — how a caller finds the face a point of a drawing
    /// lands in across successive splits.
    /// `false` for a stale face.
    pub fn face_contains_point(&self, face: FaceId, p: Point3) -> bool {
        let Some(f) = self.faces.get(face) else {
            return false;
        };
        if f.plane.signed_distance(p).abs() > tol::PLANE_DIST {
            return false;
        }
        let normal = f.plane.normal();
        let outer: Vec<Point3> = self.loop_positions(f.outer_loop).collect();
        if !point_inside_polygon(p, &outer, normal) {
            return false;
        }
        !f.inner_loops.iter().any(|&il| {
            let hole: Vec<Point3> = self.loop_positions(il).collect();
            point_inside_polygon(p, &hole, normal)
        })
    }

    /// Whether `p` is within `dist` of this Object's surface: close to the
    /// plane of a face and inside its outline, or close to an edge.
    pub(crate) fn point_on_surface_within(&self, p: Point3, dist: f64) -> bool {
        self.faces.values().any(|f| {
            if f.plane.signed_distance(p).abs() > dist {
                return false;
            }
            let normal = f.plane.normal();
            let outer: Vec<Point3> = self.loop_positions(f.outer_loop).collect();
            let holes: Vec<Vec<Point3>> = f
                .inner_loops
                .iter()
                .map(|&l| self.loop_positions(l).collect())
                .collect();
            let near = |ring: &[Point3]| crate::geom2d::point_on_ring_within(p, ring, dist);
            near(&outer)
                || holes.iter().any(|h| near(h))
                || (point_inside_polygon(p, &outer, normal)
                    && !holes.iter().any(|h| point_inside_polygon(p, h, normal)))
        })
    }

    /// Decides how a closed loop drawn on `face` imprints: a loop clear of
    /// the face boundary becomes a new sub-face ([`Object::split_face_inner`]);
    /// a loop that RUNS ALONG part of the outer boundary (a rectangle drawn
    /// from one edge's midpoint to another's, or flush against an edge)
    /// contributes only its off-boundary sides, each maximal run of which is
    /// a boundary-to-boundary chord for [`Object::split_face`]. The drawn
    /// region then exists as one of the split's faces rather than as a
    /// hole-bounded sub-face — which is what SketchUp users expect when they
    /// draw right up to an edge.
    ///
    /// Pure classification: no mutation, no tolerance beyond
    /// [`tol::POINT_MERGE`](crate::tol::POINT_MERGE). This looks at `face`'s
    /// OWN outer boundary only: a loop that only touches it at isolated
    /// points (no shared segment) stays [`LoopImprintPlan::Inner`] here.
    /// Drawing on a face as a user does goes through the drafting engine
    /// ([`crate::Document::draft`]), which arranges the loop against every
    /// edge of the plane's drawing.
    ///
    /// # Errors
    /// - [`StickyError::UnknownFace`] — stale `face`.
    /// - [`StickyError::PathTooShort`] — fewer than three points.
    pub fn plan_loop_imprint(
        &self,
        face: FaceId,
        loop_path: &[Point3],
    ) -> Result<LoopImprintPlan, StickyError> {
        let f = self.faces.get(face).ok_or(StickyError::UnknownFace)?;
        if loop_path.len() < 3 {
            return Err(StickyError::PathTooShort);
        }
        let outer: Vec<Point3> = self.loop_positions(f.outer_loop).collect();
        let on_boundary = |p: Point3| -> bool {
            (0..outer.len()).any(|i| {
                point_on_segment(p, outer[i], outer[(i + 1) % outer.len()], tol::POINT_MERGE)
            })
        };
        let n = loop_path.len();
        // A segment lies on the boundary when both its endpoints AND its
        // midpoint do — the midpoint test rejects a chord that merely joins
        // two boundary points across the interior.
        let seg_on_boundary: Vec<bool> = (0..n)
            .map(|i| {
                let a = loop_path[i];
                let b = loop_path[(i + 1) % n];
                let mid = Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, (a.z + b.z) / 2.0);
                on_boundary(a) && on_boundary(b) && on_boundary(mid)
            })
            .collect();
        if !seg_on_boundary.iter().any(|&b| b) {
            return Ok(LoopImprintPlan::Inner(loop_path.to_vec()));
        }
        if seg_on_boundary.iter().all(|&b| b) {
            // The loop IS the boundary: nothing to cut.
            return Ok(LoopImprintPlan::Nothing);
        }
        // Rotate so index 0 starts an on-boundary run, then collect every
        // maximal run of OFF-boundary segments as one chord path.
        let start = (0..n)
            .find(|&i| seg_on_boundary[i] && !seg_on_boundary[(i + 1) % n])
            .expect("a mixed loop has a boundary→interior transition");
        let mut chords: Vec<Vec<Point3>> = Vec::new();
        let mut current: Vec<Point3> = Vec::new();
        for k in 1..=n {
            let i = (start + k) % n;
            if seg_on_boundary[i] {
                // The chord already ends at this segment's start (pushed as
                // the previous off-boundary segment's end).
                if !current.is_empty() {
                    chords.push(std::mem::take(&mut current));
                }
            } else {
                if current.is_empty() {
                    current.push(loop_path[i]);
                }
                current.push(loop_path[(i + 1) % n]);
            }
        }
        Ok(LoopImprintPlan::Chords(chords))
    }

    /// Sticky rule inside an Object: imprints a closed `loop_path` strictly
    /// inside `face`, splitting it into a new coplanar **sub-face** (the loop
    /// interior) plus the parent face, which now carries the loop as a hole.
    /// This is the within-Object "draw a rectangle on a face" gesture; the
    /// sub-face can then be push/pulled (emboss/recess).
    ///
    /// Purely additive surgery — no existing boundary is rewired. The loop edges
    /// become twin half-edge pairs (sub-face on one side, the parent's hole on
    /// the other), so the mesh stays manifold and watertight. The sub-face shares
    /// the parent's plane and outward normal.
    ///
    /// Requires a simple loop **strictly interior** to the face (on its plane,
    /// inside the outer boundary). A loop that fully encloses existing holes —
    /// shapes, bosses, recesses, or holes drawn earlier — adopts them as holes
    /// of the new sub-face; a loop touching the boundary, crossing or touching
    /// a hole, or self-intersecting refuses cleanly. (Drawing a loop that
    /// touches or crosses the face's edges or its shapes goes through the
    /// drafting engine, [`crate::Document::draft`], which lowers it to the
    /// cuts and re-traces it needs.)
    ///
    /// # Errors
    /// See [`StickyError`]; all leave the object untouched.
    pub fn split_face_inner(
        &mut self,
        face: FaceId,
        loop_path: &[Point3],
    ) -> Result<FaceSplitInnerReport, StickyError> {
        self.split_face_inner_impl(face, loop_path, None, &[], &[])
    }

    /// [`Object::split_face_inner`] carrying the analytic circle the imprinted
    /// loop's edges are chord facets of, so a later push-through re-attributes
    /// the tunnel walls as [`SurfaceRef::Cylinder`](crate::topo::SurfaceRef)
    /// instead of losing the circle at the imprint (the true-curves design,
    /// playtest fix C3). `curve` is stamped onto every edge of the new loop —
    /// correct for a drawn circle, a closed chain of chord facets of ONE
    /// circle. `None` behaves exactly like [`Object::split_face_inner`]. A
    /// loop that is only partly a curve (a pie or segment: an arc closed by
    /// lines) uses [`Object::split_face_inner_with_curves`].
    ///
    /// The caller owns the truth: `curve.center`/`radius` must be the circle
    /// the `loop_path` vertices actually lie on (the drawing tool computed it).
    /// The kernel never fits a circle to the points — a wrong claim is caught
    /// by the validator, never silently repaired.
    pub fn split_face_inner_with_curve(
        &mut self,
        face: FaceId,
        loop_path: &[Point3],
        curve: Option<crate::sketch::CurveGeom>,
    ) -> Result<FaceSplitInnerReport, StickyError> {
        let curves = curve
            .map(|g| vec![Some(g); loop_path.len()])
            .unwrap_or_default();
        self.split_face_inner_impl(face, loop_path, None, &curves, &[])
    }

    /// [`Object::split_face_inner`] with a per-edge analytic claim: `curves[k]`
    /// is the circle loop edge `k` (`loop_path[k]` → `loop_path[k+1]`, the
    /// last closing back to the first) is a chord facet of, or `None` for a
    /// plain edge. This is how an arc closed by lines (a pie or segment) keeps
    /// its arc on a face exactly as the same shape keeps it in a ground
    /// sketch. Empty `curves` claims nothing.
    ///
    /// # Errors
    /// [`StickyError::CurveClaimOffLoop`] when `curves` is neither empty nor
    /// one entry per edge, or a claimed edge's endpoints are not on its
    /// circle; plus everything [`Object::split_face_inner`] refuses.
    pub fn split_face_inner_with_curves(
        &mut self,
        face: FaceId,
        loop_path: &[Point3],
        curves: &[Option<crate::sketch::CurveGeom>],
    ) -> Result<FaceSplitInnerReport, StickyError> {
        self.split_face_inner_impl(face, loop_path, None, curves, &[])
    }

    /// [`Object::split_face_inner`] with explicit attributes for the created
    /// sub-face. This is undo's path for reversing a `merge_inner_face` —
    /// the merge report snapshotted the dissolved sub-face's attributes
    /// ([`FaceMergeInnerReport::sub_face_attrs`]) so the sub-face comes back
    /// with exactly what it carried, never a fresh copy inherited from the
    /// current parent (which would resurrect an analytic surface claim the
    /// sub-face had legitimately lost, or lose its own paint). `None` = the
    /// sub-face inherits the parent's attributes (the forward/tool
    /// semantics).
    pub fn split_face_inner_with_attrs(
        &mut self,
        face: FaceId,
        loop_path: &[Point3],
        restore: Option<crate::topo::FaceAttrs>,
    ) -> Result<FaceSplitInnerReport, StickyError> {
        self.split_face_inner_impl(face, loop_path, restore, &[], &[])
    }

    /// Shared body of the [`Object::split_face_inner`] family. `restore` is
    /// the undo attribute snapshot (see [`Object::split_face_inner_with_attrs`]);
    /// `curve` stamps the imprinted loop's edges (see
    /// [`Object::split_face_inner_with_curve`]). `edge_attrs` gives each
    /// loop edge back the attribute dictionary it carried when a
    /// `merge_inner_face` dissolved it ([`FaceMergeInnerReport::edge_attrs`]),
    /// in the same per-edge order as `curves`; empty gives every new edge
    /// none (the forward/tool semantics). Crate-internal so history's
    /// dispatch can supply them all at once.
    pub(crate) fn split_face_inner_impl(
        &mut self,
        face: FaceId,
        loop_path: &[Point3],
        restore: Option<crate::topo::FaceAttrs>,
        curves: &[Option<crate::sketch::CurveGeom>],
        edge_attrs: &[crate::attr::AttrDict],
    ) -> Result<FaceSplitInnerReport, StickyError> {
        // ---- validation (no mutation) ----
        if !self.faces.contains_key(face) {
            return Err(StickyError::UnknownFace);
        }
        if loop_path.len() < 3 {
            return Err(StickyError::PathTooShort);
        }
        if !curves.is_empty() && curves.len() != loop_path.len() {
            return Err(StickyError::CurveClaimOffLoop);
        }
        if !edge_attrs.is_empty() && edge_attrs.len() != loop_path.len() {
            return Err(StickyError::WouldCorrupt);
        }
        let face_plane = self.faces[face].plane;
        let normal = face_plane.normal();
        let n = loop_path.len();

        // No zero-length edges.
        for k in 0..n {
            if loop_path[k].approx_eq(loop_path[(k + 1) % n], tol::POINT_MERGE) {
                return Err(StickyError::LoopSelfIntersects);
            }
        }

        // Every vertex on the plane and strictly inside the face region, the
        // loop simple, its edges clear of the boundary and of every hole ring;
        // holes it fully encloses come back to be adopted by the sub-face.
        let adopted = self.check_loop_strictly_inside(face, loop_path, None)?;

        // Normalise winding to CCW seen from the face normal, so the sub-face
        // faces the same way as the parent.
        let mut pts = loop_path.to_vec();
        let reversed = signed_area_on_plane(&pts, normal) < 0.0;
        if reversed {
            pts.reverse();
        }
        // Per-edge claims follow the winding: edge `i` of the reversed loop
        // (`pts[i]` → `pts[i+1]`) is edge `n-2-i` (mod n) of the caller's.
        let curves: Vec<Option<crate::sketch::CurveGeom>> = if curves.is_empty() {
            vec![None; n]
        } else if reversed {
            (0..n).map(|i| curves[(2 * n - 2 - i) % n]).collect()
        } else {
            curves.to_vec()
        };
        // Edge dictionaries follow the winding the same way.
        let edge_attrs: Vec<crate::attr::AttrDict> = if edge_attrs.is_empty() {
            vec![crate::attr::AttrDict::new(); n]
        } else if reversed {
            (0..n)
                .map(|i| edge_attrs[(2 * n - 2 - i) % n].clone())
                .collect()
        } else {
            edge_attrs.to_vec()
        };

        // The caller owns the analytic truth: a supplied circle claim must
        // describe the edge it is stamped onto (both endpoints chord facet
        // endpoints, i.e. on the circle). Reject a mismatch up front with a
        // typed error — the kernel never fits a circle to the points and
        // never commits stale metadata (map-or-drop; the same invariant the
        // validator enforces, checked here before any surgery so a wrong
        // claim is a clean refusal, not a corruption backstop).
        for (k, g) in curves.iter().enumerate() {
            let Some(g) = g else {
                continue;
            };
            if !curve_geom_is_finite(g) || g.radius <= tol::POINT_MERGE {
                return Err(StickyError::CurveClaimOffLoop);
            }
            for p in [pts[k], pts[(k + 1) % n]] {
                if ((p - g.center).length() - g.radius).abs() > self.planarity_tol {
                    return Err(StickyError::CurveClaimOffLoop);
                }
            }
        }

        // ---- additive surgery on a clone (strong guarantee) ----
        let mut obj = self.clone();

        let verts: Vec<VertexId> = pts
            .iter()
            .map(|&p| {
                obj.vertices.insert(Vertex {
                    position: p,
                    outgoing: HalfEdgeId::default(),
                })
            })
            .collect();

        let sub_loop = obj.loops.insert(Loop {
            face: FaceId::default(),
            first_half_edge: HalfEdgeId::default(),
            kind: LoopKind::Outer,
        });
        let hole_loop = obj.loops.insert(Loop {
            face,
            first_half_edge: HalfEdgeId::default(),
            kind: LoopKind::Inner,
        });
        // Imprinted sub-face inherits the parent face's material, UV frame
        // ( +  extension), and analytic surface (a sub-face of a chord facet
        // lies on the same chord plane of the same cylinder) — unless undo
        // supplied the dissolved sub-face's own snapshot to restore.
        let sub_attrs = restore.unwrap_or_else(|| obj.faces[face].attrs());
        let sub_face = obj.faces.insert(Face {
            outer_loop: sub_loop,
            inner_loops: Vec::new(),
            plane: face_plane,
            material: sub_attrs.material,
            back_material: sub_attrs.back_material,
            uv_frame: sub_attrs.uv_frame,
            surface: sub_attrs.surface,
            blend: sub_attrs.blend,
            attrs: sub_attrs.attrs,
        });
        obj.loops[sub_loop].face = sub_face;

        // sub-face half-edges: h_sub[k] = verts[k] -> verts[k+1] (CCW).
        let h_sub: Vec<HalfEdgeId> = (0..n)
            .map(|k| {
                obj.half_edges.insert(HalfEdge {
                    origin: verts[k],
                    twin: None,
                    next: HalfEdgeId::default(),
                    prev: HalfEdgeId::default(),
                    edge: EdgeId::default(),
                    loop_id: sub_loop,
                })
            })
            .collect();
        // hole half-edges: h_hole[k] = twin of h_sub[k] = verts[k+1] -> verts[k] (CW).
        let h_hole: Vec<HalfEdgeId> = (0..n)
            .map(|k| {
                obj.half_edges.insert(HalfEdge {
                    origin: verts[(k + 1) % n],
                    twin: None,
                    next: HalfEdgeId::default(),
                    prev: HalfEdgeId::default(),
                    edge: EdgeId::default(),
                    loop_id: hole_loop,
                })
            })
            .collect();

        let mut new_edges = Vec::with_capacity(n);
        for k in 0..n {
            obj.half_edges[h_sub[k]].next = h_sub[(k + 1) % n];
            obj.half_edges[h_sub[k]].prev = h_sub[(k + n - 1) % n];
            // The hole winds opposite, so its `next` walks the array backwards.
            obj.half_edges[h_hole[k]].next = h_hole[(k + n - 1) % n];
            obj.half_edges[h_hole[k]].prev = h_hole[(k + 1) % n];

            obj.half_edges[h_sub[k]].twin = Some(h_hole[k]);
            obj.half_edges[h_hole[k]].twin = Some(h_sub[k]);
            // Each edge of a drawn circle or arc is a chord facet of its
            // circle: stamp the caller's per-edge claim so a later push or
            // push-through attributes the walls (true-curves C3).
            let edge = obj.edges.insert(Edge {
                half_edge: h_sub[k],
                twin_half_edge: Some(h_hole[k]),
                curve: curves[k],
                soft: false,
                crease: false,
                polygon: None,
                attrs: AttrSlot::NONE,
            });
            obj.set_edge_attrs(edge, edge_attrs[k].clone());
            obj.half_edges[h_sub[k]].edge = edge;
            obj.half_edges[h_hole[k]].edge = edge;
            new_edges.push(edge);

            obj.vertices[verts[k]].outgoing = h_sub[k];
        }
        obj.loops[sub_loop].first_half_edge = h_sub[0];
        obj.loops[hole_loop].first_half_edge = h_hole[0];
        obj.faces[face].inner_loops.push(hole_loop);
        // The loop was drawn AROUND these holes: they now belong to the new
        // sub-face. Their rings, twins, and vertices are untouched — only the
        // owning face changes — so whatever sits across each hole (a nested
        // shape, a boss's walls) is carried along unchanged.
        for &il in &adopted {
            obj.faces[face].inner_loops.retain(|&l| l != il);
            obj.faces[sub_face].inner_loops.push(il);
            obj.loops[il].face = sub_face;
        }

        // The sub-face joins the parent's shell.
        let shell = obj
            .shells
            .iter()
            .find(|(_, s)| s.faces.contains(&face))
            .map(|(id, _)| id)
            .expect("parent face belongs to a shell");
        obj.shells[shell].faces.push(sub_face);

        obj.check_invariants();
        // Always-on backstop (generalized in): release WASM compiles
        // out check_invariants(), so re-validate and refuse — never commit — an
        // op that slipped past the up-front guards yet corrupted topology.
        obj.validate().map_err(|_| StickyError::WouldCorrupt)?;
        *self = obj;
        Ok(FaceSplitInnerReport {
            sub_face,
            parent: face,
            new_edges,
            adopted_holes: adopted,
        })
    }

    /// Inverse of [`split_face_inner`]: dissolves an imprinted `sub_face` back
    /// into its parent, removing the loop and the parent's hole. Deletes the
    /// sub-face, its loop, the parent's matching hole loop, and the shared edges,
    /// half-edges, and vertices. Holes the sub-face carried — nested shapes, or
    /// a boss, recess, or hole it was drawn around — are handed back to the
    /// parent, never deleted; undo re-imprints the same loop, which adopts them
    /// again.
    ///
    /// # Errors
    /// [`StickyError::UnknownFace`] for a stale handle, [`StickyError::NotAnInnerFace`]
    /// if `sub_face` is not a clean imprinted island (its boundary not entirely
    /// twinned with one parent's hole loop). All leave the object untouched.
    pub fn merge_inner_face(
        &mut self,
        sub_face: FaceId,
    ) -> Result<FaceMergeInnerReport, StickyError> {
        if !self.faces.contains_key(sub_face) {
            return Err(StickyError::UnknownFace);
        }
        let sub_loop = self.faces[sub_face].outer_loop;
        let h_sub: Vec<HalfEdgeId> = self.loop_half_edges(sub_loop).collect();

        // Every sub-loop half-edge must be twinned onto a single Inner loop of a
        // single other parent face.
        let mut hole_loop: Option<LoopId> = None;
        let mut h_hole: Vec<HalfEdgeId> = Vec::with_capacity(h_sub.len());
        for &h in &h_sub {
            let t = self.half_edges[h].twin.ok_or(StickyError::NotAnInnerFace)?;
            let l = self.half_edges[t].loop_id;
            match hole_loop {
                None => hole_loop = Some(l),
                Some(hl) if hl == l => {}
                Some(_) => return Err(StickyError::NotAnInnerFace),
            }
            h_hole.push(t);
        }
        let hole_loop = hole_loop.ok_or(StickyError::NotAnInnerFace)?;
        if self.loops[hole_loop].kind != LoopKind::Inner {
            return Err(StickyError::NotAnInnerFace);
        }
        let parent = self.loops[hole_loop].face;
        if parent == sub_face {
            return Err(StickyError::NotAnInnerFace);
        }

        // Capture loop positions (sub-loop order) so the op is invertible (redo).
        let loop_path: Vec<Point3> = h_sub
            .iter()
            .map(|&h| self.vertices[self.half_edges[h].origin].position)
            .collect();
        // Snapshot the sub-face's attribute state so undo restores exactly
        // what it carried — see FaceMergeInnerReport::sub_face_attrs.
        let sub_face_attrs = self.faces[sub_face].attrs();
        // ...and each loop edge's circle claim, for the same reason.
        let curves: Vec<Option<crate::sketch::CurveGeom>> = h_sub
            .iter()
            .map(|&h| self.edges[self.half_edges[h].edge].curve)
            .collect();
        // ...and each loop edge's attribute dictionary (empty when no loop
        // edge carries one, the common case).
        let edge_attrs: Vec<crate::attr::AttrDict> = if h_sub
            .iter()
            .all(|&h| self.edges[self.half_edges[h].edge].attrs.is_none())
        {
            Vec::new()
        } else {
            h_sub
                .iter()
                .map(|&h| {
                    self.edge_attrs(self.half_edges[h].edge)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect()
        };

        // ---- removal surgery on a clone ----
        let mut obj = self.clone();
        let verts: Vec<VertexId> = h_sub.iter().map(|&h| obj.half_edges[h].origin).collect();
        obj.faces[parent].inner_loops.retain(|&l| l != hole_loop);
        // Whatever the sub-face encloses goes back to the parent: dissolving a
        // shape never deletes what was drawn or built inside it.
        let sub_holes = std::mem::take(&mut obj.faces[sub_face].inner_loops);
        for il in sub_holes {
            obj.loops[il].face = parent;
            obj.faces[parent].inner_loops.push(il);
        }
        for &h in &h_sub {
            obj.edges.remove(obj.half_edges[h].edge);
        }
        for &h in h_sub.iter().chain(h_hole.iter()) {
            obj.half_edges.remove(h);
        }
        obj.loops.remove(sub_loop);
        obj.loops.remove(hole_loop);
        obj.faces.remove(sub_face);
        for (_, s) in obj.shells.iter_mut() {
            s.faces.retain(|&f| f != sub_face);
        }
        for &v in &verts {
            obj.vertices.remove(v);
        }

        obj.check_invariants();
        // Always-on backstop.
        obj.validate().map_err(|_| StickyError::WouldCorrupt)?;
        *self = obj;
        Ok(FaceMergeInnerReport {
            parent,
            loop_path,
            sub_face_attrs,
            curves,
            edge_attrs,
        })
    }

    /// Whether `face` is a flat imprinted sub-face (its boundary entirely twinned
    /// with one coplanar parent's hole loop) — the kind [`extrude_sub_face`]
    /// raises into a boss or recess.
    pub fn is_flat_sub_face(&self, face: FaceId) -> bool {
        self.flat_sub_face(face).is_some()
    }

    /// `(parent, hole_loop, sub half-edges, hole half-edges)` if `face` is a flat
    /// imprinted sub-face, else `None`. `h_hole[k]` is the twin of `h_sub[k]`.
    fn flat_sub_face(
        &self,
        face: FaceId,
    ) -> Option<(FaceId, LoopId, Vec<HalfEdgeId>, Vec<HalfEdgeId>)> {
        if !self.faces.contains_key(face) || !self.faces[face].inner_loops.is_empty() {
            return None;
        }
        let sub_loop = self.faces[face].outer_loop;
        let h_sub: Vec<HalfEdgeId> = self.loop_half_edges(sub_loop).collect();
        if h_sub.len() < 3 {
            return None;
        }
        let mut hole_loop: Option<LoopId> = None;
        let mut h_hole = Vec::with_capacity(h_sub.len());
        for &h in &h_sub {
            let t = self.half_edges[h].twin?;
            let l = self.half_edges[t].loop_id;
            match hole_loop {
                None => hole_loop = Some(l),
                Some(hl) if hl == l => {}
                Some(_) => return None,
            }
            h_hole.push(t);
        }
        let hole_loop = hole_loop?;
        if self.loops[hole_loop].kind != LoopKind::Inner {
            return None;
        }
        let parent = self.loops[hole_loop].face;
        if parent == face {
            return None;
        }
        Some((parent, hole_loop, h_sub, h_hole))
    }

    /// `(parent, hole_loop)` if `face` is an imprint: its outer loop entirely
    /// twinned to one Inner loop of one other face facing the same way.
    /// Unlike [`flat_sub_face`](Self::flat_sub_face) this allows the face
    /// to carry holes of its own (nested imprints), so a nested imprint's
    /// outer is itself an imprint.
    pub(crate) fn imprint_parent(&self, face: FaceId) -> Option<(FaceId, LoopId)> {
        let f = self.faces.get(face)?;
        let mut hole_loop: Option<LoopId> = None;
        let mut count = 0usize;
        for h in self.loop_half_edges(f.outer_loop) {
            let t = self.half_edges[h].twin?;
            let l = self.half_edges[t].loop_id;
            match hole_loop {
                None => hole_loop = Some(l),
                Some(hl) if hl == l => {}
                Some(_) => return None,
            }
            count += 1;
        }
        let hole_loop = hole_loop?;
        if count < 3 || self.loops[hole_loop].kind != LoopKind::Inner {
            return None;
        }
        let parent = self.loops[hole_loop].face;
        if parent == face {
            return None;
        }
        let same_way =
            (self.faces[parent].plane.normal() - f.plane.normal()).length() < tol::NORMAL_DIRECTION;
        same_way.then_some((parent, hole_loop))
    }

    /// The faces across each hole of `face`, each tagged `true` when it is a
    /// flat nested imprint (its outer loop is exactly this hole, and it faces
    /// the same way) and `false` otherwise (a tunnel, a boss, a recess). A
    /// hole with no face across it at all (an open shell's bare rim) is
    /// reported as `(None, false)` so nothing treats it as movable.
    fn holes_across(&self, face: FaceId) -> Vec<(LoopId, Option<FaceId>, bool)> {
        let Some(f) = self.faces.get(face) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &il in &f.inner_loops {
            let mut across: Option<FaceId> = None;
            let mut flat = true;
            for h in self.loop_half_edges(il) {
                let Some(t) = self.half_edges[h].twin else {
                    flat = false;
                    continue;
                };
                let l = self.half_edges[t].loop_id;
                let g = self.loops[l].face;
                match across {
                    None => across = Some(g),
                    Some(prev) if prev == g => {}
                    Some(_) => flat = false,
                }
                if self.loops[l].kind != LoopKind::Outer {
                    flat = false;
                }
            }
            let Some(g) = across else {
                out.push((il, None, false));
                continue;
            };
            if flat {
                flat = self
                    .imprint_parent(g)
                    .is_some_and(|(p, hl)| p == face && hl == il);
            }
            out.push((il, Some(g), flat));
        }
        out
    }

    /// Every imprint nested inside `face` that moves with it, innermost first
    /// (post-order), or [`StickyError::NestedNotFlat`] if any hole of `face`
    /// or of a nested imprint holds something other than a flat imprint. A
    /// hole in `pinned` (and everything inside it) is skipped: it stays put.
    pub(crate) fn imprint_descendants(
        &self,
        face: FaceId,
        pinned: &[LoopId],
    ) -> Result<Vec<FaceId>, StickyError> {
        let mut out = Vec::new();
        for (il, g, flat) in self.holes_across(face) {
            if pinned.contains(&il) {
                continue;
            }
            let (Some(g), true) = (g, flat) else {
                return Err(StickyError::NestedNotFlat);
            };
            out.extend(self.imprint_descendants(g, pinned)?);
            out.push(g);
        }
        Ok(out)
    }

    /// The gates a closed loop must pass to sit strictly inside `face` (the
    /// `split_face_inner` contract), returning the holes it would adopt:
    /// every vertex on the plane, strictly inside the outer boundary and
    /// outside every hole (except `skip_hole`, the loop's own hole when
    /// re-placing an existing imprint), the loop simple, and its edges clear
    /// of the outer boundary and of every hole ring (a loop spanning a
    /// concave notch is refused even though all its vertices are inside).
    /// A hole the loop fully ENCLOSES — a shape, boss, recess, or hole drawn
    /// earlier — is not a refusal: its loop id comes back, and the caller
    /// hands it to the new sub-face. Only crossing or touching another shape
    /// refuses. Pure.
    pub(crate) fn check_loop_strictly_inside(
        &self,
        face: FaceId,
        loop_path: &[Point3],
        skip_hole: Option<LoopId>,
    ) -> Result<Vec<LoopId>, StickyError> {
        let f = &self.faces[face];
        let face_plane = f.plane;
        let normal = face_plane.normal();
        let outer_pts: Vec<Point3> = self.loop_positions(f.outer_loop).collect();
        let holes: Vec<(LoopId, Vec<Point3>)> = f
            .inner_loops
            .iter()
            .filter(|&&il| Some(il) != skip_hole)
            .map(|&il| (il, self.loop_positions(il).collect()))
            .collect();
        for (index, &p) in loop_path.iter().enumerate() {
            if face_plane.signed_distance(p).abs() > tol::PLANE_DIST {
                return Err(StickyError::PointNotOnFace { index });
            }
            if !point_inside_polygon(p, &outer_pts, normal)
                || holes
                    .iter()
                    .any(|(_, h)| point_inside_polygon(p, h, normal))
            {
                return Err(StickyError::LoopNotStrictlyInside { index });
            }
        }
        if !polygon_is_simple(loop_path) {
            return Err(StickyError::LoopSelfIntersects);
        }
        // A loop edge crossing the outer boundary (possible on a concave
        // face even with every vertex inside) would leave the face.
        if boundaries_contact(loop_path, &outer_pts) {
            return Err(StickyError::LoopNotStrictlyInside { index: 0 });
        }
        // Every other hole is wholly outside the loop (untouched) or wholly
        // inside it (adopted). A ring the loop crosses or touches would be
        // split between two faces, which no single imprint can represent.
        let mut adopted = Vec::new();
        for (il, hole) in &holes {
            if boundaries_contact(loop_path, hole) {
                return Err(StickyError::LoopNotStrictlyInside { index: 0 });
            }
            let inside = hole
                .iter()
                .filter(|&&hp| point_inside_polygon(hp, loop_path, normal))
                .count();
            if inside == hole.len() {
                adopted.push(*il);
            } else if inside > 0 {
                return Err(StickyError::LoopNotStrictlyInside { index: 0 });
            }
        }
        Ok(adopted)
    }

    /// Slide, turn, scale, or mirror an imprint on its face, in place: every
    /// vertex of `sub_face`'s outer loop — and, recursively, of every flat
    /// imprint nested inside it — moves by `xf`; no handle changes, so a
    /// selection of the sub-face survives the edit. `Edge::curve` claims on
    /// the moved loops map with it (center as a point, radius by the
    /// scale), so a moved circle still pushes through as a smooth cylinder.
    ///
    /// `xf` must be a similarity that maps the parent face's plane onto
    /// itself — translation in the plane, rotation about the normal,
    /// uniform scale about a point of the plane, a mirror across a line in
    /// the plane, and also a map that turns the normal over while keeping
    /// the plane (a mirror across the face's own plane, a point reflection
    /// through a point of it, a half turn about a line in it), or any
    /// composition — else [`StickyError::NotInPlane`]. Only the loop's
    /// orientation in the plane matters: when
    /// `det(xf) · (moved normal · normal) < 0` (an in-plane mirror) the
    /// moved loops are run the other way afterwards and stay
    /// counter-clockwise about the parent's normal; otherwise (a point
    /// reflection, a mirror across the face plane) nothing is reversed.
    /// Handles are kept either way. The moved outer loop must still sit
    /// strictly inside the parent and clear of its boundary
    /// ([`StickyError::LoopNotStrictlyInside`]). Another shape, boss,
    /// recess, or hole on the parent that the moved shape comes to fully
    /// ENCLOSE is adopted — it becomes a hole of the innermost moved shape
    /// around it, exactly as drawing around it would — while one it would
    /// cross, touch, or land inside refuses
    /// [`StickyError::LoopNotStrictlyInside`]. A hole of the imprint
    /// holding anything but a flat nested imprint refuses
    /// [`StickyError::NestedNotFlat`] (a shape holding a boss cannot
    /// slide). Not an imprint at all: [`StickyError::NotAnInnerFace`].
    ///
    /// Reversed by the same op with [`TransformSubFaceReport::inverse`],
    /// pinning [`TransformSubFaceReport::adopted`].
    ///
    /// # Errors
    /// See above; all leave the object untouched.
    pub fn transform_sub_face(
        &mut self,
        sub_face: FaceId,
        xf: &Transform,
    ) -> Result<TransformSubFaceReport, StickyError> {
        self.transform_sub_face_pinned(sub_face, xf, &[], true)
    }

    /// [`Object::transform_sub_face`] with `pinned` holes held in place: each
    /// ring (a hole's vertex positions) names a hole anywhere inside the
    /// shape that does NOT move with it and afterwards belongs to whichever
    /// face encloses it — the parent, once the move carried the shape away.
    /// This is how the inverse of a move that adopted a shape gives it back.
    ///
    /// `gate_placement: false` is history replay mode (DEVELOPMENT.md rule
    /// 9): the placement refusals are skipped — a replay re-enters an
    /// accepted state and is verified against the recorded proof — while
    /// the structural checks and the always-on validator still run.
    pub(crate) fn transform_sub_face_pinned(
        &mut self,
        sub_face: FaceId,
        xf: &Transform,
        pinned: &[Vec<Point3>],
        gate_placement: bool,
    ) -> Result<TransformSubFaceReport, StickyError> {
        if !self.faces.contains_key(sub_face) {
            return Err(StickyError::UnknownFace);
        }
        let (parent, own_hole) = self
            .imprint_parent(sub_face)
            .ok_or(StickyError::NotAnInnerFace)?;
        let scale = xf.similarity_scale().ok_or(StickyError::NotInPlane)?;
        let inverse = xf.inverse().map_err(|_| StickyError::NotInPlane)?;
        let plane = self.faces[parent].plane;
        let normal = plane.normal();
        // The plane must map onto itself: the normal kept or turned over
        // (up to the similarity's scale), and the moved loop still on it
        // (checked below). Turning the normal over is no refusal: a map
        // that keeps the plane — a mirror across the face's own plane, a
        // point reflection through a point of it, a half turn about a line
        // in it — acts on the loop as a move within the plane.
        let moved_normal = xf.apply_vector(normal) * (1.0 / scale);
        if (moved_normal - normal).length() >= tol::NORMAL_DIRECTION
            && (moved_normal + normal).length() >= tol::NORMAL_DIRECTION
        {
            return Err(StickyError::NotInPlane);
        }
        // What matters for the loop is its orientation IN the plane: seen
        // from the normal, the moved loops' winding reverses exactly when
        // the map's orientation and its action on the normal disagree
        // (det(xf) · (moved_normal · normal) < 0) — an in-plane mirror, or
        // a half turn about an in-plane line. A point reflection or a
        // mirror across the face plane flips both and reverses nothing.
        // Reversed loops are run the other way after the move so they stay
        // counter-clockwise about the parent's normal; the face planes do
        // not change.
        let reverses = xf.determinant() * moved_normal.dot(normal) < 0.0;
        // Resolve each pinned ring to the hole loop it names. A ring that
        // names no live hole is a recorded-inverse mismatch — a kernel bug by
        // the history contract — refused typed rather than guessed.
        let mut pinned_loops: Vec<LoopId> = Vec::with_capacity(pinned.len());
        for ring in pinned {
            let found = self
                .loops
                .iter()
                .filter(|(_, l)| l.kind == LoopKind::Inner)
                .map(|(id, _)| id)
                .find(|&id| {
                    let here: Vec<Point3> = self.loop_positions(id).collect();
                    same_ring_positions(&here, ring)
                })
                .ok_or(StickyError::WouldCorrupt)?;
            pinned_loops.push(found);
        }
        let descendants = self.imprint_descendants(sub_face, &pinned_loops)?;
        let moved_faces: Vec<FaceId> = std::iter::once(sub_face)
            .chain(descendants.iter().copied())
            .collect();
        let moved_ring = |obj: &Object, g: FaceId| -> Vec<Point3> {
            obj.loop_positions(obj.faces[g].outer_loop)
                .map(|p| xf.apply_point(p))
                .collect()
        };
        let moved_outer = moved_ring(self, sub_face);
        if moved_outer
            .iter()
            .any(|&p| plane.signed_distance(p).abs() > tol::PLANE_DIST)
        {
            return Err(StickyError::NotInPlane);
        }
        // Stationary holes: the parent's other holes (the move may adopt
        // them) and every pinned hole (held in place, re-homed afterwards).
        let stationary: Vec<LoopId> = self.faces[parent]
            .inner_loops
            .iter()
            .copied()
            .filter(|&il| il != own_hole)
            .chain(pinned_loops.iter().copied())
            .collect();

        if gate_placement {
            let outer_pts: Vec<Point3> =
                self.loop_positions(self.faces[parent].outer_loop).collect();
            for (index, &p) in moved_outer.iter().enumerate() {
                if !point_inside_polygon(p, &outer_pts, normal) {
                    return Err(StickyError::LoopNotStrictlyInside { index });
                }
            }
            if boundaries_contact(&moved_outer, &outer_pts) {
                return Err(StickyError::LoopNotStrictlyInside { index: 0 });
            }
            // Every moved ring against every stationary one: touching or
            // crossing refuses, and so does a moved shape landing INSIDE a
            // stationary ring (it would belong to that shape, not move
            // across it). A stationary ring landing inside a moved one is
            // the adoption case, handled after the move.
            let moved_rings: Vec<Vec<Point3>> =
                moved_faces.iter().map(|&g| moved_ring(self, g)).collect();
            for &st in &stationary {
                let ring: Vec<Point3> = self.loop_positions(st).collect();
                for m in &moved_rings {
                    if boundaries_contact(m, &ring)
                        || m.iter().any(|&p| point_inside_polygon(p, &ring, normal))
                    {
                        return Err(StickyError::LoopNotStrictlyInside { index: 0 });
                    }
                }
            }
        }

        // ---- in-place move on a clone (strong guarantee) ----
        let mut obj = self.clone();
        let loops: Vec<LoopId> = moved_faces
            .iter()
            .map(|&g| obj.faces[g].outer_loop)
            .collect();
        let mut verts: Vec<VertexId> = Vec::new();
        let mut edges: Vec<EdgeId> = Vec::new();
        for &l in &loops {
            for h in obj.loop_half_edges(l).collect::<Vec<_>>() {
                let v = obj.half_edges[h].origin;
                if !verts.contains(&v) {
                    verts.push(v);
                }
                let e = obj.half_edges[h].edge;
                if !edges.contains(&e) {
                    edges.push(e);
                }
            }
        }
        for &v in &verts {
            let p = obj.vertices[v].position;
            obj.vertices[v].position = xf.apply_point(p);
        }
        if reverses {
            // Every loop whose vertices moved: each moved face's outer loop
            // and the hole loop it is twinned with (the parent's own hole
            // for the imprint, a moved face's hole for a nested one). The
            // set is closed under twinning, and a pinned hole, which did
            // not move, is not in it.
            let mut flipped: Vec<LoopId> = Vec::with_capacity(loops.len() * 2);
            for &l in &loops {
                let first = obj
                    .loop_half_edges(l)
                    .next()
                    .ok_or(StickyError::WouldCorrupt)?;
                let twin = obj.half_edges[first]
                    .twin
                    .ok_or(StickyError::WouldCorrupt)?;
                flipped.push(l);
                flipped.push(obj.half_edges[twin].loop_id);
            }
            obj.reverse_loops(&flipped);
        }
        for &e in &edges {
            if let Some(g) = obj.edges[e].curve {
                obj.edges[e].curve = Some(crate::sketch::CurveGeom {
                    center: xf.apply_point(g.center),
                    radius: g.radius * scale,
                });
            }
            if let Some(g) = obj.edges[e].polygon {
                obj.edges[e].polygon = Some(crate::sketch::CurveGeom {
                    center: xf.apply_point(g.center),
                    radius: g.radius * scale,
                });
            }
        }

        // Re-home every stationary hole to the innermost moved shape that now
        // encloses it, else to the parent. Nesting is a tree, so the smallest
        // enclosing outer ring is the innermost one.
        let outer_area = |obj: &Object, g: FaceId| -> f64 {
            let ring: Vec<Point3> = obj.loop_positions(obj.faces[g].outer_loop).collect();
            signed_area_on_plane(&ring, normal).abs()
        };
        let mut adopted: Vec<Vec<Point3>> = Vec::new();
        for &st in &stationary {
            let ring: Vec<Point3> = obj.loop_positions(st).collect();
            let new_owner = moved_faces
                .iter()
                .copied()
                .filter(|&g| {
                    let outer: Vec<Point3> = obj.loop_positions(obj.faces[g].outer_loop).collect();
                    ring.iter()
                        .all(|&p| point_inside_polygon(p, &outer, normal))
                })
                .min_by(|&a, &b| outer_area(&obj, a).total_cmp(&outer_area(&obj, b)))
                .unwrap_or(parent);
            let old_owner = obj.loops[st].face;
            if new_owner != old_owner {
                obj.faces[old_owner].inner_loops.retain(|&l| l != st);
                obj.faces[new_owner].inner_loops.push(st);
                obj.loops[st].face = new_owner;
                if old_owner == parent {
                    adopted.push(ring);
                }
            }
        }

        obj.check_invariants();
        // Always-on backstop.
        obj.validate().map_err(|_| StickyError::WouldCorrupt)?;
        *self = obj;
        Ok(TransformSubFaceReport {
            sub_face,
            parent,
            xf: *xf,
            inverse,
            adopted,
        })
    }

    /// Push/pull a flat imprinted sub-face by `distance` along its outward normal,
    /// generating fresh perpendicular walls between the moved sub-face and its
    /// parent's hole. Positive embosses a boss; negative recesses. Reversed by
    /// [`collapse_sub_face`]; handle-stable (the sub-face keeps its id).
    ///
    /// When the sub-face boundary is a clean circle chain (every boundary edge
    /// a full chord of one imprinted circle — [`Edge::curve`](crate::topo::Edge::curve)),
    /// the raised walls are stamped [`SurfaceRef::Cylinder`](crate::topo::SurfaceRef)
    /// so the boss shades smooth and a wall push offsets its radius, exactly as
    /// a from-extrusion cylinder does. A mixed or partial loop stamps nothing
    /// (map-or-drop). The raised sub-face itself drops any inherited surface
    /// claim (it leaves its chord plane), while its raised rim edges carry the
    /// base rim's circle claims translated by the sweep (the map half).
    ///
    /// # Errors
    /// See [`PushPullError`]; [`PushPullError::NotASubFace`] if `sub_face` is not
    /// a flat imprinted sub-face. All leave the object untouched.
    pub fn extrude_sub_face(
        &mut self,
        sub_face: FaceId,
        distance: f64,
    ) -> Result<PushPullReport, PushPullError> {
        self.extrude_sub_face_impl(sub_face, distance, GuardMode::Enforced)
    }

    /// [`extrude_sub_face`](Object::extrude_sub_face) in history-replay mode
    /// (DEVELOPMENT.md rule 9): the centroid-ray obstruction guard is
    /// skipped — the caller is the [`History`](crate::history::History),
    /// which dispatches only recorded inverses/redos and verifies the result
    /// against the recorded state's fingerprint before committing. Every
    /// structural refusal and the validator backstop still run.
    pub(crate) fn extrude_sub_face_replay(
        &mut self,
        sub_face: FaceId,
        distance: f64,
    ) -> Result<PushPullReport, PushPullError> {
        self.extrude_sub_face_impl(sub_face, distance, GuardMode::Replay)
    }

    fn extrude_sub_face_impl(
        &mut self,
        sub_face: FaceId,
        distance: f64,
        guards: GuardMode,
    ) -> Result<PushPullReport, PushPullError> {
        if self.watertight != WatertightState::Watertight {
            return Err(PushPullError::ObjectNotSolid);
        }
        if !distance.is_finite() || distance.abs() < tol::POINT_MERGE {
            return Err(PushPullError::DistanceTooSmall);
        }
        let (parent, _hole_loop, h_sub, h_hole) = self
            .flat_sub_face(sub_face)
            .ok_or(PushPullError::NotASubFace)?;
        let n = h_sub.len();
        let normal = self.faces[sub_face].plane.normal();
        let sweep = normal * distance;

        // Each boss side wall is a chord facet of the cylinder swept from the
        // circle its base edge claims (`Edge::curve`) — the pull-UP mirror of
        // `from_extrusion`'s per-edge `wall_surface` and of the push-THROUGH
        // tunnel stamping (playtest fix C3). Stamped PER FACET, never per
        // ring: an arc closed by a line (a pie or segment) bosses into smooth
        // arc walls and flat closing walls, on a face exactly as the same
        // shape does from a ground sketch. The gate is `chord_facet_ok`: a
        // claimed edge subtending more than one draw-floor step is a secant
        // (an arc's closing chord, a coarse polygon's side), and sweeping it
        // into a "cylinder wall" would be a map-or-drop soundness break
        // (stamp-wrong is worse than don't-stamp). A plain edge stamps
        // nothing. The axis is the sweep direction through the circle's
        // center; angular and axial extent derive from the facets (the
        // true-curves design §4.6, clause `extrude_sub_face`).
        let facet_curves: Vec<Option<crate::sketch::CurveGeom>> = (0..n)
            .map(|k| {
                let g = self.edges[self.half_edges[h_sub[k]].edge].curve?;
                let p = self.vertices[self.half_edges[h_sub[k]].origin].position;
                let q = self.vertices[self.half_edges[h_sub[(k + 1) % n]].origin].position;
                chord_facet_ok(p, q, &g).then_some(g)
            })
            .collect();
        // A regular polygon's side keeps its mark on the raised rim too (no
        // wall stamp: a polygon's walls are flat).
        let facet_polys: Vec<Option<crate::sketch::CurveGeom>> = (0..n)
            .map(|k| self.edges[self.half_edges[h_sub[k]].edge].polygon)
            .collect();

        // Obstruction guard: unlike `push_pull`, an extrusion has no
        // push-through semantics — a recess deeper than the material under
        // the sub-face (or a boss driven through geometry in front of it)
        // would self-intersect while staying manifold, invisibly to the
        // validator. Probe with a ray from the ring's vertex average along
        // the sweep and refuse at the nearest face it crosses. Best-effort
        // like `push_pull`'s neighbor-vertex guard: for a non-convex ring the
        // vertex average can fall outside the sub-face, where the probe would
        // test a line the sweep never occupies and refuse legal extrusions
        // (including recorded inverses, which must never fail) — the guard is
        // skipped there rather than guessed. Skipped entirely on history
        // replay (rule 9): the collapse this extrusion reverses recorded the
        // raised state's fingerprint, and a centroid ray probed at replay
        // time can see the opposite face closer than the recess depth and
        // refuse a state that was already accepted.
        if guards == GuardMode::Enforced {
            let ring: Vec<Point3> = self
                .loop_positions(self.faces[sub_face].outer_loop)
                .collect();
            let inv = 1.0 / ring.len() as f64;
            let centroid = ring.iter().fold(Point3::new(0.0, 0.0, 0.0), |acc, p| {
                Point3::new(acc.x + p.x * inv, acc.y + p.y * inv, acc.z + p.z * inv)
            });
            let mut limit = f64::INFINITY;
            if point_inside_polygon(centroid, &ring, normal) {
                let dir = normal * distance.signum();
                for (f, face_data) in &self.faces {
                    if f == sub_face || f == parent {
                        continue;
                    }
                    let denom = face_data.plane.normal().dot(dir);
                    if denom.abs() < tol::NORMAL_DIRECTION {
                        continue; // ray parallel to the face's plane
                    }
                    let t = -face_data.plane.signed_distance(centroid) / denom;
                    if t <= tol::POINT_MERGE || t >= limit {
                        continue;
                    }
                    let hit = centroid + dir * t;
                    let outer: Vec<Point3> = self.loop_positions(face_data.outer_loop).collect();
                    // A hit anywhere inside the outer ring counts — including
                    // inside a hole: the swept region is wider than one ray,
                    // so crossing an annular face's opening still intersects
                    // its material for any realistically sized sub-face, and
                    // the validator cannot catch what slips through here.
                    if point_inside_polygon(hit, &outer, face_data.plane.normal()) {
                        limit = t;
                    }
                }
            }
            if distance.abs() >= limit - tol::POINT_MERGE {
                return Err(PushPullError::NonManifoldResult);
            }
        }

        let mut obj = self.clone();

        // The shared loop vertices stay with the parent hole; the sub-face gets a
        // fresh raised copy `vt`.
        let a: Vec<VertexId> = h_sub.iter().map(|&h| obj.half_edges[h].origin).collect();
        let vt: Vec<VertexId> = a
            .iter()
            .map(|&v| {
                let p = obj.vertices[v].position + sweep;
                obj.vertices.insert(Vertex {
                    position: p,
                    outgoing: HalfEdgeId::default(),
                })
            })
            .collect();
        // The old shared edge of each sub/hole pair: the hole keeps it, the
        // sub-face's half-edge gets a fresh one.
        let old_edge: Vec<EdgeId> = h_sub.iter().map(|&h| obj.half_edges[h].edge).collect();

        // Re-point the sub-face loop onto the raised vertices; hand the old shared
        // vertices to the hole loop.
        for k in 0..n {
            obj.half_edges[h_sub[k]].origin = vt[k];
            obj.vertices[vt[k]].outgoing = h_sub[k];
            obj.vertices[a[k]].outgoing = h_hole[(k + n - 1) % n];
        }

        // One quad wall per edge. wa twins the sub edge, wc the hole edge,
        // wb/wd the verticals (shared with neighbouring walls).
        let mut wa = vec![HalfEdgeId::default(); n];
        let mut wb = vec![HalfEdgeId::default(); n];
        let mut wc = vec![HalfEdgeId::default(); n];
        let mut wd = vec![HalfEdgeId::default(); n];
        let mut walls = Vec::with_capacity(n);
        for k in 0..n {
            let wloop = obj.loops.insert(Loop {
                face: FaceId::default(),
                first_half_edge: HalfEdgeId::default(),
                kind: LoopKind::Outer,
            });
            let mk = |origin: VertexId, obj: &mut Object| {
                obj.half_edges.insert(HalfEdge {
                    origin,
                    twin: None,
                    next: HalfEdgeId::default(),
                    prev: HalfEdgeId::default(),
                    edge: EdgeId::default(),
                    loop_id: wloop,
                })
            };
            wa[k] = mk(vt[(k + 1) % n], &mut obj); // vt[k+1] -> vt[k]
            wb[k] = mk(vt[k], &mut obj); // vt[k] -> a[k]
            wc[k] = mk(a[k], &mut obj); // a[k] -> a[k+1]
            wd[k] = mk(a[(k + 1) % n], &mut obj); // a[k+1] -> vt[k+1]
            obj.half_edges[wa[k]].next = wb[k];
            obj.half_edges[wb[k]].next = wc[k];
            obj.half_edges[wc[k]].next = wd[k];
            obj.half_edges[wd[k]].next = wa[k];
            obj.half_edges[wb[k]].prev = wa[k];
            obj.half_edges[wc[k]].prev = wb[k];
            obj.half_edges[wd[k]].prev = wc[k];
            obj.half_edges[wa[k]].prev = wd[k];
            obj.loops[wloop].first_half_edge = wa[k];
            let wall_pts = [
                obj.vertices[vt[(k + 1) % n]].position,
                obj.vertices[vt[k]].position,
                obj.vertices[a[k]].position,
                obj.vertices[a[(k + 1) % n]].position,
            ];
            let plane = crate::serialize::own_ring_plane(&wall_pts, &[], obj.planarity_tol)
                .map_err(|_| PushPullError::NonManifoldResult)?;
            let wface = obj.faces.insert(Face {
                outer_loop: wloop,
                inner_loops: Vec::new(),
                plane,
                // Freshly generated boss walls take the default material and no
                // UV frame. `surface` carries the swept cylinder when this
                // wall's base edge is a chord facet of a drawn circle (computed
                // above), else `None` — so bossing an imprinted circle or arc
                // raises walls that shade smooth and whose push offsets the
                // radius, while a straight edge stays a flat facet.
                material: None,
                back_material: None,
                uv_frame: None,
                surface: facet_curves[k].map(|g| crate::topo::SurfaceRef::Cylinder {
                    axis_point: g.center,
                    axis: normal,
                    radius: g.radius,
                }),
                blend: None,
                attrs: AttrSlot::NONE,
            });
            obj.loops[wloop].face = wface;
            walls.push(wface);
        }

        // Twins + edges.
        for k in 0..n {
            // wa[k] ↔ h_sub[k] (new edge).
            obj.half_edges[wa[k]].twin = Some(h_sub[k]);
            obj.half_edges[h_sub[k]].twin = Some(wa[k]);
            // The raised rim is the base rim translated by the sweep: a chord
            // of an imprinted circle stays a chord of that circle moved with
            // it (map-or-drop, the map half), so the boss's top keeps its
            // circle identity, snaps, and a later push-through's true profile.
            // Only a facet that stamped its wall carries (the same per-facet
            // gate): a secant's claim stays on the unmoved base edge, but
            // copying it onto a fresh edge would hand push-through and
            // inference a "circle facet" the wall refused.
            let top_curve = facet_curves[k].map(|g| crate::sketch::CurveGeom {
                center: g.center + sweep,
                radius: g.radius,
            });
            let top_poly = facet_polys[k].map(|g| crate::sketch::CurveGeom {
                center: g.center + sweep,
                radius: g.radius,
            });
            let e_top = obj.edges.insert(Edge {
                half_edge: h_sub[k],
                twin_half_edge: Some(wa[k]),
                curve: top_curve,
                soft: false,
                crease: false,
                polygon: top_poly,
                attrs: AttrSlot::NONE,
            });
            obj.half_edges[h_sub[k]].edge = e_top;
            obj.half_edges[wa[k]].edge = e_top;
            // wc[k] ↔ h_hole[k] (reuse the old shared edge).
            obj.half_edges[wc[k]].twin = Some(h_hole[k]);
            obj.half_edges[h_hole[k]].twin = Some(wc[k]);
            obj.edges[old_edge[k]].half_edge = h_hole[k];
            obj.edges[old_edge[k]].twin_half_edge = Some(wc[k]);
            obj.half_edges[h_hole[k]].edge = old_edge[k];
            obj.half_edges[wc[k]].edge = old_edge[k];
            // wb[k] ↔ wd[k-1] (vertical, new edge).
            let prev = (k + n - 1) % n;
            obj.half_edges[wb[k]].twin = Some(wd[prev]);
            obj.half_edges[wd[prev]].twin = Some(wb[k]);
            let e_vert = obj.edges.insert(Edge {
                half_edge: wb[k],
                twin_half_edge: Some(wd[prev]),
                curve: None,
                soft: false,
                crease: false,
                polygon: None,
                attrs: AttrSlot::NONE,
            });
            obj.half_edges[wb[k]].edge = e_vert;
            obj.half_edges[wd[prev]].edge = e_vert;
        }

        // Refit the moved sub-face plane (translated; same normal).
        refit_face_plane(&mut obj, sub_face)?;
        // The raised sub-face left its chord plane: its inherited analytic
        // surface claim drops (map-or-drop, the true-curves design).
        obj.faces[sub_face].surface = None;
        obj.faces[sub_face].blend = None;

        let shell = obj
            .shells
            .iter()
            .find(|(_, s)| s.faces.contains(&parent))
            .map(|(id, _)| id)
            .expect("parent face belongs to a shell");
        for &w in &walls {
            obj.shells[shell].faces.push(w);
        }
        // Defensive map-or-drop: the raised sub-face is fresh geometry (its new
        // edges carry no claim and the base ring is unmoved), so this is a
        // no-op today, but every subset-moving op examines Edge::curve rather
        // than leaving a claim unchecked (the true-curves design §4.2).
        obj.drop_stale_edge_curves();

        obj.check_invariants();
        // Always-on backstop.
        obj.validate()
            .map_err(|_| PushPullError::NonManifoldResult)?;
        *self = obj;
        Ok(PushPullReport {
            face: sub_face,
            created_faces: walls,
            removed_faces: vec![],
            // extrude_sub_face has its own inverse (collapse_sub_face).
            requires_unbuild_inverse: false,
        })
    }

    /// Inverse of [`extrude_sub_face`]: flattens a raised sub-face back into its
    /// parent, removing the generated walls. The sub-face keeps its handle. The
    /// reported `distance` is how far it was raised (re-extruding restores it).
    ///
    /// # Errors
    /// [`PushPullError::NotASubFace`] if `sub_face` is not a raised sub-face (its
    /// boundary twinned with quad walls that bridge to one parent's hole). Leaves
    /// the object untouched on error.
    pub fn collapse_sub_face(
        &mut self,
        sub_face: FaceId,
    ) -> Result<CollapseSubFaceReport, PushPullError> {
        if !self.faces.contains_key(sub_face) || !self.faces[sub_face].inner_loops.is_empty() {
            return Err(PushPullError::NotASubFace);
        }
        let sub_loop = self.faces[sub_face].outer_loop;
        let h_sub: Vec<HalfEdgeId> = self.loop_half_edges(sub_loop).collect();
        let n = h_sub.len();
        if n < 3 {
            return Err(PushPullError::NotASubFace);
        }

        // Walk each wall: wa twins the sub edge; the quad is wa→wb→wc→wd; wc
        // twins the parent's hole edge.
        let mut wa = vec![HalfEdgeId::default(); n];
        let mut wb = vec![HalfEdgeId::default(); n];
        let mut wc = vec![HalfEdgeId::default(); n];
        let mut wd = vec![HalfEdgeId::default(); n];
        let mut walls = Vec::with_capacity(n);
        let mut h_hole = vec![HalfEdgeId::default(); n];
        let mut hole_loop: Option<LoopId> = None;
        for k in 0..n {
            let a = self.half_edges[h_sub[k]]
                .twin
                .ok_or(PushPullError::NotASubFace)?;
            wa[k] = a;
            wb[k] = self.half_edges[a].next;
            wc[k] = self.half_edges[wb[k]].next;
            wd[k] = self.half_edges[wc[k]].next;
            if self.half_edges[wd[k]].next != a {
                return Err(PushPullError::NotASubFace); // not a quad wall
            }
            let wall_face = self.loops[self.half_edges[a].loop_id].face;
            // A wall that has been built upon (it carries imprinted rings) is
            // no longer a sacrificial quad: removing it would orphan its
            // inner loops and their sub-faces. (History unwinds are immune —
            // LIFO order undoes the imprint before the extrude — so this
            // refusal only ever hits forward collapses.)
            if !self.faces[wall_face].inner_loops.is_empty() {
                return Err(PushPullError::NotASubFace);
            }
            walls.push(wall_face);
            let hh = self.half_edges[wc[k]]
                .twin
                .ok_or(PushPullError::NotASubFace)?;
            h_hole[k] = hh;
            let l = self.half_edges[hh].loop_id;
            match hole_loop {
                None => hole_loop = Some(l),
                Some(hl) if hl == l => {}
                Some(_) => return Err(PushPullError::NotASubFace),
            }
        }
        let hole_loop = hole_loop.ok_or(PushPullError::NotASubFace)?;
        if self.loops[hole_loop].kind != LoopKind::Inner {
            return Err(PushPullError::NotASubFace);
        }
        let parent = self.loops[hole_loop].face;
        if parent == sub_face {
            return Err(PushPullError::NotASubFace);
        }

        // a[k] (parent hole vertex) = origin of wc[k]; vt[k] = current raised
        // sub-face vertex = origin of h_sub[k]. The raise distance is the offset
        // along the normal.
        let a: Vec<VertexId> = (0..n).map(|k| self.half_edges[wc[k]].origin).collect();
        let vt: Vec<VertexId> = (0..n).map(|k| self.half_edges[h_sub[k]].origin).collect();
        let normal = self.faces[parent].plane.normal();
        let distance = normal.dot(self.vertices[vt[0]].position - self.vertices[a[0]].position);

        // Every vertical must be exactly the sweep: vt[k] = a[k] + normal·d.
        // A wall subdivided by a later corner-to-corner cut still presents
        // quad pieces whose shape and hole-loop wiring masquerade as
        // sacrificial walls, but the cut edge poses as a NON-sweep-aligned
        // "vertical" — collapsing would silently destroy that user geometry
        // and orphan the cut's recorded inverse. Refuse instead.
        // Gate at the object's planarity regime: native geometry constructs
        // verticals exactly (POINT_MERGE-scale noise at most), but imported
        // objects carry f32 quantization and Newell-fitted normals, so their
        // legitimate verticals deviate up to the same tolerance the validator
        // itself honors for their faces.
        let sweep = normal * distance;
        let gate = self.planarity_tol.max(tol::POINT_MERGE);
        for k in 0..n {
            let delta = self.vertices[vt[k]].position - self.vertices[a[k]].position;
            if (delta - sweep).length() > gate {
                return Err(PushPullError::NotASubFace);
            }
        }

        // ---- removal surgery on a clone ----
        let mut obj = self.clone();
        for k in 0..n {
            // Restore the shared sub/hole edge, reusing the hole's current edge.
            let shared = obj.half_edges[h_hole[k]].edge;
            obj.edges[shared].half_edge = h_sub[k];
            obj.edges[shared].twin_half_edge = Some(h_hole[k]);
            obj.half_edges[h_sub[k]].edge = shared;
            obj.half_edges[h_sub[k]].twin = Some(h_hole[k]);
            obj.half_edges[h_hole[k]].twin = Some(h_sub[k]);
            obj.half_edges[h_sub[k]].origin = a[k];
            obj.vertices[a[k]].outgoing = h_sub[k];

            // Delete the sub-face's top edge and the vertical edge.
            obj.edges.remove(obj.half_edges[wa[k]].edge);
            obj.edges.remove(obj.half_edges[wb[k]].edge);
        }
        // Delete wall half-edges, loops, faces, and the raised vertices.
        for k in 0..n {
            for &h in &[wa[k], wb[k], wc[k], wd[k]] {
                let lp = obj.half_edges[h].loop_id;
                obj.half_edges.remove(h);
                obj.loops.remove(lp);
            }
        }
        for &w in &walls {
            obj.faces.remove(w);
        }
        for (_, s) in obj.shells.iter_mut() {
            s.faces.retain(|f| !walls.contains(f));
        }
        for &v in &vt {
            obj.vertices.remove(v);
        }
        // The sub-face is flat again: same plane as the parent.
        obj.faces[sub_face].plane = obj.faces[parent].plane;
        // Welding the raised sub-face back down moves its vertices; drop any
        // per-edge claim that no longer holds (map-or-drop for Edge::curve).
        obj.drop_stale_edge_curves();

        obj.check_invariants();
        // Always-on backstop.
        obj.validate()
            .map_err(|_| PushPullError::NonManifoldResult)?;
        *self = obj;
        Ok(CollapseSubFaceReport { sub_face, distance })
    }

    /// Sticky rule inside an Object: cuts `face` in two along `path`, whose
    /// endpoints lie on the face boundary (snapping to vertices, or splitting
    /// edges, within [`tol::POINT_MERGE`](crate::tol::POINT_MERGE)) and whose interior points lie
    /// strictly inside the face on its plane.
    ///
    /// The cut inserts twin half-edge pairs, so the mesh stays manifold and
    /// the watertightness state cannot change. Partial strokes are not
    /// accepted — see the module-level "no dangling edges" decision.
    ///
    /// Both endpoints anchor on the face's **outer** loop (the face splits
    /// into two faces side by side, holes going to whichever side holds
    /// them), or both on the **same hole** loop (a cut drawn around the
    /// outside of a shape, from one of its sides to another): the face
    /// keeps its handle (`new_faces[0]`) and its outer loop, the region
    /// between the cut and the hole becomes a new face (`new_faces[1]`,
    /// inheriting the face's attributes, taking every other hole inside
    /// it), and the hole is rerouted along the cut. Ends on two different
    /// loops would join two boundaries without splitting the face: refused
    /// [`StickyError::EndpointNotOnBoundary`] for the first end not on the
    /// outer loop, as is an end on no boundary at all; an end where two
    /// boundary loops meet is [`StickyError::PathNotSimple`].
    ///
    /// # Errors
    /// See [`StickyError`]; all leave the object untouched.
    pub fn split_face(
        &mut self,
        face: FaceId,
        path: &[Point3],
    ) -> Result<FaceSplitReport, StickyError> {
        self.split_face_impl(face, path, None, &[])
    }

    /// [`Object::split_face`] with a per-edge analytic claim: `curves[k]` is
    /// the circle path edge `k` (`path[k]` → `path[k+1]`) is a chord facet of,
    /// or `None` for a plain edge — an arc drawn edge to edge keeps its circle
    /// on the solid ([`Edge::curve`](crate::topo::Edge::curve)), so pushing
    /// either side raises smooth walls and the rim keeps its snaps, exactly as
    /// the same arc does from a ground sketch. Empty `curves` claims nothing.
    ///
    /// # Errors
    /// [`StickyError::CurveClaimOffLoop`] when `curves` is neither empty nor
    /// one entry per path edge, or a claimed edge's endpoints are not on its
    /// circle; plus everything [`Object::split_face`] refuses.
    pub fn split_face_with_curves(
        &mut self,
        face: FaceId,
        path: &[Point3],
        curves: &[Option<crate::sketch::CurveGeom>],
    ) -> Result<FaceSplitReport, StickyError> {
        self.split_face_impl(face, path, None, curves)
    }

    /// [`Object::split_face`] with an explicit attribute restoration: after
    /// the split, each present entry of `restore` is applied to whichever
    /// result face contains its interior point. This is undo's path for
    /// reversing a `merge_faces` — the merge report snapshotted each
    /// pre-merge face's attributes ([`FaceMergeReport::prior_attrs`]) so the
    /// two sides come back with exactly what they carried, never re-derived
    /// copies of the merged survivor's. An absent per-face entry is the
    /// snapshot's best-effort fallback (a face too thin to pin an interior
    /// point in): that face inherits instead. `restore: None` = both result
    /// faces inherit the split face's attributes (the forward/tool
    /// semantics).
    pub fn split_face_with_attrs(
        &mut self,
        face: FaceId,
        path: &[Point3],
        restore: Option<[Option<FaceAttrsAt>; 2]>,
    ) -> Result<FaceSplitReport, StickyError> {
        self.split_face_impl(face, path, restore, &[])
    }

    /// Shared body of the [`Object::split_face`] family: `restore` is the
    /// undo attribute snapshot ([`Object::split_face_with_attrs`]), `curves`
    /// the per-edge claims ([`Object::split_face_with_curves`]). Crate-internal
    /// so history's undo of a merge can pass both.
    pub(crate) fn split_face_impl(
        &mut self,
        face: FaceId,
        path: &[Point3],
        restore: Option<[Option<FaceAttrsAt>; 2]>,
        curves: &[Option<crate::sketch::CurveGeom>],
    ) -> Result<FaceSplitReport, StickyError> {
        // --- validation (before any mutation) ---
        if !self.faces.contains_key(face) {
            return Err(StickyError::UnknownFace);
        }
        if path.len() < 2 {
            return Err(StickyError::PathTooShort);
        }
        if !curves.is_empty() && curves.len() != path.len() - 1 {
            return Err(StickyError::CurveClaimOffLoop);
        }

        let face_plane = self.faces[face].plane;
        let outer_loop = self.faces[face].outer_loop;
        let inner_loops: Vec<LoopId> = self.faces[face].inner_loops.clone();

        // Collect outer loop half-edges and vertex positions.
        let outer_hes: Vec<HalfEdgeId> = self.loop_half_edges(outer_loop).collect();

        // --- classify endpoints: both on the outer loop, or both on one hole ---
        let last = *path.last().unwrap();
        let ep0_outer = classify_endpoint(self, &outer_hes, path[0])?;
        let ep1_outer = classify_endpoint(self, &outer_hes, last)?;
        // `anchor_hole`: the hole loop a hole-anchored cut runs from and back
        // to (`None` for an ordinary outer-loop cut).
        let on_outer = (ep0_outer.is_some(), ep1_outer.is_some());
        let (ep0, ep1, anchor_hole) = match (ep0_outer, ep1_outer) {
            (Some(a), Some(b)) => (a, b, None),
            _ => {
                // Not both on the outer loop: the only other cut that can
                // split the face runs from one hole loop back to the SAME
                // hole loop. Anything else refuses exactly as an outer-only
                // cut always has — the first end not on the outer loop.
                let not_outer = StickyError::EndpointNotOnBoundary {
                    which: if on_outer.0 { 1 } else { 0 },
                };
                let mut found = None;
                for &il in &inner_loops {
                    let hes: Vec<HalfEdgeId> = self.loop_half_edges(il).collect();
                    if let (Some(h0), Some(h1)) = (
                        classify_endpoint(self, &hes, path[0])?,
                        classify_endpoint(self, &hes, last)?,
                    ) {
                        found = Some((h0, h1, il));
                        break;
                    }
                }
                let Some((h0, h1, il)) = found else {
                    return Err(not_outer);
                };
                // An end that also lies on the outer loop or on another hole
                // sits where two boundary loops meet (a pinch): no cut from
                // there splits the face into exactly two.
                for hit in [&h0, &h1] {
                    if let EndpointHit::Vertex(v) = hit {
                        let elsewhere = std::iter::once(outer_loop)
                            .chain(inner_loops.iter().copied())
                            .filter(|&l| l != il)
                            .any(|l| {
                                self.loop_half_edges(l)
                                    .any(|h| self.half_edges[h].origin == *v)
                            });
                        if elsewhere {
                            return Err(StickyError::PathNotSimple);
                        }
                    }
                }
                if on_outer.0 || on_outer.1 {
                    return Err(StickyError::PathNotSimple);
                }
                (h0, h1, Some(il))
            }
        };

        // --- validate interior path points ---
        // Build outer loop vertex positions for point-in-polygon test.
        let outer_pts: Vec<Point3> = outer_hes
            .iter()
            .map(|&h| self.vertices[self.half_edges[h].origin].position)
            .collect();

        // Build inner loop vertex positions for hole containment check.
        let hole_pts: Vec<Vec<Point3>> = inner_loops
            .iter()
            .map(|&il| self.loop_positions(il).collect())
            .collect();

        // Validate interior points (indices 1..path.len()-1).
        for (idx, &pt) in path.iter().enumerate().skip(1).take(path.len() - 2) {
            // Must be on the face plane.
            if face_plane.signed_distance(pt).abs() > tol::PLANE_DIST {
                return Err(StickyError::PointNotOnFace { index: idx });
            }
            // Must be strictly inside the face (inside outer boundary, outside all holes).
            if !point_inside_polygon(pt, &outer_pts, face_plane.normal()) {
                return Err(StickyError::PointNotOnFace { index: idx });
            }
            for hole in &hole_pts {
                if point_inside_polygon(pt, hole, face_plane.normal()) {
                    return Err(StickyError::PointNotOnFace { index: idx });
                }
            }
        }

        // --- check path simplicity ---
        // The interior polyline must not self-intersect or graze a hole boundary.
        // Build the full path point list (using actual resolved positions for endpoints).
        let ep0_pos = endpoint_position(self, &ep0);
        let ep1_pos = endpoint_position(self, &ep1);

        let mut resolved_path: Vec<Point3> = Vec::with_capacity(path.len());
        resolved_path.push(ep0_pos);
        resolved_path.extend_from_slice(&path[1..path.len() - 1]);
        resolved_path.push(ep1_pos);

        // A cut whose two ends land on one boundary point is a closed loop
        // through that point (it would pinch the face, never split it in
        // two), and a zero-length segment is no edge at all: both refuse
        // before anything mutates.
        if ep0_pos.approx_eq(ep1_pos, tol::POINT_MERGE)
            || resolved_path
                .windows(2)
                .any(|w| w[0].approx_eq(w[1], tol::POINT_MERGE))
        {
            return Err(StickyError::PathNotSimple);
        }

        // A claimed edge's resolved endpoints must lie on its circle (the
        // caller owns the analytic truth; the kernel never fits a circle).
        for (k, g) in curves.iter().enumerate() {
            let Some(g) = g else {
                continue;
            };
            if !curve_geom_is_finite(g) || g.radius <= tol::POINT_MERGE {
                return Err(StickyError::CurveClaimOffLoop);
            }
            for p in [resolved_path[k], resolved_path[k + 1]] {
                if ((p - g.center).length() - g.radius).abs() > self.planarity_tol {
                    return Err(StickyError::CurveClaimOffLoop);
                }
            }
        }

        // Check path self-intersections: every pair of non-adjacent segments,
        // the first and the last included (the path is open — its two ends
        // were checked apart above — so they share no vertex).
        let n_seg = resolved_path.len() - 1;
        for i in 0..n_seg {
            let a = resolved_path[i];
            let b = resolved_path[i + 1];
            for j in (i + 2)..n_seg {
                let c = resolved_path[j];
                let d = resolved_path[j + 1];
                if segments_intersect(a, b, c, d) {
                    return Err(StickyError::PathNotSimple);
                }
            }
        }
        // Check path segments against hole boundaries. A hole-anchored cut
        // touches its own hole at its two ends, exactly as an outer cut
        // touches the outer loop: skip the anchoring hole's segments the
        // resolved endpoints lie on, only for the path's first/last segment
        // respectively (the outer-boundary crossing test below does the same).
        for (hi, hole) in hole_pts.iter().enumerate() {
            let anchoring = anchor_hole == Some(inner_loops[hi]);
            let nh = hole.len();
            for i in 0..n_seg {
                let a = resolved_path[i];
                let b = resolved_path[i + 1];
                for j in 0..nh {
                    let c = hole[j];
                    let d = hole[(j + 1) % nh];
                    if anchoring
                        && ((i == 0 && point_near_segment(a, c, d, tol::POINT_MERGE))
                            || (i == n_seg - 1 && point_near_segment(b, c, d, tol::POINT_MERGE)))
                    {
                        continue;
                    }
                    if segments_intersect(a, b, c, d) {
                        return Err(StickyError::PathNotSimple);
                    }
                }
            }
        }

        // The open interior of every cut segment must stay strictly inside
        // the face. Endpoints anchor ON the boundary by construction, but a
        // segment interior that touches it — running along a boundary edge,
        // passing through a boundary vertex, or spanning a concave notch
        // outside the face — would not produce exactly two faces (the
        // PathNotSimple contract). The interior-POINT checks above cannot see
        // these cases: a two-point chord has no interior points at all.
        let boundary_polys: Vec<&[Point3]> = std::iter::once(outer_pts.as_slice())
            .chain(hole_pts.iter().map(|h| h.as_slice()))
            .collect();
        for w in resolved_path.windows(2) {
            let (a, b) = (w[0], w[1]);
            // No boundary vertex may lie strictly inside a cut segment.
            for poly in &boundary_polys {
                for &v in *poly {
                    if point_near_segment(v, a, b, tol::POINT_MERGE)
                        && !v.approx_eq(a, tol::POINT_MERGE)
                        && !v.approx_eq(b, tol::POINT_MERGE)
                    {
                        return Err(StickyError::PathNotSimple);
                    }
                }
            }
            // The midpoint must be strictly inside the face and clear of the
            // boundary (catches chords collinear with a boundary edge and
            // chords spanning a notch outside the face).
            let mid = a + (b - a) * 0.5;
            if !point_inside_polygon(mid, &outer_pts, face_plane.normal()) {
                return Err(StickyError::PathNotSimple);
            }
            for hole in &hole_pts {
                if point_inside_polygon(mid, hole, face_plane.normal()) {
                    return Err(StickyError::PathNotSimple);
                }
            }
            for poly in &boundary_polys {
                let n = poly.len();
                for i in 0..n {
                    if point_near_segment(mid, poly[i], poly[(i + 1) % n], tol::POINT_MERGE) {
                        return Err(StickyError::PathNotSimple);
                    }
                }
            }
        }
        // A cut segment may not CROSS the outer boundary at all (a midpoint
        // sample cannot see a chord that exits through an off-center concave
        // notch and re-enters). Contact at the two anchored endpoints is the
        // only legal touch: skip boundary segments the resolved endpoints lie
        // on, and only for the path's first/last segment respectively.
        let n_outer = outer_pts.len();
        for (si, w) in resolved_path.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            for i in 0..n_outer {
                let (c, d) = (outer_pts[i], outer_pts[(i + 1) % n_outer]);
                let anchor_exempt = (si == 0 && point_near_segment(a, c, d, tol::POINT_MERGE))
                    || (si == n_seg - 1 && point_near_segment(b, c, d, tol::POINT_MERGE));
                if anchor_exempt {
                    continue;
                }
                if segments_intersect(a, b, c, d) {
                    return Err(StickyError::PathNotSimple);
                }
            }
        }

        // --- all checks passed — clone and mutate ---
        let mut obj = self.clone();
        let mut report = match anchor_hole {
            None => do_split_face(&mut obj, face, path, &ep0, &ep1)?,
            Some(hole) => do_split_face_hole(&mut obj, face, hole, path, &ep0, &ep1)?,
        };
        for hit in [&ep0, &ep1] {
            if let EndpointHit::Vertex(_) = hit {
                let at = endpoint_position(self, hit);
                if !report
                    .vertex_ends
                    .iter()
                    .any(|&q| crate::retrace::bits(q) == crate::retrace::bits(at))
                {
                    report.vertex_ends.push(at);
                }
            }
        }
        if let Some(restore) = restore {
            apply_split_restore(&mut obj, &report.new_faces, &restore);
        }
        // The cut's edges come back in path order: stamp each claimed edge
        // with its circle (validated above against the resolved endpoints).
        for (k, &e) in report.new_edges.iter().enumerate() {
            if let Some(&g) = curves.get(k) {
                obj.edges[e].curve = g;
            }
        }
        obj.check_invariants();
        // Release-safe backstop: `check_invariants` is compiled out of release
        // builds (the shipped wasm), so a path that slips past the up-front
        // checks yet corrupts topology (a near-degenerate cut from a noisy UI
        // snap) would otherwise commit and panic on a later access. The
        // always-on validator refuses it here, leaving `self` untouched.
        obj.validate().map_err(|_| StickyError::WouldCorrupt)?;
        *self = obj;
        Ok(report)
    }

    /// Inverse sticky rule: dissolves the boundary between the two coplanar
    /// faces adjacent to `edge`, merging them into one face. If the two faces
    /// share a chain of edges, the entire shared chain dissolves (a single
    /// face cannot have two disconnected boundaries to the same neighbor).
    ///
    /// The two sides are two faces' outer loops (faces side by side), or one
    /// face's outer loop and a hole loop of the face around it, facing the
    /// same way (a leftover between a shape and the imprint it was drawn in,
    /// or the lune a hole-anchored `split_face` made): the inner face then
    /// dissolves into the face holding the hole, which keeps its handle,
    /// outer loop, plane, and attributes, and the hole is rerouted around
    /// what was dissolved. The dissolved face's attributes ride the report's
    /// `prior_attrs` so undo restores them. A run covering the inner face's
    /// whole boundary or the whole hole is a whole-imprint dissolve
    /// ([`Object::merge_inner_face`]), refused
    /// [`StickyError::SharedChainCoversBoundary`]; an inner face that also
    /// touches the hole at a vertex off the run would pinch it, refused
    /// [`StickyError::SharedChainDisconnected`]; two hole loops are
    /// [`StickyError::BoundaryEdge`].
    ///
    /// `split_face` followed by `merge_faces` on any returned cut edge is the
    /// identity (up to handle renaming). Chain-endpoint vertices left with
    /// exactly two collinear edges are healed away (the edges merge), so a
    /// split followed by a merge leaves no scar — this is what makes the
    /// identity property hold.
    ///
    /// A run passing through a vertex that other edges also use (the faces
    /// touch another boundary there, as a disc's arc does at the point where
    /// its hole touches the outer loop) dissolves as the pieces that vertex
    /// splits it into, through the re-trace that merges several runs: the
    /// vertex survives as an end of each piece, and is healed away when it
    /// is left a straight two-edge scar, exactly as erasing those edges
    /// heals it. Its undo re-inserts the pieces.
    ///
    /// # Errors
    /// See [`StickyError`]; all leave the object untouched.
    pub fn merge_faces(&mut self, edge: EdgeId) -> Result<FaceMergeReport, StickyError> {
        self.merge_faces_impl(edge, true, &[])
    }

    /// [`Object::merge_faces`] that leaves every run end at one of
    /// `keep_vertices` (matched within [`tol::POINT_MERGE`]) in place even
    /// when the merge leaves it a straight two-edge scar: the undo of a
    /// split passes the split's [`FaceSplitReport::vertex_ends`], so a cut
    /// that started at the joint of a straight run gives that joint back.
    pub(crate) fn merge_faces_keeping(
        &mut self,
        edge: EdgeId,
        keep_vertices: &[Point3],
    ) -> Result<FaceMergeReport, StickyError> {
        self.merge_faces_impl(edge, true, keep_vertices)
    }

    /// [`Object::merge_faces`], with merges along several separate runs
    /// allowed (`multi_run`) or refused [`StickyError::SharedChainDisconnected`]
    /// as they were before the re-trace existed. The boolean seam cleanup
    /// merges with `!multi_run` until no such merge is left, so that
    /// answer does not change, and only then closes what remains (a ring
    /// of coplanar faces) with `multi_run`.
    fn merge_faces_impl(
        &mut self,
        edge: EdgeId,
        multi_run: bool,
        keep_vertices: &[Point3],
    ) -> Result<FaceMergeReport, StickyError> {
        // --- validation ---
        let edge_data = match self.edges.get(edge) {
            Some(e) => *e,
            None => return Err(StickyError::UnknownEdge),
        };

        let twin_he_id = match edge_data.twin_half_edge {
            Some(t) => t,
            None => return Err(StickyError::BoundaryEdge),
        };

        let he_id = edge_data.half_edge;
        let he = self.half_edges[he_id];
        let twin_he = self.half_edges[twin_he_id];

        // Get the two loops (and thus two faces).
        let loop_a = he.loop_id;
        let loop_b = twin_he.loop_id;

        let face_a = self.loops[loop_a].face;
        let face_b = self.loops[loop_b].face;

        if face_a == face_b {
            return Err(StickyError::SameFaceOnBothSides);
        }

        // Two outer loops: two faces side by side. One outer loop and one
        // hole loop: a face inside a hole of the other, sharing part of its
        // boundary with that hole. Two hole loops cannot be coplanar
        // neighbors (only a tunnel's walls meet hole to hole) — refused.
        let into_hole = match (self.loops[loop_a].kind, self.loops[loop_b].kind) {
            (LoopKind::Outer, LoopKind::Outer) => None,
            (LoopKind::Outer, LoopKind::Inner) => Some((face_a, face_b, loop_b)),
            (LoopKind::Inner, LoopKind::Outer) => Some((face_b, face_a, loop_a)),
            (LoopKind::Inner, LoopKind::Inner) => return Err(StickyError::BoundaryEdge),
        };

        // Check coplanarity of the two faces.
        let plane_a = self.faces[face_a].plane;
        let plane_b = self.faces[face_b].plane;
        let normal_diff = (plane_a.normal() - plane_b.normal()).length();
        let normal_diff2 = (plane_a.normal() + plane_b.normal()).length();
        let normals_parallel =
            normal_diff < tol::NORMAL_DIRECTION || normal_diff2 < tol::NORMAL_DIRECTION;
        if !normals_parallel {
            return Err(StickyError::FacesNotCoplanar);
        }
        // Check that the planes are the same (not antiparallel opposite planes).
        // For a manifold solid, coplanar faces with same normal are on the same plane.
        // Verify via the plane distance: a vertex of face_b should be on plane_a.
        let sample_b = {
            let loop_id = self.faces[face_b].outer_loop;
            let h = self.loops[loop_id].first_half_edge;
            self.vertices[self.half_edges[h].origin].position
        };
        if plane_a.signed_distance(sample_b).abs() > tol::PLANE_DIST {
            return Err(StickyError::FacesNotCoplanar);
        }
        // A face sitting in a hole of the other must also face the same way:
        // two coplanar faces of one solid facing apart are not one surface.
        if into_hole.is_some() && normal_diff >= tol::NORMAL_DIRECTION {
            return Err(StickyError::FacesNotCoplanar);
        }

        // Several separate runs between the two loops: every run dissolves
        // at once through the re-trace (two faces side by side gain a hole
        // where they enclosed another face; a face in a hole splits that
        // hole). The face holding the hole, else `face_a`, survives. So does
        // one run passing through a vertex other edges also use (a hole
        // touching the outer loop there): that vertex outlives the dissolve,
        // so the run goes as the pieces it splits into there, the scar it
        // leaves heals as erasing those edges heals it, and the undo
        // re-inserts the pieces, each boundary to boundary — one cut whose
        // interior ran through a boundary vertex could not be replayed. The
        // boolean seam cleanup (`!multi_run`) keeps its unsplit runs.
        let runs: Vec<Vec<Point3>> = {
            let runs = self.shared_run_half_edges(loop_a, loop_b);
            let runs = if multi_run {
                self.split_runs_at_touches(runs)
            } else {
                runs
            };
            runs.iter().map(|run| self.run_positions(run)).collect()
        };
        if runs.len() > 1 {
            if !multi_run {
                return Err(StickyError::SharedChainDisconnected);
            }
            let keep = into_hole.map_or(face_a, |(_, owner, _)| owner);
            let prior_attrs = match into_hole {
                None => [attrs_snapshot(self, face_a), attrs_snapshot(self, face_b)],
                Some((inner, owner, _)) => {
                    [attrs_snapshot(self, inner), attrs_snapshot(self, owner)]
                }
            };
            let r = self.retrace_face_impl(keep, &[], &runs, &[], Some(keep), keep_vertices)?;
            debug_assert_eq!(r.faces, vec![keep], "one merged face, the survivor");
            return Ok(FaceMergeReport {
                merged_face: keep,
                removed_edges: r.removed_edges,
                prior_attrs,
            });
        }

        // --- clone and mutate ---
        let mut obj = self.clone();
        let report = match into_hole {
            None => do_merge_faces(&mut obj, face_a, face_b, keep_vertices)?,
            Some((inner, owner, hole)) => {
                do_merge_into_hole(&mut obj, inner, owner, hole, keep_vertices)?
            }
        };
        obj.check_invariants();
        // Always-on backstop.
        obj.validate().map_err(|_| StickyError::WouldCorrupt)?;
        *self = obj;
        Ok(report)
    }

    /// The separate runs of edges along which `loop_a` meets `loop_b`
    /// (half-edges of one twinned into the other), each as `loop_a`'s
    /// half-edges in loop order ([`Object::run_positions`] gives its
    /// points). Empty when they share none, and when every half-edge of
    /// `loop_a` is shared (one closed run has no start).
    pub(crate) fn shared_run_half_edges(
        &self,
        loop_a: LoopId,
        loop_b: LoopId,
    ) -> Vec<Vec<HalfEdgeId>> {
        let hes: Vec<HalfEdgeId> = self.loop_half_edges(loop_a).collect();
        let shared = |h: HalfEdgeId| {
            self.half_edges[h]
                .twin
                .is_some_and(|t| self.half_edges[t].loop_id == loop_b)
        };
        let n = hes.len();
        let mut runs = Vec::new();
        for i in 0..n {
            if !shared(hes[i]) || shared(hes[(i + n - 1) % n]) {
                continue;
            }
            let mut run = Vec::new();
            let mut k = i;
            while shared(hes[k % n]) {
                run.push(hes[k % n]);
                k += 1;
            }
            runs.push(run);
        }
        runs
    }

    /// The vertex positions of a run of consecutive loop half-edges: every
    /// origin, then the last half-edge's destination.
    pub(crate) fn run_positions(&self, run: &[HalfEdgeId]) -> Vec<Point3> {
        let mut pts: Vec<Point3> = run
            .iter()
            .map(|&h| self.vertices[self.half_edges[h].origin].position)
            .collect();
        if let Some(&last) = run.last() {
            pts.push(self.vertices[self.half_edges[self.half_edges[last].next].origin].position);
        }
        pts
    }

    /// Splits each run of shared half-edges at every interior vertex that
    /// other edges also use: a point where the run touches another boundary
    /// of the two faces (a hole touching the outer loop at one vertex, say).
    /// Such a vertex outlives the dissolve, so it is an end of the edges
    /// removed, not a point inside them: the merge removes the pieces, and
    /// its undo inserts them, each running boundary to boundary. A vertex
    /// only the run passes through departs exactly two half-edges (the run's
    /// own, one in each loop); any more is a touch.
    pub(crate) fn split_runs_at_touches(&self, runs: Vec<Vec<HalfEdgeId>>) -> Vec<Vec<HalfEdgeId>> {
        let interior: std::collections::BTreeSet<VertexId> = runs
            .iter()
            .flat_map(|run| run.iter().skip(1))
            .map(|&h| self.half_edges[h].origin)
            .collect();
        if interior.is_empty() {
            return runs;
        }
        let mut departing: std::collections::BTreeMap<VertexId, usize> =
            std::collections::BTreeMap::new();
        for he in self.half_edges.values() {
            if interior.contains(&he.origin) {
                *departing.entry(he.origin).or_default() += 1;
            }
        }
        let touch = |h: HalfEdgeId| departing[&self.half_edges[h].origin] > 2;
        let mut pieces = Vec::new();
        for run in runs {
            let mut piece = Vec::new();
            for (k, &h) in run.iter().enumerate() {
                if k > 0 && touch(h) {
                    pieces.push(std::mem::take(&mut piece));
                }
                piece.push(h);
            }
            pieces.push(piece);
        }
        pieces
    }

    /// The interior edges whose two adjacent faces are coplanar, facing the
    /// same way, and identically painted — whatever loops the two sides
    /// are (faces side by side, or a face sitting in a hole of the other) —
    /// as world-space endpoint segments.
    ///
    /// Callers about to run a boolean collect these from each operand and
    /// pass them as the result's `preserve` set: such an edge is a deliberate
    /// artifact (a shape drawn on a face but not yet pushed or pulled), not
    /// a seam the boolean introduced, and must survive the cleanup even if
    /// the boolean rebuilds the faces around it so that it would otherwise
    /// qualify for [`Object::merge_coplanar_faces`]. Listing an edge can
    /// only stop a dissolve, never cause one. Pure query.
    pub fn coplanar_edge_segments(&self) -> Vec<(Point3, Point3)> {
        let mut out = Vec::new();
        for (_eid, edge) in &self.edges {
            let Some((a, b)) = self.coplanar_pair_endpoints(edge, true) else {
                continue;
            };
            out.push((a, b));
        }
        out
    }

    /// Dissolve every interior edge whose two adjacent faces are coplanar
    /// and identically painted, repeating until none remain — the cleanup
    /// run on boolean results (union / subtract / intersect and through-cut
    /// push/pull) so the seam where two solids joined does not linger as a
    /// stray edge across what is now one continuous face.
    ///
    /// `preserve` holds edge segments that must NOT be dissolved even though
    /// they qualify: the operands' pre-existing coplanar edges (face imprints
    /// awaiting push/pull — see [`Object::coplanar_edge_segments`]). A
    /// candidate is kept when its midpoint lies on any preserve segment
    /// (within [`tol::POINT_MERGE`]), which also protects imprint edges the
    /// boolean trimmed into shorter pieces.
    ///
    /// Differing face materials or UV frames are a hard stop (a painted face
    /// never bleeds into its neighbor); only edges between two faces' outer
    /// loops are candidates (an edge along a hole loop is a shape drawn on
    /// the face, never a seam); and edges [`Object::merge_faces`] refuses
    /// (boundary, same face on both sides, not coplanar within tolerance)
    /// are skipped, never forced — every dissolve goes
    /// through that validated primitive, so watertightness is preserved by
    /// construction. Two faces meeting along several separate runs (the
    /// last two pieces of a ring, say, an annulus the boolean built in
    /// pieces) merge into one face with a hole, but only once no pair
    /// meeting along one run is left. Returns the number of edges dissolved.
    pub fn merge_coplanar_faces(&mut self, preserve: &[(Point3, Point3)]) -> usize {
        self.merge_coplanar_faces_impl(preserve, None)
    }

    /// [`Object::merge_coplanar_faces`] over the edges between two of
    /// `faces` only (a boolean that kept the rest of the object as it was:
    /// every other edge is one an operand already had, which `preserve`
    /// would keep anyway). A merge's survivor is one of the pair, so the
    /// set stays the faces the boolean made.
    pub(crate) fn merge_coplanar_faces_within(
        &mut self,
        preserve: &[(Point3, Point3)],
        faces: &[FaceId],
    ) -> usize {
        self.merge_coplanar_faces_impl(preserve, Some(faces))
    }

    /// The operand edges `preserve` needs for a boolean that rebuilt only
    /// `faces` of this object: [`Object::coplanar_edge_segments`] of the
    /// edges on those faces.
    pub(crate) fn coplanar_edge_segments_of(&self, faces: &[FaceId]) -> Vec<(Point3, Point3)> {
        let mut edges: Vec<EdgeId> = Vec::new();
        for &f in faces {
            for l in self.face_loops(f) {
                edges.extend(self.loop_half_edges(l).map(|h| self.half_edges[h].edge));
            }
        }
        edges.sort_unstable();
        edges.dedup();
        edges
            .into_iter()
            .filter_map(|e| self.coplanar_pair_endpoints(&self.edges[e], true))
            .collect()
    }

    fn merge_coplanar_faces_impl(
        &mut self,
        preserve: &[(Point3, Point3)],
        within: Option<&[FaceId]>,
    ) -> usize {
        let mut dissolved = 0;
        // Pairs meeting along several separate runs (the last two pieces of
        // a ring of coplanar faces, closing it into one face with a hole)
        // dissolve only once no pair meeting along one run is left, one
        // per round: until then the cleanup's answer is the one it gave
        // before such merges were possible, and a pair that a later
        // single-run merge would have joined whole never encloses the
        // face between its runs as a hole.
        let mut several_runs = false;
        let mut set: slotmap::SecondaryMap<FaceId, ()> = slotmap::SecondaryMap::new();
        for &f in within.unwrap_or(&[]) {
            set.insert(f, ());
        }
        loop {
            // Fresh scan each round: a merge deletes its edge and one face,
            // and can expose new coplanar pairs. Slotmap key order is
            // deterministic for a deterministically built object, so the
            // merge order (and thus the result) is reproducible.
            let candidates: Vec<EdgeId> = match within {
                None => self.edges.keys().collect(),
                Some(_) => {
                    let face_of = |h: HalfEdgeId| self.loops[self.half_edges[h].loop_id].face;
                    let mut c: Vec<EdgeId> = set
                        .keys()
                        .filter(|&f| self.faces.contains_key(f))
                        .flat_map(|f| self.face_loops(f))
                        .flat_map(|l| self.loop_half_edges(l).collect::<Vec<_>>())
                        .filter(|&h| {
                            self.half_edges[h]
                                .twin
                                .is_some_and(|t| set.contains_key(face_of(t)))
                        })
                        .map(|h| self.half_edges[h].edge)
                        .collect();
                    c.sort_unstable();
                    c.dedup();
                    c
                }
            };
            let mut progress = false;
            for eid in candidates {
                // An earlier merge this round may have deleted the edge.
                let Some(edge) = self.edges.get(eid).copied() else {
                    continue;
                };
                if self.mergeable_edge_endpoints(&edge).is_none() {
                    continue;
                }
                // merge_faces dissolves EVERY edge the two faces share, not
                // just this candidate — so the preserve check must cover the
                // pair's whole shared set, or a preserved imprint that joined
                // the chain through an earlier merge would die as collateral.
                let chain = self.shared_face_pair_segments(&edge);
                let preserved = chain.iter().any(|&(a, b)| {
                    let mid = Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, (a.z + b.z) / 2.0);
                    preserve
                        .iter()
                        .any(|&(p, q)| point_on_segment(mid, p, q, tol::POINT_MERGE))
                });
                if preserved {
                    continue;
                }
                if several_runs {
                    let (he, tw) = (
                        self.half_edges[edge.half_edge],
                        self.half_edges[edge.twin_half_edge.expect("mergeable edge")],
                    );
                    if self.shared_run_half_edges(he.loop_id, tw.loop_id).len() < 2 {
                        continue;
                    }
                }
                if self.merge_faces_impl(eid, several_runs, &[]).is_ok() {
                    dissolved += 1;
                    progress = true;
                    // Back to single runs: the merge may have opened
                    // ordinary seams, which go first as always.
                    if several_runs {
                        break;
                    }
                }
            }
            if progress {
                several_runs = false;
            } else if !several_runs {
                several_runs = true;
            } else {
                break;
            }
        }
        dissolved
    }

    /// If `edge` separates two distinct, identically-painted, coplanar faces
    /// bounded by outer loops on both sides, its world endpoints; else
    /// `None`. [`Object::merge_coplanar_faces`]'s candidate scan: boolean
    /// seam cleanup dissolves only edges between faces side by side.
    fn mergeable_edge_endpoints(&self, edge: &Edge) -> Option<(Point3, Point3)> {
        self.coplanar_pair_endpoints(edge, false)
    }

    /// If `edge` separates two distinct, identically-painted, coplanar faces,
    /// its world endpoints; else `None`. Both sides must be outer loops, or
    /// — with `allow_hole` — one may be a hole loop of a face facing the same
    /// way (a face sitting in a hole of the other, as a shape drawn up to an
    /// imprint's edge leaves). The shared geometry test behind
    /// [`Object::coplanar_edge_segments`] and the boolean seam-cleanup
    /// candidates.
    fn coplanar_pair_endpoints(&self, edge: &Edge, allow_hole: bool) -> Option<(Point3, Point3)> {
        let twin_he_id = edge.twin_half_edge?;
        let he = self.half_edges[edge.half_edge];
        let twin_he = self.half_edges[twin_he_id];

        let loop_a = he.loop_id;
        let loop_b = twin_he.loop_id;
        let (kind_a, kind_b) = (self.loops[loop_a].kind, self.loops[loop_b].kind);
        let across_hole = match (kind_a, kind_b) {
            (LoopKind::Outer, LoopKind::Outer) => false,
            (LoopKind::Outer, LoopKind::Inner) | (LoopKind::Inner, LoopKind::Outer)
                if allow_hole =>
            {
                true
            }
            _ => return None,
        };

        let face_a = self.loops[loop_a].face;
        let face_b = self.loops[loop_b].face;
        if face_a == face_b {
            return None;
        }

        let fa = &self.faces[face_a];
        let fb = &self.faces[face_b];
        // `same_surface` is not symmetric at the edge of its tolerance, so
        // the claim of the face a merge would keep goes first, as the merge
        // itself compares them: the face holding the hole, else `face_a`.
        let (kept, other) = if across_hole && kind_b == LoopKind::Inner {
            (fb, fa)
        } else {
            (fa, fb)
        };
        if fa.material != fb.material
            || fa.back_material != fb.back_material
            || fa.uv_frame != fb.uv_frame
            || !SurfaceRef::same_claim(kept.surface, other.surface)
            || fa.blend != fb.blend
            || !self.face_attrs_eq(face_a, face_b)
        {
            return None;
        }

        // Same coplanarity test merge_faces itself validates with.
        let normal_diff = (fa.plane.normal() - fb.plane.normal()).length();
        let normal_diff2 = (fa.plane.normal() + fb.plane.normal()).length();
        if normal_diff >= tol::NORMAL_DIRECTION && normal_diff2 >= tol::NORMAL_DIRECTION {
            return None;
        }
        // A face in a hole of the other must face the same way too (the
        // same refusal `merge_faces` makes).
        if across_hole && normal_diff >= tol::NORMAL_DIRECTION {
            return None;
        }
        let sample_b = {
            let h = self.loops[fb.outer_loop].first_half_edge;
            self.vertices[self.half_edges[h].origin].position
        };
        if fa.plane.signed_distance(sample_b).abs() > tol::PLANE_DIST {
            return None;
        }

        let a = self.vertices[he.origin].position;
        let b = self.vertices[twin_he.origin].position;
        Some((a, b))
    }

    /// Every edge shared between the two faces adjacent to `edge` (a
    /// half-edge on one face's outer loop twinned into the other's), as
    /// world segments — the full set a `merge_faces` on that edge would
    /// dissolve, connected or not. Empty for a boundary edge.
    fn shared_face_pair_segments(&self, edge: &Edge) -> Vec<(Point3, Point3)> {
        let Some(twin_he_id) = edge.twin_half_edge else {
            return Vec::new();
        };
        let loop_a = self.half_edges[edge.half_edge].loop_id;
        let loop_b = self.half_edges[twin_he_id].loop_id;
        let mut out = Vec::new();
        for h in self.loop_half_edges(loop_a) {
            let hh = self.half_edges[h];
            if let Some(t) = hh.twin
                && self.half_edges[t].loop_id == loop_b
            {
                let a = self.vertices[hh.origin].position;
                let b = self.vertices[self.half_edges[hh.next].origin].position;
                out.push((a, b));
            }
        }
        out
    }

    /// Explicit combination of two solids — the only way Objects ever join
    /// (ARCHITECTURE.md: no implicit welding, ever).
    ///
    /// `b_to_a` maps `b`'s frame into `a`'s; the result lives in `a`'s frame.
    /// Inputs are untouched (non-destructive at the kernel level; the
    /// document layer decides what replaces what). The result is watertight
    /// and may have multiple shells (e.g., subtracting a slab that cuts `a`
    /// in two). A Union of solids that share a line and nothing else holds
    /// both, each a shell with vertices of its own, as one of solids that
    /// stand apart does.
    ///
    /// # Errors
    /// See [`BooleanError`]. Degenerate contact (a result that would touch
    /// itself along an edge) is refused, not repaired — resolution strategies (nudging,
    /// merge-group containers) belong to M2 UX. A subtract whose operands
    /// are disjoint or only touch, so that nothing is removed, refuses as
    /// [`BooleanError::NothingRemoved`] rather than returning `a` unchanged.
    ///
    /// A face the cut leaves narrower than [`tol::FEATURE_MIN`] is merged
    /// into its neighbors and logged ([`BooleanTidy`]);
    /// [`Object::boolean_reported`] also hands back what was merged.
    pub fn boolean(
        op: BooleanOp,
        a: &Object,
        b: &Object,
        b_to_a: &Transform,
    ) -> Result<Object, BooleanError> {
        Object::boolean_reported(op, a, b, b_to_a, &mut BooleanTidy::default())
    }

    /// [`Object::boolean`], adding what its tidy merged to `tidy` (sites in
    /// `a`'s frame). `tidy` is untouched on `Err`.
    pub fn boolean_reported(
        op: BooleanOp,
        a: &Object,
        b: &Object,
        b_to_a: &Transform,
        tidy: &mut BooleanTidy,
    ) -> Result<Object, BooleanError> {
        crate::boolean::execute(op, a, b, b_to_a, tidy)
    }

    /// [`Object::boolean`], also returning what it rebuilt when it kept an
    /// operand's untouched faces in place ([`crate::boolean::BooleanTouch`]).
    /// What the boolean's tidy merged is added to `tidy`
    /// ([`Object::boolean_reported`]).
    pub(crate) fn boolean_region(
        op: BooleanOp,
        a: &Object,
        b: &Object,
        b_to_a: &Transform,
        tidy: &mut BooleanTidy,
    ) -> Result<(Object, Option<crate::boolean::BooleanTouch>), BooleanError> {
        let contact = crate::boolean::LineContact::Apart;
        let diagonals = Diagonals::default();
        crate::boolean::execute_region(op, a, b, b_to_a, contact, diagonals, tidy)
    }

    /// [`Object::boolean_reported`] for a caller that joins one solid to
    /// another and answers in its own way when they do not join: a Union
    /// whose operands share a line and nothing else refuses
    /// [`BooleanError::DegenerateContact`] instead of returning both side
    /// by side.
    pub(crate) fn boolean_joined_reported(
        op: BooleanOp,
        a: &Object,
        b: &Object,
        b_to_a: &Transform,
        tidy: &mut BooleanTidy,
    ) -> Result<Object, BooleanError> {
        let contact = crate::boolean::LineContact::Refuse;
        let diagonals = Diagonals::default();
        crate::boolean::execute_region(op, a, b, b_to_a, contact, diagonals, tidy).map(|(o, _)| o)
    }

    /// [`Object::boolean`] as the document commits it: the coplanar seams
    /// the boolean introduced are dissolved
    /// ([`Object::merge_coplanar_faces`]) while the coplanar edges either
    /// operand already had (drawn imprints, carried into `a`'s frame
    /// through `b_to_a`) are kept. [`Document::boolean`](crate::Document::boolean)
    /// and the boolean through a placement commit exactly this product, so
    /// a pure computation of the same two solids (the API's
    /// `hew.compute.boolean`) yields the same geometry the commit would.
    ///
    /// # Errors
    /// As [`Object::boolean`].
    pub fn boolean_product(
        op: BooleanOp,
        a: &Object,
        b: &Object,
        b_to_a: &Transform,
    ) -> Result<Object, BooleanError> {
        Object::boolean_product_reported(op, a, b, b_to_a, &mut BooleanTidy::default())
    }

    /// [`Object::boolean_product`], adding what the boolean's tidy merged
    /// to `tidy` ([`Object::boolean_reported`]).
    pub fn boolean_product_reported(
        op: BooleanOp,
        a: &Object,
        b: &Object,
        b_to_a: &Transform,
        tidy: &mut BooleanTidy,
    ) -> Result<Object, BooleanError> {
        let mut own = BooleanTidy::default();
        let (mut result, touch) = Object::boolean_region(op, a, b, b_to_a, &mut own)?;
        // `b`'s edges, where the boolean had them.
        let in_a = |(p, q): (Point3, Point3)| {
            own.snapped
                .follow((b_to_a.apply_point(p), b_to_a.apply_point(q)))
        };
        // A boolean that kept an operand's untouched faces looks only where
        // it rebuilt.
        match touch {
            None => {
                let mut preserve = a.coplanar_edge_segments();
                preserve.extend(b.coplanar_edge_segments().into_iter().map(in_a));
                result.merge_coplanar_faces(&preserve);
            }
            Some(touch) => {
                let mut preserve = a.coplanar_edge_segments_of(&touch.near[0]);
                preserve.extend(
                    b.coplanar_edge_segments_of(&touch.near[1])
                        .into_iter()
                        .map(in_a),
                );
                result.merge_coplanar_faces_within(&preserve, &touch.new_faces);
            }
        }
        tidy.absorb(&own, &Transform::IDENTITY);
        Ok(result)
    }

    /// Partition this Object's faces into connected components by shared-edge
    /// (twin) adjacency, rebuilding each component as its own independent
    /// Object.
    ///
    /// Two faces are in the same component iff a chain of shared edges connects
    /// them; a vertex-only touch does not connect them (and never arises in a
    /// valid manifold). A connected Object yields a single-element `Vec`
    /// (returned as a clone, untouched). A multi-shell Object — e.g. the result
    /// of a cut that severed a solid into disjoint pieces — yields one Object
    /// per shell.
    ///
    /// Each split-out component is rebuilt via [`Object::from_faces_with_holes`]
    /// so per-face material / UV frames and the outer+inner loop structure are
    /// preserved; this object's `default_material` and `planarity_tol` carry
    /// over. Results are validated in debug builds before return.
    ///
    /// This is the shared primitive behind Slice and a push-through
    /// subtract that fully severs a solid: the boolean/cut machinery may
    /// leave one Object holding two disjoint watertight shells, which this
    /// splits back into independent solids the document can own separately.
    pub fn split_connected_components(&self) -> Vec<Object> {
        let components = self.face_components();
        if components.len() <= 1 {
            return vec![self.clone()];
        }
        let claims = self.edge_claims_by_piece(&components);
        components
            .iter()
            .zip(&claims)
            .map(|(faces, claims)| self.rebuild_component_with(faces, claims))
            .collect()
    }

    /// Partition this Object into discrete **solids**: connected face
    /// components regrouped so each positive-signed-volume shell becomes one
    /// Object carrying every **cavity** shell (negative signed volume) it
    /// contains — the shell-assignment primitive behind
    /// [`Document::boolean_nodes`](crate::Document::boolean_nodes)
    /// (the group-ops design §2.3).
    ///
    /// Unlike [`Object::split_connected_components`], which emits one Object
    /// per component unconditionally, this never strands a cavity as its own
    /// inside-out "solid": each cavity attaches to the smallest
    /// positive-volume component whose interior contains it (the immediate
    /// host under nesting — a floating island inside a cavity is itself a
    /// positive component and splits out as a discrete solid). Containment is
    /// the boolean classifier's parity ray-cast ([`point_in_shell_faces`]),
    /// volumes are divergence-theorem sums over every loop (hole loops wind
    /// opposite and subtract correctly).
    ///
    /// Degenerate inputs fall back conservatively to a single clone of the
    /// whole Object (never a wrong split): a cavity with no containing
    /// positive component, or a result with no positive component at all.
    /// A connected Object also returns a single clone, untouched.
    ///
    /// Deterministic: component order, volume comparison (`f64::total_cmp`),
    /// and host tie-breaking (first, i.e. lowest component index) are all
    /// derived from the deterministic face iteration order. Each returned
    /// Object is rebuilt via the same path as
    /// [`Object::split_connected_components`] (materials/UV frames/analytic
    /// surfaces preserved, `default_material` and `planarity_tol` carried
    /// over, debug-validated before return).
    pub fn split_solids(&self) -> Vec<Object> {
        let components = self.face_components();
        if components.len() <= 1 {
            return vec![self.clone()];
        }

        // Signed volume per component: positive = a solid's outer boundary,
        // negative = the walls of a cavity.
        let component_volume =
            |faces: &[FaceId]| -> f64 { self.signed_volume_of(faces.iter().copied()) };
        let volumes: Vec<f64> = components.iter().map(|f| component_volume(f)).collect();
        let positive: Vec<usize> = (0..components.len())
            .filter(|&i| volumes[i] > 0.0)
            .collect();
        if positive.is_empty() {
            // Cavity-only result: nothing can host the shells. Conservative
            // fallback — keep the whole Object rather than emit inside-out
            // pieces (should be unreachable from a valid boolean).
            return vec![self.clone()];
        }
        if positive.len() == components.len() {
            // No cavities: every component is its own discrete solid.
            let claims = self.edge_claims_by_piece(&components);
            return components
                .iter()
                .zip(&claims)
                .map(|(faces, claims)| self.rebuild_component_with(faces, claims))
                .collect();
        }

        // Flatten each positive component once for the parity casts.
        let shell_faces = |faces: &[FaceId]| -> Vec<ShellFace> {
            faces
                .iter()
                .map(|&fid| {
                    let f = &self.faces[fid];
                    (
                        f.plane,
                        self.loop_positions(f.outer_loop).collect(),
                        f.inner_loops
                            .iter()
                            .map(|&il| self.loop_positions(il).collect())
                            .collect(),
                    )
                })
                .collect()
        };
        let positive_faces: Vec<Vec<ShellFace>> = positive
            .iter()
            .map(|&i| shell_faces(&components[i]))
            .collect();

        let mut grouped: Vec<Vec<FaceId>> =
            positive.iter().map(|&i| components[i].clone()).collect();
        for ci in 0..components.len() {
            if volumes[ci] > 0.0 {
                continue;
            }
            // Sample the cavity at one of its vertices (distinct components
            // share no geometry, so the point lies on no host face) and
            // attach it to the smallest containing positive component.
            let sample = self
                .loop_positions(self.faces[components[ci][0]].outer_loop)
                .next()
                .expect("a face loop has at least three vertices");
            let host = (0..positive.len())
                .filter(|&j| point_in_shell_faces(&positive_faces[j], sample))
                .min_by(|&a, &b| volumes[positive[a]].total_cmp(&volumes[positive[b]]));
            match host {
                Some(j) => grouped[j].extend(components[ci].iter().copied()),
                // A cavity nothing contains: conservative fallback, as above.
                None => return vec![self.clone()],
            }
        }
        let claims = self.edge_claims_by_piece(&grouped);
        grouped
            .iter()
            .zip(&claims)
            .map(|(faces, claims)| self.rebuild_component_with(faces, claims))
            .collect()
    }

    /// Partition this Object's faces into connected components by shared-edge
    /// (twin) adjacency, in deterministic first-appearance order — the shared
    /// substrate of [`Object::split_connected_components`] and
    /// [`Object::split_solids`]. A connected Object yields one component.
    pub(crate) fn face_components(&self) -> Vec<Vec<FaceId>> {
        // Faces in deterministic slotmap order, with a dense index for union-find.
        let face_ids: Vec<FaceId> = self.faces.keys().collect();
        if face_ids.len() <= 1 {
            return vec![face_ids];
        }
        let index_of: std::collections::BTreeMap<FaceId, usize> =
            face_ids.iter().enumerate().map(|(i, &f)| (f, i)).collect();

        // Union-find with path compression. `find` is iterative (no recursion).
        let mut parent: Vec<usize> = (0..face_ids.len()).collect();
        fn find(parent: &mut [usize], x: usize) -> usize {
            let mut root = x;
            while parent[root] != root {
                root = parent[root];
            }
            let mut cur = x;
            while parent[cur] != root {
                let next = parent[cur];
                parent[cur] = root;
                cur = next;
            }
            root
        }

        // Union faces that share an edge (a half-edge with its twin on the other
        // face). Iterate half-edges in slotmap order for determinism.
        for he in self.half_edges.values() {
            if let Some(twin) = he.twin {
                let fa = self.loops[he.loop_id].face;
                let fb = self.loops[self.half_edges[twin].loop_id].face;
                let ra = find(&mut parent, index_of[&fa]);
                let rb = find(&mut parent, index_of[&fb]);
                if ra != rb {
                    parent[ra] = rb;
                }
            }
        }

        // Group faces by root, preserving first-appearance order of roots so the
        // output ordering is deterministic.
        let mut component_of_root: std::collections::BTreeMap<usize, usize> =
            std::collections::BTreeMap::new();
        let mut components: Vec<Vec<FaceId>> = Vec::new();
        for (i, &fid) in face_ids.iter().enumerate() {
            let root = find(&mut parent, i);
            let comp = *component_of_root.entry(root).or_insert_with(|| {
                components.push(Vec::new());
                components.len() - 1
            });
            components[comp].push(fid);
        }

        components
    }

    /// Rebuild the subset of faces `faces` (all from `self`) as a standalone
    /// Object, remapping only the vertices those faces reference. Helper for
    /// [`Object::split_connected_components`]; `faces` must form a closed shell
    /// for the result to be watertight (the splitter guarantees this for a
    /// valid manifold).
    pub(crate) fn rebuild_component(&self, faces: &[FaceId]) -> Object {
        self.rebuild_component_with(faces, &self.edge_claims())
    }

    /// [`Object::rebuild_component`] with this object's edge claims built
    /// once by the caller, for a split into many pieces.
    #[allow(clippy::type_complexity)] // mirrors from_faces_with_holes' spec tuple
    pub(crate) fn rebuild_component_with(
        &self,
        faces: &[FaceId],
        claims: &crate::repair::EdgeClaims,
    ) -> Object {
        // Remap a loop's vertices to dense local indices, appending unseen
        // positions in first-encounter order (deterministic given the loop and
        // face iteration order).
        fn loop_indices(
            obj: &Object,
            lid: LoopId,
            positions: &mut Vec<Point3>,
            local_index: &mut std::collections::BTreeMap<VertexId, usize>,
        ) -> Vec<usize> {
            obj.loop_half_edges(lid)
                .map(|h| {
                    let v = obj.half_edges[h].origin;
                    *local_index.entry(v).or_insert_with(|| {
                        positions.push(obj.vertices[v].position);
                        positions.len() - 1
                    })
                })
                .collect()
        }

        let mut positions: Vec<Point3> = Vec::new();
        let mut local_index: std::collections::BTreeMap<VertexId, usize> =
            std::collections::BTreeMap::new();
        let mut specs: Vec<crate::build::FaceSpec> = Vec::with_capacity(faces.len());
        for &fid in faces {
            let face = &self.faces[fid];
            let outer = loop_indices(self, face.outer_loop, &mut positions, &mut local_index);
            let inner: Vec<Vec<usize>> = face
                .inner_loops
                .iter()
                .map(|&il| loop_indices(self, il, &mut positions, &mut local_index))
                .collect();
            specs.push((
                outer,
                inner,
                face.plane,
                face.material,
                face.uv_frame,
                face.surface,
                // Each face keeps its own dictionary; edges are rebuilt
                // fresh and carry none (like their curve claims).
                self.face_attrs(fid).cloned().unwrap_or_default(),
            ));
        }

        let mut obj = Object::from_faces_with_holes(&positions, &specs);
        let backs: Vec<crate::material::FaceMaterial> =
            faces.iter().map(|&f| self.faces[f].back_material).collect();
        obj.set_built_back_materials(&backs);
        let blends: Vec<Option<crate::topo::BlendTag>> =
            faces.iter().map(|&f| self.faces[f].blend).collect();
        obj.set_built_blends(&blends);
        // Every edge of a piece is an edge of this object, unchanged: it
        // keeps its soft, crease, curve and polygon marks.
        obj.apply_edge_claims(claims);
        // Carry over object-level state the rebuild path does not know about.
        obj.default_material = self.default_material;
        obj.texture_axes = self.texture_axes;
        obj.planarity_tol = self.planarity_tol;
        // The records of the blends this piece carries.
        obj.set_blend_records(self.blend_records().clone());
        obj.check_invariants();
        obj
    }

    /// Cut this watertight solid by `plane` into the two pieces on either side
    /// (ARCHITECTURE.md  — the Fusion *Split Body* / Onshape *Split Part* model).
    ///
    /// Returns `(positive, negative)`: the piece on the plane's normal side and
    /// the piece on the opposite side, each an independent watertight Object
    /// sharing the (coincident) cut face. The cut reuses the boolean machinery
    ///: the solid is intersected with the closed half-space on each
    /// side, realized as a box whose only face passing through the interior is
    /// the cut plane (its other five faces sit a margin outside the solid's
    /// extent, so they meet nothing — general position). A plane coincident
    /// with an existing face, or merely grazing an edge/vertex, is refused as
    /// [`SliceError::Degenerate`], exactly as booleans refuse degenerate
    /// contact. A plane the solid does not straddle is
    /// [`SliceError::PlaneMissesSolid`]. Materials, per-face UV frames, and the
    /// object base material propagate through the boolean unchanged.
    ///
    /// On any `Err`, nothing is produced (the caller's source object is
    /// untouched).
    pub fn slice(&self, plane: &Plane) -> Result<(Object, Object), SliceError> {
        self.slice_reported(plane, &mut BooleanTidy::default())
    }

    /// Whether [`Object::slice`] would answer
    /// [`SliceError::PlaneMissesSolid`] for `plane`. `false` for an object
    /// that is not a solid, which `slice` refuses as
    /// [`SliceError::NotSolid`]. Read-only, and linear in the vertex count,
    /// except for a plane within [`tol::MAKING`] of the solid's far side:
    /// there the booleans can find a sliver empty, so the cut is tried and
    /// thrown away.
    pub fn slice_misses(&self, plane: &Plane) -> bool {
        if self.watertight != WatertightState::Watertight {
            return false;
        }
        let (n_lo, n_hi) = self.extent_across(plane);
        if n_hi <= tol::POINT_MERGE || n_lo >= -tol::POINT_MERGE {
            return true;
        }
        (n_hi <= tol::MAKING || n_lo >= -tol::MAKING)
            && matches!(self.slice(plane), Err(SliceError::PlaneMissesSolid))
    }

    /// The lowest and highest signed distance of the vertices from `plane`.
    fn extent_across(&self, plane: &Plane) -> (f64, f64) {
        let n = plane.normal();
        let pp = plane.point().to_vec();
        self.vertices
            .values()
            .map(|v| (v.position.to_vec() - pp).dot(n))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                (lo.min(d), hi.max(d))
            })
    }

    /// [`Object::slice`], adding what its two booleans' tidy merged to
    /// `tidy` (sites in this object's frame); `tidy` is untouched on `Err`.
    pub fn slice_reported(
        &self,
        plane: &Plane,
        tidy: &mut BooleanTidy,
    ) -> Result<(Object, Object), SliceError> {
        if self.watertight != WatertightState::Watertight {
            return Err(SliceError::NotSolid);
        }

        // In-plane orthonormal basis (u, v) with u × v = n, plus a point on the
        // plane (closest point to the origin: n * offset).
        let n = plane.normal();
        let pp = plane.point();
        let pp_v = pp.to_vec();
        // A reference vector not parallel to n, so the cross product is stable.
        let aux = if n.x.abs() < 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let u = aux
            .cross(n)
            .normalized()
            .map_err(|_| SliceError::Degenerate)?;
        let v = n.cross(u); // unit by construction (n ⟂ u, both unit)

        // Object extent in the (u, v, n) frame, relative to pp.
        let (mut u_lo, mut u_hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut v_lo, mut v_hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut n_lo, mut n_hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for vert in self.vertices.values() {
            let d = vert.position.to_vec() - pp_v;
            let (du, dv, dn) = (d.dot(u), d.dot(v), d.dot(n));
            u_lo = u_lo.min(du);
            u_hi = u_hi.max(du);
            v_lo = v_lo.min(dv);
            v_hi = v_hi.max(dv);
            n_lo = n_lo.min(dn);
            n_hi = n_hi.max(dn);
        }

        // The plane must pass through the interior with real material on both
        // sides; a graze (extent within tolerance on either side) is no cut.
        let cut = tol::POINT_MERGE;
        if n_hi <= cut || n_lo >= -cut {
            return Err(SliceError::PlaneMissesSolid);
        }

        // Half-space boxes: a rectangle on the cut plane, oversized in u/v so the
        // whole cross-section fits, extruded past the solid on each side. The
        // margin pushes every non-cut box face clear of the solid (general
        // position); it scales with the extent so it is never swamped by f64.
        let span = (u_hi - u_lo).max(v_hi - v_lo).max(n_hi - n_lo);
        let m = (span * 0.5).max(1.0);
        let (ru_lo, ru_hi) = (u_lo - m, u_hi + m);
        let (rv_lo, rv_hi) = (v_lo - m, v_hi + m);
        let corner = |du: f64, dv: f64| {
            let w = pp_v + u * du + v * dv;
            Point3::new(w.x, w.y, w.z)
        };
        // CCW about +n (u × v = n): (lo,lo) → (hi,lo) → (hi,hi) → (lo,hi).
        let rect = vec![
            corner(ru_lo, rv_lo),
            corner(ru_hi, rv_lo),
            corner(ru_hi, rv_hi),
            corner(ru_lo, rv_hi),
        ];
        let face_plane = Plane::from_point_normal(pp, n).map_err(|_| SliceError::Degenerate)?;
        let profile = Profile::new(face_plane, rect, vec![]).map_err(|_| SliceError::Degenerate)?;

        // +n box extends from the plane to past the solid's far +n extent; the
        // −n box extends the other way (negative distance sweeps along −n).
        let plus_box =
            Object::from_extrusion(&profile, n_hi + m).map_err(|_| SliceError::Degenerate)?;
        let minus_box =
            Object::from_extrusion(&profile, n_lo - m).map_err(|_| SliceError::Degenerate)?;

        let map_bool = |e: BooleanError| match e {
            BooleanError::EmptyResult => SliceError::PlaneMissesSolid,
            BooleanError::OperandNotSolid { .. } => SliceError::NotSolid,
            _ => SliceError::Degenerate,
        };
        let mut both = BooleanTidy::default();
        let id = &Transform::IDENTITY;
        let positive =
            Object::boolean_reported(BooleanOp::Intersect, self, &plus_box, id, &mut both)
                .map_err(map_bool)?;
        let negative =
            Object::boolean_reported(BooleanOp::Intersect, self, &minus_box, id, &mut both)
                .map_err(map_bool)?;

        positive.check_invariants();
        negative.check_invariants();
        // Always-on backstop: refuse a cut that corrupted either
        // piece rather than hand back invalid solids.
        positive.validate().map_err(|_| SliceError::Degenerate)?;
        negative.validate().map_err(|_| SliceError::Degenerate)?;
        tidy.absorb(&both, id);
        Ok((positive, negative))
    }

    /// Whether a push/pull of `face` by `distance` drives it into or past
    /// other material of the same solid — the through case that must become
    /// a boolean ([`Object::push_through`]) rather than a translate.
    ///
    /// Inward: the nearest opposing wall (a face that front-faces `face` and
    /// whose projected footprint overlaps `face`'s — the wall the swept face
    /// would punch through, detected by the wall *face* rather than its
    /// vertices so a small imprint over a large opposite wall is caught) or
    /// the nearest co-facing wall the sweep's side walls would slice into
    /// ([`Object::blocking_wall_depth`]); the push is through once
    /// `|distance|` reaches it. Outward: the nearest wall AHEAD of the face
    /// that the pulled prism would grow into or past — a co-facing one
    /// ([`Object::engulfing_wall_depth`]: the stem of a P-shaped slab pulled
    /// out past the bowl's end, or a notched bowl pulled back out past the
    /// stem) or a facing one across a gap ([`Object::facing_wall_depth`]:
    /// one arm of a U pulled across the slot into the other); the pull is
    /// through once `distance` reaches it. Either way, a face whose boundary
    /// vertex is pinned by a face it shares no edge with
    /// ([`Object::moved_ring_is_pinned`]) is through at ANY distance, since
    /// no translation of its ring can leave that other face planar.
    /// So is a push the flat path would take as a pure in-place translation
    /// that folds a neighbor face's outline over a fixed part of its own
    /// boundary ([`Object::translation_folds_a_neighbor`]: a step's low top
    /// pushed down past a slot that reaches the step) — the flat path can
    /// only refuse it, while the boolean cuts or grows the solid as it
    /// should.
    /// So is a push that a neighbor nearly runs along, off square by less
    /// than a person could measure over its depth: the flat path would wall
    /// off the film between the two, while the boolean takes it away
    /// ([`Object::push_through`]).
    /// So is a push beside a neighbor that slants away under the face (a
    /// wedge's long face): the flat path would stand its new wall outside
    /// the solid there and can only refuse, while the boolean takes what
    /// material the sweep meets. So is one beside a bent neighbor (an
    /// imported face a little off flat) that the flat path refuses.
    /// Returns `false` for non-solids, stale faces, and attributed cylinder
    /// walls (which never overshoot: push/pull on them is a radial offset of
    /// the whole logical wall, the true-curves design §4.6, and deep pushes
    /// refuse there with a typed error).
    pub fn push_pull_overshoots(&self, face: FaceId, distance: f64) -> bool {
        self.push_pull_overshoots_prepared(
            face,
            distance,
            &self.overshoot_prep(face, distance >= 0.0),
        )
    }

    /// The parts of [`Object::push_pull_overshoots`] that do not depend on
    /// the distance, for `face` and one direction (`pull`: a distance of at
    /// least zero): whether it is a cylinder wall, whether its ring is
    /// pinned, what the in-place translation test needs, and the nearer of
    /// the two walls on that side. Each is a scan of the object; with this
    /// in hand a further distance of the same sign costs only the
    /// translation test. Taken in the original order, so a cylinder wall
    /// or a pinned ring skips the rest.
    pub(crate) fn overshoot_prep(&self, face: FaceId, pull: bool) -> OvershootPrep {
        if self
            .faces
            .get(face)
            .is_some_and(|f| matches!(f.surface, Some(crate::topo::SurfaceRef::Cylinder { .. })))
        {
            return OvershootPrep {
                cylinder: true,
                pinned: false,
                flat: None,
                depth: None,
                films: Vec::new(),
            };
        }
        if self.moved_ring_is_pinned(face) {
            return OvershootPrep {
                cylinder: false,
                pinned: true,
                flat: None,
                depth: None,
                films: Vec::new(),
            };
        }
        let (opposing, blocking) = if pull {
            (
                self.facing_wall_depth(face),
                self.engulfing_wall_depth(face),
            )
        } else {
            (
                self.opposing_wall_depth(face),
                self.blocking_wall_depth(face),
            )
        };
        let depth = match (opposing, blocking) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        };
        OvershootPrep {
            cylinder: false,
            pinned: false,
            flat: self.flat_translation_prep(face),
            depth,
            films: if pull {
                Vec::new()
            } else {
                let mut walls = self.film_walls(face, Diagonals::default());
                walls.retain(|w| w.slanted);
                walls
            },
        }
    }

    /// The walls beside `face` that a push into the solid runs along, each
    /// measured against the side the push sweeps from the shared edge. One
    /// that stays close to that side without lying in it
    /// ([`FilmWall::film`]) would leave a film nobody can see or make: the
    /// arm of an L with one corner a few microns high, whose end face's top
    /// edge slopes one way and the arm's top another. Empty for a face that
    /// is not of a solid. A bent wall is read along `diagonals`, which must
    /// be the ones the boolean will cut it along.
    fn film_walls(&self, face: FaceId, diagonals: Diagonals) -> Vec<FilmWall> {
        let mut walls = Vec::new();
        if self.watertight != WatertightState::Watertight {
            return walls;
        }
        let Some(f) = self.faces.get(face) else {
            return walls;
        };
        let normal = f.plane.normal();
        for loop_id in std::iter::once(f.outer_loop).chain(f.inner_loops.iter().copied()) {
            for h in self.loop_half_edges(loop_id) {
                let he = &self.half_edges[h];
                let Some(twin) = he.twin else {
                    continue;
                };
                let wall = &self.faces[self.loops[self.half_edges[twin].loop_id].face];
                let wall_normal = wall.plane.normal();
                let from = self.vertices[he.origin].position;
                let to = self.vertices[self.half_edges[he.next].origin].position;
                let length = (to - from).length();
                let Ok(dir) = (to - from).normalized() else {
                    continue;
                };
                // The loop runs with the material on its left, so this
                // points out of it, in the face.
                let out = dir.cross(normal);
                if wall_normal.dot(out) <= tol::NORMAL_DIRECTION {
                    continue;
                }
                let rings: Vec<Point3> = self.loop_positions(wall.outer_loop).collect();
                let holes: Vec<Vec<Point3>> = wall
                    .inner_loops
                    .iter()
                    .map(|&il| self.loop_positions(il).collect())
                    .collect();
                let flat = crate::boolean::flat_pieces(&rings, &holes, &wall.plane, diagonals);
                let frame = FilmFrame {
                    from,
                    length,
                    dir,
                    normal,
                    out,
                };
                let whole: Vec<Vec<FilmPoint>> = flat
                    .iter()
                    .map(|piece| piece.iter().map(|&p| frame.see(p)).collect())
                    .collect();
                let pieces: Vec<Vec<FilmPoint>> = whole
                    .iter()
                    .map(|seen| {
                        let seen = clip_film(seen, |p| p.depth);
                        let seen = clip_film(&seen, |p| p.along);
                        clip_film(&seen, |p| length - p.along)
                    })
                    .collect();
                walls.push(FilmWall {
                    edge: h,
                    frame,
                    corners: rings.len(),
                    slanted: wall_normal.dot(normal).abs() > tol::NORMAL_DIRECTION,
                    triangles: if pieces.len() > 1 { whole } else { Vec::new() },
                    pieces,
                });
            }
        }
        walls
    }

    /// Whether `result`, what a push of `face` by `depth` made of this
    /// solid, holds a loose piece that is only what a bent wall left over the
    /// cut. Such a piece
    ///
    /// - lies whole between the side the push swept and the wall, no farther
    ///   out than the wall is from flat ([`FilmWall::bend`]), and
    /// - touches the rest at a point that is no corner of this solid: the
    ///   push itself pinched the two apart there.
    ///
    /// Anything else is a piece the push split the solid into, and stays: a
    /// real one reaches farther than a bend, and one that meets the rest at
    /// a corner the solid had (a step's) was set off from it before. No
    /// thickness is judged: under [`tol::MAKING`] there is no such piece,
    /// because the tool clears the wall ([`Object::film_clearing_profile`]).
    ///
    /// A tool moved clear of a bent wall ([`BentWalls::Cleared`]) leaves the
    /// same piece without the touch, so there the first of the two decides.
    fn cuts_a_bend_loose(
        &self,
        result: &Object,
        face: FaceId,
        depth: f64,
        diagonals: Diagonals,
        bent: BentWalls,
    ) -> bool {
        let shells = result.face_components();
        if shells.len() < 2 {
            return false;
        }
        let mut walls: Vec<(f64, FilmWall)> = self
            .film_walls(face, diagonals)
            .into_iter()
            .map(|w| (w.bend(depth), w))
            .collect();
        walls.retain(|&(bend, _)| bend > 0.0);
        if walls.is_empty() {
            return false;
        }
        let corners = |faces: &[FaceId]| -> Vec<Point3> {
            let mut corners = Vec::new();
            for &f in faces {
                let f = &result.faces[f];
                for lid in std::iter::once(f.outer_loop).chain(f.inner_loops.iter().copied()) {
                    corners.extend(result.loop_positions(lid));
                }
            }
            corners
        };
        let shells: Vec<Vec<Point3>> = shells.iter().map(|s| corners(s)).collect();
        let at = |p: Point3, q: Point3| (p - q).length() <= tol::POINT_MERGE;
        let own = |p: Point3| self.vertices.values().any(|v| at(v.position, p));
        shells.iter().enumerate().any(|(i, shell)| {
            let over_the_cut = shell.iter().all(|&p| {
                walls
                    .iter()
                    .any(|(bend, w)| w.bend_covers(w.frame.see(p), *bend, w.frame.length, depth))
            });
            over_the_cut
                && (bent == BentWalls::Cleared
                    || shell.iter().any(|&p| {
                        let mut rest = shells.iter().enumerate().filter(|&(j, _)| j != i);
                        rest.any(|(_, s)| s.iter().any(|&q| at(p, q))) && !own(p)
                    }))
        })
    }

    /// Whether one wall beside `face` is bent, and flat but for one corner. A
    /// push that leaves a wedge of such a wall loose is refused; where the
    /// wall is bent at more corners, or more walls are, it commits.
    fn bent_at_one_corner(&self, face: FaceId) -> bool {
        let Some(f) = self.faces.get(face) else {
            return false;
        };
        let beside: std::collections::BTreeSet<FaceId> = std::iter::once(f.outer_loop)
            .chain(f.inner_loops.iter().copied())
            .flat_map(|lid| self.loop_half_edges(lid))
            .filter_map(|h| self.half_edges[h].twin)
            .map(|twin| self.loops[self.half_edges[twin].loop_id].face)
            .collect();
        let mut bent = beside.iter().map(|&w| &self.faces[w]).filter(|w| {
            std::iter::once(w.outer_loop)
                .chain(w.inner_loops.iter().copied())
                .flat_map(|lid| self.loop_positions(lid))
                .any(|p| w.plane.signed_distance(p).abs() > tol::PLANE_DIST)
        });
        let (Some(wall), None) = (bent.next(), bent.next()) else {
            return false;
        };
        let outline: Vec<Point3> = self.loop_positions(wall.outer_loop).collect();
        let holes: Vec<Point3> = wall
            .inner_loops
            .iter()
            .flat_map(|&lid| self.loop_positions(lid))
            .collect();
        let flat = |ring: &[Point3], holes: &[Point3]| {
            Plane::from_polygon_unfloored(ring).is_some_and(|plane| {
                let mut corners = ring.iter().chain(holes);
                corners.all(|&p| plane.signed_distance(p).abs() <= tol::PLANE_DIST)
            })
        };
        let without = |corners: &[Point3], i: usize| [&corners[..i], &corners[i + 1..]].concat();
        (0..outline.len()).any(|i| flat(&without(&outline, i), &holes))
            || (0..holes.len()).any(|i| flat(&outline, &without(&holes, i)))
    }

    /// `profile` (of `face`) with each side a push of `depth` would leave a
    /// film along ([`Object::film_walls`]) moved out just past the wall
    /// there, so the swept tool takes the wall whole. Outside the wall is
    /// air, and nothing moves by more than a person could measure. A bent
    /// wall that leaves more than a film moves its side as `bent` says.
    /// `None` when no side moves.
    fn film_clearing_profile(
        &self,
        face: FaceId,
        depth: f64,
        diagonals: Diagonals,
        bent: BentWalls,
    ) -> Option<Profile> {
        let mut offsets: std::collections::BTreeMap<HalfEdgeId, f64> =
            std::collections::BTreeMap::new();
        for w in self.film_walls(face, diagonals) {
            if let Some(rise) = w.film(depth) {
                offsets.insert(w.edge, rise + tol::PUSH_FILM_CLEARANCE);
            } else if bent == BentWalls::Cleared && w.pieces.len() > 1 {
                offsets.insert(w.edge, tol::PUSH_FILM_CLEARANCE);
            }
        }
        if offsets.is_empty() {
            return None;
        }
        let exact = self.profile_from_face(face)?;
        let f = &self.faces[face];
        let normal = f.plane.normal();
        type Ring = (Vec<Point3>, Vec<Option<crate::sketch::CurveGeom>>);
        let widen = |lid: LoopId,
                     circle: &dyn Fn(usize) -> Option<crate::sketch::CurveGeom>|
         -> Option<Ring> {
            let hes: Vec<HalfEdgeId> = self.loop_half_edges(lid).collect();
            let pts: Vec<Point3> = self.loop_positions(lid).collect();
            let n = pts.len();
            // Each side's outward direction and how far it moves.
            let sides: Vec<(Vec3, f64)> = (0..n)
                .map(|i| {
                    let dir = (pts[(i + 1) % n] - pts[i]).normalized().ok()?;
                    let by = offsets.get(&hes[i]).copied().unwrap_or(0.0);
                    Some((dir.cross(normal), by))
                })
                .collect::<Option<_>>()?;
            let moved = |i: usize| sides[(i + n - 1) % n].1 > 0.0 || sides[i].1 > 0.0;
            let (mut ring, mut claims) = (Vec::new(), Vec::new());
            for i in 0..n {
                let ((m0, a), (m1, b)) = (sides[(i + n - 1) % n], sides[i]);
                // A side that moved or slid is no longer a chord of its
                // circle.
                let claim = circle(i).filter(|_| !moved(i) && !moved((i + 1) % n));
                if !moved(i) {
                    ring.push(pts[i]);
                    claims.push(claim);
                    continue;
                }
                // Where the two moved sides cross.
                let c = m0.dot(m1);
                let cross = m0 * (a - b * c) + m1 * (b - a * c);
                let sin2 = 1.0 - c * c;
                if sin2 > tol::NORMAL_DIRECTION
                    && cross.length() <= tol::PUSH_FILM_MITER * a.max(b) * sin2
                {
                    ring.push(pts[i] + cross * (1.0 / sin2));
                } else {
                    ring.push(pts[i] + m0 * a);
                    if (a - b).abs() > tol::POINT_MERGE {
                        claims.push(None);
                        ring.push(pts[i] + m1 * b);
                    }
                }
                claims.push(claim);
            }
            Some((ring, claims))
        };
        let (outer, outer_claims) = widen(f.outer_loop, &|i| exact.outer_curve(i))?;
        let mut holes = Vec::new();
        let mut hole_claims = Vec::new();
        for (k, &il) in f.inner_loops.iter().enumerate() {
            let (ring, claims) = widen(il, &|i| exact.hole_curve(k, i))?;
            holes.push(ring);
            hole_claims.push(claims);
        }
        let mut profile = Profile::new(f.plane, outer, holes).ok()?;
        profile.set_curve_attribution(outer_claims, hole_claims);
        Some(profile)
    }

    /// [`Object::push_pull_overshoots`] of `face` by `distance` from its
    /// [`Object::overshoot_prep`] for the sign of `distance`.
    pub(crate) fn push_pull_overshoots_prepared(
        &self,
        face: FaceId,
        distance: f64,
        prep: &OvershootPrep,
    ) -> bool {
        !prep.cylinder
            && (self.reaches_past_prepared(face, distance, prep)
                || self.cut_for_a_wall_prepared(face, distance, prep))
    }

    /// Whether sweeping `face` by `distance` meets other material of the
    /// solid, or moves a corner a face beside it holds in place: the part of
    /// [`Object::push_pull_overshoots`] that is no matter of how square a
    /// wall beside the face is.
    fn reaches_past_prepared(&self, face: FaceId, distance: f64, prep: &OvershootPrep) -> bool {
        let reach = if distance >= 0.0 { distance } else { -distance };
        prep.pinned
            || self.flat_translation_folds_prepared(face, distance, prep.flat.as_ref())
            || prep
                .depth
                .is_some_and(|depth| reach >= depth - tol::POINT_MERGE)
    }

    /// Whether a push of `face` by `distance` has to be cut as a boolean
    /// because of a wall beside it: the other part of
    /// [`Object::push_pull_overshoots`].
    fn cut_for_a_wall_prepared(&self, face: FaceId, distance: f64, prep: &OvershootPrep) -> bool {
        // Beside a bent wall the flat path is asked, on a copy: it keeps
        // every push it can make.
        distance <= -tol::POINT_MERGE
            && (prep.films.iter().any(|w| w.needs_boolean(-distance))
                || (prep.films.iter().any(|w| w.bends_outside(-distance))
                    && self.flat_sweep_refuses(face, distance)))
    }

    /// Whether [`Object::push_pull_overshoots`] holds for `face` and
    /// `distance` only because a wall beside the face is off square or bent.
    /// The push then reaches no other material: to the person making it, it
    /// is a push in place, whatever it is computed as.
    pub(crate) fn overshoots_only_beside_a_wall(&self, face: FaceId, distance: f64) -> bool {
        let prep = self.overshoot_prep(face, distance >= 0.0);
        !prep.cylinder
            && !self.reaches_past_prepared(face, distance, &prep)
            && self.cut_for_a_wall_prepared(face, distance, &prep)
    }

    /// Whether the flat path, run on a copy, answers `NonManifoldResult` to
    /// `face` swept by `distance`.
    fn flat_sweep_refuses(&self, face: FaceId, distance: f64) -> bool {
        let mut copy = self.clone();
        let swept = if copy.is_flat_sub_face(face) {
            copy.extrude_sub_face(face, distance).map(|_| ())
        } else {
            copy.push_pull(face, distance).map(|_| ())
        };
        matches!(swept, Err(PushPullError::NonManifoldResult))
    }

    /// How each boundary half-edge of `face` (over `boundary_loops`, its
    /// outer loop and holes) relates to the neighbor across it, judged by
    /// the angle between their normals. `None` if an edge has no twin (an
    /// open boundary: not a solid).
    fn boundary_edge_kinds(
        &self,
        face: FaceId,
        boundary_loops: &[LoopId],
    ) -> Option<std::collections::BTreeMap<HalfEdgeId, BoundaryEdgeKind>> {
        let face_normal = self.faces[face].plane.normal();
        let mut kinds = std::collections::BTreeMap::new();
        for &loop_id in boundary_loops {
            for h in self.loop_half_edges(loop_id) {
                let twin_h = self.half_edges[h].twin?;
                let neighbor_face = self.loops[self.half_edges[twin_h].loop_id].face;
                let dot = face_normal
                    .dot(self.faces[neighbor_face].plane.normal())
                    .abs();
                let kind = if dot <= tol::NORMAL_DIRECTION {
                    BoundaryEdgeKind::Transverse
                } else if dot >= 1.0 - tol::NORMAL_DIRECTION {
                    BoundaryEdgeKind::Coplanar
                } else {
                    BoundaryEdgeKind::Slanted
                };
                kinds.insert(h, kind);
            }
        }
        Some(kinds)
    }

    /// What [`Object::push_pull_overshoots`] needs, independent of the
    /// distance, to tell whether [`Object::push_pull`] of the face would
    /// take the pure-translate path (every boundary edge transverse, no
    /// step to collapse) and that translation would fold a neighbor
    /// ([`Object::translation_folds_a_neighbor`]) — the push its
    /// obstruction guard refuses. `None` when no distance takes that path
    /// (not a solid, a stale or curved face, a boundary edge that is not
    /// transverse), else the face's boundary, its edge kinds, its ring and
    /// the faces a translation of the ring reshapes in their planes.
    fn flat_translation_prep(&self, face: FaceId) -> Option<FlatTranslationPrep> {
        if self.watertight != WatertightState::Watertight {
            return None;
        }
        let f = self.faces.get(face)?;
        if f.surface.is_some() {
            return None;
        }
        let boundary_loops: Vec<LoopId> = std::iter::once(f.outer_loop)
            .chain(f.inner_loops.iter().copied())
            .collect();
        let edge_kinds = self.boundary_edge_kinds(face, &boundary_loops)?;
        if edge_kinds
            .values()
            .any(|k| !matches!(k, BoundaryEdgeKind::Transverse))
        {
            return None;
        }
        let mut moved: std::collections::BTreeSet<VertexId> = std::collections::BTreeSet::new();
        for &loop_id in &boundary_loops {
            for h in self.loop_half_edges(loop_id) {
                moved.insert(self.half_edges[h].origin);
            }
        }
        let reshaped = self.faces_reshaped_in_plane(face, &moved);
        Some(FlatTranslationPrep {
            boundary_loops,
            edge_kinds,
            moved,
            reshaped,
        })
    }

    /// Whether the push by `distance` folds a neighbor, from the face's
    /// [`Object::flat_translation_prep`]: the distance-dependent part.
    /// `false` for anything the flat path would not translate in place.
    fn flat_translation_folds_prepared(
        &self,
        face: FaceId,
        distance: f64,
        prep: Option<&FlatTranslationPrep>,
    ) -> bool {
        if !distance.is_finite() || distance.abs() < tol::POINT_MERGE {
            return false;
        }
        let Some(prep) = prep else {
            return false;
        };
        let sweep = self.faces[face].plane.normal() * distance;
        if !find_collapse_plans(self, face, &prep.boundary_loops, &prep.edge_kinds, sweep)
            .is_empty()
        {
            return false;
        }
        self.translation_folds_a_neighbor(&prep.moved, sweep, &prep.reshaped)
    }

    /// The faces an in-place translation of `face`'s ring (`moved`, along
    /// its normal) reshapes within their own planes: every other face
    /// holding a moved vertex whose plane holds the sweep direction. On the
    /// flat path these are `face`'s edge neighbors and also any face that
    /// meets `face` at a vertex only — a wall's sub-face below an imprinted
    /// diagonal from a top corner, whose outline the sinking corner swings
    /// the diagonal across. Its outline folds the same way an edge
    /// neighbor's does ([`Object::translation_folds_a_neighbor`]). (A face
    /// holding a moved vertex whose plane the sweep LEAVES is pinned
    /// instead, [`Object::moving_vertices_pin_a_face`].) In [`FaceId`]
    /// order.
    fn faces_reshaped_in_plane(
        &self,
        face: FaceId,
        moved: &std::collections::BTreeSet<VertexId>,
    ) -> Vec<FaceId> {
        let Some(f) = self.faces.get(face) else {
            return Vec::new();
        };
        let normal = f.plane.normal();
        let mut out: std::collections::BTreeSet<FaceId> = std::collections::BTreeSet::new();
        for he in self.half_edges.values() {
            if !moved.contains(&he.origin) {
                continue;
            }
            let other = self.loops[he.loop_id].face;
            if other != face
                && self.faces[other].plane.normal().dot(normal).abs() <= tol::NORMAL_DIRECTION
            {
                out.insert(other);
            }
        }
        out.into_iter().collect()
    }

    /// Whether translating the vertices `moved` by `sweep` folds one of
    /// `neighbors` (the faces the translation reshapes in their own planes,
    /// [`Object::faces_reshaped_in_plane`]: those sharing an edge with the
    /// moved face, and those meeting it at a vertex only). Each neighbor's
    /// outline changes only where it holds a moved vertex: an edge between
    /// two moved vertices sweeps the parallelogram between its old and new
    /// positions, and an edge from a fixed vertex to a moved one sweeps the
    /// triangle the moving end draws.
    /// The new outline crosses itself exactly when one of those regions
    /// holds a fixed part of the neighbor's boundary — a fixed vertex
    /// (within [`tol::POINT_MERGE`], the region's own fixed corner aside),
    /// a fixed edge reaching more than that tolerance into it, or the fixed
    /// end of a moving edge lying on the path its other end travels. A
    /// fixed vertex ahead of the face but beside every such region (a rim
    /// vertex of a cylinder's top beside a block's wall, #93; a slot's
    /// corner beside a step's low top, KB-35) folds nothing.
    fn translation_folds_a_neighbor(
        &self,
        moved: &std::collections::BTreeSet<VertexId>,
        sweep: Vec3,
        neighbors: &[FaceId],
    ) -> bool {
        let eps = tol::POINT_MERGE;
        for &nf in neighbors {
            let (u, v) = crate::geom2d::plane_axes(self.faces[nf].plane.normal());
            let flat = |p: Point3| [p.to_vec().dot(u), p.to_vec().dot(v)];
            let s = [sweep.dot(u), sweep.dot(v)];
            let ahead = |p: [f64; 2]| [p[0] + s[0], p[1] + s[1]];
            // Regions: the swept polygon, and its fixed corner (a triangle's)
            // with the moving end whose path it must not lie on.
            let mut regions: Vec<SweptRegion> = Vec::new();
            let mut fixed_points: Vec<(VertexId, [f64; 2])> = Vec::new();
            let mut fixed_edges: Vec<([f64; 2], [f64; 2])> = Vec::new();
            let face = &self.faces[nf];
            for loop_id in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied())
            {
                for h in self.loop_half_edges(loop_id) {
                    let o = self.half_edges[h].origin;
                    let d = self.half_edges[self.half_edges[h].next].origin;
                    let (po, pd) = (
                        flat(self.vertices[o].position),
                        flat(self.vertices[d].position),
                    );
                    match (moved.contains(&o), moved.contains(&d)) {
                        (true, true) => regions.push((vec![po, pd, ahead(pd), ahead(po)], None)),
                        (true, false) => {
                            regions.push((vec![pd, po, ahead(po)], Some((d, po))));
                        }
                        (false, true) => {
                            regions.push((vec![po, pd, ahead(pd)], Some((o, pd))));
                        }
                        (false, false) => fixed_edges.push((po, pd)),
                    }
                    if !moved.contains(&o) {
                        fixed_points.push((o, po));
                    }
                }
            }
            for (poly, corner) in &regions {
                if let Some((_, from)) = corner {
                    // The moving end runs into or past the edge's fixed end.
                    if dist_to_segment_2d(poly[0], *from, ahead(*from)) <= eps {
                        return true;
                    }
                }
                let own = corner.map(|(c, _)| c);
                if fixed_points
                    .iter()
                    .any(|&(id, q)| Some(id) != own && in_convex_2d(q, poly, eps))
                {
                    return true;
                }
                if fixed_edges
                    .iter()
                    .any(|&(a, b)| segment_enters_convex_2d(a, b, poly, eps))
                {
                    return true;
                }
            }
        }
        false
    }

    /// Whether translating `face`'s boundary ring in place would drag a
    /// vertex that some OTHER face is built on — a face sharing only that
    /// vertex with `face` (no edge), whose plane the sweep leaves. A P-shaped
    /// slab whose bowl is thinner than its stem has one at the bowl's inner
    /// corner: the stem's exposed north face, the bowl's top, the stem's
    /// east wall, and the bowl's south wall all meet there, and the south
    /// wall shares no edge with the north face yet would be bent off its
    /// plane by any translation of it. The flat path can only refuse such a
    /// sweep (its validator sees the bent face); realized as a boolean of
    /// the swept prism instead, the bowl's corner stays where it is and the
    /// moved block simply grows past or recedes from it. Faces whose plane
    /// CONTAINS the sweep direction (the side walls around `face`) reshape
    /// in-plane under a translation and do not count.
    fn moved_ring_is_pinned(&self, face: FaceId) -> bool {
        let Some(f) = self.faces.get(face) else {
            return false;
        };
        let ring: std::collections::BTreeSet<VertexId> = std::iter::once(f.outer_loop)
            .chain(f.inner_loops.iter().copied())
            .flat_map(|l| self.loop_half_edges(l).map(|h| self.half_edges[h].origin))
            .collect();
        self.moving_vertices_pin_a_face(face, &ring)
    }

    /// Whether translating the vertices `moving` of `face` along its normal
    /// would bend a face that shares one of them with `face` but no edge
    /// (so is no neighbor the push refits), and whose plane the sweep
    /// leaves. A hole touching its face's outer loop at one point, pushed
    /// into a pocket, makes one: the pocket wall's facets at the touch
    /// vertex share only that vertex with the side face the wall is tangent
    /// to.
    fn moving_vertices_pin_a_face(
        &self,
        face: FaceId,
        moving: &std::collections::BTreeSet<VertexId>,
    ) -> bool {
        !self.faces_pinned_by_moving(face, moving).is_empty()
    }

    /// The faces [`Object::moving_vertices_pin_a_face`] finds: those that
    /// share a moving vertex with `face` but no edge, and whose plane the
    /// sweep leaves.
    fn faces_pinned_by_moving(
        &self,
        face: FaceId,
        moving: &std::collections::BTreeSet<VertexId>,
    ) -> Vec<FaceId> {
        if self.watertight != WatertightState::Watertight {
            return Vec::new();
        }
        let Some(f) = self.faces.get(face) else {
            return Vec::new();
        };
        let normal = f.plane.normal();
        let mut neighbors: std::collections::BTreeSet<FaceId> = std::collections::BTreeSet::new();
        for loop_id in std::iter::once(f.outer_loop).chain(f.inner_loops.iter().copied()) {
            for h in self.loop_half_edges(loop_id) {
                if let Some(twin) = self.half_edges[h].twin {
                    neighbors.insert(self.loops[self.half_edges[twin].loop_id].face);
                }
            }
        }
        let mut pinned = std::collections::BTreeSet::new();
        for he in self.half_edges.values() {
            if !moving.contains(&he.origin) {
                continue;
            }
            let other = self.loops[he.loop_id].face;
            if other != face
                && !neighbors.contains(&other)
                && self.faces[other].plane.normal().dot(normal).abs() > tol::NORMAL_DIRECTION
            {
                pinned.insert(other);
            }
        }
        pinned.into_iter().collect()
    }

    /// The inward distance from `face`'s plane to the nearest CO-FACING wall
    /// the sweep would run into — a face whose outward normal points the
    /// same way as `face`'s, whose plane lies inside the swept column's
    /// depth, and whose footprint (projected along the push) touches or
    /// overlaps `face`'s. Past that plane the translated walls would cut
    /// through the material that wall bounds (a P-shaped slab: pushing the
    /// bowl's east face past the stem's east face), which the flat
    /// translate-and-build path can only refuse as non-manifold; realized as
    /// a subtract instead, the same push carves the material exactly as a
    /// user expects. `None` when no such wall exists — the common case, where
    /// the flat path stays in charge. See [`Object::push_pull_overshoots`].
    fn blocking_wall_depth(&self, face: FaceId) -> Option<f64> {
        self.co_facing_wall_depth(face, -1.0)
    }

    /// The outward distance from `face`'s plane to the nearest CO-FACING wall
    /// AHEAD of it — the mirror image of [`Object::blocking_wall_depth`]: a
    /// face whose outward normal points the same way as `face`'s, whose
    /// plane lies outward of `face`'s, and whose footprint (projected along
    /// the pull) touches or overlaps `face`'s. Pulling `face` that far
    /// translates its side walls through the material that wall bounds (a
    /// P-shaped slab: pulling the stem's east face past the bowl's east
    /// face, or pulling a notched bowl back out past the stem), which the
    /// flat translate path can only refuse as non-manifold; realized as a
    /// union of the pulled prism instead, the pull grows the material exactly
    /// as a user expects. `None` when no such wall exists.
    fn engulfing_wall_depth(&self, face: FaceId) -> Option<f64> {
        self.co_facing_wall_depth(face, 1.0)
    }

    /// Shared body of [`Object::blocking_wall_depth`] (`along = -1`, walls
    /// inward of the face) and [`Object::engulfing_wall_depth`] (`along =
    /// +1`, walls outward of it): the distance along `along × normal` to the
    /// nearest co-facing wall whose footprint touches or overlaps `face`'s.
    fn co_facing_wall_depth(&self, face: FaceId, along: f64) -> Option<f64> {
        if self.watertight != WatertightState::Watertight {
            return None;
        }
        let f = self.faces.get(face)?;
        let mplane = f.plane;
        let mnormal = mplane.normal();
        let mouter: Vec<Point3> = self.loop_positions(f.outer_loop).collect();
        let mut nearest = f64::INFINITY;
        for (fid, other) in &self.faces {
            if fid == face {
                continue;
            }
            // Co-facing only: opposing walls are the through case
            // (`opposing_wall_depth`); perpendicular faces are the pushed
            // face's own walls and their neighbors.
            if mnormal.dot(other.plane.normal()) <= tol::NORMAL_DIRECTION.mul_add(-1.0, 1.0) {
                continue;
            }
            // Strictly on the swept side of the moved plane.
            let oouter: Vec<Point3> = self.loop_positions(other.outer_loop).collect();
            let Some(&sample) = oouter.first() else {
                continue;
            };
            let inward = along * mplane.signed_distance(sample);
            if inward <= tol::POINT_MERGE {
                continue;
            }
            // Footprints projected along the push: overlap OR mere contact —
            // a shared boundary line is exactly where the extended walls
            // would slice into the neighbor's material.
            let projected: Vec<Point3> = oouter
                .iter()
                .map(|&p| {
                    let d = mplane.signed_distance(p);
                    Point3::new(
                        p.x - mnormal.x * d,
                        p.y - mnormal.y * d,
                        p.z - mnormal.z * d,
                    )
                })
                .collect();
            let touches = mouter
                .iter()
                .any(|&p| point_inside_polygon(p, &projected, mnormal))
                || projected
                    .iter()
                    .any(|&p| point_inside_polygon(p, &mouter, mnormal))
                || boundaries_contact(&mouter, &projected);
            if touches {
                nearest = nearest.min(inward);
            }
        }
        nearest.is_finite().then_some(nearest)
    }

    /// The inward distance from `face`'s plane to the nearest opposing wall
    /// directly across from it — the depth at which an inward push punches
    /// through. `None` if `face` is stale, the object is not solid, or nothing
    /// faces it across the swept column. See [`Object::push_pull_overshoots`].
    fn opposing_wall_depth(&self, face: FaceId) -> Option<f64> {
        self.front_facing_wall_depth(face, -1.0)
    }

    /// The outward distance from `face`'s plane to the nearest wall that
    /// faces it across a gap — the mirror image of
    /// [`Object::opposing_wall_depth`]: a face whose outward normal points
    /// back toward `face`, whose plane lies outward of `face`'s, and whose
    /// projected footprint overlaps `face`'s (one arm of a U-shaped part
    /// seen from the other arm across the slot). Pulling `face` that far
    /// drives it into the material that wall bounds, which the flat path
    /// refuses; realized as a union instead, the pull bridges the gap.
    /// `None` when nothing faces `face` across its swept column.
    fn facing_wall_depth(&self, face: FaceId) -> Option<f64> {
        self.front_facing_wall_depth(face, 1.0)
    }

    /// Shared body of [`Object::opposing_wall_depth`] (`along = -1`, walls
    /// inward of the face) and [`Object::facing_wall_depth`] (`along = +1`,
    /// walls outward of it): the distance along `along × normal` to the
    /// nearest part of a front-facing wall whose footprint overlaps `face`'s.
    fn front_facing_wall_depth(&self, face: FaceId, along: f64) -> Option<f64> {
        if self.watertight != WatertightState::Watertight {
            return None;
        }
        let f = self.faces.get(face)?;
        let mplane = f.plane;
        let mnormal = mplane.normal();
        let mouter: Vec<Point3> = self.loop_positions(f.outer_loop).collect();

        let mut nearest = f64::INFINITY;
        for (fid, other) in &self.faces {
            if fid == face {
                continue;
            }
            // Only walls that front-face this one (normals roughly opposed) can
            // be punched through; skip co-facing and perpendicular faces.
            if mnormal.dot(other.plane.normal()) >= -tol::NORMAL_DIRECTION {
                continue;
            }
            let oouter: Vec<Point3> = self.loop_positions(other.outer_loop).collect();
            // Footprint overlap (projected along the sweep) — see
            // `footprints_overlap` for why a corner-of-either-inside-the-other
            // test alone was not enough.
            if !footprints_overlap(&mouter, &oouter, mnormal) {
                continue;
            }
            // Nearest part of this wall along the swept direction.
            for &p in &oouter {
                let ahead = along * mplane.signed_distance(p);
                if ahead > tol::POINT_MERGE {
                    nearest = nearest.min(ahead);
                }
            }
        }
        nearest.is_finite().then_some(nearest)
    }

    /// A face's boundary as a [`Profile`] — outer + hole rings in the
    /// winding `Profile::new` expects (the face outer loop is CCW and
    /// inner loops CW seen from the normal), carrying the analytic circle
    /// each boundary edge is a chord facet of (stamped at imprint /
    /// extrusion) so downstream sweeps re-stamp true-curve walls. The
    /// loop half-edges walk in the same order as `loop_positions`, so the
    /// attribution stays parallel to the profile boundaries. `None` when
    /// the face is stale or its boundary fails profile validation.
    pub(crate) fn profile_from_face(&self, face: FaceId) -> Option<Profile> {
        self.profile_from_face_impl(face, false)
    }

    /// [`Object::profile_from_face`], and an edge with no circle claim of
    /// its own takes the circle its neighbor face's surface claim cuts in
    /// this face's plane, when that claim is a surface of revolution about
    /// an axis square to the face (a cylinder, cone or torus) or a sphere,
    /// and both ends lie on that circle. An extruded circle's cap rim gets
    /// its circle back this way: extrusion stamps the wall, not the rim.
    pub(crate) fn profile_from_face_with_rims(&self, face: FaceId) -> Option<Profile> {
        self.profile_from_face_impl(face, true)
    }

    /// The circle `claim` cuts in `plane` through `p` and `q`, when `claim`
    /// is a surface of revolution about an axis square to `plane` (or a
    /// sphere) and both points lie on it.
    fn rim_circle_of(
        claim: &crate::topo::SurfaceRef,
        plane: &Plane,
        p: Point3,
        q: Point3,
    ) -> Option<crate::sketch::CurveGeom> {
        use crate::topo::SurfaceRef;
        let n = plane.normal();
        let (on_axis, axis) = match *claim {
            SurfaceRef::Cylinder {
                axis_point, axis, ..
            } => (axis_point, Some(axis)),
            SurfaceRef::Cone { apex, axis, .. } => (apex, Some(axis)),
            SurfaceRef::Torus { center, axis, .. } => (center, Some(axis)),
            SurfaceRef::Sphere { center, .. } => (center, None),
        };
        if axis.is_some_and(|a| a.dot(n).abs() < 1.0 - tol::NORMAL_DIRECTION) {
            return None;
        }
        if claim.distance(p).abs() > tol::PLANE_DIST || claim.distance(q).abs() > tol::PLANE_DIST {
            return None;
        }
        let center = on_axis - n * plane.signed_distance(on_axis);
        let (rp, rq) = ((p - center).length(), (q - center).length());
        ((rp - rq).abs() <= tol::PLANE_DIST && rp > tol::POINT_MERGE)
            .then_some(crate::sketch::CurveGeom { center, radius: rp })
    }

    fn profile_from_face_impl(&self, face: FaceId, derive_rims: bool) -> Option<Profile> {
        let f = self.faces.get(face)?;
        let outer: Vec<Point3> = self.loop_positions(f.outer_loop).collect();
        let holes: Vec<Vec<Point3>> = f
            .inner_loops
            .iter()
            .map(|&il| self.loop_positions(il).collect())
            .collect();
        // A solid edge's claim reaches the swept tool only as a genuine facet
        // (`chord_facet_ok`): a secant carrying a claim — an arc's closing
        // chord — must not become a "cylinder" tunnel wall. A sketch profile
        // needs no such gate (the sketch owns its curve chains' density).
        let loop_curves = |lid: crate::ids::LoopId| -> Vec<Option<crate::sketch::CurveGeom>> {
            self.loop_half_edges(lid)
                .map(|h| {
                    let he = self.half_edges[h];
                    let p = self.vertices[he.origin].position;
                    let q = self.vertices[self.half_edges[he.next].origin].position;
                    let edge = &self.edges[he.edge];
                    // A stored circle lies in the plane of the face it was
                    // drawn on (a cap, a boss's rim, a round's end wall);
                    // seen from a face in another plane the edge is a chord
                    // of no circle in the profile's plane, and only a rim
                    // derived in this plane can stand for it.
                    let stored = edge.curve.filter(|g| {
                        f.plane.signed_distance(g.center).abs()
                            <= self.planarity_tol.max(tol::PLANE_DIST)
                    });
                    let g = match stored {
                        Some(g) => g,
                        None if derive_rims => {
                            let twin = if edge.half_edge == h {
                                edge.twin_half_edge?
                            } else {
                                edge.half_edge
                            };
                            let other = self.loops[self.half_edges[twin].loop_id].face;
                            let claim = self.faces[other].surface?;
                            Self::rim_circle_of(&claim, &f.plane, p, q)?
                        }
                        None => return None,
                    };
                    chord_facet_ok(p, q, &g).then_some(g)
                })
                .collect()
        };
        let outer_curves = loop_curves(f.outer_loop);
        let hole_curves: Vec<Vec<Option<crate::sketch::CurveGeom>>> =
            f.inner_loops.iter().map(|&il| loop_curves(il)).collect();
        let mut profile = Profile::new(f.plane, outer, holes).ok()?;
        profile.set_curve_attribution(outer_curves, hole_curves);
        Some(profile)
    }

    /// Push or pull `face` by `distance` past other material of the same
    /// solid, realized as a boolean of the face's profile swept by
    /// `distance`. Inward (negative): a subtract — the swept material is
    /// removed, a recess that breaks the far wall becomes a through-hole, and
    /// a cut that fully severs the solid leaves a multi-shell result (the
    /// caller splits it with [`Object::split_connected_components`]).
    /// Outward (positive): a union — the swept prism is added, growing past
    /// the co-facing wall ahead of the face (the stem of a P-shaped slab
    /// pulled out past the bowl's end) or across a gap into the wall facing
    /// it (one arm of a U pulled into the other) as one solid. Per-face materials and
    /// UV frames propagate through the boolean. The source is borrowed, not
    /// mutated.
    ///
    /// A wall beside `face` that an inward push runs along, but not quite
    /// parallel to (within [`tol::MAKING`] over the push), is removed whole:
    /// the swept material reaches just past it, so no film stays behind.
    ///
    /// A bent wall beside `face` is cut as flat triangles. Where an inward
    /// push cannot be made with them (the solid would touch itself, say), the
    /// wall's other triangulations are tried before the push refuses.
    ///
    /// # Errors
    /// - [`PushPullError::ObjectNotSolid`] — not watertight.
    /// - [`PushPullError::UnknownFace`] — stale `face`.
    /// - [`PushPullError::DistanceTooSmall`] — `|distance|` below tolerance.
    /// - [`PushPullError::WouldVanish`] — the subtract removes all material.
    /// - [`PushPullError::NonManifoldResult`] — the swept tool is degenerate or
    ///   the contact is tangent (refused, not repaired), or the cut would
    ///   leave a wedge of a wall bent at one corner over it, touching the
    ///   rest at a point.
    pub fn push_through(&self, face: FaceId, distance: f64) -> Result<Object, PushPullError> {
        self.push_through_reported(face, distance, &mut BooleanTidy::default())
    }

    /// [`Object::push_through`], adding what its boolean's tidy merged to
    /// `tidy` (sites in this object's frame); `tidy` is untouched on `Err`.
    pub fn push_through_reported(
        &self,
        face: FaceId,
        distance: f64,
        tidy: &mut BooleanTidy,
    ) -> Result<Object, PushPullError> {
        self.push_through_with_cause(face, distance, tidy)
            .map_err(|(e, _)| e)
    }

    /// [`Object::push_through_reported`], keeping with a refusal the
    /// boolean's own error when the boolean is what refused (`None` for a
    /// gate, a profile or tool that could not be built, or the validation
    /// backstop after a boolean that succeeded).
    pub(crate) fn push_through_with_cause(
        &self,
        face: FaceId,
        distance: f64,
        tidy: &mut BooleanTidy,
    ) -> Result<Object, PushRefusal> {
        let plain = |e: PushPullError| (e, None);
        if self.watertight != WatertightState::Watertight {
            return Err(plain(PushPullError::ObjectNotSolid));
        }
        if !self.faces.contains_key(face) {
            return Err(plain(PushPullError::UnknownFace));
        }
        if !distance.is_finite() || distance.abs() < tol::POINT_MERGE {
            return Err(plain(PushPullError::DistanceTooSmall));
        }
        let touches = (
            PushPullError::NonManifoldResult,
            Some(BooleanError::DegenerateContact),
        );
        let before = tidy.clone();
        match self.push_through_along(face, distance, Diagonals::default(), BentWalls::Met, tidy) {
            Ok(Some((result, false))) => Ok(result),
            Ok(Some((result, true))) => {
                let mut merged = BooleanTidy::default();
                match self.push_through_along(
                    face,
                    distance,
                    Diagonals::AS_STORED,
                    BentWalls::Met,
                    &mut merged,
                ) {
                    Ok(Some((stored, _))) => {
                        *tidy = before;
                        tidy.absorb(&merged, &Transform::IDENTITY);
                        Ok(stored)
                    }
                    _ => Ok(result),
                }
            }
            Ok(None) => Err(touches),
            Err(e) if distance < 0.0 && e.0 == touches.0 && e.1.is_some() => self
                .push_through_other_diagonals(face, distance, tidy)
                .ok_or(e),
            Err(e) => Err(e),
        }
    }

    /// An inward push of `face` that the boolean refuses when the bent walls
    /// beside `face` are cut along the default diagonals, tried along the
    /// others. What a bent wall leaves over the cut follows its diagonals, so
    /// the line where the result touches itself, or a triangle too close to
    /// a plane of the tool to cut, is there for one choice and not for the
    /// next. A choice that cuts the solid in more
    /// pieces is taken at once, since the others only hold the same pieces
    /// together by what is left over the cut; else the first that works. The
    /// stored diagonals come after those, then one that leaves a wedge of the
    /// wall loose.
    ///
    /// Last, all of them again with the tool clear of the bent walls
    /// ([`BentWalls::Cleared`]). Where rounding noise puts part of a bent
    /// wall a few nanometers over the tool's side, what the push leaves
    /// there thins to nothing along the line where that side leaves the
    /// solid, and touches the rest along it whichever diagonals are cut.
    ///
    /// `None` when no wall beside `face` is bent or no choice works.
    fn push_through_other_diagonals(
        &self,
        face: FaceId,
        distance: f64,
        tidy: &mut BooleanTidy,
    ) -> Option<Object> {
        let walls = self.film_walls(face, Diagonals::default());
        let bent = walls.iter().filter(|w| w.pieces.len() > 1);
        let choices = bent.map(|w| w.corners).max()?.min(MAX_DIAGONAL_CHOICES);
        let whole = self.face_components().len();
        let mut first = None;
        let mut loose = None;
        for choice in 1..choices {
            let mut merged = BooleanTidy::default();
            let Ok(Some((result, left_loose))) = self.push_through_along(
                face,
                distance,
                Diagonals(choice),
                BentWalls::Met,
                &mut merged,
            ) else {
                continue;
            };
            if left_loose {
                loose.get_or_insert((result, merged));
                continue;
            }
            let splits = result.face_components().len() > whole;
            if splits || first.is_none() {
                first = Some((result, merged));
            }
            if splits {
                break;
            }
        }
        if first.is_none() {
            let mut merged = BooleanTidy::default();
            let stored = self.push_through_along(
                face,
                distance,
                Diagonals::AS_STORED,
                BentWalls::Met,
                &mut merged,
            );
            if let Ok(Some((result, _))) = stored {
                first = Some((result, merged));
            }
        }
        let (result, merged) = first.or(loose).or_else(|| {
            (0..choices).find_map(|choice| {
                let mut merged = BooleanTidy::default();
                let diagonals = Diagonals(choice);
                let cleared = BentWalls::Cleared;
                self.push_through_along(face, distance, diagonals, cleared, &mut merged)
                    .ok()?
                    .map(|(result, _)| (result, merged))
            })
        })?;
        tidy.absorb(&merged, &Transform::IDENTITY);
        Some(result)
    }

    /// [`Object::push_through_with_cause`] with the bent faces cut along
    /// `diagonals`, its arguments already checked, and whether the result
    /// holds a wedge of a bent wall come loose
    /// ([`Object::cuts_a_bend_loose`]). `Ok(None)` when it does and the bend
    /// is one corner's ([`Object::bent_at_one_corner`]).
    fn push_through_along(
        &self,
        face: FaceId,
        distance: f64,
        diagonals: Diagonals,
        bent: BentWalls,
        tidy: &mut BooleanTidy,
    ) -> Result<Option<(Object, bool)>, PushRefusal> {
        let plain = |e: PushPullError| (e, None);
        let clearing = (distance < 0.0)
            .then(|| self.film_clearing_profile(face, -distance, diagonals, bent))
            .flatten();
        let profile = clearing
            .or_else(|| self.profile_from_face(face))
            .ok_or(plain(PushPullError::NonManifoldResult))?;
        let tool = Object::from_extrusion(&profile, distance)
            .map_err(|_| plain(PushPullError::NonManifoldResult))?;
        let op = if distance < 0.0 {
            BooleanOp::Subtract
        } else {
            BooleanOp::Union
        };
        let mut merged = BooleanTidy::default();
        let built = crate::boolean::execute_region(
            op,
            self,
            &tool,
            &Transform::IDENTITY,
            crate::boolean::LineContact::Apart,
            diagonals,
            &mut merged,
        );
        match built.map(|(o, _)| o) {
            Ok(mut result) => {
                let loose = distance < 0.0
                    && self.cuts_a_bend_loose(&result, face, -distance, diagonals, bent);
                if loose && self.bent_at_one_corner(face) {
                    return Ok(None);
                }
                // A swept wall whose profile edge had no circle claim (a rim
                // chord the face's own edges cut short, or one whose curve
                // was lost) came out unclaimed; where it lies flush in a
                // claimed cylinder facet it is part of that facet, so it
                // takes the claim the merge below needs to join them.
                result.adopt_flush_cylinder_claims(
                    &tool,
                    &merged.snapped,
                    &self.faces[face].plane,
                    distance,
                );
                // Dissolve coplanar seams the boolean introduced (a cut or
                // grown wall flush with an existing wall must read as ONE
                // face), but
                // preserve this object's pre-existing coplanar edges — face
                // imprints awaiting their own push/pull. The tool is a fresh
                // extrusion with no imprints, so it contributes none.
                let preserve = self.coplanar_edge_segments();
                result.merge_coplanar_faces(&preserve);
                result.check_invariants();
                // Always-on backstop.
                result
                    .validate()
                    .map_err(|_| plain(PushPullError::NonManifoldResult))?;
                tidy.absorb(&merged, &Transform::IDENTITY);
                Ok(Some((result, loose)))
            }
            Err(e @ BooleanError::EmptyResult) => Err((PushPullError::WouldVanish, Some(e))),
            // The tool is swept from a face of this solid, so it can remove
            // nothing only when the sweep had no depth: a vanishing distance,
            // not damaged geometry.
            Err(e @ BooleanError::NothingRemoved) => {
                Err((PushPullError::DistanceTooSmall, Some(e)))
            }
            Err(e) => Err((PushPullError::NonManifoldResult, Some(e))),
        }
    }

    /// Whether a push of `face` by `distance` into the solid would lay one
    /// of its new walls along an existing wall line: some edge of the object
    /// runs straight along the direction of travel ON the sweep line of a
    /// vertex of the face's boundary, inside the swept depth, and neither of
    /// the two faces meeting at that edge shares an edge with `face`. That
    /// is a wall of another hole (or an outside corner) the face touches at a
    /// point, seen from the face itself or met further along (a pocket cut
    /// from the far side): the new tunnel wall would share that line with
    /// it, one edge between four faces. The faces beside `face` are left
    /// out, so the ordinary corner edges of a prism are not a witness.
    /// Read only; `false` for a pull, a stale face or no such edge.
    /// [`Document::push_pull_check`](crate::Document::push_pull_check)
    /// asks it through a memo of the scan; this uncached form is the
    /// reference the specs call.
    #[cfg(test)]
    pub(crate) fn push_sweep_meets_wall_line(&self, face: FaceId, distance: f64) -> bool {
        if distance.is_nan() || distance >= 0.0 {
            return false;
        }
        Self::wall_line_within(self.push_sweep_wall_line_start(face), distance)
    }

    /// `Object::push_sweep_meets_wall_line` from a face's
    /// [`Object::push_sweep_wall_line_start`]: the depth-dependent part of
    /// the test, O(1). A witness `(edge, vertex)` overlaps the swept depth
    /// `reach` when `min(hi, reach) - l > POINT_MERGE` with `l` its start
    /// (its low end clamped to the face's plane); that is `hi - l` and
    /// `reach - l` both over the tolerance, and the second only gets
    /// easier as `l` falls, so the smallest start decides it exactly.
    pub(crate) fn wall_line_within(start: Option<f64>, distance: f64) -> bool {
        if distance.is_nan() || distance >= 0.0 {
            return false;
        }
        let reach = -distance;
        start.is_some_and(|l| reach - l > tol::POINT_MERGE)
    }

    /// The part of `Object::push_sweep_meets_wall_line` that does not
    /// depend on how deep the push goes: over every witness (an edge along
    /// the direction of travel, on the sweep line of a boundary vertex of
    /// `face`, away from the faces beside it) whose span reaches more than
    /// a point past the face's plane, the smallest depth at which that
    /// span starts (its low end, clamped to the plane). `None` for a stale
    /// face or no witness. A scan of every edge: what a drag remembers.
    pub(crate) fn push_sweep_wall_line_start(&self, face: FaceId) -> Option<f64> {
        let f = self.faces.get(face)?;
        let travel = -f.plane.normal();
        let loops: Vec<LoopId> = std::iter::once(f.outer_loop)
            .chain(f.inner_loops.iter().copied())
            .collect();
        let mut ring: Vec<Point3> = Vec::new();
        let mut beside: std::collections::BTreeSet<FaceId> = std::collections::BTreeSet::new();
        beside.insert(face);
        for &l in &loops {
            for h in self.loop_half_edges(l) {
                let he = &self.half_edges[h];
                ring.push(self.vertices[he.origin].position);
                if let Some(t) = he.twin {
                    beside.insert(self.loops[self.half_edges[t].loop_id].face);
                }
            }
        }
        let lateral = |p: Point3, q: Point3| {
            let d = q - p;
            (d - travel * d.dot(travel)).length()
        };
        let mut start: Option<f64> = None;
        for e in self.edges.values() {
            let he = &self.half_edges[e.half_edge];
            let near = self.loops[he.loop_id].face;
            let far = e
                .twin_half_edge
                .map(|t| self.loops[self.half_edges[t].loop_id].face);
            if beside.contains(&near) || far.is_some_and(|g| beside.contains(&g)) {
                continue;
            }
            let a = self.vertices[he.origin].position;
            let b = self.vertices[self.half_edges[he.next].origin].position;
            let d = b - a;
            let along = d.dot(travel).abs();
            if along <= tol::POINT_MERGE || (d - travel * d.dot(travel)).length() > tol::POINT_MERGE
            {
                continue;
            }
            for &p in &ring {
                if lateral(p, a) > tol::POINT_MERGE {
                    continue;
                }
                // The edge's span along the sweep, from the face's plane:
                // it counts when it reaches more than a point past the
                // plane, from where it starts. (`min(hi, reach)` is
                // `reach` for a NaN `hi`, so such a span counts from 0.)
                let (sa, sb) = ((a - p).dot(travel), (b - p).dot(travel));
                let (lo, hi) = (sa.min(sb), sa.max(sb));
                let l = lo.max(0.0);
                let spans = hi.is_nan() || hi - l > tol::POINT_MERGE;
                if spans && start.is_none_or(|s| l < s) {
                    start = Some(l);
                }
            }
        }
        start
    }

    /// How deep a push or pull of `face` by `distance` reaches through the
    /// whole object: the farthest any vertex lies from the face's plane in
    /// the direction of travel (inward for a push, outward for a pull), at
    /// least zero. A sweep that goes at least this far leaves nothing of the
    /// object beyond its end, so every such distance of the same sign has
    /// the same outcome. `None` for a stale face.
    pub fn push_pull_reach(&self, face: FaceId, distance: f64) -> Option<f64> {
        let f = self.faces.get(face)?;
        let n = f.plane.normal();
        let travel = if distance < 0.0 { -n } else { n };
        Some(
            self.vertices
                .values()
                .map(|v| (f.plane.signed_distance(v.position) * n.dot(travel)).max(0.0))
                .fold(0.0, f64::max),
        )
    }

    /// [`Object::push_through_reported`]'s claim pass: an unclaimed face of
    /// this push-through result that the swept `tool` made — it lies in the
    /// plane of one of the tool's side walls and inside the slab the sweep of
    /// `distance` from `base` covers — takes the cylinder claim of a neighbor
    /// it shares an edge with, when the two lie in one plane facing the same
    /// way and the claim holds on the face
    /// ([`crate::surface::validate_face_claim`]). Only the claim changes,
    /// and with it the soft mark on the face's joints with same-surface
    /// neighbors; no vertex moves. Repeats until nothing changes, so a wall
    /// split into several strips claims every one of them. A wall the boolean
    /// moved (`snapped`) is compared by the plane it was moved to.
    fn adopt_flush_cylinder_claims(
        &mut self,
        tool: &Object,
        snapped: &crate::boolean::Snapped,
        base: &Plane,
        distance: f64,
    ) {
        use crate::topo::SurfaceRef;
        let sweep = base.normal();
        let walls: Vec<Plane> = tool
            .faces
            .iter()
            .filter(|(_, f)| f.plane.normal().dot(sweep).abs() <= tol::NORMAL_DIRECTION)
            .map(|(id, f)| snapped.plane_of(id).unwrap_or(f.plane))
            .collect();
        let (lo, hi) = (distance.min(0.0), distance.max(0.0));
        let same_plane = |a: &Plane, b: &Plane| {
            (a.normal() - b.normal()).length() < tol::NORMAL_DIRECTION
                && (a.offset() - b.offset()).abs() <= tol::PLANE_DIST
        };
        let mut all_adopted: Vec<FaceId> = Vec::new();
        loop {
            let mut adopted: Vec<(FaceId, SurfaceRef)> = Vec::new();
            for (fid, f) in &self.faces {
                if f.surface.is_some() || !walls.iter().any(|w| same_plane(w, &f.plane)) {
                    continue;
                }
                let points: Vec<Point3> = std::iter::once(f.outer_loop)
                    .chain(f.inner_loops.iter().copied())
                    .flat_map(|l| self.loop_positions(l))
                    .collect();
                if !points.iter().all(|&p| {
                    let s = base.signed_distance(p);
                    s >= lo - tol::PLANE_DIST && s <= hi + tol::PLANE_DIST
                }) {
                    continue;
                }
                let claim = self
                    .loop_half_edges(f.outer_loop)
                    .filter_map(|h| self.half_edges[h].twin)
                    .map(|t| self.loops[self.half_edges[t].loop_id].face)
                    .filter(|&n| n != fid)
                    .find_map(|n| {
                        let nf = &self.faces[n];
                        let claim = nf.surface?;
                        (matches!(claim, SurfaceRef::Cylinder { .. })
                            && same_plane(&nf.plane, &f.plane)
                            && crate::surface::validate_face_claim(
                                &claim,
                                &f.plane,
                                &points,
                                self.planarity_tol,
                            ))
                        .then_some(claim)
                    });
                if let Some(claim) = claim {
                    adopted.push((fid, claim));
                }
            }
            if adopted.is_empty() {
                break;
            }
            for &(fid, claim) in &adopted {
                self.faces[fid].surface = Some(claim);
            }
            all_adopted.extend(adopted.into_iter().map(|(fid, _)| fid));
        }
        // The boolean's rederivation marked an edge soft where both faces
        // claim one surface (R1), before these faces had their claim: mark
        // the joints of the adopted faces the same way, so a facet joint
        // reads as one soft seam and its pieces can rejoin.
        for fid in all_adopted {
            let Some(claim) = self.faces[fid].surface else {
                continue;
            };
            let hes: Vec<HalfEdgeId> = std::iter::once(self.faces[fid].outer_loop)
                .chain(self.faces[fid].inner_loops.iter().copied())
                .flat_map(|l| self.loop_half_edges(l).collect::<Vec<_>>())
                .collect();
            for h in hes {
                let Some(t) = self.half_edges[h].twin else {
                    continue;
                };
                let other = self.loops[self.half_edges[t].loop_id].face;
                let eid = self.half_edges[h].edge;
                if other != fid
                    && !self.edges[eid].crease
                    && self.faces[other]
                        .surface
                        .is_some_and(|s| s.same_surface(&claim))
                {
                    self.edges[eid].soft = true;
                }
            }
        }
    }
}

// ============================================================== private helpers

/// One region a neighbor's moving boundary sweeps, in the neighbor's 2D
/// frame: the polygon, and for a triangle its fixed corner with the
/// position the edge's other end moves from
/// ([`Object::translation_folds_a_neighbor`]).
type SweptRegion = (Vec<[f64; 2]>, Option<(VertexId, [f64; 2])>);

/// Distance from `p` to the closed segment `a`–`b`, in a face's 2D frame.
fn dist_to_segment_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 0.0 {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    };
    let (ex, ey) = (p[0] - (a[0] + dx * t), p[1] - (a[1] + dy * t));
    (ex * ex + ey * ey).sqrt()
}

/// The convex polygon `poly`'s edges as `(start, unit inward normal)`, or
/// `None` when it has no area to speak of (a swept triangle whose fixed
/// corner lies on its moving end's path: a segment).
fn convex_inward_edges_2d(poly: &[[f64; 2]], tol: f64) -> Option<Vec<([f64; 2], [f64; 2])>> {
    let n = poly.len();
    let mut area2 = 0.0;
    let mut perimeter = 0.0;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        area2 += a[0] * b[1] - b[0] * a[1];
        perimeter += ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    }
    if area2.abs() * 0.5 <= tol * perimeter {
        return None;
    }
    let sign = area2.signum();
    let mut edges = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len <= tol {
            continue;
        }
        // Left of a counter-clockwise edge is inside.
        edges.push((a, [-dy / len * sign, dx / len * sign]));
    }
    Some(edges)
}

/// Whether `q` lies in the closed convex polygon `poly` or within `tol` of
/// it (a degenerate polygon: within `tol` of one of its edges).
fn in_convex_2d(q: [f64; 2], poly: &[[f64; 2]], tol: f64) -> bool {
    match convex_inward_edges_2d(poly, tol) {
        Some(edges) => edges
            .iter()
            .all(|(a, n)| (q[0] - a[0]) * n[0] + (q[1] - a[1]) * n[1] >= -tol),
        None => {
            let k = poly.len();
            (0..k).any(|i| dist_to_segment_2d(q, poly[i], poly[(i + 1) % k]) <= tol)
        }
    }
}

/// Whether the segment `a`–`b` reaches more than `tol` inside the convex
/// polygon `poly` (never, for a polygon with no area): clipped to the
/// polygon shrunk by `tol`, something of it is left.
fn segment_enters_convex_2d(a: [f64; 2], b: [f64; 2], poly: &[[f64; 2]], tol: f64) -> bool {
    let Some(edges) = convex_inward_edges_2d(poly, tol) else {
        return false;
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for (p, n) in &edges {
        let fa = (a[0] - p[0]) * n[0] + (a[1] - p[1]) * n[1] - tol;
        let fb = (b[0] - p[0]) * n[0] + (b[1] - p[1]) * n[1] - tol;
        if fa <= 0.0 && fb <= 0.0 {
            return false;
        }
        if fa < 0.0 {
            lo = lo.max(fa / (fa - fb));
        } else if fb < 0.0 {
            hi = hi.min(fa / (fa - fb));
        }
        if lo >= hi {
            return false;
        }
    }
    lo < hi
}

/// Whether `point` lies on the segment `a`→`b` within `tol` (distance to the
/// CLAMPED closest point — a point beyond an endpoint measures to that
/// endpoint, so collinear-but-outside points do not qualify).
fn point_on_segment(point: Point3, a: Point3, b: Point3, tol: f64) -> bool {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 <= f64::EPSILON {
        0.0
    } else {
        ((point - a).dot(ab) / len2).clamp(0.0, 1.0)
    };
    let closest = Point3::new(a.x + ab.x * t, a.y + ab.y * t, a.z + ab.z * t);
    (point - closest).length() <= tol
}

/// One face of a closed shell, flattened for the parity cast: its plane,
/// outer loop positions, and hole loop positions.
pub(crate) type ShellFace = (Plane, Vec<Point3>, Vec<Vec<Point3>>);

/// Points strictly inside the simple flat polygon `poly` (on z = 0, seen
/// from +z): candidates are the vertex average and the centroid of each
/// corner's triangle (`p[i-1]`, `p[i]`, `p[i+1]`) — every simple polygon
/// has a convex ear whose triangle lies inside it — and each is CHECKED to
/// lie inside and off the boundary, so a concave outline's average sitting
/// in its own notch is rejected rather than trusted.
fn polygon_interior_samples(poly: &[Point3]) -> Vec<Point3> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let nf = n as f64;
    let sum = poly
        .iter()
        .fold(Vec3::new(0.0, 0.0, 0.0), |acc, p| acc + p.to_vec());
    let mut out = vec![Point3::new(sum.x / nf, sum.y / nf, sum.z / nf)];
    for i in 0..n {
        let (a, b, c) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
        out.push(Point3::new(
            (a.x + b.x + c.x) / 3.0,
            (a.y + b.y + c.y) / 3.0,
            (a.z + b.z + c.z) / 3.0,
        ));
    }
    out.retain(|&p| strictly_inside_flat(p, poly));
    out
}

/// Whether `p` lies inside the flat polygon `poly` (on z = 0) and not
/// within [`tol::POINT_MERGE`] of its boundary, which
/// [`point_inside_polygon`] would answer either way.
fn strictly_inside_flat(p: Point3, poly: &[Point3]) -> bool {
    !crate::geom2d::point_on_ring(p, poly)
        && point_inside_polygon(p, poly, Vec3::new(0.0, 0.0, 1.0))
}

/// Whether two face outlines overlap when both are projected along
/// `normal` — the question the through-cut detection asks of the pushed face
/// and a wall it might punch through. A vertex of either strictly inside
/// the other is the plain case; but a sub-face whose every vertex is a
/// corner of the solid (a diagonal triangle across a box face, a face
/// split corner to corner) has NO vertex strictly inside the far wall's
/// outline, nor the far wall's corners inside it. Two more tests settle
/// it: points verified to lie strictly INSIDE each outline
/// (`polygon_interior_samples`) tested against the other, and a proper
/// crossing of the two boundaries. Mere boundary CONTACT (a shared edge, a
/// corner touching an edge) is deliberately not overlap: a face beside the
/// far wall's footprint slides past it, it does not punch through it. So
/// every inside test here excludes points on the other outline's boundary
/// (within [`tol::POINT_MERGE`]): `point_inside_polygon` answers those by
/// the luck of edge orientation, which once read a shared edge as overlap
/// in some orientations and not others (KB-35). The interior samples are
/// verified, never assumed: a concave outline's vertex average can sit in
/// its own notch — and inside some unrelated face parked there — which
/// would have reported overlap between two outlines that do not even touch.
fn footprints_overlap(a: &[Point3], b: &[Point3], normal: Vec3) -> bool {
    let (u, v) = crate::geom2d::plane_axes(normal);
    let flat = |p: &Point3| Point3::new(p.to_vec().dot(u), p.to_vec().dot(v), 0.0);
    let a: Vec<Point3> = a.iter().map(flat).collect();
    let b: Vec<Point3> = b.iter().map(flat).collect();
    if a.iter().any(|&p| strictly_inside_flat(p, &b))
        || b.iter().any(|&p| strictly_inside_flat(p, &a))
    {
        return true;
    }
    if polygon_interior_samples(&a)
        .into_iter()
        .any(|p| strictly_inside_flat(p, &b))
        || polygon_interior_samples(&b)
            .into_iter()
            .any(|p| strictly_inside_flat(p, &a))
    {
        return true;
    }
    let na = a.len();
    let nb = b.len();
    for i in 0..na {
        let (p, q) = (a[i], a[(i + 1) % na]);
        for j in 0..nb {
            let (r, s) = (b[j], b[(j + 1) % nb]);
            if crate::geom2d::segments_cross_properly(p, q, r, s) {
                return true;
            }
        }
    }
    false
}

/// A few non-axis-aligned ray directions for [`point_in_shell_faces`]; the
/// first one whose cast grazes no face boundary decides the parity (same
/// posture as the boolean classifier's `RAY_DIRS`).
const WALL_GUARD_RAY_DIRS: [Vec3; 4] = [
    Vec3::new(0.4651, 0.7345, 0.4949),
    Vec3::new(0.8012, -0.3461, 0.4877),
    Vec3::new(-0.3299, 0.5813, 0.7438),
    Vec3::new(0.1234, -0.5678, 0.8137),
];

/// Point-in-solid by ray-cast parity against a closed face set — the boolean
/// classifier's mechanism (`crates/kernel/src/boolean.rs::point_in_solid`),
/// restated over plain loop positions for the whole-wall offset guards.
/// Tries each candidate direction until one casts cleanly (no boundary
/// graze, no in-plane run through `p`); falls back to the first direction's
/// count if all graze. Deterministic either way.
pub(crate) fn point_in_shell_faces(faces: &[ShellFace], p: Point3) -> bool {
    for d in WALL_GUARD_RAY_DIRS {
        let (count, ambiguous) = shell_face_ray_cast(faces, p, d);
        if !ambiguous {
            return count % 2 == 1;
        }
    }
    shell_face_ray_cast(faces, p, WALL_GUARD_RAY_DIRS[0]).0 % 2 == 1
}

/// Counts forward crossings of the ray `p + t·d` (t > 0) through the face
/// set, flagging the cast ambiguous if a hit grazes a face boundary or the
/// ray lies in a face's plane through `p`.
fn shell_face_ray_cast(faces: &[ShellFace], p: Point3, d: Vec3) -> (usize, bool) {
    let mut count = 0;
    let mut ambiguous = false;
    for (plane, outer, holes) in faces {
        let denom = d.dot(plane.normal());
        let signed = plane.signed_distance(p);
        if denom.abs() < tol::NORMALIZE_MIN_LENGTH {
            if signed.abs() <= tol::PLANE_DIST {
                ambiguous = true;
            }
            continue;
        }
        let t = -signed / denom;
        if t <= tol::POINT_MERGE {
            continue;
        }
        let hit = p + d * t;
        let near = |poly: &[Point3]| {
            (0..poly.len()).any(|i| {
                point_on_segment(hit, poly[i], poly[(i + 1) % poly.len()], tol::POINT_MERGE)
            })
        };
        if near(outer) || holes.iter().any(|h| near(h)) {
            ambiguous = true;
            continue;
        }
        let n = plane.normal();
        if point_inside_polygon(hit, outer, n)
            && !holes.iter().any(|h| point_inside_polygon(hit, h, n))
        {
            count += 1;
        }
    }
    (count, ambiguous)
}

/// Detects and undoes the exact inverse of [`push_pull_build_walls`]'s
/// unweld: a push whose sweep exactly closes a coplanar step it (or an
/// earlier coplanar-aware push) built. A previously built cut wall is itself
/// perpendicular to the moved face, so it classifies as an ordinary
/// `Transverse` boundary edge ('s dot-product test cannot tell "an
/// original side wall" from "a wall straddling a cut" apart — both are
/// perpendicular); this scan instead recognizes the wall by shape: a quad
/// whose far edge (two hops around from the moved face's edge) is itself
/// twinned with a face that IS coplanar with the moved face — the sibling the
/// wall was built to bridge to.
///
/// Returns `Ok(Some(removed_faces))` if every such wall's far edge sits
/// exactly `sweep` away (within [`tol::POINT_MERGE`]) — i.e. the wall is
/// collapsing to zero height — after welding `face`'s boundary straight back
/// onto the sibling the wall was bridging to and removing the wall and its
/// spliced junction steps. Returns `Ok(None)` (object untouched, no Transverse
/// edge qualifies) so the caller falls back to [`push_pull_build_walls`]'s
/// raise path — including the ordinary case where every neighbor really is
/// just an unrelated side wall.
///
/// Scope: this only ever welds a step shut. It never merges `face`
/// into a flush single face with its sibling (the cut edge persists, exactly
/// reversing the unweld) and never attempts push-through.
struct CollapsePlan {
    h: HalfEdgeId,
    h_hole: HalfEdgeId,
    hb: HalfEdgeId,
    hc: HalfEdgeId,
    hd: HalfEdgeId,
    wall_face: FaceId,
    far_a: VertexId,
    far_b: VertexId,
}

/// Pure (non-mutating) detection half of `try_collapse_coplanar_step`: finds
/// every Transverse boundary half-edge `h` (moved face, origin `va`, twin
/// `h_hole` on a candidate wall `w`) where `w`'s loop is a quad
/// `h_hole(vb) -> hb(va) -> hc(far_a) -> hd(far_b) -> h_hole`, `hc`'s far-side
/// twin is coplanar with the moved face (the telltale sign `w` is a cut wall,
/// not an ordinary side wall), and both `position(va) + sweep ==
/// position(far_a)` and `position(vb) + sweep == position(far_b)` — i.e. this
/// sweep exactly closes a step built by an earlier coplanar-aware push.
///
/// Read-only: callers use this both to decide whether to apply the collapse
/// (`try_collapse_coplanar_step`) and to know — *before* Step 3's
/// interior-obstruction guard runs — that vertices on these candidate walls
/// are part of the step machinery, not a genuine fixed obstruction.
fn find_collapse_plans(
    obj: &Object,
    face: FaceId,
    boundary_loops: &[LoopId],
    edge_kinds: &std::collections::BTreeMap<HalfEdgeId, BoundaryEdgeKind>,
    sweep: Vec3,
) -> Vec<CollapsePlan> {
    let face_normal = obj.faces[face].plane.normal();
    let mut plans = Vec::new();
    for &loop_id in boundary_loops {
        for h in obj.loop_half_edges(loop_id) {
            if !matches!(edge_kinds[&h], BoundaryEdgeKind::Transverse) {
                continue;
            }
            let va = obj.half_edges[h].origin;
            let h_hole = obj.half_edges[h].twin.expect("watertight boundary edge");
            let vb = obj.half_edges[h_hole].origin;
            let hb = obj.half_edges[h_hole].next;
            let hc = obj.half_edges[hb].next;
            let hd = obj.half_edges[hc].next;
            if obj.half_edges[hd].next != h_hole {
                continue; // wall isn't a quad — not a cut wall built by us.
            }
            let Some(hc_twin) = obj.half_edges[hc].twin else {
                continue;
            };
            let far_face = obj.loops[obj.half_edges[hc_twin].loop_id].face;
            let far_normal = obj.faces[far_face].plane.normal();
            // A step sibling shares the moved face's normal DIRECTION (dot ≈ +1):
            // it came from the same `split_face`d face. The opposite side of the
            // solid is antiparallel (dot ≈ -1); collapsing onto it is push-THROUGH,
            // not a step re-merge, and must fall through to the WouldVanish path.
            if face_normal.dot(far_normal) < 1.0 - tol::NORMAL_DIRECTION {
                continue; // far side isn't a same-facing coplanar sibling.
            }
            let far_a = obj.half_edges[hc].origin;
            let far_b = obj.half_edges[hd].origin;
            let target_a = obj.vertices[va].position + sweep;
            let target_b = obj.vertices[vb].position + sweep;
            if !target_a.approx_eq(obj.vertices[far_a].position, tol::POINT_MERGE)
                || !target_b.approx_eq(obj.vertices[far_b].position, tol::POINT_MERGE)
            {
                continue; // shape matches a cut wall, but this push doesn't close it exactly.
            }
            let wall_face = obj.loops[obj.half_edges[h_hole].loop_id].face;
            plans.push(CollapsePlan {
                h,
                h_hole,
                hb,
                hc,
                hd,
                wall_face,
                far_a,
                far_b,
            });
        }
    }
    plans
}

/// The plan-finder for [`Object::unbuild_push_pull`], the exact inverse of a
/// translate-and-build sweep. Like [`find_collapse_plans`] it matches each
/// recorded quad wall on the moved face's boundary and reads off the collapse
/// plan, but it is driven by the RECORDED set of `walls` the forward push
/// created rather than by re-detecting collapsibility, and it therefore drops
/// the coplanar-far-face restriction: a wall built along a *slanted* neighbor
/// bridges a face that is NOT coplanar with the moved one, yet is removed
/// identically.
///
/// A recorded wall must still be the **pristine quad** it was built as, or its
/// plan is skipped so the caller refuses typed (leaving the object untouched)
/// rather than corrupting it. Undo is LIFO, so in the common case the wall is
/// pristine — but an intervening op can alter it (e.g. a `split_face_inner`
/// appends a hole loop and a sub-face, leaving the outer 4-cycle untouched),
/// and removing such a wall would orphan its hole (a debug validator panic, a
/// release corruption). The completeness check is therefore: only walls in
/// `walls`, whose outer loop is a clean 4-cycle, that carry **no inner loops**,
/// and that this inverse `sweep` (`−distance·n`) closes exactly. Any deviation
/// skips the wall; the caller requires every recorded wall to yield a plan, so
/// one skip is a typed refusal, not a partial un-build.
fn find_unbuild_plans(
    obj: &Object,
    boundary_loops: &[LoopId],
    walls: &std::collections::BTreeSet<FaceId>,
    sweep: Vec3,
) -> Vec<CollapsePlan> {
    let mut plans = Vec::new();
    for &loop_id in boundary_loops {
        for h in obj.loop_half_edges(loop_id) {
            let Some(h_hole) = obj.half_edges[h].twin else {
                continue;
            };
            let wall_face = obj.loops[obj.half_edges[h_hole].loop_id].face;
            if !walls.contains(&wall_face) {
                continue;
            }
            // A hole appended to the wall (by an intervening imprint) leaves the
            // outer 4-cycle intact but would be orphaned on removal: refuse.
            if !obj.faces[wall_face].inner_loops.is_empty() {
                continue;
            }
            let vb = obj.half_edges[h_hole].origin;
            let hb = obj.half_edges[h_hole].next;
            let hc = obj.half_edges[hb].next;
            let hd = obj.half_edges[hc].next;
            if obj.half_edges[hd].next != h_hole {
                continue; // recorded face's outer loop is no longer a quad.
            }
            let va = obj.half_edges[h].origin;
            let far_a = obj.half_edges[hc].origin;
            let far_b = obj.half_edges[hd].origin;
            let target_a = obj.vertices[va].position + sweep;
            let target_b = obj.vertices[vb].position + sweep;
            if !target_a.approx_eq(obj.vertices[far_a].position, tol::POINT_MERGE)
                || !target_b.approx_eq(obj.vertices[far_b].position, tol::POINT_MERGE)
            {
                continue; // this inverse sweep does not close the recorded wall.
            }
            plans.push(CollapsePlan {
                h,
                h_hole,
                hb,
                hc,
                hd,
                wall_face,
                far_a,
                far_b,
            });
        }
    }
    plans
}

fn try_collapse_coplanar_step(
    obj: &mut Object,
    face: FaceId,
    boundary_loops: &[LoopId],
    edge_kinds: &std::collections::BTreeMap<HalfEdgeId, BoundaryEdgeKind>,
    sweep: Vec3,
) -> Result<Option<Vec<FaceId>>, PushPullError> {
    let plans = find_collapse_plans(obj, face, boundary_loops, edge_kinds, sweep);
    if plans.is_empty() {
        return Ok(None);
    }
    collapse_plans_surgery(obj, face, boundary_loops, &plans, sweep).map(Some)
}

/// The topology surgery that reverses a translate-and-build sweep: given
/// `plans` (one per pristine quad wall to remove), it welds each moved-face
/// wall edge back onto the neighbor edge the wall bridged, retires the raised
/// junction copies onto their originals, un-splices the junction steps that
/// reshaped the straddling transverse walls, removes the wall faces, and
/// translates every non-welded boundary vertex back by `sweep`. Shared by the
/// coplanar step-close ([`try_collapse_coplanar_step`], plans from
/// [`find_collapse_plans`]) and the exact push/pull inverse
/// ([`Object::unbuild_push_pull`], plans from [`find_unbuild_plans`], which may
/// bridge a non-coplanar neighbor). Returns the removed wall faces.
fn collapse_plans_surgery(
    obj: &mut Object,
    face: FaceId,
    boundary_loops: &[LoopId],
    plans: &[CollapsePlan],
    sweep: Vec3,
) -> Result<Vec<FaceId>, PushPullError> {
    // Every vertex on the moved face's boundary that ISN'T a junction welded
    // back onto a sibling below (i.e. every corner Pass 1 of the original
    // push translated in place rather than raising, because both its incident
    // edges were Transverse) still needs to translate back by `sweep` now —
    // exactly mirroring the fast (pure-translate) path. Collected up front,
    // before any welding below changes the loops' membership.
    let welded: std::collections::BTreeSet<VertexId> =
        plans.iter().flat_map(|p| [p.far_a, p.far_b]).collect();
    let mut to_translate: Vec<VertexId> = Vec::new();
    for &loop_id in boundary_loops {
        for h in obj.loop_half_edges(loop_id) {
            let v = obj.half_edges[h].origin;
            if !welded.contains(&v) && !to_translate.contains(&v) {
                to_translate.push(v);
            }
        }
    }
    for v in to_translate {
        obj.vertices[v].position = obj.vertices[v].position + sweep;
    }

    let mut removed_faces = Vec::new();
    // The raised junction copies retired by the re-weld below. They are still
    // referenced by the straddling transverse side walls (their step vertices),
    // so after the per-plan surgery every remaining reference to a raised copy
    // is welded onto its surviving sibling vertex — otherwise a side-wall edge
    // keeps starting at a vertex the moved face no longer shares, breaking the
    // twin-origin involution (validate.rs `twin.origin == next.origin`).
    let mut welds: Vec<(VertexId, VertexId)> = Vec::new();
    // Loops of every wall being collapsed: a vertical whose twin lives in one
    // of these is shared with an ADJACENT collapsing wall (interior cut
    // vertex), not spliced into a transverse wall — see the unsplice below.
    let collapsing_wall_loops: std::collections::BTreeSet<LoopId> = plans
        .iter()
        .map(|p| obj.faces[p.wall_face].outer_loop)
        .collect();
    for plan in plans {
        // Weld `h` directly onto whatever the wall's far edge (`hc`) was
        // twinned with — exactly reversing `build_coplanar_wall`'s "wc
        // reuses the old shared edge" move. `h`'s origin retires the raised
        // copy in favor of `far_a` (mirrors Pass 2's repoint in reverse); its
        // DESTINATION — `h.next`'s origin, currently the other raised copy —
        // must likewise retire to `far_b`, or that raised vertex is left
        // dangling once the wall (its only other referrer) is removed below.
        let hc_twin = obj.half_edges[plan.hc].twin;
        let h_next = obj.half_edges[plan.h].next;
        let raised_a = obj.half_edges[plan.h].origin;
        let raised_b = obj.half_edges[h_next].origin;
        if raised_a != plan.far_a {
            welds.push((raised_a, plan.far_a));
        }
        if raised_b != plan.far_b {
            welds.push((raised_b, plan.far_b));
        }
        obj.half_edges[plan.h].origin = plan.far_a;
        obj.vertices[plan.far_a].outgoing = plan.h;
        obj.half_edges[h_next].origin = plan.far_b;
        match hc_twin {
            Some(t) => {
                let edge = obj.half_edges[t].edge;
                obj.half_edges[plan.h].twin = Some(t);
                obj.half_edges[plan.h].edge = edge;
                obj.half_edges[t].twin = Some(plan.h);
                obj.half_edges[t].edge = edge;
                obj.edges[edge].half_edge = t;
                obj.edges[edge].twin_half_edge = Some(plan.h);
            }
            None => return Err(PushPullError::NonManifoldResult),
        }
        obj.vertices[plan.far_b].outgoing = obj.half_edges[plan.h].twin.expect("just set");

        // Un-splice the two junction steps (`hb`/`hd`) from the straddling
        // transverse walls, undoing whichever of `splice_after`/`splice_before`
        // created each one. A vertical shared with an ADJACENT collapsing
        // wall is not a junction step: its twin is that wall's own vertical,
        // which dies with that wall's removal (and may already be gone if the
        // adjacent plan ran first) — skip it instead of unsplicing.
        for &step in &[plan.hb, plan.hd] {
            let Some(step_he) = obj.half_edges.get(step) else {
                continue; // removed with an already-collapsed adjacent wall
            };
            let step_twin = step_he.twin.expect("junction step is twinned");
            let Some(twin_he) = obj.half_edges.get(step_twin) else {
                continue; // twin removed with an already-collapsed adjacent wall
            };
            if collapsing_wall_loops.contains(&twin_he.loop_id) {
                continue; // shared vertical of an adjacent collapsing wall
            }
            unsplice_step(obj, step_twin);
        }

        // Remove the wall face, its loop, its 4 half-edges, and the 2 edges
        // that belonged solely to it (the verticals; the far edge's `Edge`
        // was just reassigned above, and `h`'s old edge is removed with it).
        let h_edge = obj.half_edges[plan.h_hole].edge;
        let hb_edge = obj.half_edges[plan.hb].edge;
        let hd_edge = obj.half_edges[plan.hd].edge;
        obj.edges.remove(h_edge);
        obj.edges.remove(hb_edge);
        obj.edges.remove(hd_edge);
        let wall_loop = obj.half_edges[plan.h_hole].loop_id;
        obj.loops.remove(wall_loop);
        for &he in &[plan.h_hole, plan.hb, plan.hc, plan.hd] {
            obj.half_edges.remove(he);
        }
        let shell = obj
            .shells
            .iter()
            .find(|(_, s)| s.faces.contains(&plan.wall_face))
            .map(|(id, _)| id)
            .expect("wall face belongs to a shell");
        obj.shells[shell].faces.retain(|&f| f != plan.wall_face);
        obj.faces.remove(plan.wall_face);
        removed_faces.push(plan.wall_face);
    }

    // Weld every retired raised junction copy onto its surviving sibling: any
    // half-edge still starting at a raised copy (the straddling side walls'
    // step vertices) is repointed to the original, then the raised vertex is
    // removed. This restores the twin-origin involution at the junctions.
    for (raised, survivor) in welds {
        if raised == survivor || !obj.vertices.contains_key(raised) {
            continue;
        }
        let hes: Vec<HalfEdgeId> = obj
            .half_edges
            .iter()
            .filter(|(_, he)| he.origin == raised)
            .map(|(h, _)| h)
            .collect();
        for h in hes {
            obj.half_edges[h].origin = survivor;
        }
        // `survivor` already has a valid outgoing from the re-weld; the raised
        // copy is now unreferenced.
        obj.vertices.remove(raised);
    }

    // Refit the moved face's plane (its Coplanar edges now sit on the
    // sibling's old boundary again).
    refit_face_plane(obj, face)?;

    // Refit the straddling transverse walls' planes too (they un-stepped
    // back to quads/pentagons and the planarity check must see the new
    // boundary, never a hand-translated one). Refit every current neighbor
    // of the moved face — cheap, and correct regardless of which walls were
    // actually touched.
    let mut refit_faces: Vec<FaceId> = Vec::new();
    for &loop_id in boundary_loops {
        for h in obj.loop_half_edges(loop_id) {
            if let Some(t) = obj.half_edges[h].twin {
                let nf = obj.loops[obj.half_edges[t].loop_id].face;
                if !refit_faces.contains(&nf) {
                    refit_faces.push(nf);
                }
            }
        }
    }
    for nf in refit_faces {
        refit_face_plane(obj, nf)?;
    }
    Ok(removed_faces)
}

/// Undoes whichever of `splice_after`/`splice_before` created the junction
/// step half-edge twinned with `step_twin` (the moved face's now-removed
/// vertical, i.e. `step_twin` is the half-edge actually embedded in the
/// straddling transverse wall's loop). Two shapes, distinguished by whether
/// `step_twin`'s origin is the raised vertex (a `splice_after` "down" step,
/// origin never repointed — just unlink and remove) or the original vertex
/// (impossible here, since `splice_after` never repoints; kept for the
/// `splice_before` "up" step, where the step's `next` was repointed to the
/// raised copy and must be repointed back).
fn unsplice_step(obj: &mut Object, step_twin: HalfEdgeId) {
    let prev = obj.half_edges[step_twin].prev;
    let next = obj.half_edges[step_twin].next;
    // `splice_after` shape: `step_twin` was inserted between `prev` and
    // `next`, origin untouched elsewhere — just unlink it.
    // `splice_before` shape: `step_twin` was inserted between `prev` and
    // `next`, and `next`'s origin was repointed to the raised copy that is
    // about to vanish — repoint it back to `step_twin`'s own origin (the
    // original vertex, which both share).
    if obj.half_edges[next].origin != obj.half_edges[step_twin].origin {
        let v_orig = obj.half_edges[step_twin].origin;
        obj.half_edges[next].origin = v_orig;
        obj.vertices[v_orig].outgoing = next;
    }
    obj.half_edges[prev].next = next;
    obj.half_edges[next].prev = prev;
    // The loop's anchor may be the half-edge being removed.
    let loop_id = obj.half_edges[step_twin].loop_id;
    if obj.loops[loop_id].first_half_edge == step_twin {
        obj.loops[loop_id].first_half_edge = next;
    }
    // `prev` (and `next`, in the splice_before shape) already have valid
    // `outgoing` half-edges that survive this removal — `step_twin` was
    // never anyone's recorded `outgoing` except possibly transiently, and
    // a quad wall's other three half-edges always include one starting at
    // each of `step_twin`'s endpoints.
    obj.half_edges.remove(step_twin);
}

/// The hybrid surgery behind `push_pull`'s coplanar-aware mode: walks
/// every boundary loop of the moved face, translating vertices in place where
/// every incident edge is transverse (the pre- behavior), and unwelding +
/// building a wall where an edge is coplanar (a `split_face` cut edge shared
/// with a sibling sub-face).
///
/// At a **junction** — a vertex where a coplanar edge meets a transverse one,
/// i.e. a cut endpoint `split_face` planted on the moved face's outer
/// boundary — the vertex is shared by the moved face, the sibling, and one
/// straddling transverse wall. It is unwelded: the moved face gets a raised
/// copy, while the sibling and a new "step" edge spliced into the straddling
/// wall's loop keep the original. The straddling wall thereby reshapes from a
/// quad into an L-shaped (still planar) polygon; its plane is refit from its
/// new boundary, never translated by hand (KERNEL_GUIDE "Traps").
///
/// Mirrors `extrude_sub_face`'s per-edge wall construction (`wa`/`wb`/`wc`/`wd`)
/// one coplanar edge at a time instead of over a whole imprinted sub-face, so
/// the wall's two "vertical" half-edges are shared either with the next
/// coplanar wall around an interior cut vertex (exactly as `extrude_sub_face`
/// shares them between consecutive walls), or with the spliced step inside a
/// straddling transverse wall at a junction.
///
/// Returns the newly created wall faces, or refuses with a typed
/// [`PushPullError`] (never partially mutates: the caller validates and swaps
/// only on success).
fn push_pull_build_walls(
    obj: &mut Object,
    face: FaceId,
    boundary_loops: &[LoopId],
    edge_kinds: &std::collections::BTreeMap<HalfEdgeId, BoundaryEdgeKind>,
    neighbor_faces: &[FaceId],
    sweep: Vec3,
) -> Result<Vec<FaceId>, PushPullError> {
    // A "wall edge" is any non-transverse boundary edge: a coplanar
    // `split_face` sibling (`dot ≈ 1`) or a slanted wedge/facet neighbor
    // (`0 < dot < 1`). Both unweld and grow a fresh quad wall — the
    // construction is identical; only the wall's resulting plane differs. A
    // transverse edge (`dot ≈ 0`) instead keeps its neighbor and extends it in
    // place. (Before the flat-face translate-and-build generalization this
    // path saw only coplanar edges; slanted ones stretched. Now they share
    // exactly one surgery.)
    let is_wall_edge = |h: &HalfEdgeId| {
        matches!(
            edge_kinds[h],
            BoundaryEdgeKind::Coplanar | BoundaryEdgeKind::Slanted
        )
    };
    // Snapshot each boundary loop's half-edges AND original vertices up front
    // — every later pass mutates origins/positions, so the un-raised vertex
    // at each position must be read once, before any of that happens.
    struct LoopWalk {
        /// Boundary half-edges of the moved face, in cycle order.
        hes: Vec<HalfEdgeId>,
        /// `verts[k]` is the ORIGINAL vertex at `hes[k]`'s origin.
        verts: Vec<VertexId>,
    }
    let walks: Vec<LoopWalk> = boundary_loops
        .iter()
        .map(|&loop_id| {
            let hes: Vec<HalfEdgeId> = obj.loop_half_edges(loop_id).collect();
            let verts: Vec<VertexId> = hes.iter().map(|&h| obj.half_edges[h].origin).collect();
            LoopWalk { hes, verts }
        })
        .collect();

    // --- Pass 1: classify each boundary vertex and create raised copies. ---
    // A vertex is "raised" (gets a fresh copy at +sweep; the original stays
    // put for whoever doesn't move) iff at least one of its two incident
    // boundary half-edges in the moved face's loop is Coplanar. A vertex with
    // both edges Transverse translates in place, exactly as pre-.
    //
    // A vertex the moved face's loops share (a hole touching the outer loop
    // or another hole at one point) is visited once per loop through it, and
    // the visits may disagree: a pure transverse corner of the outer loop
    // and a wall corner of the hole. Such a MIXED vertex is raised too; the
    // transverse neighbors at its pure corner follow the raised copy (they
    // stretch, exactly as at an unshared transverse corner), while the faces
    // on the hole's side keep the original.
    //
    // A shared vertex that is a wall corner in two of those loops (a hole
    // touching the outer loop where an outer edge beside it bounds a
    // coplanar or slanted neighbor, or two touching holes) would get one
    // vertical per loop: two edges between the vertex and its raised copy,
    // one straight segment held by four faces. No manifold object holds
    // that, so the sweep is refused before anything is built.
    let mut raise_at: std::collections::BTreeSet<VertexId> = std::collections::BTreeSet::new();
    let mut plain_at: std::collections::BTreeSet<VertexId> = std::collections::BTreeSet::new();
    for walk in &walks {
        let n = walk.hes.len();
        for k in 0..n {
            let h = walk.hes[k];
            let h_prev = walk.hes[(k + n - 1) % n];
            if is_wall_edge(&h) || is_wall_edge(&h_prev) {
                if !raise_at.insert(walk.verts[k]) {
                    return Err(PushPullError::NonManifoldResult);
                }
            } else {
                plain_at.insert(walk.verts[k]);
            }
        }
    }
    let mut raised: std::collections::BTreeMap<VertexId, VertexId> =
        std::collections::BTreeMap::new();
    // Copies minted in walk order, as before shared vertices existed.
    for walk in &walks {
        for &v in &walk.verts {
            if raise_at.contains(&v) && !raised.contains_key(&v) {
                let p = obj.vertices[v].position + sweep;
                let copy = obj.vertices.insert(Vertex {
                    position: p,
                    outgoing: HalfEdgeId::default(),
                });
                raised.insert(v, copy);
            }
        }
    }
    for &v in plain_at.difference(&raise_at) {
        // Pure transverse corner: translate in place (shared with the
        // transverse neighbor wall, which extends to follow it).
        obj.vertices[v].position = obj.vertices[v].position + sweep;
    }
    let mixed: std::collections::BTreeSet<VertexId> =
        plain_at.intersection(&raise_at).copied().collect();
    // At each pure corner of a mixed vertex, the neighbor half-edges leaving
    // it between the corner's two transverse edges, found by turning about
    // the vertex (twin of prev) from the incoming edge's twin to the
    // outgoing edge, before any origin is repointed.
    let mut followers: Vec<(HalfEdgeId, VertexId)> = Vec::new();
    for walk in &walks {
        let n = walk.hes.len();
        for k in 0..n {
            let v = walk.verts[k];
            let (h, h_prev) = (walk.hes[k], walk.hes[(k + n - 1) % n]);
            if !mixed.contains(&v) || is_wall_edge(&h) || is_wall_edge(&h_prev) {
                continue;
            }
            let mut g = obj.half_edges[h_prev]
                .twin
                .ok_or(PushPullError::NonManifoldResult)?;
            let mut steps_taken = 0;
            while g != h {
                followers.push((g, raised[&v]));
                g = obj.half_edges[obj.half_edges[g].prev]
                    .twin
                    .ok_or(PushPullError::NonManifoldResult)?;
                steps_taken += 1;
                if steps_taken > obj.half_edges.len() {
                    return Err(PushPullError::NonManifoldResult);
                }
            }
        }
    }

    // --- Pass 2: repoint the moved face's own boundary onto raised copies. ---
    // The original vertex keeps its identity (the sibling/wall still uses
    // it), so if its `outgoing` happened to be this now-repointed half-edge,
    // it must be repatched to something that still starts there — a sibling
    // or wall half-edge sharing the same original vertex always exists,
    // since a raised vertex is by definition shared with at least one other
    // face that did not move.
    for walk in &walks {
        let n = walk.hes.len();
        for (k, &h) in walk.hes.iter().enumerate() {
            let v_orig = walk.verts[k];
            if let Some(&v_raised) = raised.get(&v_orig) {
                if obj.vertices[v_orig].outgoing == h {
                    let h_prev = walk.hes[(k + n - 1) % n];
                    let fallback = obj.half_edges[h_prev]
                        .twin
                        .expect("watertight boundary edge");
                    obj.vertices[v_orig].outgoing = fallback;
                }
                obj.half_edges[h].origin = v_raised;
                obj.vertices[v_raised].outgoing = h;
            }
        }
    }

    // The transverse neighbors at a mixed vertex's pure corners follow the
    // raised copy; every vertex the repointing touched gets a live outgoing.
    for &(g, to) in &followers {
        obj.half_edges[g].origin = to;
    }
    for &v in &mixed {
        let copy = raised[&v];
        let out_of = |obj: &Object, x: VertexId| {
            obj.half_edges
                .iter()
                .find(|(_, he)| he.origin == x)
                .map(|(id, _)| id)
        };
        if let Some(o) = out_of(obj, v) {
            obj.vertices[v].outgoing = o;
        }
        if let Some(o) = out_of(obj, copy) {
            obj.vertices[copy].outgoing = o;
        }
    }

    // --- Pass 3: per junction (a raised vertex where a Transverse edge meets
    // a Coplanar one in the moved face's loop), splice a "step" half-edge
    // into the straddling transverse wall's loop, connecting the raised copy
    // to the original. Exactly one direction is created here — `down`
    // (raised -> original) if the junction sits at a Transverse half-edge's
    // ORIGIN, `up` (original -> raised) if it sits at its DESTINATION — the
    // opposite direction is the new coplanar wall's vertical (Pass 4), twinned
    // to this one.
    //
    // Reasoning (mirroring `extrude_sub_face`'s wb[k] <-> wd[k-1] sharing):
    // the wall's existing half-edge already agrees with the moved face on the
    // non-junction end (translated in place in Pass 1), so only the junction
    // end needs a new vertex spliced into the wall's loop.
    let mut steps: std::collections::BTreeMap<VertexId, StepEdges> =
        std::collections::BTreeMap::new();
    for walk in &walks {
        let n = walk.hes.len();
        for k in 0..n {
            let h = walk.hes[k];
            if !matches!(edge_kinds[&h], BoundaryEdgeKind::Transverse) {
                continue;
            }
            let twin_h = obj.half_edges[h].twin.expect("watertight boundary edge");
            let wall_loop = obj.half_edges[twin_h].loop_id;

            // Junction at `h`'s origin (walk.verts[k]): `twin_h`'s
            // DESTINATION is this vertex (twin_h runs dest_of_h -> origin_of_h).
            // Splice a `down` step (raised -> original) right after `twin_h`.
            // (Only where the loop turns from a wall edge onto this one: a
            // mixed vertex's pure corner has no junction, its neighbors
            // follow the raised copy.)
            let v = walk.verts[k];
            let h_prev = walk.hes[(k + n - 1) % n];
            let h_next = walk.hes[(k + 1) % n];
            if let Some(&v_raised) = raised.get(&v)
                && is_wall_edge(&h_prev)
                && steps.entry(v).or_default().down.is_none()
            {
                let step = match collinear_step_down(obj, twin_h, v, v_raised, sweep) {
                    Some(step) => step,
                    None => splice_after(obj, wall_loop, twin_h, v_raised, v),
                };
                steps.entry(v).or_default().down = Some(step);
            }
            // Junction at `h`'s destination (walk.verts[(k+1)%n]): `twin_h`'s
            // ORIGIN is this vertex. Splice an `up` step (original -> raised)
            // right before `twin_h`, then repoint `twin_h`'s origin to raised.
            let v_dest = walk.verts[(k + 1) % n];
            if let Some(&v_raised) = raised.get(&v_dest)
                && is_wall_edge(&h_next)
                && steps.entry(v_dest).or_default().up.is_none()
            {
                let step = match collinear_step_up(obj, twin_h, v_dest, v_raised, sweep) {
                    Some(step) => step,
                    None => splice_before(obj, wall_loop, twin_h, v_dest, v_raised),
                };
                steps.entry(v_dest).or_default().up = Some(step);
            }
        }
    }

    // --- Pass 4: build a wall along each Coplanar boundary edge, mirroring
    // `extrude_sub_face`'s per-edge construction. The two verticals at each
    // end either reuse a Pass-3 step (junction) or are created fresh here and
    // shared with the next coplanar wall around an interior cut vertex
    // (exactly as `extrude_sub_face`'s `wb[k]`/`wd[k-1]` share one).
    let shell = obj
        .shells
        .iter()
        .find(|(_, s)| s.faces.contains(&face))
        .map(|(id, _)| id)
        .expect("moved face belongs to a shell");
    let mut created_faces = Vec::new();
    for walk in &walks {
        let n = walk.hes.len();
        for k in 0..n {
            let h = walk.hes[k];
            if !is_wall_edge(&h) {
                continue;
            }
            let v_a = walk.verts[k]; // edge origin, original vertex
            let v_b = walk.verts[(k + 1) % n]; // edge dest, original vertex
            let va_raised = raised[&v_a];
            let vb_raised = raised[&v_b];
            let h_sub = h; // already repointed to va_raised by Pass 2
            let h_hole = obj.half_edges[h].twin.expect("watertight boundary edge");

            // `wb = down(v_a)` (va_raised -> v_a), this wall's own half-edge.
            // Its twin is `up(v_a)`: either Pass 3's junction splice, an
            // earlier Pass-4 wall's `wd` at this same interior-cut vertex, or
            // freshly created now (registered under `.down` for a later wall
            // to find as ITS `up(v_a)` partner).
            let wb = obj.new_half_edge(va_raised);
            match steps.entry(v_a).or_default().up.take() {
                Some(partner) => twin_half_edges(obj, wb, partner),
                None => steps.entry(v_a).or_default().down = Some(wb),
            }
            // `wd = up(v_b)` (v_b -> vb_raised), this wall's own half-edge.
            // Its twin is `down(v_b)`: Pass 3's junction splice, an earlier
            // Pass-4 wall's `wb` at this vertex, or created now.
            let wd = obj.new_half_edge(v_b);
            match steps.entry(v_b).or_default().down.take() {
                Some(partner) => twin_half_edges(obj, wd, partner),
                None => steps.entry(v_b).or_default().up = Some(wd),
            }

            let wface =
                build_coplanar_wall(obj, h_sub, h_hole, wb, wd, va_raised, vb_raised, v_a, v_b)?;
            obj.shells[shell].faces.push(wface);
            created_faces.push(wface);
        }
    }

    // --- Pass 5: refit planes. ---
    // Moved face.
    {
        refit_face_plane(obj, face)?;
    }
    // Every original neighbor face — transverse walls (extended or step-
    // reshaped) and the wall-edge siblings are all unaffected in count here;
    // `neighbor_faces` already excludes the moved face itself.
    for &nf in neighbor_faces {
        refit_face_plane(obj, nf)?;
    }

    Ok(created_faces)
}

/// Per-original-vertex bookkeeping for `push_pull_build_walls`'s unweld:
/// `down` is a half-edge `raised(v) -> v`; `up` is `v -> raised(v)`. Each is
/// filled by whichever pass (junction splice, or an earlier coplanar wall at
/// an interior cut vertex) creates that direction first; the next consumer
/// twins against it instead of creating a duplicate.
#[derive(Default)]
struct StepEdges {
    down: Option<HalfEdgeId>,
    up: Option<HalfEdgeId>,
}

impl Object {
    /// A bare half-edge with `origin` set and everything else left as a
    /// placeholder, for callers that wire `next`/`prev`/`loop_id`/`edge`/`twin`
    /// themselves afterward (mirrors the `mk` closure in `extrude_sub_face`).
    fn new_half_edge(&mut self, origin: VertexId) -> HalfEdgeId {
        self.half_edges.insert(HalfEdge {
            origin,
            twin: None,
            next: HalfEdgeId::default(),
            prev: HalfEdgeId::default(),
            edge: EdgeId::default(),
            loop_id: LoopId::default(),
        })
    }
}

/// A face ring's plane: the Newell fit, or on an imported object the small
/// ring the file format accepts (D-70), so an edit next to a sub-micron
/// facet a union left does not refuse it as degenerate.
fn ring_plane(obj: &Object, ring: &[Point3]) -> Result<Plane, crate::math::MathError> {
    Plane::from_polygon(ring).or_else(|e| {
        if obj.planarity_tol > tol::PLANE_DIST {
            crate::serialize::outer_ring_plane(ring, true)
        } else {
            Err(e)
        }
    })
}

/// The first face other than `moved` that touches any of `vertices` and
/// whose loops no longer lie on its stored plane (within the object's
/// planarity tolerance), or `None` when every such face is still flat.
fn face_bent_at_vertices(
    obj: &Object,
    vertices: &std::collections::BTreeSet<VertexId>,
    moved: FaceId,
) -> Option<FaceId> {
    let mut seen = std::collections::BTreeSet::new();
    for (_, h) in obj.half_edges.iter() {
        if !vertices.contains(&h.origin) {
            continue;
        }
        let fid = obj.loops[h.loop_id].face;
        if fid == moved || !seen.insert(fid) {
            continue;
        }
        let f = &obj.faces[fid];
        let bent = std::iter::once(f.outer_loop)
            .chain(f.inner_loops.iter().copied())
            .flat_map(|l| obj.loop_positions(l))
            .any(|p| f.plane.signed_distance(p).abs() > obj.planarity_tol);
        if bent {
            return Some(fid);
        }
    }
    None
}

/// Refits `face`'s plane from its current outer loop, refusing the two
/// silent in-plane corruptions a vertex translation can produce: a boundary
/// that self-intersects (the face folded over itself laterally), and a
/// winding whose Newell normal flipped against the face's previous
/// orientation (net signed area crossed zero). Both keep every vertex on the
/// plane and every twin consistent, so the final validator backstop cannot
/// see them — this refit is the only place they are observable.
fn refit_face_plane(obj: &mut Object, face: FaceId) -> Result<(), PushPullError> {
    let outer_loop = obj.faces[face].outer_loop;
    let pts: Vec<Point3> = obj.loop_positions(outer_loop).collect();
    if !polygon_is_simple(&pts) {
        return Err(PushPullError::NonManifoldResult);
    }
    let hole_pts: Vec<Point3> = obj.faces[face]
        .inner_loops
        .iter()
        .flat_map(|&l| obj.loop_positions(l))
        .collect();
    let new_plane = crate::serialize::own_ring_plane(&pts, &hole_pts, obj.planarity_tol)
        .map_err(|_| PushPullError::NonManifoldResult)?;
    if new_plane.normal().dot(obj.faces[face].plane.normal()) <= 0.0 {
        return Err(PushPullError::NonManifoldResult);
    }
    // Inner loops must stay inside the (possibly reshaped) outer boundary: a
    // translation that swings a boundary edge across an imprinted ring
    // leaves the ring poking outside its face — planar and twin-consistent,
    // and fatal to the ring's own inverses. The test is the validator's own
    // containment rule (no crossing, no stretch of a hole edge outside;
    // point contacts allowed: a vertex both rings hold, a vertex of one on
    // an edge of the other), with no hole edge running along an outer edge.
    let graze = obj.planarity_tol.max(tol::POINT_MERGE);
    for &il in &obj.faces[face].inner_loops {
        let hole: Vec<Point3> = obj.loop_positions(il).collect();
        if hole_leaves_outer(&pts, &hole, new_plane.normal(), graze, false)
            || hole.iter().any(|&hp| {
                !point_inside_polygon(hp, &pts, new_plane.normal()) && !near_ring(hp, &pts, graze)
            })
        {
            return Err(PushPullError::NonManifoldResult);
        }
    }
    obj.faces[face].plane = new_plane;
    Ok(())
}

/// Validates the RESULT of a translate-and-build sweep
/// ([`push_pull_build_walls`]), reusing the sweep-validity checks the earlier
/// stretch path introduced: no zero-length boundary edge, every reshaped or
/// created face boundary well-formed ([`check_face_boundary`]), no face
/// interpenetration ([`faces_improperly_contact`]), and no disjoint shell
/// engulfed by the swept prism.
///
/// Together these BOUND the sweep by geometric validity, which is the whole
/// asymmetry the flat-face push/pull ruling asks for:
/// - An **outward pull** erects a prism of fresh material on the face; on a
///   convex-enough solid the moved face travels away from the fixed structure
///   and the new walls are non-degenerate, so every check passes and the pull
///   is unbounded regardless of neighbor angle. (The interpenetration and
///   engulfment checks still fire if a pull's walls would reach into a distant
///   part of a non-convex solid — a real self-intersection, refused typed.)
/// - An **inward push** refuses typed the instant the moved face conflicts
///   with the fixed structure it is pushed into — for a wedge's slant face the
///   very first infinitesimal push drives the moved face across a fixed
///   neighbor's interior, so it cannot be pushed in at all; the exact limit is
///   derived here, never hardcoded.
///
/// The object is inspected, never mutated (the caller commits only on `Ok`).
fn validate_sweep_result(
    obj: &Object,
    face: FaceId,
    orig_plane: Plane,
    old_outer: &[Point3],
    old_holes: &[Vec<Point3>],
    created_faces: &[FaceId],
    distance: f64,
) -> Result<(), PushPullError> {
    let normal = orig_plane.normal();

    // Touched = the moved face, the walls just erected, and every face still
    // adjacent to the moved face (the transverse neighbors reshaped by spliced
    // junction steps). These hold all the geometry the sweep created or moved;
    // the fixed neighbors beyond the new walls never moved.
    let mut touched: std::collections::BTreeSet<FaceId> = created_faces.iter().copied().collect();
    touched.insert(face);
    for lid in std::iter::once(obj.faces[face].outer_loop)
        .chain(obj.faces[face].inner_loops.iter().copied())
    {
        for h in obj.loop_half_edges(lid) {
            if let Some(t) = obj.half_edges[h].twin {
                touched.insert(obj.loops[obj.half_edges[t].loop_id].face);
            }
        }
    }

    // Zero-length boundary edges are the collapse signature (a wall or the
    // moved face itself pushed flat): positions merge while the half-edge
    // structure still holds distinct vertices, which the validator cannot see.
    for &tf in &touched {
        let loops: Vec<LoopId> = std::iter::once(obj.faces[tf].outer_loop)
            .chain(obj.faces[tf].inner_loops.iter().copied())
            .collect();
        for lid in loops {
            let pts: Vec<Point3> = obj.loop_positions(lid).collect();
            for (i, &pt) in pts.iter().enumerate() {
                if pt.approx_eq(pts[(i + 1) % pts.len()], tol::POINT_MERGE) {
                    return Err(PushPullError::NonManifoldResult);
                }
            }
        }
    }

    // The pushed-past-flat family (a self-intersecting boundary, a flipped
    // Newell normal, an escaped or overlapping hole ring) on every touched
    // face. A degenerate wall (from_polygon fails) is refused here too.
    for &tf in &touched {
        check_face_boundary(obj, tf)?;
    }

    // Interpenetration guard (DEVELOPMENT.md rule 4). Any touched face
    // contacting another face of the object away from the elements they
    // legitimately share (common vertices, twin edges) is a self-intersection
    // that stays planar and twin-consistent — invisible to the structural
    // validator, observable only here. This is what stops an inward push the
    // moment the moved face crosses a fixed neighbor.
    let all_faces: Vec<FaceId> = obj.faces.keys().collect();
    for &t in &touched {
        for &g in &all_faces {
            if g == t || (touched.contains(&g) && g <= t) {
                continue;
            }
            if faces_improperly_contact(obj, t, g) {
                return Err(PushPullError::NonManifoldResult);
            }
        }
    }

    // Engulfment guard: interpenetration cannot see a small disjoint shell the
    // moved face sweeps cleanly PAST — afterwards nothing intersects, but the
    // shell sits inside newly claimed material. The moved face translated
    // rigidly, so the swept region is the prism bounded by the original and
    // translated planes and, laterally, by the face's old/new footprints. Any
    // vertex of geometry uninvolved in the sweep that lands strictly inside
    // that prism was swept over: refuse. (Touched faces' own vertices are
    // exempt — they legitimately occupy the band.)
    let touched_verts: std::collections::BTreeSet<VertexId> = touched
        .iter()
        .flat_map(|&tf| {
            std::iter::once(obj.faces[tf].outer_loop)
                .chain(obj.faces[tf].inner_loops.iter().copied())
                .collect::<Vec<_>>()
        })
        .flat_map(|lid| obj.loop_half_edges(lid).collect::<Vec<_>>())
        .map(|h| obj.half_edges[h].origin)
        .collect();
    let new_outer: Vec<Point3> = obj.loop_positions(obj.faces[face].outer_loop).collect();
    let new_holes: Vec<Vec<Point3>> = obj.faces[face]
        .inner_loops
        .iter()
        .map(|&il| obj.loop_positions(il).collect())
        .collect();
    let inside_footprint = |p: Point3, outer: &[Point3], holes: &[Vec<Point3>]| {
        point_inside_polygon(p, outer, normal)
            && !holes.iter().any(|h| point_inside_polygon(p, h, normal))
    };
    for (vid, vtx) in &obj.vertices {
        if touched_verts.contains(&vid) {
            continue;
        }
        let sd = orig_plane.signed_distance(vtx.position);
        let in_band = if distance > 0.0 {
            sd > tol::POINT_MERGE && sd < distance - tol::POINT_MERGE
        } else {
            sd < -tol::POINT_MERGE && sd > distance + tol::POINT_MERGE
        };
        if in_band
            && (inside_footprint(vtx.position, old_outer, old_holes)
                || inside_footprint(vtx.position, &new_outer, &new_holes))
        {
            return Err(PushPullError::NonManifoldResult);
        }
    }

    Ok(())
}

/// The axis of revolution recovered from a drawn-circle Follow Me path
/// (the follow-me design §9): the line through the circle's `center`
/// along `dir` (the path plane normal). Transporting a radial profile around
/// such a path is a revolution about this axis, so a profile vertex on the
/// axis is a POLE — the miter transport fixes it across every station.
#[derive(Clone, Copy)]
struct PoleAxis {
    center: Point3,
    dir: Vec3,
}

impl PoleAxis {
    /// Perpendicular distance from `p` to the axis line.
    fn distance(&self, p: Point3) -> f64 {
        let d = p - self.center;
        (d - self.dir * d.dot(self.dir)).length()
    }
}

/// How far past corner `pts[corner]` along its outgoing leg the joint's
/// miter plane reaches: the largest component along the outgoing direction
/// of the profile ring carried (as the sweep carries it, along each leg
/// onto each joint's bisector plane) to that corner, measured from the
/// corner. An end cap placed nearer the corner than this sits behind part
/// of the ring. Zero when the corner is straight or the path is degenerate.
///
/// `turn` is a generated sweep's `(angle, scale, pivot)` at the corner: the
/// corner ring is turned and scaled about the carried pivot exactly as
/// `assemble_twisted_sweep` builds it (in the section square to the
/// incoming leg, then carried back onto the miter plane along that leg),
/// so the span is the reach of the ring the sweep really places there.
/// The span is never less than the untransformed carried ring's reach,
/// which is what the advance check reads: a stop either one would refuse
/// ends at the corner.
fn miter_span_at(
    pts: &[Point3],
    corner: usize,
    profile: &Profile,
    turn: Option<(f64, f64, Point3)>,
) -> f64 {
    let mut ring: Vec<Point3> = profile
        .outer()
        .iter()
        .chain(profile.holes().iter().flatten())
        .copied()
        .collect();
    // The pivot rides along as one more carrier (the last).
    if let Some((_, _, pivot)) = turn {
        ring.push(pivot);
    }
    // Legs in order, skipping zero-length ones (a corner seam's wedge wrap).
    // Leg `j` runs `pts[j] → pts[j + 1]`, wrapping to `pts[0]` past the end:
    // a closed path's last corner `pts[n - 1]` leaves on the wrap leg back
    // to its seam, and without that leg its span would read as zero.
    let n = pts.len();
    let mut dirs: Vec<(usize, Vec3)> = Vec::new();
    for j in 0..=corner.min(n - 1) {
        if let Ok(d) = (pts[(j + 1) % n] - pts[j]).normalized() {
            dirs.push((j, d));
        }
    }
    let mut span = 0.0f64;
    for w in dirs.windows(2) {
        let ((_, d_in), (j, d_out)) = (w[0], w[1]);
        let Ok(bis) = (d_in + d_out).normalized() else {
            return 0.0;
        };
        let Ok(miter) = Plane::from_point_normal(pts[j], bis) else {
            return 0.0;
        };
        let denom = d_in.dot(bis);
        if denom.abs() <= tol::NORMALIZE_MIN_LENGTH {
            return 0.0;
        }
        for v in ring.iter_mut() {
            *v = *v + d_in * (-miter.signed_distance(*v) / denom);
        }
        if j == corner {
            let placed: Vec<Point3> = match turn {
                None => ring.clone(),
                Some((angle, scale, _)) => {
                    let c = ring.pop().unwrap_or(pts[j]);
                    let axis = if bis.dot(d_in) < 0.0 { -bis } else { bis };
                    ring.iter()
                        .map(|&p| {
                            let square = p - d_in * (p - c).dot(d_in);
                            let r = crate::station::rotate_about(square, c, d_in, angle);
                            let r = c + (r - c) * scale;
                            r - d_in * ((r - c).dot(axis) / d_in.dot(axis))
                        })
                        .collect()
                }
            };
            // The advance check reads the carried ring before any turn or
            // scale, so a stop it would refuse snaps too: the span is the
            // farther of the two reaches.
            let ring_len = placed.len();
            span = placed
                .iter()
                .chain(ring.iter().take(ring_len))
                .map(|&v| (v - pts[j]).dot(d_out))
                .fold(0.0f64, f64::max);
        }
    }
    span
}

/// `path` without its STRAIGHT vertices: a vertex lying on the segment
/// between its two neighbors (within [`tol::POINT_MERGE`]), where the path
/// runs straight on, and whose two segments carry no curve attribution.
/// Such a vertex is no corner — a face's rim gets one wherever an imprint
/// ends on it — and the path through it is the same line either way, so
/// sweeping the merged segment is reading the path, not repairing it.
/// As a station inside a corner's miter span it is not harmless: it
/// splits a side in two, so a corner seam or a profile wider than the
/// short piece reads as folding where the sweep runs straight (#75).
/// Attributed segments are left as they are (their tangents are measured
/// against the drawn curve, and a facet chord is never collinear with its
/// curve neighbor). An open path's ends always stay; a closed path's wrap
/// vertex is tested like any other. `path_curves` is kept per segment
/// (empty stays empty).
fn drop_straight_path_vertices(
    path: &[Point3],
    closed: bool,
    path_curves: &[Option<crate::sketch::CurveGeom>],
) -> (Vec<Point3>, Vec<Option<crate::sketch::CurveGeom>>) {
    let mut pts = path.to_vec();
    let mut curves = path_curves.to_vec();
    let attributed = !curves.is_empty();
    let min = if closed { 3 } else { 2 };
    // Segment `i - 1` arrives at vertex `i`, segment `i` leaves it.
    let straight_at = |pts: &[Point3], curves: &[Option<crate::sketch::CurveGeom>], i: usize| {
        let n = pts.len();
        let prev = (i + n - 1) % n;
        if attributed && (curves[prev].is_some() || curves[i].is_some()) {
            return false;
        }
        let (a, v, b) = (pts[prev], pts[i], pts[(i + 1) % n]);
        let ab = b - a;
        let len2 = ab.length_squared();
        if len2 <= tol::POINT_MERGE * tol::POINT_MERGE
            || v.approx_eq(a, tol::POINT_MERGE)
            || v.approx_eq(b, tol::POINT_MERGE)
        {
            return false;
        }
        let t = (v - a).dot(ab) / len2;
        t > 0.0 && t < 1.0 && (a + ab * t).approx_eq(v, tol::POINT_MERGE)
    };
    // One removal at a time, rescanning: dropping a vertex changes its
    // neighbors' segments. Paths are short and straight runs rare.
    loop {
        let n = pts.len();
        if n <= min {
            break;
        }
        let interior = if closed { 0..n } else { 1..n - 1 };
        let Some(i) = interior
            .into_iter()
            .find(|&i| straight_at(&pts, &curves, i))
        else {
            break;
        };
        pts.remove(i);
        if attributed {
            // The merged segment (prev → next) keeps segment `i - 1`'s
            // slot; both were unattributed.
            curves.remove(i);
        }
    }
    (pts, curves)
}

/// Recovers the revolution axis when `path` is a single drawn CIRCLE — every
/// segment carrying the SAME analytic [`CurveGeom`] (one center and radius,
/// within tolerance), closed and planar. Only then is the miter transport a
/// clean revolution about the circle's center axis, where an on-axis profile
/// vertex closes a manifold pole; on any other closed loop the would-be pole
/// is carried off the axis and the sweep still refuses (design §9). Returns
/// `None` for an open, unattributed, or multi-circle path.
fn circular_path_axis(
    path: &[Point3],
    path_curves: &[Option<crate::sketch::CurveGeom>],
    closed: bool,
) -> Option<PoleAxis> {
    if !closed || path.len() < 3 || path_curves.len() != path.len() {
        return None;
    }
    let first = path_curves[0]?;
    if !first.radius.is_finite() || first.radius <= tol::POINT_MERGE {
        return None;
    }
    for c in path_curves {
        let g = (*c)?;
        if !g.center.approx_eq(first.center, tol::POINT_MERGE)
            || (g.radius - first.radius).abs() > tol::POINT_MERGE
        {
            return None;
        }
    }
    let dir = Plane::from_polygon(path).ok()?.normal();
    Some(PoleAxis {
        center: first.center,
        dir,
    })
}

/// Auto-orientation's fold (design §2c): the minimal rigid rotation that
/// lands the profile plane's normal on the path tangent at the path's
/// nearest approach to the profile, hinged on the CREASE — the line in the
/// profile plane through the projection of that nearest point, along
/// `normal × tangent`. A flat flap touching the path folds up hinged where
/// it touches; a detached profile folds about the crease nearest the path
/// and the carry (design §2a) then re-attaches it.
///
/// When the nearest segment carries a [`CurveGeom`], the tangent and
/// nearest point are taken from the ANALYTIC circle, not the chord — the
/// folded plane then contains the circle's center exactly (the
/// `(center − Q) · tangent = 0` identity), which the radial anchor's
/// 1e-9 gates demand; a chord-based fold would miss by the facet sagitta
/// and still refuse.
///
/// Returns `None` when no fold can help: a degenerate path, a normal
/// already parallel to the tangent (the refusal was not about
/// orientation), or a rebuild the [`Profile`] validator refuses.
fn orient_profile_to_path(
    profile: &Profile,
    path: &[Point3],
    closed: bool,
    path_curves: &[Option<crate::sketch::CurveGeom>],
) -> Option<Profile> {
    let plane = profile.plane();
    let n = plane.normal();
    let outer = profile.outer();
    if path.len() < 2 || outer.is_empty() {
        return None;
    }
    let centroid = {
        let mut acc = Vec3::ZERO;
        for p in outer {
            acc = acc + p.to_vec();
        }
        Point3::ORIGIN + acc / outer.len() as f64
    };

    // Nearest CANDIDATE band of the path to the profile centroid, wrap
    // included for a closed path. The candidate set must match what
    // `from_follow_me_impl`'s own anchor test can actually re-validate after
    // the fold, or the retry silently reproduces the original refusal:
    //  - CLOSED path: the anchor scan tests every segment, so every band is
    //    a fair candidate here too.
    //  - OPEN path: the anchor scan only ever attaches at the path's two
    //    ENDS (design §2a) — an interior band's own tangent has no bearing
    //    on either end's perpendicularity, so folding onto one leaves the
    //    retry checking the same two ends against an orientation the fold
    //    never touched. Restricting the search to the two end bands makes
    //    the fold's target congruent with what the retry actually re-tests,
    //    so it succeeds exactly when a fold legitimately can.
    let bands = if closed { path.len() } else { path.len() - 1 };
    let candidates: Vec<usize> = if closed {
        (0..bands).collect()
    } else {
        // A single-band open path has one candidate, counted once.
        let mut ks = vec![0];
        if bands > 1 {
            ks.push(bands - 1);
        }
        ks
    };
    let mut best: Option<(f64, usize, Point3, Vec3)> = None;
    for k in candidates {
        let a = path[k];
        let b = path[(k + 1) % path.len()];
        let ab = b - a;
        let len2 = ab.length_squared();
        if len2 <= tol::POINT_MERGE * tol::POINT_MERGE {
            continue;
        }
        let t = ((centroid - a).dot(ab) / len2).clamp(0.0, 1.0);
        let q = a + ab * t;
        let d2 = (centroid - q).length_squared();
        if best.is_none_or(|(bd, ..)| d2 < bd) {
            let dir = (ab / len2.sqrt()).normalized().ok()?;
            best = Some((d2, k, q, dir));
        }
    }
    let (_, k, mut q, mut tangent) = best?;

    // Analytic upgrade for an attributed nearest segment: Q on the drawn
    // circle at the centroid's own radial, T the exact tangent there. The
    // folded plane must contain the circle's CENTER (the radial family),
    // which constrains the hinge below.
    let mut center = None;
    if let Some(g) = path_curves.get(k).copied().flatten() {
        let a = path[k];
        if let Ok(curve_normal) = tangent.cross(a - g.center).normalized() {
            let off = centroid - g.center;
            let in_plane = off - curve_normal * off.dot(curve_normal);
            if let Ok(radial) = in_plane.normalized()
                && let Ok(t_exact) = curve_normal.cross(radial).normalized()
            {
                q = g.center + radial * g.radius;
                center = Some(g.center);
                // Keep the chord's sense so the fold sign is stable.
                tangent = if t_exact.dot(tangent) >= 0.0 {
                    t_exact
                } else {
                    -t_exact
                };
            }
        }
    }

    // Minimal rotation n → ±tangent about the crease.
    let target = if n.dot(tangent) >= 0.0 {
        tangent
    } else {
        -tangent
    };
    let cos = n.dot(target).clamp(-1.0, 1.0);
    if cos >= 1.0 - tol::NORMAL_DIRECTION {
        // Orientation is already perpendicular. For a plain path the
        // refusal was not about orientation and no fold can help; on an
        // attributed circle the plane may still be perpendicular-but-
        // OFF-CENTER — a pure slide along the normal onto the radial
        // plane through the center is the minimal rigid fix.
        let c = center?;
        let shift = n * plane.signed_distance(c);
        return rebuild_profile(profile, n, |p| p + shift);
    }
    // Fold about the crease through the projection of Q onto the profile
    // plane — local to where the profile sits, so a touching flap hinges
    // where it touches. For an attributed circle, follow the fold with a
    // translation along the folded normal by whatever residual the local
    // hinge left, landing the plane EXACTLY on the circle's center (the
    // radial family's gate is 1e-9); the residual is zero for a
    // perpendicular fold and grows only as the fold shrinks, degenerating
    // smoothly into the pure slide above.
    let axis = n.cross(target).normalized().ok()?;
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let hinge = q + n * -plane.signed_distance(q);
    let rotate = move |p: Point3| -> Point3 {
        let v = p - hinge;
        hinge + v * cos + axis.cross(v) * sin + axis * (axis.dot(v) * (1.0 - cos))
    };
    let shift = match center {
        Some(c) => target * -((rotate(outer[0]) - c).dot(target)),
        None => Vec3::ZERO,
    };
    rebuild_profile(profile, target, move |p| rotate(p) + shift)
}

/// Restates the points a refusal names on a `moved` copy of a profile as the
/// matching points of the profile as `drawn`. [`rebuild_profile`] keeps the
/// vertex order, so the two correspond by index.
fn name_drawn_points(error: FollowMeError, moved: &Profile, drawn: &Profile) -> FollowMeError {
    match error {
        FollowMeError::ProfileCrossesAxis { points } => {
            let drawn_at = |p: Point3| {
                let i = moved.outer().iter().position(|&q| q == p)?;
                drawn.outer().get(i).copied()
            };
            FollowMeError::ProfileCrossesAxis {
                points: points.and_then(|[a, b]| Some([drawn_at(a)?, drawn_at(b)?])),
            }
        }
        other => other,
    }
}

/// The profile carried along the straight of a tangent joint it sits on,
/// to that straight's midpoint: a translation along the profile normal,
/// since the straight is square to the profile plane. A tangent joint here
/// is a path vertex on the profile plane between a straight square to the
/// plane and a curve-attributed segment. The joint nearest the profile's
/// centroid is used; `None` when the profile sits on no such joint.
fn carry_off_tangent_joint(
    profile: &Profile,
    path: &[Point3],
    path_curves: &[Option<crate::sketch::CurveGeom>],
) -> Option<Profile> {
    let plane = profile.plane();
    let n = plane.normal();
    let m = path.len();
    let curve = |j: usize| path_curves.get(j).copied().flatten();
    let outer = profile.outer();
    let centroid = Point3::ORIGIN
        + outer.iter().fold(Vec3::ZERO, |acc, p| acc + p.to_vec()) / outer.len() as f64;
    let mut best: Option<(f64, Vec3)> = None;
    for j in 0..m {
        if curve(j).is_some() {
            continue;
        }
        let (a, b) = (path[j], path[(j + 1) % m]);
        let Ok(dir) = (b - a).normalized() else {
            continue;
        };
        if n.dot(dir).abs() < 1.0 - tol::NORMAL_DIRECTION {
            continue;
        }
        let mid = a + (b - a) * 0.5;
        // (joint, the segment across it from this straight)
        for (joint, across) in [(a, (j + m - 1) % m), (b, (j + 1) % m)] {
            if plane.signed_distance(joint).abs() > tol::POINT_MERGE || curve(across).is_none() {
                continue;
            }
            let d2 = (joint - centroid).length_squared();
            if best.is_none_or(|(bd, _)| d2 < bd) {
                best = Some((d2, n * n.dot(mid - joint)));
            }
        }
    }
    let (_, shift) = best?;
    rebuild_profile(profile, n, |p| p + shift)
}

/// Rebuilds a [`Profile`] under a rigid point map with a known resulting
/// plane `normal`, carrying every [`CurveGeom`] attribution through the
/// same map. `None` when the rebuilt boundary fails [`Profile::new`]'s
/// validation (it should not — the map is rigid).
fn rebuild_profile(
    profile: &Profile,
    normal: Vec3,
    map: impl Fn(Point3) -> Point3,
) -> Option<Profile> {
    let outer_r: Vec<Point3> = profile.outer().iter().map(|&p| map(p)).collect();
    let holes_r: Vec<Vec<Point3>> = profile
        .holes()
        .iter()
        .map(|h| h.iter().map(|&p| map(p)).collect())
        .collect();
    let new_plane = Plane::from_point_normal(outer_r[0], normal).ok()?;
    let mut rebuilt = Profile::new(new_plane, outer_r, holes_r).ok()?;
    let map_curve = |g: crate::sketch::CurveGeom| crate::sketch::CurveGeom {
        center: map(g.center),
        radius: g.radius,
    };
    let outer_curves: Vec<Option<crate::sketch::CurveGeom>> = (0..profile.outer().len())
        .map(|i| profile.outer_curve(i).map(map_curve))
        .collect();
    let hole_curves: Vec<Vec<Option<crate::sketch::CurveGeom>>> = profile
        .holes()
        .iter()
        .enumerate()
        .map(|(hi, h)| {
            (0..h.len())
                .map(|i| profile.hole_curve(hi, i).map(map_curve))
                .collect()
        })
        .collect();
    rebuilt.set_curve_attribution(outer_curves, hole_curves);
    Some(rebuilt)
}

/// Marks the given global-position-index pairs SOFT on a freshly built
/// object's edges (design §7b). Pairs must be vertex-index pairs of edges
/// that exist; a pair whose edge is absent (a wall the assembly suppressed)
/// is skipped silently — the mark is cosmetic-honest, never structural.
fn mark_soft_edges(obj: &mut Object, soft_pairs: &[(usize, usize)]) {
    if soft_pairs.is_empty() {
        return;
    }
    let vids: Vec<crate::ids::VertexId> = obj.vertices().keys().collect();
    let mut by_pair: std::collections::BTreeMap<
        (crate::ids::VertexId, crate::ids::VertexId),
        crate::ids::EdgeId,
    > = std::collections::BTreeMap::new();
    for (eid, e) in obj.edges() {
        let he = &obj.half_edges()[e.half_edge];
        let a = he.origin;
        let b = match e.twin_half_edge {
            Some(t) => obj.half_edges()[t].origin,
            None => obj.half_edges()[he.next].origin,
        };
        let key = if a < b { (a, b) } else { (b, a) };
        by_pair.insert(key, eid);
    }
    for &(gi, gj) in soft_pairs {
        let (Some(&va), Some(&vb)) = (vids.get(gi), vids.get(gj)) else {
            continue;
        };
        let key = if va < vb { (va, vb) } else { (vb, va) };
        if let Some(&eid) = by_pair.get(&key) {
            obj.edges[eid].soft = true;
        }
    }
}

/// Whether `plane` contains the revolution `axis` line: the profile is radial
/// (its normal perpendicular to the axis, the axis point on the plane). Only
/// a radial profile can reach the axis to form a pole (design §9).
fn profile_plane_contains_axis(plane: Plane, axis: &PoleAxis) -> bool {
    plane.normal().dot(axis.dir).abs() <= tol::NORMAL_DIRECTION
        && plane.signed_distance(axis.center).abs() <= tol::PLANE_DIST
}

/// Whether `profile`'s outer boundary is a single analytic circle centered on
/// the revolution `axis` (design §9.2). This is the exact, deterministic test
/// for "splitting the crossing profile is FAITHFUL": a circle centered on the
/// axis is mirror-symmetric about it and crosses it at exactly two points, so
/// revolving one half is lossless (the discarded half is the mirror) and the
/// result is a single sphere.
///
/// The attribution is **not trusted**: the public Sketch API stamps every
/// segment added under an open curve bracket with that bracket's `CurveGeom`,
/// on the circle or not, so a mislabeled profile (real facets plus a detour
/// out to an off-circle lump) reports one center and radius for every edge
/// while not being a circle at all. So this re-verifies the geometry against
/// the claim, exactly as [`cylinder_claim_holds`] re-verifies a `SurfaceRef`
/// (map-or-drop): the attribution must be consistent, its center on the axis,
/// AND every boundary vertex must sit AT the radius from that center. This is
/// phase-independent — an off-phase circle's facet vertices genuinely lie on
/// the circle, so it passes, which is why vertex-ON-circle is the right test
/// where vertex-mirror-symmetry was not.
fn outer_is_axis_centered_circle(profile: &Profile, axis: &PoleAxis) -> bool {
    let outer = profile.outer();
    let m = outer.len();
    if m < 3 {
        return false;
    }
    let Some(g0) = profile.outer_curve(0) else {
        return false;
    };
    if !g0.radius.is_finite()
        || g0.radius <= tol::POINT_MERGE
        || axis.distance(g0.center) > tol::POINT_MERGE
    {
        return false;
    }
    let attribution_consistent = (0..m).all(|k| {
        matches!(profile.outer_curve(k), Some(g)
            if g.center.approx_eq(g0.center, tol::POINT_MERGE)
                && (g.radius - g0.radius).abs() <= tol::POINT_MERGE)
    });
    let vertices_on_circle = outer
        .iter()
        .all(|&p| ((p - g0.center).length() - g0.radius).abs() <= tol::PLANE_DIST);
    attribution_consistent && vertices_on_circle
}

/// Splits a profile that CROSSES the revolution axis into the one-sided half
/// whose diameter lies on the axis (design §9), so the sweep revolves ONE side
/// 360° (a single shell) instead of both (a double cover). Returns:
/// - `Ok(None)` when the profile does not cross — entirely on one side, or only
///   touching the axis — so no split is needed (the pole assembly handles a
///   touching profile; a clear-of-axis one makes a torus).
/// - `Ok(Some(half))` when the crossing is FAITHFUL to split: the outer
///   boundary is an analytic circle centered on the axis, so the two halves
///   are mirror images and discarding one is lossless (the sphere). The kept
///   half is CCW about the profile normal, attribution dropped (its split
///   walls export as honest facets).
/// - `Err(ProfileCrossesAxis)` for any OTHER crossing — an asymmetric
///   silhouette (revolving one half would silently drop the geometry the user
///   drew on the other), a multi-lobe crossing (whose split would sever into
///   disjoint shells), an off-center circle, or a holed profile. Refused
///   typed, document untouched — never split, truncated, or disconnected
///   (rule 4, upholding §9.2's own promise).
fn split_profile_for_pole(
    profile: &Profile,
    axis: &PoleAxis,
) -> Result<Option<Profile>, FollowMeError> {
    let plane = profile.plane();
    let n = plane.normal();
    let Ok(radial) = axis.dir.cross(n).normalized() else {
        return Ok(None); // axis parallel to the profile normal: not radial.
    };
    let outer = profile.outer();
    let radial_of = |p: Point3| (p - axis.center).dot(radial);
    let mut min_r = f64::INFINITY;
    let mut max_r = f64::NEG_INFINITY;
    for &p in outer {
        let v = radial_of(p);
        min_r = min_r.min(v);
        max_r = max_r.max(v);
    }
    // Not a crossing: entirely on one side, or merely touching the axis.
    if min_r >= -tol::POINT_MERGE || max_r <= tol::POINT_MERGE {
        return Ok(None);
    }
    // A crossing may be split ONLY when doing so is faithful — a lossless,
    // single-shell revolve of one mirror-image half. The exact criterion is an
    // axis-centered analytic circle (the sphere). Anything else is refused,
    // never split (a dropped lobe / disjoint shells are worse than a clean
    // refusal, rule 4).
    if !profile.holes().is_empty() || !outer_is_axis_centered_circle(profile, axis) {
        let farthest = |value: f64| outer.iter().copied().find(|&p| radial_of(p) == value);
        return Err(FollowMeError::ProfileCrossesAxis {
            points: farthest(min_r).zip(farthest(max_r)).map(|(a, b)| [a, b]),
        });
    }
    // Sutherland–Hodgman clip to the +radial half-plane, inserting the two
    // axis crossings as poles. A circle centered on the axis is symmetric, so
    // the +radial half is a deterministic, lossless choice (rule 7).
    let m = outer.len();
    let mut half: Vec<Point3> = Vec::with_capacity(m + 2);
    for k in 0..m {
        let cur = outer[k];
        let nxt = outer[(k + 1) % m];
        let sc = radial_of(cur);
        let sn = radial_of(nxt);
        let cur_in = sc >= -tol::POINT_MERGE;
        let nxt_in = sn >= -tol::POINT_MERGE;
        if nxt_in {
            if !cur_in {
                half.push(cur + (nxt - cur) * (sc / (sc - sn)));
            }
            half.push(nxt);
        } else if cur_in {
            half.push(cur + (nxt - cur) * (sc / (sc - sn)));
        }
    }
    half.dedup_by(|a, b| a.approx_eq(*b, tol::POINT_MERGE));
    while half.len() >= 2 && half[0].approx_eq(half[half.len() - 1], tol::POINT_MERGE) {
        half.pop();
    }
    if half.len() < 3 {
        return Err(FollowMeError::ProfileCrossesAxis { points: None });
    }
    // Orient CCW about the plane normal, then validate as a fresh profile; a
    // degenerate clip is refused typed, never a silently repaired region.
    let mut twice_area = Vec3::ZERO;
    for k in 0..half.len() {
        twice_area =
            twice_area + (half[k] - axis.center).cross(half[(k + 1) % half.len()] - axis.center);
    }
    if twice_area.dot(n) < 0.0 {
        half.reverse();
    }
    let mut split = Profile::new(plane, half, vec![])
        .map_err(|_| FollowMeError::ProfileCrossesAxis { points: None })?;
    // Carry the parent circle's identity onto the half-profile (design
    // §7c): the split's gate guarantees the outer ring IS one attributed
    // axis-centered circle, so every surviving edge — including the two
    // CLIPPED partial chords at the poles — belongs to it; without this
    // the longitudinal softening sees no shared curve and a sphere keeps
    // hard latitude seams per facet. The identity is a smoothness/
    // adjacency claim only: wall stamps still verify-or-drop, and profile
    // attribution is never written as a validated edge claim on result
    // edges. The closing edge that LIES ALONG the axis is honestly
    // unattributed (it is straight, and its wall is the suppressed
    // interior).
    let parent = (0..profile.outer().len()).find_map(|k| profile.outer_curve(k));
    if let Some(g) = parent {
        let ring = split.outer().to_vec();
        let on_axis = |q: Point3| axis.distance(q) <= tol::POINT_MERGE;
        let curves: Vec<Option<crate::sketch::CurveGeom>> = (0..ring.len())
            .map(|k| {
                let a = ring[k];
                let b = ring[(k + 1) % ring.len()];
                (!(on_axis(a) && on_axis(b))).then_some(g)
            })
            .collect();
        split.set_curve_attribution(curves, Vec::new());
    }
    Ok(Some(split))
}

/// Whether a swept wall quad genuinely lies on the cylinder it is about to
/// claim, by the validator's own predicates tightened to "vertices AT the
/// radius" (a chord facet's corners sit exactly on the cylinder, not merely
/// inside it). [`Object::from_follow_me`] stamps a wall only when this
/// holds and silently omits the stamp otherwise — stamping wrong is worse
/// than not stamping (map-or-drop, the true-curves design); the geometry
/// itself is identical either way.
/// Stamps each wall in `walls` that is a chord facet of a drawn circle's
/// cylinder along `axis`: some edge of the wall carries an
/// [`Edge::curve`](crate::topo::Edge::curve) claim that at least
/// [`crate::sketch::MIN_CIRCLE_SEGMENTS`] edges of the object share (a genuine
/// circle of short facets, never a coarse polygon), and every wall vertex lies
/// on that cylinder ([`cylinder_claim_holds`]). The claimed edge must also be
/// a genuine facet, not a secant ([`chord_facet_ok`]), so the closing chord
/// of an arc never becomes a "cylinder" wall. A wall failing any test stays a
/// flat facet (map-or-drop: stamp-wrong is worse than don't-stamp).
///
/// A stamped quad wall's opposite edge (the rim the push raised, a fresh edge)
/// takes the claimed edge's circle translated along the wall, when both of its
/// endpoints lie on that translated circle: the raised rim keeps the circle's
/// identity exactly as the boss op's raised rim does (the map half).
fn stamp_circle_walls(obj: &mut Object, walls: &[FaceId], axis: Vec3) {
    let tol_on = obj.planarity_tol;
    for &w in walls {
        let Some(face) = obj.faces.get(w) else {
            continue;
        };
        if face.surface.is_some() {
            continue;
        }
        let ring: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
        let plane = face.plane;
        let mut stamp = None;
        for h in obj.loop_half_edges(face.outer_loop) {
            let Some(g) = obj.edges[obj.half_edges[h].edge].curve else {
                continue;
            };
            let he = obj.half_edges[h];
            let p = obj.vertices[he.origin].position;
            let q = obj.vertices[obj.half_edges[he.next].origin].position;
            if !chord_facet_ok(p, q, &g) {
                continue;
            }
            let surface = crate::topo::SurfaceRef::Cylinder {
                axis_point: g.center,
                axis,
                radius: g.radius,
            };
            if cylinder_claim_holds(&ring, &plane, &surface) {
                stamp = Some((surface, h, g));
                break;
            }
        }
        let Some((surface, h, g)) = stamp else {
            continue;
        };
        obj.faces[w].surface = Some(surface);

        // Carry the circle onto the quad's opposite edge. Loop order is
        // h (p0 -> p1), n1, opp (q0 -> q1), n3 (q1 -> p0): q1 sits over p0.
        let n1 = obj.half_edges[h].next;
        let opp = obj.half_edges[n1].next;
        let n3 = obj.half_edges[opp].next;
        if obj.half_edges[n3].next != h {
            continue; // not a quad
        }
        let opp_edge = obj.half_edges[opp].edge;
        if obj.edges[opp_edge].curve.is_some() {
            continue;
        }
        let p0 = obj.vertices[obj.half_edges[h].origin].position;
        let q0 = obj.vertices[obj.half_edges[opp].origin].position;
        let q1 = obj.vertices[obj.half_edges[n3].origin].position;
        let offset = q1 - p0;
        if offset.cross(axis).length() > tol::PLANE_DIST {
            continue; // the wall is not swept along the axis
        }
        let center = g.center + offset;
        let on = |x: Point3| ((x - center).length() - g.radius).abs() <= tol_on;
        if on(q0) && on(q1) {
            obj.edges[opp_edge].curve = Some(crate::sketch::CurveGeom {
                center,
                radius: g.radius,
            });
        }
    }
}

/// Whether the chord `p` → `q` claiming circle `g` is a genuine FACET of it —
/// short enough to be one of the draw tools' facets rather than a secant. A
/// facet subtends at most one step of a ring at the density floor
/// ([`crate::sketch::MIN_CIRCLE_SEGMENTS`] facets per turn, 15°: the
/// coarsest circle any tool draws; arcs facet at the same per-turn density),
/// and the gate allows half a step more (22.5°) so a floor-density circle
/// carried through instance poses, similarities, and the wasm boundary never
/// sits on the threshold, while the coarsest secants that could carry a
/// claim — a skip-connected 12-gon's 30° side, an arc's closing chord, a
/// triangle — stay well outside it. The kernel owns "what density counts as
/// a curve": a claimed edge subtending more is real geometry but not a
/// cylinder facet, and stamping a wall from it would sweep a secant into a
/// "cylinder" (stamp-wrong is worse than don't-stamp, map-or-drop). One gate
/// for every solid-side wall-stamping path: boss, wall-building push/pull,
/// and push-through.
pub(crate) fn chord_facet_ok(p: Point3, q: Point3, g: &crate::sketch::CurveGeom) -> bool {
    if !g.radius.is_finite() || g.radius <= tol::POINT_MERGE {
        return false;
    }
    let half = ((q - p).length() / (2.0 * g.radius)).min(1.0);
    let subtends = 2.0 * trig::asin(half);
    let step = std::f64::consts::TAU / crate::sketch::MIN_CIRCLE_SEGMENTS as f64;
    subtends <= 1.5 * step
}

fn cylinder_claim_holds(quad: &[Point3], plane: &Plane, surface: &crate::topo::SurfaceRef) -> bool {
    // Cylinder stamping only; other classes verify through
    // `SurfaceRef::holds_on`.
    let crate::topo::SurfaceRef::Cylinder {
        axis_point,
        axis,
        radius,
    } = *surface
    else {
        return false;
    };
    if !radius.is_finite()
        || radius <= tol::POINT_MERGE
        || (axis.length() - 1.0).abs() > tol::NORMAL_DIRECTION
    {
        return false;
    }
    if axis.dot(plane.normal()).abs() > tol::NORMAL_DIRECTION {
        return false;
    }
    if plane.signed_distance(axis_point).abs() > radius + tol::PLANE_DIST {
        return false;
    }
    quad.iter().all(|&p| {
        let d = p - axis_point;
        let radial = (d - axis * d.dot(axis)).length();
        (radial - radius).abs() <= tol::PLANE_DIST
    })
}

/// [`Object::wall_touch_prep`]: what the dry run of a cylinder wall
/// offset's loop-contact check needs that does not depend on the distance.
#[derive(Debug, Clone)]
pub(crate) struct WallTouchPrep {
    /// The wall's axis point, unit axis, radius, and the sign that turns a
    /// push distance into a change of radius; `None` when the face is not
    /// an offsettable cylinder wall.
    wall: Option<(Point3, Vec3, f64, f64)>,
    /// The loops of each face the offset reshapes, at the current
    /// positions.
    faces: Vec<Vec<LoopRing>>,
}

/// Where the radial offset of a cylinder wall (axis through `axis_point`
/// along unit `axis`, radius scaled by `scale`) takes `p`: the same scale
/// about its foot on the axis.
fn radial_offset(p: Point3, axis_point: Point3, axis: Vec3, scale: f64) -> Point3 {
    let axial = axis * (p - axis_point).dot(axis);
    let foot = axis_point + axial;
    foot + (p - foot) * scale
}

/// One loop of a face as its vertices in order, each with the position it
/// is judged at and whether the wall offset moves it.
pub(crate) type LoopRing = Vec<(VertexId, Point3, bool)>;

/// The loops of face `fid` (outer first) as [`LoopRing`]s: each vertex at
/// `pos`, and moved when it is in `moved`.
pub(crate) fn face_loop_rings(
    obj: &Object,
    fid: FaceId,
    moved: &std::collections::BTreeSet<VertexId>,
    pos: impl Fn(VertexId) -> Point3,
) -> Vec<LoopRing> {
    let f = &obj.faces[fid];
    std::iter::once(f.outer_loop)
        .chain(f.inner_loops.iter().copied())
        .map(|l| {
            obj.loop_half_edges(l)
                .map(|h| {
                    let v = obj.half_edges[h].origin;
                    (v, pos(v), moved.contains(&v))
                })
                .collect()
        })
        .collect()
}

/// Whether loops of face `fid` touch at a point they do not share, with a
/// moved element in the touch: [`rings_touch_apart`] of the face's loops,
/// each vertex at `pos`, the vertices in `moved` moved.
pub(crate) fn loops_touch_apart(
    obj: &Object,
    fid: FaceId,
    moved: &std::collections::BTreeSet<VertexId>,
    pos: impl Fn(VertexId) -> Point3,
) -> bool {
    rings_touch_apart(&face_loop_rings(obj, fid, moved, pos))
}

/// Whether two loops of one face touch at a point they do not share: a
/// vertex of one within [`tol::POINT_MERGE`] of an edge of another, ends
/// included, that does not end at that same vertex. Every contact between
/// two loops is of that form: a vertex on a vertex, a vertex on the inside
/// of an edge, or an edge passing through a vertex (the same thing seen
/// from the other loop), and each pair of loops is tested both ways round.
/// So a moved vertex landing on another loop's vertex or edge, and a moved
/// edge passing through another loop's vertex, are both found.
///
/// The loop rule lets loops of one face touch only at vertices both hold.
/// A touch at distinct vertices, or a vertex on an edge, passes the
/// position-based checks and the validator, yet leaves a solid later
/// operations (booleans) refuse.
///
/// Only a contact with a moved vertex or an edge with a moved end counts,
/// so a touch already in the object between elements that stay where they
/// are does not refuse an offset that leaves it as it was. A touch already
/// in the object between elements that both move (two loops of one face
/// on the same wall) is still a touch after the offset, since the radial
/// map is affine, so it refuses every offset of that wall; only a damaged
/// file holds one. Used by the wall offset and its dry run, never by
/// `validate` or the loader, so files holding such a touch still open.
pub(crate) fn rings_touch_apart(rings: &[LoopRing]) -> bool {
    let eps = tol::POINT_MERGE;
    let eps2 = eps * eps;
    let boxes: Vec<(Point3, Point3)> = rings
        .iter()
        .map(|r| {
            r.iter().fold(
                (
                    Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
                    Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
                ),
                |(lo, hi), &(_, p, _)| {
                    (
                        Point3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
                        Point3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
                    )
                },
            )
        })
        .collect();
    let in_box = |p: Point3, (lo, hi): (Point3, Point3)| {
        p.x >= lo.x - eps
            && p.x <= hi.x + eps
            && p.y >= lo.y - eps
            && p.y <= hi.y + eps
            && p.z >= lo.z - eps
            && p.z <= hi.z + eps
    };
    let moves: Vec<bool> = rings.iter().map(|r| r.iter().any(|x| x.2)).collect();
    let seg_dist2 = |p: Point3, a: Point3, b: Point3| {
        let ab = b - a;
        let len2 = ab.dot(ab);
        let t = if len2 > 0.0 {
            ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = p - (a + ab * t);
        d.dot(d)
    };
    for (i, a) in rings.iter().enumerate() {
        for (j, b) in rings.iter().enumerate() {
            if i == j || !(moves[i] || moves[j]) || b.is_empty() {
                continue;
            }
            for &(va, pa, ma) in a {
                if !in_box(pa, boxes[j]) {
                    continue;
                }
                for k in 0..b.len() {
                    let (v0, p0, m0) = b[k];
                    let (v1, p1, m1) = b[(k + 1) % b.len()];
                    if va == v0 || va == v1 || !(ma || m0 || m1) {
                        continue;
                    }
                    if seg_dist2(pa, p0, p1) <= eps2 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Whether faces `a` and `b` of one Object make contact anywhere other than
/// along the elements they legitimately share — their common vertices and
/// their twinned (shared) edges. A boundary segment of one face crossing the
/// other's interior, poking a vertex into it, or overlapping it coplanarly
/// is improper contact: interpenetrating geometry that stays planar and
/// twin-consistent, which the structural validator cannot see.
///
/// Exactness posture: a crossing point is classified against the other
/// face's strict interior, its boundary decided explicitly (within
/// [`tol::POINT_MERGE`] of a loop) before any inside test, so the answer
/// does not turn with the object. A crossing or a single coplanar contact
/// on the boundary is a point touch (the solid pinched at a point) and is
/// accepted, unless the line where the two planes meet runs on from it
/// through both faces. For coplanar faces that means: a single point
/// touch is accepted, but a coplanar boundary piece that runs on into the
/// other face's interior is refused. A coplanar overlap of a boundary
/// segment with the other face's boundary is refused only when an end of
/// the overlap is not legitimate contact; an overlap between two shared
/// vertices is accepted. Contact within [`tol::POINT_MERGE`] of a shared
/// vertex or shared edge is legitimate (that is exactly how adjacent
/// faces of a manifold touch), and so is contact on a tangent edge
/// ([`on_tangent_edge`]). A single point touch between unrelated faces is
/// accepted; contact along more than a point, or crossing into the other
/// face, is refused.
pub(crate) fn faces_improperly_contact(obj: &Object, a: FaceId, b: FaceId) -> bool {
    let verts_of = |f: FaceId| -> std::collections::BTreeSet<VertexId> {
        std::iter::once(obj.faces[f].outer_loop)
            .chain(obj.faces[f].inner_loops.iter().copied())
            .flat_map(|lid| obj.loop_half_edges(lid).collect::<Vec<_>>())
            .map(|h| obj.half_edges[h].origin)
            .collect()
    };
    let va = verts_of(a);
    let vb = verts_of(b);
    let shared_pts: Vec<Point3> = va
        .intersection(&vb)
        .map(|&v| obj.vertices[v].position)
        .collect();
    // Segments of `a` twinned into `b` (the legitimately shared edges).
    let mut shared_segs: Vec<(Point3, Point3)> = Vec::new();
    for lid in
        std::iter::once(obj.faces[a].outer_loop).chain(obj.faces[a].inner_loops.iter().copied())
    {
        for h in obj.loop_half_edges(lid) {
            if let Some(t) = obj.half_edges[h].twin
                && obj.loops[obj.half_edges[t].loop_id].face == b
            {
                let p = obj.vertices[obj.half_edges[h].origin].position;
                let q = obj.vertices[obj.half_edges[obj.half_edges[h].next].origin].position;
                shared_segs.push((p, q));
            }
        }
    }
    boundary_pokes_face(obj, a, b, &shared_pts, &shared_segs)
        || boundary_pokes_face(obj, b, a, &shared_pts, &shared_segs)
}

/// One direction of [`faces_improperly_contact`]: whether any boundary
/// segment of `x` contacts the interior of face `y` away from their shared
/// vertices/edges. Segments strictly on one side of `y`'s plane cannot;
/// crossing segments are tested at the crossing point; segments lying in
/// `y`'s plane are cut at every contact with `y`'s boundary and probed one
/// interior point per piece (coplanar overlap).
fn boundary_pokes_face(
    obj: &Object,
    x: FaceId,
    y: FaceId,
    shared_pts: &[Point3],
    shared_segs: &[(Point3, Point3)],
) -> bool {
    let y_plane = obj.faces[y].plane;
    let y_normal = y_plane.normal();
    let y_outer: Vec<Point3> = obj.loop_positions(obj.faces[y].outer_loop).collect();
    let y_holes: Vec<Vec<Point3>> = obj.faces[y]
        .inner_loops
        .iter()
        .map(|&il| obj.loop_positions(il).collect())
        .collect();
    // A point within POINT_MERGE of one of y's loops is on y's boundary.
    // The inside test answers such a point by the orientation of the edge
    // it sits on, so the same contact would read inside or outside as the
    // whole object is turned: boundary points are decided here first.
    let on_y_boundary = |p: Point3| -> bool {
        crate::geom2d::point_on_ring(p, &y_outer)
            || y_holes.iter().any(|h| crate::geom2d::point_on_ring(p, h))
    };
    // Strictly inside y: inside the outer loop, outside every hole, and on
    // none of the loops.
    let in_y_interior = |p: Point3| -> bool {
        !on_y_boundary(p)
            && point_inside_polygon(p, &y_outer, y_normal)
            && !y_holes.iter().any(|h| point_inside_polygon(p, h, y_normal))
    };
    let is_shared_contact = |p: Point3| -> bool {
        shared_pts.iter().any(|&s| s.approx_eq(p, tol::POINT_MERGE))
            || shared_segs
                .iter()
                .any(|&(s0, s1)| point_on_segment(p, s0, s1, tol::POINT_MERGE))
    };
    // Contact along a line where the solid touches itself from one side
    // ([`on_tangent_edge`]) is legitimate too; checked only once a contact
    // is otherwise improper (it scans the object's edges).
    let is_legit_contact =
        |p: Point3| -> bool { is_shared_contact(p) || on_tangent_edge(obj, p, y) };
    for lid in
        std::iter::once(obj.faces[x].outer_loop).chain(obj.faces[x].inner_loops.iter().copied())
    {
        for h in obj.loop_half_edges(lid) {
            // A twinned (shared) edge is legitimate contact by definition.
            if let Some(t) = obj.half_edges[h].twin
                && obj.loops[obj.half_edges[t].loop_id].face == y
            {
                continue;
            }
            let p = obj.vertices[obj.half_edges[h].origin].position;
            let q = obj.vertices[obj.half_edges[obj.half_edges[h].next].origin].position;
            let sdp = y_plane.signed_distance(p);
            let sdq = y_plane.signed_distance(q);
            if (sdp > tol::PLANE_DIST && sdq > tol::PLANE_DIST)
                || (sdp < -tol::PLANE_DIST && sdq < -tol::PLANE_DIST)
            {
                continue; // strictly one side of y's plane: no contact.
            }
            if sdp.abs() <= tol::PLANE_DIST && sdq.abs() <= tol::PLANE_DIST {
                // Segment lies in y's plane. Its overlap with y's material
                // is a union of sub-intervals whose endpoints are contacts
                // with y's boundary (or the segment's own ends), which
                // makes the complete test two-part:
                // (1) exact 2D segment/segment contacts against every
                //     boundary segment of y (point sampling misses the
                //     off-center plus-sign crossing). A collinear overlap
                //     with y's boundary away from the shared vertices/edges
                //     is improper on its own (line contact); a single
                //     contact point is a point touch, a pinch, judged by
                //     the pieces beside it;
                // (2) cut the segment at ALL boundary contacts, whitelisted
                //     ones included, and probe each piece's midpoint for
                //     non-shared strict interior containment. Every
                //     material-overlap interval is bounded by boundary
                //     contacts, so it contains a probed midpoint — this
                //     catches a chord whose only boundary contacts are
                //     whitelisted (a diagonal between two shared corners
                //     slicing across y), which crossing detection alone
                //     cannot see, and it subsumes endpoint testing for a
                //     segment lying wholly inside y (no contact at all:
                //     the single piece is the whole segment).
                let len = (q - p).length();
                if len <= tol::POINT_MERGE {
                    continue; // degenerate segment: refused upstream anyway.
                }
                let dir = (q - p) / len;
                let mut cuts: Vec<f64> = vec![0.0, len];
                for ylid in std::iter::once(obj.faces[y].outer_loop)
                    .chain(obj.faces[y].inner_loops.iter().copied())
                {
                    for yh in obj.loop_half_edges(ylid) {
                        let r = obj.vertices[obj.half_edges[yh].origin].position;
                        let s =
                            obj.vertices[obj.half_edges[obj.half_edges[yh].next].origin].position;
                        let contacts =
                            coplanar_segment_contacts(p, q, r, s, y_normal, is_shared_contact);
                        // Two distinct contacts are a collinear overlap with
                        // y's boundary: line contact. A single contact is a
                        // point touch, improper only when a piece next to it
                        // runs into y's interior, which the probe below sees.
                        let along_boundary = contacts.len() == 2
                            && !contacts[0].approx_eq(contacts[1], tol::POINT_MERGE);
                        for c in contacts {
                            if along_boundary && !is_legit_contact(c) {
                                return true;
                            }
                            cuts.push((c - p).dot(dir).clamp(0.0, len));
                        }
                    }
                }
                cuts.sort_by(f64::total_cmp);
                cuts.dedup_by(|a, b| (*a - *b).abs() <= tol::POINT_MERGE);
                for pair in cuts.windows(2) {
                    let mid = p + dir * ((pair[0] + pair[1]) * 0.5);
                    if in_y_interior(mid) && !is_legit_contact(mid) {
                        return true;
                    }
                }
            } else {
                // Transversal crossing: the single plane-crossing point is
                // the only place the segment can touch y. When one endpoint is
                // a GENUINELY SHARED vertex lying on y's plane, take that exact
                // endpoint rather than reconstructing the crossing by
                // interpolation — the reconstruction is ill-conditioned when
                // the far endpoint is only just off-plane, so it lands ~1e-7
                // off the shared vertex (past POINT_MERGE) and reads as a
                // non-shared contact. A razor-thin sliver facet across a
                // closed-lathe seam has a Newell-fitted plane good to only
                // ~1e-9, so a neighbour wall's edge emanating from their shared
                // rim vertex trips exactly this. The snap is gated on
                // `is_shared_contact`, NOT mere plane proximity: a non-shared
                // endpoint within PLANE_DIST must fall through to the
                // interpolated crossing, or a real piercing whose near-plane
                // endpoint sits OUTSIDE y (with the crossing dead in y's
                // interior) would be masked. A genuine transversal keeps both
                // endpoints clearly off-plane, so neither snap fires anyway.
                let c = if sdp.abs() <= tol::PLANE_DIST && is_shared_contact(p) {
                    p
                } else if sdq.abs() <= tol::PLANE_DIST && is_shared_contact(q) {
                    q
                } else {
                    // On the segment: with one end within PLANE_DIST of the
                    // plane on the other end's side, the line crosses the
                    // plane past that end, where the segment is not.
                    p + (q - p) * (sdp / (sdp - sdq)).clamp(0.0, 1.0)
                };
                // Only a crossing strictly inside y is improper. A crossing
                // on y's boundary (a corner on a corner, a vertex on an
                // edge, two edges crossing) is a point touch: the solid is
                // pinched there, which every later operation handles, and
                // it is judged the same way however the object is turned.
                if in_y_interior(c) && !is_legit_contact(c) {
                    return true;
                }
                // A crossing on y's boundary is a point touch only when the
                // faces do not cut through each other from there: x's face
                // meets y's plane along the line where the two planes meet,
                // and that line must not run on from the crossing through
                // both faces (a chord whose ends are all edge-on-edge
                // crossings, as when two solids overlap in volume).
                if on_y_boundary(c)
                    && !is_legit_contact(c)
                    && plane_chord_runs_into(obj, x, y, c, &in_y_interior, &is_legit_contact)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Whether the line where the planes of faces `x` and `y` meet runs from
/// `c` (a point on both planes) through x's closed face and y's interior.
/// The line is cut wherever an edge of either face crosses the other's
/// plane; each face's boundary meets the line only at those cuts, so the
/// midpoint of the piece on either side of `c` decides the whole piece.
/// Planes too close to parallel give no line: no run.
fn plane_chord_runs_into(
    obj: &Object,
    x: FaceId,
    y: FaceId,
    c: Point3,
    in_y_interior: &dyn Fn(Point3) -> bool,
    is_legit_contact: &dyn Fn(Point3) -> bool,
) -> bool {
    let (xn, yn) = (obj.faces[x].plane.normal(), obj.faces[y].plane.normal());
    let Ok(dir) = xn.cross(yn).normalized() else {
        return false;
    };
    let loops = |f: FaceId| -> Vec<Vec<Point3>> {
        std::iter::once(obj.faces[f].outer_loop)
            .chain(obj.faces[f].inner_loops.iter().copied())
            .map(|l| obj.loop_positions(l).collect())
            .collect()
    };
    let (x_loops, y_loops) = (loops(x), loops(y));
    // Every point where an edge of `f` meets the other face's plane.
    let mut cuts: Vec<f64> = vec![0.0];
    let mut cut_edges = |rings: &[Vec<Point3>], plane: &Plane| {
        for ring in rings {
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                let (sp, sq) = (plane.signed_distance(p), plane.signed_distance(q));
                if sp.abs() <= tol::PLANE_DIST {
                    cuts.push((p - c).dot(dir));
                }
                if sq.abs() <= tol::PLANE_DIST {
                    cuts.push((q - c).dot(dir));
                }
                if (sp > tol::PLANE_DIST && sq < -tol::PLANE_DIST)
                    || (sp < -tol::PLANE_DIST && sq > tol::PLANE_DIST)
                {
                    let m = p + (q - p) * (sp / (sp - sq));
                    cuts.push((m - c).dot(dir));
                }
            }
        }
    };
    cut_edges(&x_loops, &obj.faces[y].plane);
    cut_edges(&y_loops, &obj.faces[x].plane);
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() <= tol::POINT_MERGE);
    // Closed face x: on a loop, or inside the outer loop and outside every
    // hole.
    let in_x_closed = |p: Point3| -> bool {
        if x_loops.iter().any(|r| crate::geom2d::point_on_ring(p, r)) {
            return true;
        }
        point_inside_polygon(p, &x_loops[0], xn)
            && !x_loops[1..].iter().any(|h| point_inside_polygon(p, h, xn))
    };
    let Some(at) = cuts.iter().position(|t| t.abs() <= tol::POINT_MERGE) else {
        return false;
    };
    let mut beside = Vec::new();
    if at > 0 {
        beside.push((cuts[at - 1] + cuts[at]) * 0.5);
    }
    if at + 1 < cuts.len() {
        beside.push((cuts[at] + cuts[at + 1]) * 0.5);
    }
    beside.into_iter().any(|t| {
        let m = c + dir * t;
        in_x_closed(m) && in_y_interior(m) && !is_legit_contact(m)
    })
}

/// Whether `c` lies on an edge of `obj` that touches face `y` along a
/// line from one side, starting at a TOUCH vertex: the edge lies in `y`'s
/// plane, one of its ends is a vertex of `y` that two loops of one face
/// share (a hole touching its face's outer loop, or another hole, there),
/// and every other vertex of the two faces on the edge lies strictly on one
/// side of the plane (farther than [`tol::PLANE_DIST`]). A hole touching its
/// face's outer loop at one point, pushed into a pocket or through, runs its
/// wall's generatrix there along the side face: the solid touches itself
/// along that line, which the loop rule makes legitimate. Any other
/// line contact (a ridge pushed against a face, two walls meeting along a
/// line in a face) is still improper. See [`boundary_pokes_face`].
fn on_tangent_edge(obj: &Object, c: Point3, y: FaceId) -> bool {
    let y_plane = obj.faces[y].plane;
    let y_verts: Vec<Point3> = std::iter::once(obj.faces[y].outer_loop)
        .chain(obj.faces[y].inner_loops.iter().copied())
        .flat_map(|l| obj.loop_positions(l).collect::<Vec<_>>())
        .collect();
    obj.edges.values().any(|edge| {
        let Some(t) = edge.twin_half_edge else {
            return false;
        };
        let h = edge.half_edge;
        let p = obj.vertices[obj.half_edges[h].origin].position;
        let q = obj.vertices[obj.half_edges[t].origin].position;
        if y_plane.signed_distance(p).abs() > tol::PLANE_DIST
            || y_plane.signed_distance(q).abs() > tol::PLANE_DIST
            || !point_on_segment(c, p, q, tol::POINT_MERGE)
        {
            return false;
        }
        let (vp, vq) = (obj.half_edges[h].origin, obj.half_edges[t].origin);
        let starts_at_touch = |v: VertexId, at: Point3| {
            y_verts.iter().any(|&x| same_bits(x, at)) && is_touch_vertex(obj, v)
        };
        if !starts_at_touch(vp, p) && !starts_at_touch(vq, q) {
            return false;
        }
        let mut side = 0.0f64;
        for he in [h, t] {
            let face = &obj.faces[obj.loops[obj.half_edges[he].loop_id].face];
            for l in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied()) {
                for x in obj.loop_positions(l) {
                    if same_bits(x, p) || same_bits(x, q) {
                        continue;
                    }
                    let d = y_plane.signed_distance(x);
                    if d.abs() <= tol::PLANE_DIST || (side != 0.0 && d.signum() != side) {
                        return false;
                    }
                    side = d.signum();
                }
            }
        }
        side != 0.0
    })
}

/// Whether two loops of one face of `obj` pass through vertex `v`.
fn is_touch_vertex(obj: &Object, v: VertexId) -> bool {
    obj.faces.values().any(|face| {
        std::iter::once(face.outer_loop)
            .chain(face.inner_loops.iter().copied())
            .filter(|&l| {
                obj.loop_half_edges(l)
                    .any(|h| obj.half_edges[h].origin == v)
            })
            .count()
            >= 2
    })
}

/// Contact points between two segments `p→q` and `r→s` lying in a common
/// plane with unit normal `n`: a proper crossing or endpoint touch yields
/// the single intersection point; collinear overlap yields both extremes of
/// the shared interval. Empty when the segments miss each other.
///
/// Used by [`boundary_pokes_face`]'s coplanar branch, which must whitelist
/// each contact against the faces' shared vertices/edges — so this returns
/// the actual contact locations rather than a boolean. `is_shared` reports
/// whether a point is a genuinely shared topological element of the two
/// faces; it gates the near-collinear shared-endpoint short-circuit below.
fn coplanar_segment_contacts(
    p: Point3,
    q: Point3,
    r: Point3,
    s: Point3,
    n: Vec3,
    is_shared: impl Fn(Point3) -> bool,
) -> Vec<Point3> {
    let d1 = q - p;
    let d2 = s - r;
    let (Ok(u1), Ok(u2)) = (d1.normalized(), d2.normalized()) else {
        return Vec::new(); // zero-length segment: refused upstream anyway.
    };
    let w = r - p;
    // Signed sine of the angle between the segments, in the plane.
    let denom = u1.cross(u2).dot(n);
    if denom.abs() <= tol::NORMAL_DIRECTION {
        // Parallel. Collinear only if `r` sits on p→q's carrier line.
        let off = w - u1 * w.dot(u1);
        if off.length() > tol::POINT_MERGE {
            return Vec::new();
        }
        // Overlap interval of r→s on p→q, in p→q's arc length.
        let len1 = d1.length();
        let (tr, ts) = (w.dot(u1), (s - p).dot(u1));
        let lo = tr.min(ts).max(0.0);
        let hi = tr.max(ts).min(len1);
        if lo > hi {
            return Vec::new();
        }
        return vec![p + u1 * lo, p + u1 * hi];
    }
    // Non-parallel. If the segments meet at a GENUINELY SHARED endpoint, that
    // endpoint is their unique intersection (two non-collinear segments have no
    // other common point) — return it EXACTLY rather than through the crossing
    // solve below. Two boundary segments that share a vertex and are
    // near-collinear (consecutive sweep walls across a closed-lathe seam whose
    // split fell a hair before a drawn rim vertex, leaving a sub-facet sliver)
    // drive `denom` — the in-plane sine of their tiny opening angle — toward
    // zero, so the solve is ill-conditioned and reconstructs their shared
    // vertex displaced by ~1e-8: orders past POINT_MERGE, whereupon
    // `boundary_pokes_face` misreads the shared vertex as a non-shared contact
    // and refuses a sound sweep as `SweepSelfIntersects`.
    //
    // The short-circuit is gated on `is_shared`, NOT on mere POINT_MERGE
    // proximity between the endpoints: two DISTINCT vertices that merely happen
    // to fall within POINT_MERGE of each other are not a shared element, and
    // their carrier lines can cross as far as ~POINT_MERGE / NORMAL_DIRECTION
    // away — returning the bare near-coincident endpoint there would record the
    // contact in the wrong place and MASK a genuine crossing/overlap. Only a
    // confirmed shared vertex short-circuits; everything else falls through to
    // the honest crossing solve.
    for (e1, e2) in [(p, r), (p, s), (q, r), (q, s)] {
        if e1.approx_eq(e2, tol::POINT_MERGE) && is_shared(e1) {
            return vec![e1];
        }
    }
    // Proper (or endpoint-touching) intersection: solve p + t·u1 = r + v·u2
    // by crossing both sides against each direction.
    let t = w.cross(u2).dot(n) / denom;
    let v = w.cross(u1).dot(n) / denom;
    if t >= -tol::POINT_MERGE
        && t <= d1.length() + tol::POINT_MERGE
        && v >= -tol::POINT_MERGE
        && v <= d2.length() + tol::POINT_MERGE
    {
        return vec![p + u1 * t];
    }
    Vec::new()
}

/// Whether `p` lies within `tol` of ring `ring`'s boundary.
fn near_ring(p: Point3, ring: &[Point3], tol: f64) -> bool {
    (0..ring.len()).any(|i| point_near_segment(p, ring[i], ring[(i + 1) % ring.len()], tol))
}

/// Whether two points are the very same position (exact bits).
fn same_bits(a: Point3, b: Point3) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.z.to_bits() == b.z.to_bits()
}

/// The validation half of [`refit_face_plane`], without storing the fitted
/// plane: refuses a self-intersecting outer boundary, a winding whose Newell
/// normal flipped against the face's stored orientation, and any hole-ring
/// corruption a reshaped face can carry — a hole that self-intersects, a hole
/// whose winding inverted, a hole touching or escaping the outer boundary, and
/// two holes overlapping each other. Used by [`validate_sweep_result`] to
/// check each touched face of a translate-and-build push while keeping the
/// stored (exact) planes; the pure translation moves rings rigidly and cannot
/// distort them, so `refit_face_plane` doesn't need these.
fn check_face_boundary(obj: &Object, face: FaceId) -> Result<(), PushPullError> {
    let outer_loop = obj.faces[face].outer_loop;
    let pts: Vec<Point3> = obj.loop_positions(outer_loop).collect();
    if !polygon_is_simple(&pts) {
        return Err(PushPullError::NonManifoldResult);
    }
    let fitted = Plane::from_polygon(&pts).map_err(|_| PushPullError::NonManifoldResult)?;
    let normal = obj.faces[face].plane.normal();
    if fitted.normal().dot(normal) <= 0.0 {
        return Err(PushPullError::NonManifoldResult);
    }
    let mut holes: Vec<Vec<Point3>> = Vec::new();
    for &il in &obj.faces[face].inner_loops {
        let hole: Vec<Point3> = obj.loop_positions(il).collect();
        // A slid ring must still be a simple polygon...
        if !polygon_is_simple(&hole) {
            return Err(PushPullError::NonManifoldResult);
        }
        // ...wound opposite the outer loop (a ring pushed through the apex
        // of its tapered walls comes back inverted: still simple, still
        // planar, but enclosing negated area — the validator cannot see it)...
        if signed_area_on_plane(&hole, normal) >= 0.0 {
            return Err(PushPullError::NonManifoldResult);
        }
        // ...inside the outer boundary: the validator's own containment
        // rule (no crossing, no stretch of a hole edge outside, point
        // contacts allowed), with no hole edge running along an outer edge.
        let graze = obj.planarity_tol.max(tol::POINT_MERGE);
        let on = |p: Point3, ring: &[Point3]| ring.iter().any(|&q| same_bits(p, q));
        let mids = |ring: &[Point3]| -> Vec<Point3> {
            (0..ring.len())
                .map(|i| ring[i] + (ring[(i + 1) % ring.len()] - ring[i]) * 0.5)
                .collect()
        };
        let hole_mids = mids(&hole);
        if hole_leaves_outer(&pts, &hole, normal, graze, false)
            || hole
                .iter()
                .any(|&hp| !point_inside_polygon(hp, &pts, normal) && !near_ring(hp, &pts, graze))
        {
            return Err(PushPullError::NonManifoldResult);
        }
        // ...and disjoint from every other hole (rings that slid into each
        // other claim the same area twice), but for shared vertices.
        for prev in &holes {
            if boundaries_contact_away_from_shared(prev, &hole)
                || hole
                    .iter()
                    .any(|&hp| !on(hp, prev) && point_inside_polygon(hp, prev, normal))
                || prev
                    .iter()
                    .any(|&pp| !on(pp, &hole) && point_inside_polygon(pp, &hole, normal))
                || hole_mids
                    .iter()
                    .any(|&m| point_inside_polygon(m, prev, normal))
                || mids(prev)
                    .iter()
                    .any(|&m| point_inside_polygon(m, &hole, normal))
            {
                return Err(PushPullError::NonManifoldResult);
            }
        }
        holes.push(hole);
    }
    Ok(())
}

/// Links two half-edges as twins of a shared (new) `Edge`. Does not touch
/// `next`/`prev`/`loop_id` — callers that need this freshly created (the
/// interior-cut case) wire those themselves; callers consuming an
/// already-spliced step (the junction case) leave them as spliced.
fn twin_half_edges(obj: &mut Object, a: HalfEdgeId, b: HalfEdgeId) {
    let edge = obj.edges.insert(Edge {
        half_edge: a,
        twin_half_edge: Some(b),
        curve: None,
        soft: false,
        crease: false,
        polygon: None,
        attrs: AttrSlot::NONE,
    });
    obj.half_edges[a].twin = Some(b);
    obj.half_edges[a].edge = edge;
    obj.half_edges[b].twin = Some(a);
    obj.half_edges[b].edge = edge;
}

/// Whether the edge `dir` (from a junction vertex) runs along the sweep
/// line — `sign` +1 for the same way as `sweep`, -1 for the opposite — and
/// reaches strictly past the raised vertex, so the step from the junction
/// to its raised copy lies INSIDE that edge.
fn edge_runs_along_sweep(dir: Vec3, sweep: Vec3, sign: f64) -> bool {
    let len = dir.length();
    let sw = sweep.length();
    if len <= sw + tol::POINT_MERGE || sw < tol::POINT_MERGE {
        return false;
    }
    sign * dir.dot(sweep) / (len * sw) >= 1.0 - tol::NORMAL_DIRECTION
}

/// The junction step at a solid's CORNER, `up` direction (original ->
/// raised; the junction is `twin_h`'s origin). When the transverse
/// neighbor's own edge INTO the junction vertex runs straight back along
/// the sweep — the pushed sub-face's corner is a corner of the whole solid,
/// and the neighbor's edge continues along the line the step would take —
/// a step spliced into the neighbor would double back over that edge: a
/// collinear spike the plane refit rightly refuses (the diagonal triangle
/// across a box face, pushed in: the bottom face's loop went (0,1,0) ->
/// (0,0,0) -> (0,0.3,0)). The neighbor's edge instead ends at the raised
/// vertex directly (the junction vertex leaves this neighbor), and the
/// step lives on the THIRD face across that edge, which gains the raised
/// vertex as a split of its own edge: its half-edge from the junction is
/// shortened into the step (returned; Pass 4 twins it with the coplanar
/// wall's vertical) and a new half-edge carries the remainder. `None` when
/// the neighbor's edge is not collinear (the ordinary stepped-polygon
/// case) or has no twin to carry the step.
fn collinear_step_up(
    obj: &mut Object,
    twin_h: HalfEdgeId,
    v: VertexId,
    v_raised: VertexId,
    sweep: Vec3,
) -> Option<HalfEdgeId> {
    let old_prev = obj.half_edges[twin_h].prev;
    let p_origin = obj.half_edges[old_prev].origin;
    let dir = obj.vertices[v].position - obj.vertices[p_origin].position;
    if !edge_runs_along_sweep(dir, sweep, -1.0) {
        return None;
    }
    let q = obj.half_edges[old_prev].twin?; // v -> p_origin, on the third face
    let e_old = obj.half_edges[old_prev].edge;
    // The neighbor: its edge now ends at the raised vertex (a half-edge
    // ends where its `next` begins).
    obj.half_edges[twin_h].origin = v_raised;
    obj.vertices[v_raised].outgoing = twin_h;
    // The third face: split `q` at the raised vertex. `q` keeps its origin
    // (the junction) and becomes the step; `q2` carries the rest.
    let q_next = obj.half_edges[q].next;
    let m_loop = obj.half_edges[q].loop_id;
    let q2 = obj.half_edges.insert(HalfEdge {
        origin: v_raised,
        twin: Some(old_prev),
        next: q_next,
        prev: q,
        edge: e_old,
        loop_id: m_loop,
    });
    obj.half_edges[q].next = q2;
    obj.half_edges[q_next].prev = q2;
    obj.half_edges[old_prev].twin = Some(q2);
    obj.edges[e_old].half_edge = old_prev;
    obj.edges[e_old].twin_half_edge = Some(q2);
    obj.half_edges[q].twin = None;
    obj.half_edges[q].edge = EdgeId::default();
    obj.vertices[v].outgoing = q;
    Some(q)
}

/// The `down` mirror of [`collinear_step_up`] (raised -> original; the
/// junction is `twin_h`'s destination): the neighbor's edge OUT of the
/// junction runs straight on along the sweep. That edge now starts at the
/// raised vertex, and the third face across it gains the step `raised ->
/// original` spliced after its own (now shortened) half-edge.
fn collinear_step_down(
    obj: &mut Object,
    twin_h: HalfEdgeId,
    v: VertexId,
    v_raised: VertexId,
    sweep: Vec3,
) -> Option<HalfEdgeId> {
    let old_next = obj.half_edges[twin_h].next;
    let n_dest = obj.half_edges[obj.half_edges[old_next].next].origin;
    let dir = obj.vertices[n_dest].position - obj.vertices[v].position;
    if !edge_runs_along_sweep(dir, sweep, 1.0) {
        return None;
    }
    let r = obj.half_edges[old_next].twin?; // n_dest -> v, on the third face
    obj.half_edges[old_next].origin = v_raised;
    obj.vertices[v_raised].outgoing = old_next;
    let r_next = obj.half_edges[r].next; // originates at the junction
    let m_loop = obj.half_edges[r].loop_id;
    let r2 = obj.half_edges.insert(HalfEdge {
        origin: v_raised,
        twin: None,
        next: r_next,
        prev: r,
        edge: EdgeId::default(),
        loop_id: m_loop,
    });
    obj.half_edges[r].next = r2;
    obj.half_edges[r_next].prev = r2;
    obj.vertices[v].outgoing = r_next;
    Some(r2)
}

/// Splices a fresh half-edge `origin -> existing_next.origin` into `loop_id`
/// immediately after `after`, i.e. between `after` and its current `next`.
/// Returns the new half-edge (still twin-less; the caller links it).
fn splice_after(
    obj: &mut Object,
    loop_id: LoopId,
    after: HalfEdgeId,
    origin: VertexId,
    _dest_hint: VertexId,
) -> HalfEdgeId {
    let old_next = obj.half_edges[after].next;
    let h = obj.half_edges.insert(HalfEdge {
        origin,
        twin: None,
        next: old_next,
        prev: after,
        edge: EdgeId::default(),
        loop_id,
    });
    obj.half_edges[after].next = h;
    obj.half_edges[old_next].prev = h;
    obj.vertices[origin].outgoing = h;
    h
}

/// Splices a fresh half-edge `origin -> raised` into `loop_id` immediately
/// before `before`, then repoints `before`'s own origin to `raised` (the
/// junction vertex moves with the moved face from this point in the wall's
/// loop onward). Returns the new half-edge (still twin-less).
fn splice_before(
    obj: &mut Object,
    loop_id: LoopId,
    before: HalfEdgeId,
    origin: VertexId,
    raised: VertexId,
) -> HalfEdgeId {
    let old_prev = obj.half_edges[before].prev;
    let h = obj.half_edges.insert(HalfEdge {
        origin,
        twin: None,
        next: before,
        prev: old_prev,
        edge: EdgeId::default(),
        loop_id,
    });
    obj.half_edges[old_prev].next = h;
    obj.half_edges[before].prev = h;
    obj.half_edges[before].origin = raised;
    obj.vertices[raised].outgoing = before;
    obj.vertices[origin].outgoing = h;
    h
}

/// Builds the quad wall along one coplanar boundary edge of the moved face,
/// mirroring `extrude_sub_face`'s per-edge construction (`wa`/`wb`/`wc`/`wd`).
///
/// `h_sub` is the moved face's edge, already repointed by Pass 2 to run
/// `va_raised -> vb_raised`. `h_hole` is the sibling's existing boundary
/// half-edge, untouched, running `v_b -> v_a`. `wb` (`va_raised -> v_a`) and
/// `wd` (`v_b -> vb_raised`) are the two verticals, already minted by the
/// caller. Each is twinned either before this call (against a Pass-3
/// junction splice embedded in a transverse wall's loop, or against an
/// earlier coplanar wall's vertical) or retroactively, when the NEXT
/// coplanar wall around an interior cut vertex takes it from `steps` — so a
/// vertical may legitimately still be twin-less here. This function only
/// wires their `next`/`prev`/`loop_id` into the new wall's own quad loop,
/// never their `twin`/`edge`; the final validator backstop refuses any
/// pairing the pass fails to complete.
#[allow(clippy::too_many_arguments)]
fn build_coplanar_wall(
    obj: &mut Object,
    h_sub: HalfEdgeId,
    h_hole: HalfEdgeId,
    wb: HalfEdgeId,
    wd: HalfEdgeId,
    va_raised: VertexId,
    vb_raised: VertexId,
    v_a: VertexId,
    v_b: VertexId,
) -> Result<FaceId, PushPullError> {
    // wa twins h_sub: h_sub runs va_raised -> vb_raised, so wa runs the
    // opposite direction, vb_raised -> va_raised.
    let wa = obj.new_half_edge(vb_raised);
    // wc twins h_hole: h_hole runs v_b -> v_a, so wc runs v_a -> v_b.
    let wc = obj.new_half_edge(v_a);

    let wloop = obj.loops.insert(Loop {
        face: FaceId::default(),
        first_half_edge: HalfEdgeId::default(),
        kind: LoopKind::Outer,
    });
    // Quad order: wa (vb_raised -> va_raised) -> wb (va_raised -> v_a) ->
    // wc (v_a -> v_b) -> wd (v_b -> vb_raised) -> back to wa.
    for &h in &[wa, wb, wc, wd] {
        obj.half_edges[h].loop_id = wloop;
    }
    obj.half_edges[wa].next = wb;
    obj.half_edges[wb].next = wc;
    obj.half_edges[wc].next = wd;
    obj.half_edges[wd].next = wa;
    obj.half_edges[wb].prev = wa;
    obj.half_edges[wc].prev = wb;
    obj.half_edges[wd].prev = wc;
    obj.half_edges[wa].prev = wd;
    obj.loops[wloop].first_half_edge = wa;

    // wa <-> h_sub (new edge; h_sub keeps the moved face's side).
    obj.half_edges[wa].twin = Some(h_sub);
    obj.half_edges[h_sub].twin = Some(wa);
    let e_top = obj.edges.insert(Edge {
        half_edge: h_sub,
        twin_half_edge: Some(wa),
        curve: None,
        soft: false,
        crease: false,
        polygon: None,
        attrs: AttrSlot::NONE,
    });
    obj.half_edges[h_sub].edge = e_top;
    obj.half_edges[wa].edge = e_top;

    // wc <-> h_hole (reuse the old shared edge — the sibling's boundary
    // half-edge is untouched, just re-twinned onto the wall instead of the
    // moved face).
    let old_edge = obj.half_edges[h_hole].edge;
    obj.half_edges[wc].twin = Some(h_hole);
    obj.half_edges[h_hole].twin = Some(wc);
    obj.edges[old_edge].half_edge = h_hole;
    obj.edges[old_edge].twin_half_edge = Some(wc);
    obj.half_edges[h_hole].edge = old_edge;
    obj.half_edges[wc].edge = old_edge;

    obj.vertices[vb_raised].outgoing = wa;
    obj.vertices[va_raised].outgoing = wb;
    obj.vertices[v_a].outgoing = wc;

    let wall_pts = [
        obj.vertices[vb_raised].position,
        obj.vertices[va_raised].position,
        obj.vertices[v_a].position,
        obj.vertices[v_b].position,
    ];
    let plane = crate::serialize::own_ring_plane(&wall_pts, &[], obj.planarity_tol)
        .map_err(|_| PushPullError::NonManifoldResult)?;
    let wface = obj.faces.insert(Face {
        outer_loop: wloop,
        inner_loops: Vec::new(),
        plane,
        material: None,
        back_material: None,
        uv_frame: None,
        surface: None,
        blend: None,
        attrs: AttrSlot::NONE,
    });
    obj.loops[wloop].face = wface;
    Ok(wface)
}

/// How a path endpoint lands on the outer loop.
#[derive(Debug, Clone)]
enum EndpointHit {
    /// Snapped exactly to an existing vertex.
    Vertex(VertexId),
    /// Lies in the interior of a boundary edge.
    /// `he` is the half-edge (origin → dest) that gets split; `pos` is the
    /// path endpoint itself — already validated to lie on the edge within
    /// [`tol::POINT_MERGE`] — and is where the split vertex is placed.
    /// Placing the CALLER's point rather than its re-interpolated projection
    /// keeps replayed splits bit-exact (determinism lane): an undo captures
    /// the split vertex's live position into the reconstructed path, and the
    /// redo must land the new vertex on exactly those bits, not one ulp off.
    Edge { he: HalfEdgeId, pos: Point3 },
}

/// The resolved 3-D position of an endpoint hit.
fn endpoint_position(obj: &Object, hit: &EndpointHit) -> Point3 {
    match hit {
        EndpointHit::Vertex(v) => obj.vertices[*v].position,
        EndpointHit::Edge { pos, .. } => *pos,
    }
}

/// Try to classify `pt` against the `outer_hes` loop of an object.
///
/// Returns:
/// - `Ok(Some(hit))` if on the outer loop
/// - `Ok(None)` if not on the outer loop at all (caller handles the inner-loop case)
fn classify_endpoint(
    obj: &Object,
    outer_hes: &[HalfEdgeId],
    pt: Point3,
) -> Result<Option<EndpointHit>, StickyError> {
    // First check vertex hits.
    for &h in outer_hes {
        let v = obj.half_edges[h].origin;
        if obj.vertices[v].position.approx_eq(pt, tol::POINT_MERGE) {
            return Ok(Some(EndpointHit::Vertex(v)));
        }
    }
    // Then check edge-interior hits.
    for &h in outer_hes {
        let origin = obj.vertices[obj.half_edges[h].origin].position;
        let dest_he = obj.half_edges[h].next;
        let dest = obj.vertices[obj.half_edges[dest_he].origin].position;
        let edge_vec = dest - origin;
        let edge_len_sq = edge_vec.length_squared();
        if edge_len_sq < tol::POINT_MERGE * tol::POINT_MERGE {
            continue;
        }
        // Project pt onto the edge line.
        let t = (pt - origin).dot(edge_vec) / edge_len_sq;
        if t > tol::POINT_MERGE && t < 1.0 - tol::POINT_MERGE {
            let closest = origin + edge_vec * t;
            if (pt - closest).length_squared() <= tol::POINT_MERGE * tol::POINT_MERGE {
                return Ok(Some(EndpointHit::Edge { he: h, pos: pt }));
            }
        }
    }
    Ok(None)
}

/// The live half-edge of `loop_id` a second [`EndpointHit::Edge`] splits.
///
/// Distinct edges keep their keys across the first endpoint's split
/// (slotmap key stability). A "lens" cut — a multi-segment path leaving an
/// edge and returning to the same edge — is the exception: the first
/// endpoint's `split_boundary_edge` CONSUMED the shared half-edge, so the
/// stored key is dead. The endpoint is then re-resolved against the
/// CURRENT loop: the containing sub-edge lies on the same carrier line as
/// the original edge, so projection reproduces the classification snap
/// (the split vertex is still placed at `pos` itself). Typed error if
/// nothing contains it (rule 4: never panic on a user-reachable path).
fn live_edge_hit(
    obj: &Object,
    loop_id: LoopId,
    he: HalfEdgeId,
    pos: Point3,
) -> Result<HalfEdgeId, StickyError> {
    if obj.half_edges.contains_key(he) {
        return Ok(he);
    }
    for h2 in obj.loop_half_edges(loop_id) {
        let p = obj.vertices[obj.half_edges[h2].origin].position;
        let next = obj.half_edges[h2].next;
        let q = obj.vertices[obj.half_edges[next].origin].position;
        let seg = q - p;
        let len_sq = seg.dot(seg);
        if len_sq <= tol::POINT_MERGE * tol::POINT_MERGE {
            continue;
        }
        // The parameter must lie strictly INSIDE (0, 1), exactly as
        // `classify_endpoint` requires: an unclamped projection extrapolates
        // onto the carrier line, where a point on a COLLINEAR SIBLING
        // sub-edge (the first split just divided the original edge in two)
        // sits at zero distance from its extrapolation while lying outside
        // this segment — endpoint-distance checks alone cannot tell those
        // apart, and splitting the wrong sub-edge wires a self-overlapping
        // (validator-invisible) ring.
        let s = (pos - p).dot(seg) / len_sq;
        if s <= tol::POINT_MERGE || s >= 1.0 - tol::POINT_MERGE {
            continue;
        }
        let proj = p + seg * s;
        if (pos - proj).length() <= tol::POINT_MERGE {
            return Ok(h2);
        }
    }
    Err(StickyError::EndpointNotOnBoundary { which: 1 })
}

/// Applies a recorded attribute restoration after a split (undo of a
/// merge): each present snapshot lands on whichever of the two result faces
/// contains its interior point. An absent snapshot is the merge's
/// best-effort fallback (the face was too thin to pin — see
/// [`FaceMergeReport::prior_attrs`]): that face keeps the attributes it
/// inherited from the split. A PRESENT snapshot matching neither face means
/// the split landed differently than the recorded merge — impossible for a
/// recorded inverse, so it is a debug-build assertion — and likewise leaves
/// the inherited attributes rather than guessing.
fn apply_split_restore(
    obj: &mut Object,
    new_faces: &[FaceId; 2],
    restore: &[Option<FaceAttrsAt>; 2],
) {
    for r in restore.iter().flatten() {
        let target = new_faces.iter().copied().find(|&f| {
            let face = &obj.faces[f];
            let n = face.plane.normal();
            if face.plane.signed_distance(r.point).abs() > tol::PLANE_DIST {
                return false;
            }
            let outer: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
            if !point_inside_polygon(r.point, &outer, n) {
                return false;
            }
            !face.inner_loops.iter().any(|&il| {
                let hole: Vec<Point3> = obj.loop_positions(il).collect();
                point_inside_polygon(r.point, &hole, n)
            })
        });
        debug_assert!(
            target.is_some(),
            "a recorded restore anchor must land in one of the split's fragments"
        );
        if let Some(f) = target {
            obj.faces[f].set_attrs(r.attrs);
        }
    }
}

/// Which side of a split result's outer ring `hole` lies on: `Some(true)`
/// inside it, `Some(false)` outside, `None` when the hole straddles it (or
/// offers nothing to decide by).
///
/// Points of the hole that lie ON the ring are no evidence either way.
/// Loops of one face may share isolated points (ARCHITECTURE §2.4), so a
/// hole can touch the outer loop of the face that holds it at a vertex, or
/// put a vertex on one of its edges, and the strict inside test reads such
/// a point by the accident of where it sits on the ring. The hole's edge
/// midpoints join its vertices as probes, so a hole whose every vertex
/// touches still has points to decide by. The answer depends only on the
/// geometry, never on which way the cut ran (a redo replays it reversed).
fn hole_side(hole: &[Point3], ring: &[Point3], normal: Vec3) -> Option<bool> {
    let n = hole.len();
    let probes: Vec<Point3> = (0..n)
        .flat_map(|k| [hole[k], hole[k] + (hole[(k + 1) % n] - hole[k]) * 0.5])
        .filter(|&p| !crate::geom2d::point_on_ring(p, ring))
        .collect();
    let inside = probes
        .iter()
        .filter(|&&p| point_inside_polygon(p, ring, normal))
        .count();
    match inside {
        _ if probes.is_empty() => None,
        0 => Some(false),
        k if k == probes.len() => Some(true),
        _ => None,
    }
}

/// Core split surgery on a cloned object.
///
/// Preconditions:
/// - `face` exists
/// - `ep0` and `ep1` are valid hits on `face`'s outer loop
/// - interior path points are valid
/// - path is simple
fn do_split_face(
    obj: &mut Object,
    face: FaceId,
    path: &[Point3],
    ep0: &EndpointHit,
    ep1: &EndpointHit,
) -> Result<FaceSplitReport, StickyError> {
    let face_plane = obj.faces[face].plane;
    let inner_loops: Vec<LoopId> = obj.faces[face].inner_loops.clone();

    // 1. If either endpoint is an edge hit, split that boundary edge.
    //
    //    Ordering subtlety: a STRAIGHT 2-point path cannot have both
    //    endpoints interior to the same boundary edge (it would be collinear
    //    with it), but a MULTI-SEGMENT path legally can — a "lens" cut that
    //    leaves the edge and returns to it (Arc tool, V-shaped Line chains).
    //    In that case ep0's `split_boundary_edge` CONSUMES the shared
    //    half-edge, so ep1's stored `he` key is dead by the time we get to
    //    it; blindly indexing it panics ("invalid SlotMap key used" — the
    //     lens-cut bug). ep1 therefore re-resolves against the
    //    CURRENT outer loop when its key is gone. For distinct edges,
    //    slotmap key stability makes order irrelevant, as before.
    let mut split_boundary_edges: Vec<(EdgeId, [EdgeId; 2])> = Vec::new();

    let v0 = match ep0 {
        EndpointHit::Vertex(v) => *v,
        EndpointHit::Edge { he, pos } => {
            let (v, dead_edge, new_edges) = split_boundary_edge(obj, *he, *pos);
            split_boundary_edges.push((dead_edge, new_edges));
            v
        }
    };

    // Re-read the outer loop half-edges now (ep0 split may have changed the loop).
    let outer_loop = obj.faces[face].outer_loop;

    let v1 = match ep1 {
        EndpointHit::Vertex(v) => *v,
        EndpointHit::Edge { he, pos } => {
            let live_he = live_edge_hit(obj, outer_loop, *he, *pos)?;
            let (v, dead_edge, new_edges) = split_boundary_edge(obj, live_he, *pos);
            split_boundary_edges.push((dead_edge, new_edges));
            v
        }
    };

    // A cut from a boundary point back to itself cannot split the face
    // (callers refuse it up front; this keeps the surgery typed regardless).
    if v0 == v1 {
        return Err(StickyError::PathNotSimple);
    }

    // 2. Now we have vertices v0 and v1 on the outer loop.
    //    Find the two half-edges that START at v0 and v1 on this outer loop.
    let outer_hes: Vec<HalfEdgeId> = obj.loop_half_edges(outer_loop).collect();

    let he_at_v0 = outer_hes
        .iter()
        .copied()
        .find(|&h| obj.half_edges[h].origin == v0)
        .expect("v0 is on the outer loop");
    let he_at_v1 = outer_hes
        .iter()
        .copied()
        .find(|&h| obj.half_edges[h].origin == v1)
        .expect("v1 is on the outer loop");

    // 3–5. The cut's interior vertices and its two twinned half-edge
    //      chains (forward v0 → v1 for face B, backward v1 → v0 for face A).
    let placeholder_loop = obj.faces[face].outer_loop; // fixed up when wired
    let (interior_verts, cut_fwd, cut_bwd, new_edges) =
        build_cut_chains(obj, path, v0, v1, placeholder_loop);

    // 6. Now we need to split the outer loop into two loops around the cut.
    //    Current outer loop: ... → he_at_v0 → [chain from v0 to v1] → he_at_v1 → [chain from v1 to v0] → he_at_v0 → ...
    //
    //    Face A loop: he_at_v0 → [outer chain v0→v1 (CCW)] → [predecessor of he_at_v1] → cut_bwd[0..] → (last cut_bwd) → he_at_v0
    //    Wait, let me think again.
    //
    //    The outer loop goes: ... → prev(he_at_v0) → he_at_v0 → next(he_at_v0) → ... → prev(he_at_v1) → he_at_v1 → next(he_at_v1) → ... → prev(he_at_v0) → ...
    //
    //    Let chain_A = [he_at_v0, next(he_at_v0), ..., prev(he_at_v1)]  (from v0 toward v1 around the loop)
    //    Let chain_B = [he_at_v1, next(he_at_v1), ..., prev(he_at_v0)]  (from v1 back to v0)
    //
    //    New face A loop: chain_A + cut_bwd  (outer chain v0→v1, then cut backward v1→v0)
    //    New face B loop: chain_B + cut_fwd  (outer chain v1→v0→..., then cut forward v0→v1)
    //
    //    Wait: we want CCW winding to be maintained.  The original face has CCW outer loop.
    //    Splitting with a path from v0 to v1:
    //    - Face A's boundary = outer-chain from v0 to v1 + cut-back from v1 to v0
    //    - Face B's boundary = outer-chain from v1 to v0 + cut-forward from v0 to v1
    //
    //    The winding is inherited from the original loop.

    // Collect chain_A: half-edges from he_at_v0 up to (but not including) he_at_v1.
    // Collect chain_B: half-edges from he_at_v1 up to (but not including) he_at_v0.
    let chain_a: Vec<HalfEdgeId> = collect_chain(obj, he_at_v0, he_at_v1);
    let chain_b: Vec<HalfEdgeId> = collect_chain(obj, he_at_v1, he_at_v0);

    // 7. Create two new loops and a new face.
    //    face_a (keeps the original FaceId? no — both are new).
    //    Actually, to keep it simple: create loop_a and loop_b;
    //    keep the original face id for face_a; create a new face for face_b.

    // Update the original outer_loop to be loop_a (face A).
    // Create a new loop for face B.
    let loop_b_id = obj.loops.insert(Loop {
        face: FaceId::default(), // set below
        first_half_edge: HalfEdgeId::default(),
        kind: LoopKind::Outer,
    });

    // Face B is a new face (face A reuses the original FaceId).
    let src = &obj.faces[face];
    let face_b = Face {
        outer_loop: loop_b_id,
        inner_loops: Vec::new(), // holes assigned below
        plane: face_plane,       // same plane as original
        // Both halves of a split inherit the original face's material, UV
        // frame ( +  extension), and analytic surface; face A keeps them by
        // reusing its FaceId.
        material: src.material,
        back_material: src.back_material,
        uv_frame: src.uv_frame,
        surface: src.surface,
        blend: src.blend,
        attrs: src.attrs,
    };
    let face_b_id = obj.faces.insert(face_b);
    obj.loops[loop_b_id].face = face_b_id;

    // 8. Wire face A's loop: chain_a + cut_bwd.
    //    Loop A uses the original loop id (outer_loop).
    //    cut_bwd goes from v1 → v0, which is exactly what we need after chain_a.
    //
    //    chain_a ends at prev(he_at_v1): its last element leads TO v1.
    //    cut_bwd[0] starts at v1 (its origin = v1).
    //    cut_bwd last: ends at v0 (the next half-edge after the last cut_bwd would be he_at_v0).

    // The full sequence for face A:
    //   chain_a[0], chain_a[1], ..., chain_a.last(), cut_bwd[0], ..., cut_bwd.last()
    // then wraps back to chain_a[0].

    let loop_a_seq: Vec<HalfEdgeId> = chain_a
        .iter()
        .copied()
        .chain(cut_bwd.iter().copied())
        .collect();

    let loop_b_seq: Vec<HalfEdgeId> = chain_b
        .iter()
        .copied()
        .chain(cut_fwd.iter().copied())
        .collect();

    wire_loop_sequence(obj, &loop_a_seq, outer_loop, face);
    wire_loop_sequence(obj, &loop_b_seq, loop_b_id, face_b_id);

    // Update interior vertex outgoing pointers to cut half-edges.
    // interior_verts[i] = path_verts[i+1]; the departing forward half-edge is cut_fwd[i+1].
    for i in 0..interior_verts.len() {
        obj.vertices[interior_verts[i]].outgoing = cut_fwd[i + 1];
    }
    // v0 and v1 outgoing: they might already have valid outgoing (if they were pre-existing
    // vertices), but we should make sure v0's outgoing is in a valid loop.
    // The safest update: set outgoing to the first half-edge in a loop that starts there.
    obj.vertices[v0].outgoing = he_at_v0; // still in loop_a (chain_a starts at he_at_v0)
    // v1: he_at_v1 is now in loop_b, cut_bwd[0] is in loop_a.
    obj.vertices[v1].outgoing = he_at_v1; // in loop_b (chain_b starts at he_at_v1)

    // 9. Assign hole loops to the two result faces.
    let normal = face_plane.normal();

    // Remove inner loops from the original face (will be re-assigned).
    obj.faces[face].inner_loops.clear();

    for il in &inner_loops {
        let hole_pts: Vec<Point3> = obj.loop_positions(*il).collect();
        let outer_a_pts: Vec<Point3> = obj.loop_positions(outer_loop).collect();

        // Decide by testing the hole RING itself: the cut path is validated
        // to stay clear of every hole, so the hole lies on one side of the
        // cut, inside exactly one result face. A vertex-average "centroid"
        // is NOT a usable proxy — for a concave hole it can fall outside the
        // hole entirely (and inside the other result face), silently
        // assigning the hole to a face whose outer boundary does not contain
        // it; loop-ownership checks alone cannot catch that downstream
        // (rule 4: decide correctly here, never repair later).
        match hole_side(&hole_pts, &outer_a_pts, normal) {
            Some(true) => {
                // Assign to face A.
                obj.faces[face].inner_loops.push(*il);
                obj.loops[*il].face = face;
            }
            Some(false) => {
                // Assign to face B.
                obj.faces[face_b_id].inner_loops.push(*il);
                obj.loops[*il].face = face_b_id;
            }
            None => {
                // A hole straddling both result faces means the cut path
                // crosses hole territory in a way the up-front point/midpoint
                // validation did not see. No valid assignment exists —
                // refuse rather than guess (rule 4).
                return Err(StickyError::PathNotSimple);
            }
        }
    }

    // 10. Update the shell to include the new face.
    // The original face is still in the shell; add face_b_id.
    for shell in obj.shells.values_mut() {
        if shell.faces.contains(&face) {
            shell.faces.push(face_b_id);
            break;
        }
    }

    // 11. Recompute watertightness.
    obj.watertight = if obj.half_edges.values().all(|he| he.twin.is_some()) {
        WatertightState::Watertight
    } else {
        WatertightState::Open
    };

    Ok(FaceSplitReport {
        new_faces: [face, face_b_id],
        new_edges,
        split_boundary_edges,
        vertex_ends: Vec::new(),
    })
}

/// Core surgery for a cut whose two ends lie on the same HOLE loop `hole`
/// of `face` (on a cloned object; the caller validated the path).
///
/// The cut and one of the two hole chains between its ends bound a new
/// face (the lune); the cut and the other chain are the rerouted hole.
/// Hole half-edges carry `face`'s material on their left, so the lune's
/// sequence winds counter-clockwise seen from the normal (positive area)
/// and the rerouted hole's clockwise (negative). `face` keeps its handle,
/// its outer loop, and the hole's loop id; the lune is new and inherits
/// `face`'s attributes. Every other hole of `face` lying inside the lune
/// moves to it. Adds k vertices, k + 1 edges, and one face for k interior
/// path points, so `V − E + F − H` is unchanged.
fn do_split_face_hole(
    obj: &mut Object,
    face: FaceId,
    hole: LoopId,
    path: &[Point3],
    ep0: &EndpointHit,
    ep1: &EndpointHit,
) -> Result<FaceSplitReport, StickyError> {
    let face_plane = obj.faces[face].plane;
    let normal = face_plane.normal();

    // 1. Endpoint vertices on the hole loop (splitting a hole edge splits
    //    its twin in the face across it too). The loop id is stable across
    //    `split_boundary_edge`.
    let mut split_boundary_edges: Vec<(EdgeId, [EdgeId; 2])> = Vec::new();
    let v0 = match ep0 {
        EndpointHit::Vertex(v) => *v,
        EndpointHit::Edge { he, pos } => {
            let (v, dead_edge, new_edges) = split_boundary_edge(obj, *he, *pos);
            split_boundary_edges.push((dead_edge, new_edges));
            v
        }
    };
    let v1 = match ep1 {
        EndpointHit::Vertex(v) => *v,
        EndpointHit::Edge { he, pos } => {
            let live_he = live_edge_hit(obj, hole, *he, *pos)?;
            let (v, dead_edge, new_edges) = split_boundary_edge(obj, live_he, *pos);
            split_boundary_edges.push((dead_edge, new_edges));
            v
        }
    };
    if v0 == v1 {
        return Err(StickyError::PathNotSimple);
    }

    // 2. The hole half-edges leaving each end.
    let at = |obj: &Object, v: VertexId| {
        obj.loop_half_edges(hole)
            .find(|&h| obj.half_edges[h].origin == v)
            .ok_or(StickyError::WouldCorrupt)
    };
    let he_at_v0 = at(obj, v0)?;
    let he_at_v1 = at(obj, v1)?;

    // 3–5. The cut's vertices and twinned chains.
    let (interior_verts, cut_fwd, cut_bwd, new_edges) = build_cut_chains(obj, path, v0, v1, hole);

    // 6. The two closed sequences, and which one is the lune.
    let chain_a = collect_chain(obj, he_at_v0, he_at_v1);
    let chain_b = collect_chain(obj, he_at_v1, he_at_v0);
    let seq_x: Vec<HalfEdgeId> = chain_a.iter().chain(cut_bwd.iter()).copied().collect();
    let seq_y: Vec<HalfEdgeId> = chain_b.iter().chain(cut_fwd.iter()).copied().collect();
    let area = |obj: &Object, seq: &[HalfEdgeId]| {
        let pts: Vec<Point3> = seq
            .iter()
            .map(|&h| obj.vertices[obj.half_edges[h].origin].position)
            .collect();
        signed_area_on_plane(&pts, normal)
    };
    let (ax, ay) = (area(obj, &seq_x), area(obj, &seq_y));
    let min_area = tol::POINT_MERGE * tol::POINT_MERGE;
    let (lune_seq, hole_seq) = if ax > min_area && ay < 0.0 {
        (seq_x, seq_y)
    } else if ay > min_area && ax < 0.0 {
        (seq_y, seq_x)
    } else {
        return Err(StickyError::WouldCorrupt);
    };

    // 7. The lune: a new face with a new outer loop, `face`'s attributes.
    let lune_loop = obj.loops.insert(Loop {
        face: FaceId::default(), // set by wire_loop_sequence
        first_half_edge: HalfEdgeId::default(),
        kind: LoopKind::Outer,
    });
    let src = &obj.faces[face];
    let lune_face = Face {
        outer_loop: lune_loop,
        inner_loops: Vec::new(),
        plane: face_plane,
        material: src.material,
        back_material: src.back_material,
        uv_frame: src.uv_frame,
        surface: src.surface,
        blend: src.blend,
        attrs: src.attrs,
    };
    let lune = obj.faces.insert(lune_face);
    wire_loop_sequence(obj, &lune_seq, lune_loop, lune);
    // 8. The rerouted hole keeps its loop id (still Inner, still `face`'s).
    wire_loop_sequence(obj, &hole_seq, hole, face);

    for (i, &v) in interior_verts.iter().enumerate() {
        obj.vertices[v].outgoing = cut_fwd[i + 1];
    }
    obj.vertices[v0].outgoing = he_at_v0;
    obj.vertices[v1].outgoing = he_at_v1;

    // 9. Every other hole of `face` inside the lune moves to it; one
    //    straddling the cut cannot be assigned (the up-front gates make
    //    that unreachable — refuse rather than guess, rule 4).
    let lune_pts: Vec<Point3> = obj.loop_positions(lune_loop).collect();
    let others: Vec<LoopId> = obj.faces[face]
        .inner_loops
        .iter()
        .copied()
        .filter(|&il| il != hole)
        .collect();
    for il in others {
        let pts: Vec<Point3> = obj.loop_positions(il).collect();
        match hole_side(&pts, &lune_pts, normal) {
            Some(true) => {
                obj.faces[face].inner_loops.retain(|&l| l != il);
                obj.faces[lune].inner_loops.push(il);
                obj.loops[il].face = lune;
            }
            Some(false) => {}
            None => return Err(StickyError::PathNotSimple),
        }
    }

    // 10. Shell membership and watertightness.
    for shell in obj.shells.values_mut() {
        if shell.faces.contains(&face) {
            shell.faces.push(lune);
            break;
        }
    }
    obj.watertight = if obj.half_edges.values().all(|he| he.twin.is_some()) {
        WatertightState::Watertight
    } else {
        WatertightState::Open
    };

    Ok(FaceSplitReport {
        new_faces: [face, lune],
        new_edges,
        split_boundary_edges,
        vertex_ends: Vec::new(),
    })
}

/// Steps 3–5 of a face split, shared by [`do_split_face`] and
/// [`do_split_face_hole`]: inserts the path's interior vertices and the
/// cut's twinned half-edge chains — `cut_fwd` (v0 → v1) and `cut_bwd`
/// (v1 → v0), each internally linked, every half-edge provisionally in
/// `placeholder_loop` until the caller wires the result loops — with one
/// new edge per path segment, in path order. Returns
/// `(interior_verts, cut_fwd, cut_bwd, new_edges)`.
pub(crate) fn build_cut_chains(
    obj: &mut Object,
    path: &[Point3],
    v0: VertexId,
    v1: VertexId,
    placeholder_loop: LoopId,
) -> (Vec<VertexId>, Vec<HalfEdgeId>, Vec<HalfEdgeId>, Vec<EdgeId>) {
    // 3. Build the interior path vertices.
    //    path[0] and path.last() are the endpoints; intermediate points are new vertices.
    let interior_pts: Vec<Point3> = path[1..path.len() - 1].to_vec();
    let interior_verts: Vec<VertexId> = interior_pts
        .iter()
        .map(|&pos| {
            // Placeholder outgoing; will be set below.
            obj.vertices.insert(Vertex {
                position: pos,
                outgoing: HalfEdgeId::default(),
            })
        })
        .collect();

    // 4. The cut produces two new directed half-edge chains along the path:
    //    - "forward": v0 → ... → v1 (used in face A's loop)
    //    - "backward": v1 → ... → v0 (used in face B's loop)
    //
    //    These come in twin pairs: one new Edge per path segment.
    //
    //    Path vertices in order: v0, interior_verts..., v1
    let path_verts: Vec<VertexId> = {
        let mut v = vec![v0];
        v.extend_from_slice(&interior_verts);
        v.push(v1);
        v
    };
    let n_path_segs = path_verts.len() - 1;

    // Insert the half-edges for the cut.
    let mut cut_fwd: Vec<HalfEdgeId> = Vec::with_capacity(n_path_segs);
    let mut cut_bwd: Vec<HalfEdgeId> = Vec::with_capacity(n_path_segs);
    let mut new_edges: Vec<EdgeId> = Vec::with_capacity(n_path_segs);

    // Every half-edge starts in `placeholder_loop`; the caller wires the
    // real loops.

    // First pass: create all forward and backward half-edges without wiring twins yet.
    // cut_fwd[i]: goes from path_verts[i] to path_verts[i+1]    (0 = v0, last = v1)
    // cut_bwd[i]: goes from path_verts[n_path_segs-i] to path_verts[n_path_segs-i-1]
    //             i.e. cut_bwd[0] starts at v1, cut_bwd.last() ends at v0.
    // Twin pairing: cut_fwd[i] ↔ cut_bwd[n_path_segs-1-i]
    //   (cut_fwd[i] goes v→w, cut_bwd[n_path_segs-1-i] goes w→v).
    for i in 0..n_path_segs {
        let h_fwd = obj.half_edges.insert(HalfEdge {
            origin: path_verts[i],
            twin: None, // set in second pass
            next: HalfEdgeId::default(),
            prev: HalfEdgeId::default(),
            edge: EdgeId::default(),
            loop_id: placeholder_loop, // fixed later
        });
        let h_bwd = obj.half_edges.insert(HalfEdge {
            origin: path_verts[n_path_segs - i], // reverse direction
            twin: None,
            next: HalfEdgeId::default(),
            prev: HalfEdgeId::default(),
            edge: EdgeId::default(),
            loop_id: placeholder_loop, // fixed later
        });
        cut_fwd.push(h_fwd);
        cut_bwd.push(h_bwd);
    }
    // Second pass: wire twin pairs and create Edge records.
    // cut_fwd[i] (path_verts[i]→path_verts[i+1]) pairs with
    // cut_bwd[n_path_segs-1-i] (path_verts[i+1]→path_verts[i]).
    for (i, &h_fwd) in cut_fwd.iter().enumerate() {
        let j = n_path_segs - 1 - i; // twin index in cut_bwd
        let h_bwd = cut_bwd[j];
        let edge_id = obj.edges.insert(Edge {
            half_edge: h_fwd,
            twin_half_edge: Some(h_bwd),
            curve: None,
            soft: false,
            crease: false,
            polygon: None,
            attrs: AttrSlot::NONE,
        });
        obj.half_edges[h_fwd].edge = edge_id;
        obj.half_edges[h_bwd].edge = edge_id;
        obj.half_edges[h_fwd].twin = Some(h_bwd);
        obj.half_edges[h_bwd].twin = Some(h_fwd);
        new_edges.push(edge_id);
    }
    // cut_bwd is in order v1→v0:
    // cut_bwd[0].origin = path_verts[n_path_segs] = v1
    // cut_bwd[1].origin = path_verts[n_path_segs - 1]
    // cut_bwd.last().origin = path_verts[1]  (the last interior vertex or v0 if single-seg)
    // So cut_bwd is already in the correct backward order (v1 → ... → v0).

    // 5. Wire next/prev within each cut chain.
    for i in 0..n_path_segs {
        if i + 1 < n_path_segs {
            obj.half_edges[cut_fwd[i]].next = cut_fwd[i + 1];
            obj.half_edges[cut_fwd[i + 1]].prev = cut_fwd[i];
        }
    }
    for i in 0..n_path_segs {
        if i + 1 < n_path_segs {
            obj.half_edges[cut_bwd[i]].next = cut_bwd[i + 1];
            obj.half_edges[cut_bwd[i + 1]].prev = cut_bwd[i];
        }
    }

    (interior_verts, cut_fwd, cut_bwd, new_edges)
}

/// Collect the half-edge chain starting at `start` and stopping just before `stop`.
/// The chain includes `start` but not `stop`.
fn collect_chain(obj: &Object, start: HalfEdgeId, stop: HalfEdgeId) -> Vec<HalfEdgeId> {
    let mut chain = Vec::new();
    let mut current = start;
    loop {
        chain.push(current);
        current = obj.half_edges[current].next;
        if current == stop {
            break;
        }
        // Safety guard against infinite loops (shouldn't happen with valid topology).
        if chain.len() > obj.half_edges.len() + 1 {
            panic!("collect_chain: infinite loop detected — broken topology");
        }
    }
    chain
}

/// Wire a sequence of half-edges into a closed loop, setting `next`, `prev`,
/// and `loop_id` for each.  Also sets `first_half_edge` on the loop.
pub(crate) fn wire_loop_sequence(
    obj: &mut Object,
    seq: &[HalfEdgeId],
    loop_id: LoopId,
    face_id: FaceId,
) {
    let n = seq.len();
    for i in 0..n {
        let h = seq[i];
        obj.half_edges[h].next = seq[(i + 1) % n];
        obj.half_edges[h].prev = seq[(i + n - 1) % n];
        obj.half_edges[h].loop_id = loop_id;
    }
    obj.loops[loop_id].first_half_edge = seq[0];
    obj.loops[loop_id].face = face_id;
}

/// Split a boundary (or interior) half-edge at a given position, inserting a
/// new vertex.  The original edge is removed; two new edges replace it.  The
/// neighbor face's loop (twin) is also split consistently.
///
/// Returns `(new_vertex, dead_edge_id, [edge_a_id, edge_b_id])`.
///
/// - `edge_a_id` covers `origin → new_vertex`
/// - `edge_b_id` covers `new_vertex → original_dest`
pub(crate) fn split_boundary_edge(
    obj: &mut Object,
    he: HalfEdgeId,
    pos: Point3,
) -> (VertexId, EdgeId, [EdgeId; 2]) {
    let h = obj.half_edges[he];
    let next_he = h.next;
    let prev_he = h.prev;
    let edge_id = h.edge;
    let loop_id = h.loop_id;
    let dest_v = obj.half_edges[next_he].origin;
    // Unlike `curve` (dropped below — a chord midpoint sits inside the
    // circle, so a split fragment is no longer a valid chord), `soft` is a
    // pure adjacency/shading classification a mid-edge split doesn't
    // invalidate: both fragments still join the exact same pair of faces
    // along the exact same drawn curve the whole edge did. Read it before
    // the original `Edge` is removed below and carry it to both fragments.
    let was_soft = obj.edges[edge_id].soft;
    let was_crease = obj.edges[edge_id].crease;
    // A piece of a polygon's side is still that polygon's side.
    let was_polygon = obj.edges[edge_id].polygon;
    // Both fragments keep the edge's attribute dictionary (same slot: the
    // dictionary is a value, so sharing it is safe).
    let was_attrs = obj.edges[edge_id].attrs;

    // Insert the new vertex.
    let new_v = obj.vertices.insert(Vertex {
        position: pos,
        outgoing: HalfEdgeId::default(), // set below
    });

    // Create two new half-edges for the "forward" side (in `he`'s loop).
    // h_a: origin → new_v
    // h_b: new_v → dest_v
    let h_a = obj.half_edges.insert(HalfEdge {
        origin: h.origin,
        twin: None,
        next: HalfEdgeId::default(),
        prev: prev_he,
        edge: EdgeId::default(),
        loop_id,
    });
    let h_b = obj.half_edges.insert(HalfEdge {
        origin: new_v,
        twin: None,
        next: next_he,
        prev: h_a,
        edge: EdgeId::default(),
        loop_id,
    });
    obj.half_edges[h_a].next = h_b;
    obj.half_edges[prev_he].next = h_a;
    obj.half_edges[next_he].prev = h_b;
    obj.vertices[new_v].outgoing = h_b;

    // Handle the twin side.
    let edge_a_id;
    let edge_b_id;
    // A live half-edge originating at `dest_v` to re-point its `outgoing` to, if
    // the split invalidates the one it currently caches (twin case only — see
    // the outgoing repair below).
    let mut dest_outgoing_fix: Option<HalfEdgeId> = None;

    if let Some(twin_he_id) = h.twin {
        let t = obj.half_edges[twin_he_id];
        let twin_next = t.next;
        let twin_prev = t.prev;
        let twin_loop = t.loop_id;

        // Twin goes in the opposite direction: it goes from dest_v → origin.
        // After split: t_a covers dest_v → new_v, t_b covers new_v → origin.
        let t_a = obj.half_edges.insert(HalfEdge {
            origin: dest_v,
            twin: None,
            next: HalfEdgeId::default(),
            prev: twin_prev,
            edge: EdgeId::default(),
            loop_id: twin_loop,
        });
        let t_b = obj.half_edges.insert(HalfEdge {
            origin: new_v,
            twin: None,
            next: twin_next,
            prev: t_a,
            edge: EdgeId::default(),
            loop_id: twin_loop,
        });
        obj.half_edges[t_a].next = t_b;
        obj.half_edges[twin_prev].next = t_a;
        obj.half_edges[twin_next].prev = t_b;

        // Pair: h_a ↔ t_b, h_b ↔ t_a.
        // h_a goes origin → new_v; its twin should go new_v → origin = t_b.
        // h_b goes new_v → dest_v; its twin should go dest_v → new_v = t_a.
        edge_a_id = obj.edges.insert(Edge {
            half_edge: h_a,
            twin_half_edge: Some(t_b),
            curve: None,
            soft: was_soft,
            crease: was_crease,
            polygon: was_polygon,
            attrs: was_attrs,
        });
        edge_b_id = obj.edges.insert(Edge {
            half_edge: h_b,
            twin_half_edge: Some(t_a),
            curve: None,
            soft: was_soft,
            crease: was_crease,
            polygon: was_polygon,
            attrs: was_attrs,
        });
        obj.half_edges[h_a].edge = edge_a_id;
        obj.half_edges[t_b].edge = edge_a_id;
        obj.half_edges[h_a].twin = Some(t_b);
        obj.half_edges[t_b].twin = Some(h_a);

        obj.half_edges[h_b].edge = edge_b_id;
        obj.half_edges[t_a].edge = edge_b_id;
        obj.half_edges[h_b].twin = Some(t_a);
        obj.half_edges[t_a].twin = Some(h_b);

        // `t_a` is the new half-edge originating at `dest_v` (dest_v → new_v);
        // use it to heal `dest_v.outgoing` if it cached the about-to-die twin.
        dest_outgoing_fix = Some(t_a);

        // The twin's loop needs the same first_half_edge repair as `he`'s own
        // loop below: the removed twin may be the neighbor loop's anchor.
        if obj.loops[twin_loop].first_half_edge == twin_he_id {
            obj.loops[twin_loop].first_half_edge = t_a;
        }

        // Remove old twin half-edge.
        obj.half_edges.remove(twin_he_id);
    } else {
        // Boundary edge (no twin). A split at an interior point puts the new
        // vertex INSIDE any circle the edge was a chord of (a chord midpoint
        // is nearer the center than the radius), so the fragments are no
        // longer valid chords — drop the claim (map-or-drop). `was_soft` is
        // always `false` here in practice (the validator requires a soft
        // edge to have a twin — see `validate.rs`), but it's carried anyway
        // for the same reason as the twin branch above rather than assumed.
        edge_a_id = obj.edges.insert(Edge {
            half_edge: h_a,
            twin_half_edge: None,
            curve: None,
            soft: was_soft,
            crease: was_crease,
            polygon: was_polygon,
            attrs: was_attrs,
        });
        edge_b_id = obj.edges.insert(Edge {
            half_edge: h_b,
            twin_half_edge: None,
            curve: None,
            soft: was_soft,
            crease: was_crease,
            polygon: was_polygon,
            attrs: was_attrs,
        });
        obj.half_edges[h_a].edge = edge_a_id;
        obj.half_edges[h_b].edge = edge_b_id;
    }

    // Update the loop's first_half_edge if it pointed at the removed he.
    if obj.loops[loop_id].first_half_edge == he {
        obj.loops[loop_id].first_half_edge = h_a;
    }

    // Remove old half-edge and edge.
    obj.half_edges.remove(he);
    obj.edges.remove(edge_id);

    // Repair endpoint vertices' cached `outgoing`. A vertex's `outgoing` is any
    // one valid half-edge originating there; `he` (and its twin) are gone, so a
    // vertex that cached one of them is now dangling. The new vertex was set
    // above; the two endpoints (`h.origin` and `dest_v`) are the only others
    // that could have referenced the removed half-edges. Re-point them order-
    // independently — `h_a` originates at `h.origin`, `t_a` (twin case) at
    // `dest_v`. This mirrors the merge path's outgoing healing.
    if !obj.half_edges.contains_key(obj.vertices[h.origin].outgoing) {
        obj.vertices[h.origin].outgoing = h_a; // h_a.origin == h.origin
    }
    if let Some(t_a) = dest_outgoing_fix
        && !obj.half_edges.contains_key(obj.vertices[dest_v].outgoing)
    {
        obj.vertices[dest_v].outgoing = t_a; // t_a.origin == dest_v
    }

    (new_v, edge_id, [edge_a_id, edge_b_id])
}

/// Core merge surgery on a cloned object.
///
/// Merges face_a and face_b (both with known coplanar outer loops) by
/// dissolving the entire shared boundary chain between them.
fn do_merge_faces(
    obj: &mut Object,
    face_a: FaceId,
    face_b: FaceId,
    keep_vertices: &[Point3],
) -> Result<FaceMergeReport, StickyError> {
    let outer_a = obj.faces[face_a].outer_loop;
    let outer_b = obj.faces[face_b].outer_loop;
    let face_b_surface = obj.faces[face_b].surface;
    let face_b_blend = obj.faces[face_b].blend;

    // Snapshot each input face's attribute state, pinned to a point strictly
    // inside it, BEFORE surgery: undoing this merge must give each side back
    // exactly what it carried (paint, UV frame, analytic surface), never a
    // copy of the survivor's. Geometric pinning makes the restoration
    // independent of which fragment the undo-split puts on which handle.
    //
    // BEST EFFORT, never a refusal: a face too thin to pin an interior
    // point in (every ordinate within `tol::POINT_MERGE` of another — a
    // sub-nanometer sliver, constructible only from imported polygon soup)
    // snapshots as `None` and the merge proceeds exactly as it always has;
    // undo then inherits the survivor's attributes for that face only.
    // Refusing here would reject merges the carrier itself accepts.
    let prior_attrs = [attrs_snapshot(obj, face_a), attrs_snapshot(obj, face_b)];

    // 1. Find all half-edges on outer_a whose twin is on outer_b.
    //    These form the shared chain(s).  There must be at least one.
    let hes_a: Vec<HalfEdgeId> = obj.loop_half_edges(outer_a).collect();
    let hes_b_set: std::collections::BTreeSet<HalfEdgeId> = obj.loop_half_edges(outer_b).collect();

    // Find the starting half-edge on outer_a that is in the shared chain,
    // preceded by a non-shared half-edge. This ensures we start at a boundary
    // of the shared chain.
    let shared_on_a: Vec<HalfEdgeId> = hes_a
        .iter()
        .copied()
        .filter(|&h| {
            obj.half_edges[h]
                .twin
                .map(|t| hes_b_set.contains(&t))
                .unwrap_or(false)
        })
        .collect();

    if shared_on_a.is_empty() {
        // No shared edges — the two faces are not adjacent.
        return Err(StickyError::FacesNotCoplanar);
    }

    let mut removed_edges: Vec<EdgeId> = shared_on_a
        .iter()
        .map(|&h| obj.half_edges[h].edge)
        .collect();

    // 2. Find the entry and exit points of the shared chain on outer_a.
    //    "entry" = first shared half-edge on outer_a (whose prev is not shared)
    //    "exit"  = last shared half-edge on outer_a (whose next is not shared)
    //
    //    We may have multiple disconnected shared chains.  The contract says:
    //    "the entire shared chain dissolves."  With two valid adjacent faces,
    //    there's exactly one connected chain of shared edges (two manifold faces
    //    can share a connected boundary, not multiple disconnected segments,
    //    without being non-manifold).  We handle a single chain.

    // Find the start of the chain: a shared half-edge whose prev is NOT shared.
    let shared_set_a: std::collections::BTreeSet<HalfEdgeId> =
        shared_on_a.iter().copied().collect();

    // No chain start means EVERY half-edge of face_a's outer loop is shared
    // with face_b: face_a is a disk filling (part of) face_b's boundary —
    // the sub-face/hole shape, whose dissolution is `merge_inner_face`'s
    // surgery, not this one. Reachable through the boolean seam-dissolution
    // path when a coverage piece shares its whole ring; refuse typed rather
    // than walk a chain that has no endpoints (rule 4).
    let Some(chain_start_a) = shared_on_a.iter().copied().find(|&h| {
        let prev = obj.half_edges[h].prev;
        !shared_set_a.contains(&prev)
    }) else {
        return Err(StickyError::SharedChainCoversBoundary);
    };

    // Walk the shared chain on outer_a (chain_a_seq starts at chain_start_a
    // and continues while the next half-edge is also shared).
    let mut chain_a_seq: Vec<HalfEdgeId> = Vec::new();
    {
        let mut cur = chain_start_a;
        loop {
            chain_a_seq.push(cur);
            let nxt = obj.half_edges[cur].next;
            if shared_set_a.contains(&nxt) {
                cur = nxt;
            } else {
                break;
            }
        }
    }

    // The walk above follows ONE connected run. If it did not cover every
    // shared half-edge, the two faces meet along two or more disconnected
    // chains (a bridge/dogbone adjacency) and the splice below would strand
    // the other chains' half-edges on deleted Edge records. Refuse instead —
    // supporting this needs the merged boundary rebuilt as outer + hole
    // loops, which this op does not do yet.
    if chain_a_seq.len() != shared_on_a.len() {
        return Err(StickyError::SharedChainDisconnected);
    }

    // The corresponding chain on outer_b (in reverse order of chain_a).
    // chain_a[0]'s twin is on outer_b; that twin goes B→A, which is the last
    // segment of the shared portion on B.  We need the chain on B in the
    // order they appear around outer_b.
    //
    // The twin of chain_a_seq[i] is on outer_b and goes in reverse direction.
    // twin of chain_a[0] originates at dest(chain_a[0]) = origin(chain_a[1]) (or v1).
    //
    // chain_b in outer_b order is: twin(chain_a.last()), ..., twin(chain_a[0]).
    let chain_b_seq: Vec<HalfEdgeId> = chain_a_seq
        .iter()
        .rev()
        .map(|&h| obj.half_edges[h].twin.expect("shared edge has twin"))
        .collect();

    // 3. Collect the non-shared portions of outer_a and outer_b.
    //    non_a = chain from next(chain_a.last()) to prev(chain_a[0]) (exclusive).
    //    non_b = chain from next(chain_b.last()) to prev(chain_b[0]) (exclusive).

    // last element of chain_a_seq: the half-edge just before re-entering non-shared territory.
    let chain_a_last = *chain_a_seq.last().unwrap();
    let chain_a_first = chain_a_seq[0];
    let chain_b_last = *chain_b_seq.last().unwrap();
    let chain_b_first = chain_b_seq[0];

    let after_chain_a = obj.half_edges[chain_a_last].next; // first non-shared on A (departs chain_a_start_v)
    let after_chain_b = obj.half_edges[chain_b_last].next; // first non-shared on B (departs chain_b_start_v)

    // The endpoints of the shared chain: two vertices that were inserted by
    // split_boundary_edge if endpoints landed on edge interiors.  They survive
    // the chain dissolve and may need boundary healing (see step 7 below).
    //   chain_a_start_v = origin of chain_a_first (= origin of the chain from face A's side)
    //   chain_b_start_v = origin of chain_b_first (= destination of the chain from face A's side)
    let chain_a_start_v = obj.half_edges[chain_a_first].origin;
    let chain_b_start_v = obj.half_edges[chain_b_first].origin;

    // non_a: from after_chain_a to before_chain_a (inclusive).
    let non_a: Vec<HalfEdgeId> = collect_chain(obj, after_chain_a, chain_a_first);
    // non_b: from after_chain_b to before_chain_b (inclusive).
    let non_b: Vec<HalfEdgeId> = collect_chain(obj, after_chain_b, chain_b_first);

    // 4. Build the merged outer loop: non_a + non_b (all on face_a's loop).
    //    The merged boundary goes:
    //      non_a[0] → ... → non_a.last() → non_b[0] → ... → non_b.last() → non_a[0]
    //
    //    Joining: non_a.last() (arriving at chain_a_start_v) now points to
    //             non_b[0] (after_chain_b, departing from chain_b_start_v).
    //             non_b.last() now points to non_a[0] (after_chain_a).

    let merged_seq: Vec<HalfEdgeId> = non_a.iter().copied().chain(non_b.iter().copied()).collect();

    // A vertex the merged loop would visit twice means the two faces also
    // touch away from the run (at a corner): the merged outer loop would
    // pinch there. Refuse before any mutation.
    {
        let origins: Vec<VertexId> = merged_seq
            .iter()
            .map(|&h| obj.half_edges[h].origin)
            .collect();
        let distinct: std::collections::BTreeSet<VertexId> = origins.iter().copied().collect();
        if distinct.len() != origins.len() {
            return Err(StickyError::SharedChainDisconnected);
        }
    }

    // Completion check, BEFORE any mutation: the chain walks and non-shared
    // collects are disjoint next-pointer walks, so count equality means they
    // jointly account for every half-edge of both outer loops. Anything
    // unaccounted for would survive the splice still pointing at the removed
    // outer_b loop (seen through the boolean seam-dissolution path on
    // annular operands whose boundary wiring the walks above do not cover).
    // Refuse typed rather than strand a half-edge (rule 4).
    let accounted = chain_a_seq.len() + chain_b_seq.len() + merged_seq.len();
    let outer_total = obj.loop_half_edges(outer_a).count() + obj.loop_half_edges(outer_b).count();
    if accounted != outer_total {
        return Err(StickyError::WouldCorrupt);
    }

    // 5. Wire the merged loop on outer_a.
    wire_loop_sequence(obj, &merged_seq, outer_a, face_a);

    // 6. Find interior vertices of the shared chain (those that are not the
    //    chain endpoints and will be fully orphaned after the chain dissolves).
    let mut candidate_orphans: std::collections::BTreeSet<VertexId> =
        std::collections::BTreeSet::new();
    for &h in &chain_a_seq {
        let v = obj.half_edges[h].origin;
        if v != chain_a_start_v && v != chain_b_start_v {
            candidate_orphans.insert(v);
        }
    }
    for &h in &chain_b_seq {
        let v = obj.half_edges[h].origin;
        if v != chain_a_start_v && v != chain_b_start_v {
            candidate_orphans.insert(v);
        }
    }

    // 7. Remove the shared half-edges and their edges.
    for &h in chain_a_seq.iter().chain(chain_b_seq.iter()) {
        obj.half_edges.remove(h);
    }
    for &e in &removed_edges {
        obj.edges.remove(e);
    }

    // 8. Remove actually-orphaned interior chain vertices.
    for v in &candidate_orphans {
        let still_in_use = obj.half_edges.values().any(|he| he.origin == *v);
        if !still_in_use {
            obj.vertices.remove(*v);
        }
    }

    // 9. Boundary healing: each chain-endpoint vertex now has exactly two
    //    incident edges in the merged boundary and in its neighbor face(s).
    //    If those two edges are collinear (their directions have a cross-product
    //    length below tol::NORMAL_DIRECTION), the vertex is a scar from a
    //    split_boundary_edge call and must be dissolved.
    //
    // The endpoint VERTICES are captured up front and each one's live
    // incoming/outgoing half-edges are re-derived at heal time, never taken
    // from pre-heal ids: healing the first endpoint can consume the
    // half-edges the second endpoint's stale pair referenced (a triangular
    // neighbor's single non-shared half-edge, for example), and skipping the
    // second endpoint in that case made the heal outcome depend on which
    // side happened to be `face_a` — the merge edge's primary-half-edge
    // orientation, i.e. internal representation state. Identical geometric
    // input must heal identically (the determinism invariant; History replay
    // verifies redo results against the recorded state and fails typed on
    // any asymmetry).
    let healing_removed_edges = heal_run_endpoints(
        obj,
        outer_a,
        [chain_a_start_v, chain_b_start_v],
        keep_vertices,
    );

    // 10. Fix any remaining broken outgoing pointers (shared-chain endpoints
    //     that are still present but whose outgoing pointed into the dissolved chain).
    repair_dangling_outgoing(obj);

    // 11. Combine inner loops from face_b into face_a.
    let inner_b: Vec<LoopId> = obj.faces[face_b].inner_loops.clone();
    for il in inner_b {
        obj.loops[il].face = face_a;
        obj.faces[face_a].inner_loops.push(il);
    }

    // 12. Remove face_b and its outer loop.
    obj.loops.remove(outer_b);
    obj.faces.remove(face_b);
    for shell in obj.shells.values_mut() {
        shell.faces.retain(|&f| f != face_b);
    }

    // 13. Refit plane for the merged face over the merged boundary. The
    //     walk is CHECKED, not assumed: a shared-chain configuration whose
    //     surgery left the merged loop wired through removed half-edges
    //     (seen in the boolean seam-dissolution path when a chain endpoint
    //     also touches a hole ring or a third coplanar face) must surface
    //     as the typed WouldCorrupt refusal — the caller discards the
    //     clone — rather than a panic on a dead key before validation can
    //     run (rule 4: refuse loudly, never crash).
    let boundary_pts: Vec<Point3> = {
        let Some(lp) = obj.loops.get(outer_a) else {
            return Err(StickyError::WouldCorrupt);
        };
        let first = lp.first_half_edge;
        let mut pts = Vec::new();
        let mut cur = first;
        let mut closed = false;
        for _ in 0..=obj.half_edges.len() {
            let Some(he) = obj.half_edges.get(cur) else {
                return Err(StickyError::WouldCorrupt);
            };
            let Some(v) = obj.vertices.get(he.origin) else {
                return Err(StickyError::WouldCorrupt);
            };
            pts.push(v.position);
            cur = he.next;
            if cur == first {
                closed = true;
                break;
            }
        }
        if !closed {
            return Err(StickyError::WouldCorrupt);
        }
        pts
    };
    let hole_pts: Vec<Point3> = obj.faces[face_a]
        .inner_loops
        .iter()
        .flat_map(|&l| obj.loop_positions(l))
        .collect();
    if let Ok(new_plane) =
        crate::serialize::own_ring_plane(&boundary_pts, &hole_pts, obj.planarity_tol)
    {
        obj.faces[face_a].plane = new_plane;
    }
    // The survivor keeps its analytic surface only when both faces claimed
    // one wall and the claim holds on the merged face (map-or-drop:
    // absorbing area from a face on a different — or no — cylinder would
    // make the claim a lie). `face_b_surface` was captured before face_b
    // died.
    let merged_points: Vec<Point3> = boundary_pts.iter().chain(&hole_pts).copied().collect();
    obj.faces[face_a].surface = kept_claim(
        obj.faces[face_a].surface,
        &[face_b_surface],
        &obj.faces[face_a].plane,
        &merged_points,
        obj.planarity_tol,
    );
    // The blend tag is kept only when both faces carry the same one.
    if obj.faces[face_a].blend != face_b_blend {
        obj.faces[face_a].blend = None;
    }
    // (If refit fails, keep the original plane — shouldn't happen with valid geometry.)

    // 14. Recompute watertightness.
    obj.watertight = if obj.half_edges.values().all(|he| he.twin.is_some()) {
        WatertightState::Watertight
    } else {
        WatertightState::Open
    };

    removed_edges.extend(healing_removed_edges);
    Ok(FaceMergeReport {
        merged_face: face_a,
        removed_edges,
        prior_attrs,
    })
}

/// Core surgery for a merge across a hole boundary (on a cloned object):
/// `inner`'s outer loop shares one run of edges with `hole`, a hole loop of
/// `owner`. `inner` dissolves into `owner` — `owner` keeps its handle, its
/// outer loop, its plane, and its attributes (the dissolved face's paint is
/// recorded in the report for undo) — and the hole is rerouted around what
/// was dissolved: the run is removed and the rest of `inner`'s outer loop
/// joins the hole. `inner`'s own holes move to `owner`.
///
/// Refuses, leaving the clone to be discarded: the run covers `inner`'s
/// whole outer loop or the whole hole ([`StickyError::SharedChainCoversBoundary`]
/// — dissolving a whole imprint is `merge_inner_face`'s job), the two meet
/// along several runs, or `inner` also touches the hole at a vertex off the
/// run so the rerouted hole would pinch ([`StickyError::SharedChainDisconnected`]).
fn do_merge_into_hole(
    obj: &mut Object,
    inner: FaceId,
    owner: FaceId,
    hole: LoopId,
    keep_vertices: &[Point3],
) -> Result<FaceMergeReport, StickyError> {
    let outer_in = obj.faces[inner].outer_loop;
    let inner_surface = obj.faces[inner].surface;
    let inner_blend = obj.faces[inner].blend;
    let normal = obj.faces[owner].plane.normal();
    let prior_attrs = [attrs_snapshot(obj, inner), attrs_snapshot(obj, owner)];

    // 1. The run: half-edges of `inner`'s outer loop twinned into the hole.
    let hes_in: Vec<HalfEdgeId> = obj.loop_half_edges(outer_in).collect();
    let hole_hes: std::collections::BTreeSet<HalfEdgeId> = obj.loop_half_edges(hole).collect();
    let shared: Vec<HalfEdgeId> = hes_in
        .iter()
        .copied()
        .filter(|&h| {
            obj.half_edges[h]
                .twin
                .is_some_and(|t| hole_hes.contains(&t))
        })
        .collect();
    if shared.is_empty() {
        return Err(StickyError::FacesNotCoplanar);
    }
    let shared_set: std::collections::BTreeSet<HalfEdgeId> = shared.iter().copied().collect();
    let Some(run_start) = shared
        .iter()
        .copied()
        .find(|&h| !shared_set.contains(&obj.half_edges[h].prev))
    else {
        return Err(StickyError::SharedChainCoversBoundary);
    };
    let mut run: Vec<HalfEdgeId> = vec![run_start];
    loop {
        let nxt = obj.half_edges[*run.last().expect("non-empty")].next;
        if !shared_set.contains(&nxt) {
            break;
        }
        run.push(nxt);
    }
    if run.len() != shared.len() {
        return Err(StickyError::SharedChainDisconnected);
    }
    if run.len() == hole_hes.len() {
        return Err(StickyError::SharedChainCoversBoundary);
    }

    // 2. The hole side of the run (hole order), and the two remainders.
    let chain_h: Vec<HalfEdgeId> = run
        .iter()
        .rev()
        .map(|&h| obj.half_edges[h].twin.expect("a run half-edge has a twin"))
        .collect();
    let (run_first, run_last) = (run[0], *run.last().expect("non-empty"));
    let (h_first, h_last) = (chain_h[0], *chain_h.last().expect("non-empty"));
    let v_start = obj.half_edges[run_first].origin;
    let v_end = obj.half_edges[h_first].origin;
    let non_in = collect_chain(obj, obj.half_edges[run_last].next, run_first);
    let non_h = collect_chain(obj, obj.half_edges[h_last].next, h_first);
    let merged: Vec<HalfEdgeId> = non_in.iter().chain(non_h.iter()).copied().collect();

    // 3. Checks before any mutation. A vertex the merged loop visits twice
    //    means `inner` also touches the hole away from the run: the
    //    rerouted hole would pinch there.
    let origins: Vec<VertexId> = merged.iter().map(|&h| obj.half_edges[h].origin).collect();
    let distinct: std::collections::BTreeSet<VertexId> = origins.iter().copied().collect();
    if distinct.len() != origins.len() {
        return Err(StickyError::SharedChainDisconnected);
    }
    if run.len() + chain_h.len() + merged.len() != hes_in.len() + hole_hes.len() {
        return Err(StickyError::WouldCorrupt);
    }
    let merged_pts: Vec<Point3> = origins.iter().map(|&v| obj.vertices[v].position).collect();
    if signed_area_on_plane(&merged_pts, normal) >= 0.0 {
        return Err(StickyError::WouldCorrupt);
    }

    // 4. Rewire the hole, then drop the run and its orphaned vertices.
    wire_loop_sequence(obj, &merged, hole, owner);
    let mut removed_edges: Vec<EdgeId> = run.iter().map(|&h| obj.half_edges[h].edge).collect();
    let mut candidate_orphans: std::collections::BTreeSet<VertexId> =
        std::collections::BTreeSet::new();
    for &h in run.iter().chain(chain_h.iter()) {
        let v = obj.half_edges[h].origin;
        if v != v_start && v != v_end {
            candidate_orphans.insert(v);
        }
    }
    for &h in run.iter().chain(chain_h.iter()) {
        obj.half_edges.remove(h);
    }
    for &e in &removed_edges {
        obj.edges.remove(e);
    }
    for v in &candidate_orphans {
        if !obj.half_edges.values().any(|he| he.origin == *v) {
            obj.vertices.remove(*v);
        }
    }

    // 5. Heal the run's endpoints if they are now pure collinear scars.
    let healed = heal_run_endpoints(obj, hole, [v_start, v_end], keep_vertices);
    repair_dangling_outgoing(obj);

    // 6. `inner`'s holes move to `owner`; `inner` and its outer loop go.
    let holes_in: Vec<LoopId> = obj.faces[inner].inner_loops.clone();
    for il in holes_in {
        obj.loops[il].face = owner;
        obj.faces[owner].inner_loops.push(il);
    }
    obj.loops.remove(outer_in);
    obj.faces.remove(inner);
    for shell in obj.shells.values_mut() {
        shell.faces.retain(|&f| f != inner);
    }

    // 7. `owner`'s outer ring did not move: its plane stands. Its blend tag
    //    survives only if the dissolved face carried the same one
    //    (map-or-drop; its analytic surface is decided in step 9).
    if obj.faces[owner].blend != inner_blend {
        obj.faces[owner].blend = None;
    }

    // 8. Post-check, walking the rerouted hole defensively: it must close
    //    and still wind as a hole.
    let hole_pts: Vec<Point3> = {
        let Some(lp) = obj.loops.get(hole) else {
            return Err(StickyError::WouldCorrupt);
        };
        let first = lp.first_half_edge;
        let mut pts = Vec::new();
        let mut cur = first;
        let mut closed = false;
        for _ in 0..=obj.half_edges.len() {
            let Some(he) = obj.half_edges.get(cur) else {
                return Err(StickyError::WouldCorrupt);
            };
            let Some(v) = obj.vertices.get(he.origin) else {
                return Err(StickyError::WouldCorrupt);
            };
            pts.push(v.position);
            cur = he.next;
            if cur == first {
                closed = true;
                break;
            }
        }
        if !closed {
            return Err(StickyError::WouldCorrupt);
        }
        pts
    };
    if signed_area_on_plane(&hole_pts, normal) >= 0.0 {
        return Err(StickyError::WouldCorrupt);
    }

    // 9. `owner`'s analytic surface survives only if the dissolved face
    //    claimed the same wall and the claim holds on every loop `owner`
    //    now has (map-or-drop).
    let owner_face = &obj.faces[owner];
    let merged_points: Vec<Point3> = std::iter::once(owner_face.outer_loop)
        .chain(owner_face.inner_loops.iter().copied())
        .flat_map(|l| obj.loop_positions(l))
        .collect();
    obj.faces[owner].surface = kept_claim(
        obj.faces[owner].surface,
        &[inner_surface],
        &obj.faces[owner].plane,
        &merged_points,
        obj.planarity_tol,
    );

    obj.watertight = if obj.half_edges.values().all(|he| he.twin.is_some()) {
        WatertightState::Watertight
    } else {
        WatertightState::Open
    };
    removed_edges.extend(healed);
    Ok(FaceMergeReport {
        merged_face: owner,
        removed_edges,
        prior_attrs,
    })
}

/// A face's attribute state pinned to a point strictly inside it — the
/// merge reports' undo snapshot ([`FaceMergeReport::prior_attrs`]). Best
/// effort: `None` for a face too thin to pin an interior point in.
pub(crate) fn attrs_snapshot(obj: &Object, f: FaceId) -> Option<FaceAttrsAt> {
    let face = &obj.faces[f];
    let outer: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
    let holes: Vec<Vec<Point3>> = face
        .inner_loops
        .iter()
        .map(|&il| obj.loop_positions(il).collect())
        .collect();
    let point = interior_point_of_loops(&outer, &holes, face.plane.normal())?;
    Some(FaceAttrsAt {
        point,
        attrs: face.attrs(),
    })
}

/// Re-points every vertex whose cached `outgoing` half-edge died in a merge
/// at a live half-edge leaving it.
pub(crate) fn repair_dangling_outgoing(obj: &mut Object) {
    let outgoing_map: std::collections::BTreeMap<VertexId, HalfEdgeId> = obj
        .half_edges
        .iter()
        .map(|(hid, he)| (he.origin, hid))
        .collect();
    for (_vid, vertex) in obj.vertices.iter_mut() {
        if !obj.half_edges.contains_key(vertex.outgoing)
            && let Some(&new_out) = outgoing_map.get(&_vid)
        {
            vertex.outgoing = new_out;
        }
    }
}

/// Step 9 of a merge, shared by [`do_merge_faces`] and
/// [`do_merge_into_hole`]: each dissolved run's endpoint vertex that is
/// left a pure two-edge scar of a `split_boundary_edge` call — exactly two
/// departing half-edges, one in `merged_loop` and one in a single
/// neighbor loop, their edges collinear and alike in `soft`, `crease`,
/// `polygon` and attribute slot — is healed away (the two edges merge on
/// both sides). Edges that differ in any of those marks stay apart: one
/// edge could keep only one side's. An endpoint at one of `keep_vertices` (matched
/// within [`tol::POINT_MERGE`]) is never healed: the undo of an insert
/// passes the vertices the insert met already there, which may have been
/// the joints of straight runs before it. Returns the retired edges.
pub(crate) fn heal_run_endpoints(
    obj: &mut Object,
    merged_loop: LoopId,
    endpoint_vertices: [VertexId; 2],
    keep_vertices: &[Point3],
) -> Vec<EdgeId> {
    let mut healing_removed_edges: Vec<EdgeId> = Vec::new();
    for vertex_to_heal in endpoint_vertices {
        if !obj.vertices.contains_key(vertex_to_heal) {
            continue; // healed away together with the other endpoint
        }
        let at = obj.vertices[vertex_to_heal].position;
        if keep_vertices
            .iter()
            .any(|q| q.approx_eq(at, tol::POINT_MERGE))
        {
            continue; // a joint that was there before the insert
        }

        // Heal only true scars: V must have exactly two departing
        // half-edges (one in the merged loop, one in the neighbor loop).
        // Any extra incidence means V is a real model vertex shared with
        // other geometry — removing it would strand those half-edges.
        let departing: Vec<HalfEdgeId> = obj
            .half_edges
            .iter()
            .filter(|(_, he)| he.origin == vertex_to_heal)
            .map(|(h, _)| h)
            .collect();
        if departing.len() != 2 {
            continue;
        }

        // h_out departs V along the merged loop; h_in arrives at V.
        // Every reference below is re-derived from live wiring and the heal
        // is SKIPPED if any of it is missing: an earlier heal (or, in the
        // boolean seam-dissolution path, an earlier merge over a face this
        // loop wiring still references) can leave V's neighborhood without
        // the clean two-edge scar pattern this surgery reverses. Skipping
        // leaves a legal (merely unhealed) scar vertex; the committed merge
        // still passes the full validator either way (rule 4: skip, never
        // guess).
        let Some(&h_out) = departing
            .iter()
            .find(|&&h| obj.half_edges[h].loop_id == merged_loop)
        else {
            continue; // endpoint no longer on the merged boundary
        };
        let h_in = obj.half_edges[h_out].prev;
        let (Some(h_in_he), Some(h_out_next)) = (
            obj.half_edges.get(h_in),
            obj.half_edges.get(obj.half_edges[h_out].next),
        ) else {
            continue; // wiring at V no longer forms the scar pattern
        };

        let v_pos = obj.vertices[vertex_to_heal].position;
        let prev_v_pos = obj.vertices[h_in_he.origin].position;
        let next_v_pos = obj.vertices[h_out_next.origin].position;

        let dir_in = (v_pos - prev_v_pos).normalized();
        let dir_out = (next_v_pos - v_pos).normalized();

        let collinear = match (dir_in, dir_out) {
            (Ok(a), Ok(b)) => a.cross(b).length() < tol::NORMAL_DIRECTION,
            _ => false, // degenerate edge — skip healing
        };
        if !collinear {
            continue;
        }

        // The healed edge keeps h_in's edge and its marks, so the two edges
        // must carry the same ones: a scar left by splitting one edge does
        // (both fragments inherit the parent's), but two edges marked apart
        // do not, and healing them would silently drop one side's mark — a
        // soft edge swallowing a visible hard one, say — with which side
        // wins depending on loop direction. Skip, never guess.
        {
            let e_in = &obj.edges[h_in_he.edge];
            let e_out = &obj.edges[obj.half_edges[h_out].edge];
            if e_in.soft != e_out.soft
                || e_in.crease != e_out.crease
                || e_in.attrs != e_out.attrs
                || e_in.polygon != e_out.polygon
            {
                continue;
            }
        }

        // Twin of h_in: this half-edge departs V in the neighbor face (t_out_of_v).
        // Twin of h_out: this half-edge arrives at V in the neighbor face (t_into_v).
        let (Some(t_out_of_v), Some(t_into_v)) = (h_in_he.twin, obj.half_edges[h_out].twin) else {
            continue; // boundary edge at V — not a closed scar pattern
        };
        if !obj.half_edges.contains_key(t_out_of_v) || !obj.half_edges.contains_key(t_into_v) {
            continue; // neighbor side already consumed
        }
        // The neighbor side must be ONE loop passing V exactly once —
        // t_into_v arrives at V and t_out_of_v departs it, consecutively.
        // Anything else (the two twins living in different loops, e.g. when
        // V is also touched by a hole ring or a third coplanar face in the
        // boolean seam-dissolution path) is not the two-edge scar pattern
        // this surgery reverses; splicing across two distinct loops would
        // corrupt both. Skip — an unhealed scar vertex is legal geometry.
        if obj.half_edges[t_into_v].next != t_out_of_v {
            continue;
        }
        let t_next = obj.half_edges[t_out_of_v].next; // half-edge after t_out_of_v in neighbor loop
        let neighbor_loop = obj.half_edges[t_out_of_v].loop_id;

        // In the merged loop: skip over V by connecting h_in → next(h_out).
        let h_next = obj.half_edges[h_out].next;
        obj.half_edges[h_in].next = h_next;
        obj.half_edges[h_next].prev = h_in;
        // Fix loop first_half_edge if it pointed at the removed h_out.
        if obj.loops[merged_loop].first_half_edge == h_out {
            obj.loops[merged_loop].first_half_edge = h_in;
        }

        // In the neighbor loop: skip over V by connecting t_into_v → next(t_out_of_v).
        obj.half_edges[t_into_v].next = t_next;
        obj.half_edges[t_next].prev = t_into_v;
        // Fix loop first_half_edge if it pointed at the removed t_out_of_v.
        if obj.loops[neighbor_loop].first_half_edge == t_out_of_v {
            obj.loops[neighbor_loop].first_half_edge = t_into_v;
        }

        // Repair the Edge: keep the Edge for h_in with (h_in, t_into_v) as
        // its half-edge pair. h_in may have been the TWIN side of its edge
        // (the primary being t_out_of_v, which dies below), so the primary
        // must be reset explicitly, not assumed. Retire the Edge for h_out.
        let edge_to_keep = obj.half_edges[h_in].edge;
        let edge_to_remove = obj.half_edges[h_out].edge;
        obj.edges[edge_to_keep].half_edge = h_in;
        obj.edges[edge_to_keep].twin_half_edge = Some(t_into_v);
        obj.half_edges[h_in].twin = Some(t_into_v);
        obj.half_edges[t_into_v].twin = Some(h_in);
        obj.half_edges[h_in].edge = edge_to_keep;
        obj.half_edges[t_into_v].edge = edge_to_keep;
        obj.edges.remove(edge_to_remove);
        healing_removed_edges.push(edge_to_remove);

        // Fix vertex outgoing pointer (if it pointed at the now-dead h_out or t_out_of_v).
        // Vertices prev_v and next_v retain valid half-edges; just ensure outgoing is live.
        let prev_v = obj.half_edges[h_in].origin;
        let next_v_id = obj.half_edges[h_next].origin;
        if !obj.half_edges.contains_key(obj.vertices[prev_v].outgoing) {
            obj.vertices[prev_v].outgoing = h_in;
        }
        if !obj
            .half_edges
            .contains_key(obj.vertices[next_v_id].outgoing)
        {
            obj.vertices[next_v_id].outgoing = h_next;
        }

        // Remove the healed-away elements.
        obj.half_edges.remove(h_out);
        obj.half_edges.remove(t_out_of_v);
        obj.vertices.remove(vertex_to_heal);
    }

    healing_removed_edges
}

// ================================================================= unit tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec3;
    use crate::topo::WatertightState;

    /// The solid of `foot` (counterclockwise) from z = 0 up to the heights
    /// `top` gives its corners, taken in as an imported mesh.
    fn imported_prism(foot: &[(f64, f64)], top: impl Fn(usize) -> f64) -> Object {
        let n = foot.len();
        let low = foot.iter().map(|&(x, y)| Point3::new(x, y, 0.0));
        let high = (0..n).map(|i| Point3::new(foot[i].0, foot[i].1, top(i)));
        let mut faces = vec![(0..n).rev().collect::<Vec<_>>(), (n..2 * n).collect()];
        faces.extend((0..n).map(|i| vec![i, (i + 1) % n, n + (i + 1) % n, n + i]));
        let count = faces.len();
        let mesh = crate::import::MeshRecipe {
            name: "mesh".into(),
            positions: low.chain(high).collect(),
            faces,
            face_materials: vec![crate::serialize::NO_MATERIAL; count],
            face_uv_frames: vec![None; count],
            face_holes: vec![vec![]; count],
            base_material: crate::serialize::NO_MATERIAL,
            tags: vec![],
            extra: Default::default(),
        };
        let scene = crate::import::ImportScene {
            materials: vec![],
            defs: vec![],
            roots: vec![crate::import::ImportNode::Mesh(mesh)],
            guides: vec![],
            tags: vec![],
            camera: None,
            scenes: vec![],
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        let mut doc = crate::Document::new();
        doc.ingest(scene, vec![]).expect("the mesh is taken in");
        let id = doc.visible_object_ids()[0];
        doc.object(id).expect("the solid").clone()
    }

    /// The side face of [`imported_prism`] on the footprint's edge `i`.
    fn prism_side(obj: &Object, foot: &[(f64, f64)], i: usize) -> FaceId {
        let (a, b) = (foot[i], foot[(i + 1) % foot.len()]);
        let mid = Point3::new((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, 0.5);
        obj.faces()
            .keys()
            .find(|&f| obj.face_contains_point(f, mid))
            .expect("a side face")
    }

    /// One corner of the top 1 mm off: over any cut the top is no more than
    /// 1 mm from flat, or 2 mm where that corner ends the pushed edge and
    /// tilts the side the push sweeps the other way. On a large block with a
    /// small tab the triangle at the pushed edge is a sliver whose plane
    /// stands almost upright, and distances from it run to meters. A slope
    /// of the whole top is no bend.
    #[test]
    fn a_corner_1_mm_off_bends_a_wall_by_millimeters_not_meters() {
        let foot = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (5.1, 10.0),
            (5.1, 10.1),
            (5.0, 10.1),
            (5.0, 10.0),
            (0.0, 10.0),
        ];
        let mut bent = 0;
        for slope in [0.0, 0.05] {
            for corner in 0..foot.len() {
                for off in [1e-3, -1e-3] {
                    let top =
                        |i: usize| 1.0 + slope * foot[i].0 + if i == corner { off } else { 0.0 };
                    let obj = imported_prism(&foot, top);
                    for side in 0..foot.len() {
                        let face = prism_side(&obj, &foot, side);
                        let at_edge = corner == side || corner == (side + 1) % foot.len();
                        let most = if at_edge { 2.01e-3 } else { 1.01e-3 };
                        for choice in 0..foot.len() {
                            for w in obj.film_walls(face, Diagonals(choice)) {
                                for depth in [0.05, 0.1, 1.0, 10.0] {
                                    let bend = w.bend(depth);
                                    assert!(
                                        bend <= most,
                                        "slope {slope} corner {corner} {off:e} side {side} \
                                         diagonals {choice} depth {depth}: {bend}"
                                    );
                                    bent += usize::from(bend > 0.99e-3);
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(bent > 0, "no cut saw the whole bend");
    }

    /// The arm of an L with its corner off by 0.02 mm to 1 mm: over the whole
    /// arm the top is that far from flat, sloped or not; one that only slopes
    /// is flat.
    #[test]
    fn the_bend_of_an_arm_is_what_its_corner_is_off() {
        let foot = [
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 1.0),
            (1.0, 1.0),
            (1.0, 2.0),
            (0.0, 2.0),
        ];
        for slope in [0.0, 1e-3, 0.1] {
            for off in [0.0, 2e-5, 1e-4, 1e-3] {
                let top = |i: usize| 1.0 + slope * foot[i].1 - if i == 2 { off } else { 0.0 };
                let obj = imported_prism(&foot, top);
                let walls = obj.film_walls(prism_side(&obj, &foot, 2), Diagonals::default());
                let bend = walls.iter().map(|w| w.bend(1.0)).fold(0.0, f64::max);
                assert!((bend - off).abs() <= 1e-3 * off, "{slope} {off:e}: {bend}");
            }
        }
    }

    /// `footprints_overlap` matches its doc on contact: two footprints that
    /// only share an edge, part of one, or a corner are not overlap, while
    /// any overlap of area is — including overlaps whose only evidence is
    /// boundary contact plus area (collinear edges, nested footprints that
    /// share an edge, identical ones). Checked in many orientations: the
    /// boundary points were once answered by the ray-cast's luck, which
    /// depends on the axes the projection picks (KB-34 residue, KB-35).
    #[test]
    fn footprints_overlap_counts_area_not_contact_in_every_orientation() {
        let rect =
            |x0: f64, y0: f64, x1: f64, y1: f64| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        type Pair = (Vec<(f64, f64)>, Vec<(f64, f64)>);
        let contact: Vec<Pair> = vec![
            // A shared edge (the KB-35 slot ceiling beside the low top).
            (rect(0.0, 0.0, 1.0, 1.0), rect(1.0, 0.0, 2.0, 1.0)),
            // Part of an edge.
            (rect(0.0, 0.0, 1.0, 1.0), rect(1.0, 0.25, 2.0, 0.75)),
            // A longer edge along a shorter one.
            (rect(0.0, 0.0, 1.0, 1.0), rect(1.0, -1.0, 2.0, 2.0)),
            // A corner.
            (rect(0.0, 0.0, 1.0, 1.0), rect(1.0, 1.0, 2.0, 2.0)),
            // A corner on an edge.
            (
                rect(0.0, 0.0, 1.0, 1.0),
                vec![(1.0, 0.5), (2.0, 0.0), (2.0, 1.0)],
            ),
        ];
        let overlap: Vec<Pair> = vec![
            (rect(0.0, 0.0, 2.0, 1.0), rect(1.0, 0.0, 3.0, 1.0)),
            (rect(0.0, 0.0, 10.0, 1.0), rect(9.0, 0.0, 11.0, 1.0)),
            (rect(0.0, 0.0, 1.0, 1.0), rect(0.0, 0.0, 1.0, 1.0)),
            (rect(0.0, 0.0, 2.0, 2.0), rect(0.0, 0.0, 1.0, 1.0)),
            (rect(0.0, 0.0, 2.0, 2.0), rect(1.0, 1.0, 3.0, 3.0)),
            // A diagonal triangle over its box face: corners only.
            (
                vec![(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)],
                rect(0.0, 0.0, 1.0, 1.0),
            ),
        ];
        let axes = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.3, -0.5, 0.81),
        ];
        for normal in axes {
            let normal = normal.normalized().unwrap();
            for turn in 0..8 {
                let a = f64::from(turn) * 0.7;
                let (u, v) = crate::geom2d::plane_axes(normal);
                let (c, s) = (trig::cos(a), trig::sin(a));
                // The far footprint sits 0.5 deeper along the normal.
                let place = |pts: &[(f64, f64)], depth: f64| -> Vec<Point3> {
                    pts.iter()
                        .map(|&(x, y)| {
                            let (x, y) = (x * c - y * s, x * s + y * c);
                            Point3::ORIGIN + u * x + v * y + normal * depth
                        })
                        .collect()
                };
                for (i, (p, q)) in contact.iter().enumerate() {
                    for (p, q) in [(p, q), (q, p)] {
                        assert!(
                            !footprints_overlap(&place(p, 0.0), &place(q, -0.5), normal),
                            "contact case {i} read as overlap at {normal:?} turn {turn}"
                        );
                    }
                }
                for (i, (p, q)) in overlap.iter().enumerate() {
                    for (p, q) in [(p, q), (q, p)] {
                        assert!(
                            footprints_overlap(&place(p, 0.0), &place(q, -0.5), normal),
                            "overlap case {i} missed at {normal:?} turn {turn}"
                        );
                    }
                }
            }
        }
    }

    /// The push/pull result checks hold a hole to the same containment the
    /// validator does: a hole whose vertices all sit on the outer ring but
    /// whose edge runs outside the face past a reflex corner is refused by
    /// both the reshaped-face check and the plane refit.
    #[test]
    fn a_hole_running_outside_its_face_is_refused_by_the_sweep_checks() {
        let mut obj = crate::validate::tests::l_with_a_hole_running_outside();
        let f = obj.faces.keys().next().unwrap();
        assert_eq!(
            check_face_boundary(&obj, f),
            Err(PushPullError::NonManifoldResult)
        );
        assert_eq!(
            refit_face_plane(&mut obj, f),
            Err(PushPullError::NonManifoldResult)
        );
    }

    /// An L prism (the L (0,0) (2,0) (2,1) (1,1) (1,2) (0,2), 1 tall) with a
    /// triangular tunnel through it whose top edge from (0.5, 1.5) to
    /// (1.5, 0.5) passes exactly through the L's reflex corner (1, 1) at its
    /// midpoint: a point contact the validator allows. The sweep checks
    /// hold it to the same rule, so the top face's own checks accept it and
    /// a push/pull of the top commits. Returns the solid and its top face.
    fn l_prism_with_a_tunnel_touching_the_reflex_corner() -> (Object, FaceId) {
        let l = [
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 1.0),
            (1.0, 1.0),
            (1.0, 2.0),
            (0.0, 2.0),
        ];
        let tri = [(0.5, 1.5), (1.5, 0.5), (0.4, 0.4)];
        let mut positions = Vec::new();
        for z in [1.0, 0.0] {
            for &(x, y) in l.iter().chain(tri.iter()) {
                positions.push(Point3::new(x, y, z));
            }
        }
        // Top: 0..6 the L, 6..9 the hole; bottom: +9.
        let mut faces: Vec<Vec<usize>> = vec![(0..6).collect(), (9..15).rev().collect()];
        let mut holes: Vec<Vec<Vec<usize>>> = vec![vec![vec![6, 7, 8]], vec![vec![17, 16, 15]]];
        for i in 0..6 {
            let (a, b) = (i, (i + 1) % 6);
            faces.push(vec![a + 9, b + 9, b, a]);
            holes.push(Vec::new());
        }
        for i in 0..3 {
            let (a, b) = (6 + i, 6 + (i + 1) % 3);
            faces.push(vec![b, a, a + 9, b + 9]);
            holes.push(Vec::new());
        }
        let n = faces.len();
        let obj = Object::from_polygons_with_holes_import(
            &positions,
            &faces,
            &holes,
            &vec![crate::material::FaceMaterial::default(); n],
            &vec![None; n],
        )
        .expect("the tunnelled L builds");
        let top = obj
            .faces
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .unwrap();
        (obj, top)
    }

    /// An imported hole running along its face's outer edge loads (SketchUp
    /// draws them), but a push/pull never produces one: the sweep checks
    /// pass `allow_overlap = false` and refuse it.
    #[test]
    fn an_imported_overlap_hole_the_validator_accepts_is_refused_by_the_sweep_checks() {
        let mut obj = crate::validate::tests::imported_hole_along_the_outer_edge();
        obj.validate()
            .expect("the validator accepts the imported overlap");
        let f = obj.faces.keys().next().unwrap();
        assert_eq!(
            check_face_boundary(&obj, f),
            Err(PushPullError::NonManifoldResult)
        );
        assert_eq!(
            refit_face_plane(&mut obj, f),
            Err(PushPullError::NonManifoldResult)
        );
    }

    /// An imported 4 x 4 x 1 block with a triangular tunnel (2,1) (2,3)
    /// (3.5,2), built valid, then the tunnel's apex moved to x = 4 + `out`,
    /// past the block's side by `out`. Returns it and its top face.
    fn imported_block_with_a_tunnel_poking_out(out: f64) -> (Object, FaceId) {
        let sq = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
        let tri = [(2.0, 1.0), (2.0, 3.0), (3.5, 2.0)];
        let mut positions = Vec::new();
        for z in [1.0, 0.0] {
            for &(x, y) in sq.iter().chain(tri.iter()) {
                positions.push(Point3::new(x, y, z));
            }
        }
        // Top: 0..4 the square, 4..7 the hole; bottom: +7.
        let mut faces: Vec<Vec<usize>> = vec![(0..4).collect(), (7..11).rev().collect()];
        let mut holes: Vec<Vec<Vec<usize>>> = vec![vec![vec![4, 5, 6]], vec![vec![13, 12, 11]]];
        for i in 0..4 {
            let (a, b) = (i, (i + 1) % 4);
            faces.push(vec![a + 7, b + 7, b, a]);
            holes.push(Vec::new());
        }
        for i in 0..3 {
            let (a, b) = (4 + i, 4 + (i + 1) % 3);
            faces.push(vec![b, a, a + 7, b + 7]);
            holes.push(Vec::new());
        }
        let n = faces.len();
        let mut obj = Object::from_polygons_with_holes_import(
            &positions,
            &faces,
            &holes,
            &vec![crate::material::FaceMaterial::default(); n],
            &vec![None; n],
        )
        .expect("the tunnelled block builds");
        let apexes: Vec<VertexId> = obj
            .vertices
            .iter()
            .filter(|(_, v)| (v.position.x - 3.5).abs() < 1e-12)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(apexes.len(), 2);
        for v in apexes {
            obj.vertices[v].position.x = 4.0 + out;
        }
        // The two tunnel walls through the apex turn with it.
        let ids: Vec<FaceId> = obj.faces.keys().collect();
        for f in ids {
            let ring: Vec<Point3> = obj.loop_positions(obj.faces[f].outer_loop).collect();
            obj.faces[f].plane = Plane::from_polygon(&ring).expect("a plane");
        }
        let top = obj
            .faces
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .unwrap();
        (obj, top)
    }

    /// The sweep checks hold an imported object to the validator's graze:
    /// a tunnel poking a micron past the block's side (a proper crossing of
    /// the top's ring) is within the import tolerance, so pulling and
    /// pushing the top commits and validates; poking a centimetre past, it
    /// refuses `NonManifoldResult`, untouched. Guards both sides of the
    /// tolerance for the push/pull checks.
    #[test]
    fn an_imported_hole_grazing_its_ring_pushes_and_one_past_the_graze_refuses() {
        let (obj, top) = imported_block_with_a_tunnel_poking_out(1e-6);
        obj.validate().expect("a graze loads");
        for d in [0.3, -0.3] {
            let mut o = obj.clone();
            o.push_pull(top, d)
                .unwrap_or_else(|e| panic!("push/pull {d}: {e:?}"));
            o.validate().expect("valid after the push/pull");
        }
        let (obj, top) = imported_block_with_a_tunnel_poking_out(1e-2);
        for d in [0.3, -0.3] {
            let mut o = obj.clone();
            assert_eq!(o.push_pull(top, d), Err(PushPullError::NonManifoldResult));
            assert!(
                o.vertices
                    .values()
                    .zip(obj.vertices.values())
                    .all(|(x, y)| x.position == y.position),
                "refused untouched"
            );
        }
    }

    #[test]
    fn a_hole_edge_leaving_through_a_notch_is_refused_by_the_sweep_checks() {
        let mut obj = crate::validate::tests::bay_with_a_hole_through_it();
        let f = obj.faces.keys().next().unwrap();
        assert_eq!(
            check_face_boundary(&obj, f),
            Err(PushPullError::NonManifoldResult)
        );
        assert_eq!(
            refit_face_plane(&mut obj, f),
            Err(PushPullError::NonManifoldResult)
        );
    }

    #[test]
    fn a_hole_edge_through_a_reflex_corner_passes_the_sweep_checks_and_pushes() {
        let (obj, top) = l_prism_with_a_tunnel_touching_the_reflex_corner();
        obj.validate()
            .expect("the validator allows the point contact");
        assert_eq!(obj.watertight, WatertightState::Watertight);
        assert_eq!(check_face_boundary(&obj, top), Ok(()));
        let mut refit = obj.clone();
        assert_eq!(refit_face_plane(&mut refit, top), Ok(()));
        for d in [0.3, -0.3] {
            let mut o = obj.clone();
            o.push_pull(top, d)
                .unwrap_or_else(|e| panic!("push/pull {d}: {e:?}"));
            o.validate().expect("valid after the push/pull");
        }
    }

    // ------------------------------------------- footprints_overlap tolerance

    fn xy_rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point3> {
        vec![
            Point3::new(x0, y0, 0.0),
            Point3::new(x1, y0, 0.0),
            Point3::new(x1, y1, 0.0),
            Point3::new(x0, y1, 0.0),
        ]
    }

    /// Scale-independence guard, not a regression test for the crossing fix:
    /// a bar crossing another with neither bar's corners or sampled interior
    /// point inside the other, so only the proper-crossing test sees it, at
    /// every scale. Old and new crossing code agree here; the old/new
    /// difference is reachable only through the validator caller (see the
    /// `hole_vertex_*` tests in `build.rs`), because this function's
    /// inside-checks catch every hairline case first.
    #[test]
    fn footprints_overlap_sees_a_crossing_at_every_scale() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        for k in [1e-3, 1.0, 100.0] {
            let a = xy_rect(0.0, 0.0, 10.0 * k, k);
            let b = xy_rect(8.9 * k, -3.0 * k, 9.9 * k, 6.0 * k);
            assert!(footprints_overlap(&a, &b, z), "scale {k}");
            assert!(footprints_overlap(&b, &a, z), "scale {k} swapped");
        }
    }

    // ---------------------------------------------------------------- helpers

    /// Build a unit cube (1×1×1) as a watertight Object.
    fn unit_cube() -> Object {
        Object::from_polygons(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.0, 0.0, 1.0),
                Point3::new(1.0, 0.0, 1.0),
                Point3::new(1.0, 1.0, 1.0),
                Point3::new(0.0, 1.0, 1.0),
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
        .unwrap()
    }

    /// Return the FaceId whose plane normal matches `dir`.
    fn face_with_normal(obj: &Object, dir: Vec3) -> FaceId {
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().approx_eq(dir, tol::NORMAL_DIRECTION))
            .map(|(id, _)| id)
            .expect("face with that normal must exist")
    }

    // ------------------------------- interpenetration guard primitive

    /// The plus-sign coplanar overlap: two coplanar strips crossing
    /// off-center, sharing real area but NO vertex of either inside the
    /// other and no boundary endpoint or midpoint landing inside either —
    /// point sampling misses it entirely; only real segment/segment
    /// intersection of the boundaries sees the contact. This is exactly the
    /// footprint a built wall or a rigidly translated moved face can produce
    /// when it lands coplanar with, and crossing, a stationary face.
    #[test]
    fn faces_improperly_contact_detects_plus_sign_coplanar_overlap() {
        // Two disjoint coplanar quads at z = 0 (an Open two-face object is
        // enough — the guard primitive reads geometry, not watertightness):
        // a long thin strip along x and a tall thin strip along y, crossing
        // over x ∈ [3,4] × y ∈ [-0.5, 0.5].
        let obj = Object::from_polygons(
            &[
                Point3::new(-10.0, -0.5, 0.0),
                Point3::new(10.0, -0.5, 0.0),
                Point3::new(10.0, 0.5, 0.0),
                Point3::new(-10.0, 0.5, 0.0),
                Point3::new(3.0, -5.0, 0.0),
                Point3::new(4.0, -5.0, 0.0),
                Point3::new(4.0, 8.0, 0.0),
                Point3::new(3.0, 8.0, 0.0),
            ],
            &[vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
        )
        .expect("two coplanar strips");
        let faces: Vec<FaceId> = obj.faces().keys().collect();
        assert!(
            faces_improperly_contact(&obj, faces[0], faces[1]),
            "plus-sign coplanar overlap must register as improper contact"
        );
        assert!(
            faces_improperly_contact(&obj, faces[1], faces[0]),
            "the test must be symmetric in its arguments"
        );
    }

    /// The diagonal-chord overlap: a wall standing on a floor's diagonal,
    /// sharing both diagonal endpoints as true vertices. Every boundary
    /// contact between the two faces is a whitelisted shared corner, and
    /// the wall's other edges are strictly off the floor's plane — yet the
    /// chord's interior slices straight across the floor. Crossing
    /// detection alone cannot see it (every intersection point is
    /// whitelisted); only probing between the cut points does. The dual of
    /// the plus-sign case: together they show why the coplanar test needs
    /// both parts.
    #[test]
    fn faces_improperly_contact_detects_diagonal_chord_between_shared_corners() {
        let obj = Object::from_polygons(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, 1.0),
                Point3::new(0.0, 0.0, 1.0),
            ],
            &[vec![0, 1, 2, 3], vec![0, 2, 4, 5]],
        )
        .expect("floor plus a wall on its diagonal");
        let faces: Vec<FaceId> = obj.faces().keys().collect();
        assert!(
            faces_improperly_contact(&obj, faces[0], faces[1]),
            "a chord between two shared corners slicing across the face \
             must register as improper contact"
        );
        assert!(
            faces_improperly_contact(&obj, faces[1], faces[0]),
            "the test must be symmetric in its arguments"
        );
    }

    /// Control for the diagonal-chord case: the same two-shared-corner
    /// shape on an L-shaped floor, with the chord crossing the notch —
    /// strictly OUTSIDE the floor's material. Shared corners plus an
    /// exterior chord is legitimate, not contact.
    #[test]
    fn faces_improperly_contact_ignores_chord_outside_the_face() {
        let obj = Object::from_polygons(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(1.0, 2.0, 0.0),
                Point3::new(0.0, 2.0, 0.0),
                Point3::new(2.0, 1.0, 1.0),
                Point3::new(1.0, 2.0, 1.0),
            ],
            &[vec![0, 1, 2, 3, 4, 5], vec![2, 4, 7, 6]],
        )
        .expect("L-shaped floor plus a wall bridging its notch");
        let faces: Vec<FaceId> = obj.faces().keys().collect();
        assert!(!faces_improperly_contact(&obj, faces[0], faces[1]));
        assert!(!faces_improperly_contact(&obj, faces[1], faces[0]));
    }

    /// Control for the plus-sign case: the same two strips, pulled apart so
    /// they no longer overlap, are NOT in contact.
    #[test]
    fn faces_improperly_contact_ignores_disjoint_coplanar_strips() {
        let obj = Object::from_polygons(
            &[
                Point3::new(-10.0, -0.5, 0.0),
                Point3::new(10.0, -0.5, 0.0),
                Point3::new(10.0, 0.5, 0.0),
                Point3::new(-10.0, 0.5, 0.0),
                Point3::new(3.0, 2.0, 0.0),
                Point3::new(4.0, 2.0, 0.0),
                Point3::new(4.0, 8.0, 0.0),
                Point3::new(3.0, 8.0, 0.0),
            ],
            &[vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
        )
        .expect("two coplanar strips");
        let faces: Vec<FaceId> = obj.faces().keys().collect();
        assert!(!faces_improperly_contact(&obj, faces[0], faces[1]));
        assert!(!faces_improperly_contact(&obj, faces[1], faces[0]));
    }

    /// Adversarial-review regression (HOLE 1): the transversal on-plane
    /// endpoint bypass must NOT fire on mere plane proximity — only on a
    /// GENUINELY SHARED vertex. An edge runs from (-1, 5) [within PLANE_DIST
    /// of the z = 0 plane but OUTSIDE the 10×10 square] to (20, 5) [just
    /// below], piercing the square dead-center at (5, 5, 0). The near-plane
    /// endpoint is not a shared vertex, so it must fall through to the
    /// interpolated crossing; snapping to it would place the "contact" outside
    /// the square and MASK the piercing. Tested on `boundary_pokes_face`
    /// directly so the safety-critical primitive is correct in isolation, not
    /// rescued by the symmetric wrapper.
    #[test]
    fn boundary_pokes_face_catches_piercing_from_a_non_shared_near_plane_endpoint() {
        let obj = Object::from_polygons(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(10.0, 10.0, 0.0),
                Point3::new(0.0, 10.0, 0.0),
                Point3::new(-1.0, 5.0, 6e-10),
                Point3::new(20.0, 5.0, -1.5e-9),
                Point3::new(10.0, 5.0, 10.0),
            ],
            &[vec![0, 1, 2, 3], vec![4, 5, 6]],
        )
        .expect("z=0 square plus a piercing triangle");
        let square = obj
            .faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z.abs() > 0.5)
            .map(|(id, _)| id)
            .expect("the square face");
        let tri = obj
            .faces()
            .iter()
            .find(|(_, f)| f.plane.normal().y.abs() > 0.5)
            .map(|(id, _)| id)
            .expect("the piercing triangle face");
        // The faces share no vertex or edge: no element is whitelisted.
        assert!(
            boundary_pokes_face(&obj, tri, square, &[], &[]),
            "an edge piercing the square interior must register even though \
             its near-plane endpoint lies OUTSIDE the square"
        );
    }

    /// Adversarial-review regression (HOLE 2): the coplanar shared-endpoint
    /// short-circuit must NOT fire on mere POINT_MERGE proximity between two
    /// DISTINCT vertices — only on a genuinely shared one. Two coplanar
    /// segments whose left ends sit 9e-10 apart (within POINT_MERGE, but not a
    /// shared vertex) cross at x = 0.75; returning the bare near-coincident
    /// endpoint would record the contact at x = 0 and mask the crossing. With
    /// `is_shared` false the honest crossing at 0.75 must be reported; with the
    /// endpoint genuinely shared (the lathe-seam case) it snaps to that exact
    /// endpoint and reports no spurious crossing.
    #[test]
    fn coplanar_segment_contacts_only_snaps_a_genuinely_shared_endpoint() {
        let n = Vec3::new(0.0, 0.0, 1.0);
        let p = Point3::new(0.0, 0.0, 0.0);
        let q = Point3::new(20.0, 0.0, 0.0);
        let r = Point3::new(0.0, 9e-10, 0.0);
        let s = Point3::new(20.0, -2.31e-8, 0.0);

        let honest = coplanar_segment_contacts(p, q, r, s, n, |_| false);
        assert_eq!(honest.len(), 1, "one crossing expected, got {honest:?}");
        assert!(
            honest[0].approx_eq(Point3::new(0.75, 0.0, 0.0), 1e-6),
            "distinct near-coincident endpoints must report the true crossing \
             at x=0.75, got {:?}",
            honest[0]
        );

        let shared =
            coplanar_segment_contacts(p, q, r, s, n, |pt| pt.approx_eq(p, tol::POINT_MERGE));
        assert_eq!(
            shared,
            vec![p],
            "a genuinely shared endpoint returns exactly itself, no spurious crossing"
        );
    }

    // ------------------------------------------------------ material

    /// Splitting a painted face propagates its material to *both* halves: face A
    /// keeps it by reusing the original FaceId, face B inherits it explicitly.
    #[test]
    fn split_face_propagates_material_to_both_halves() {
        use crate::ids::MaterialId;
        use slotmap::SlotMap;
        // A throwaway palette just to mint a valid MaterialId value to compare.
        let mut palette: SlotMap<MaterialId, ()> = SlotMap::with_key();
        let mat = palette.insert(());

        let mut cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));
        cube.faces[top].material = Some(mat);

        let path = vec![Point3::new(0.5, 0.0, 1.0), Point3::new(0.5, 1.0, 1.0)];
        let report = cube.split_face(top, &path).expect("split the painted top");
        cube.validate().expect("topology valid after split");

        for fid in report.new_faces {
            assert_eq!(
                cube.faces()[fid].material,
                Some(mat),
                "both split halves inherit the painted material"
            );
        }
    }

    /// An imprinted interior sub-face inherits the parent face's material.
    #[test]
    fn split_face_inner_sub_face_inherits_material() {
        use crate::ids::MaterialId;
        use slotmap::SlotMap;
        let mut palette: SlotMap<MaterialId, ()> = SlotMap::with_key();
        let mat = palette.insert(());

        let mut cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));
        cube.faces[top].material = Some(mat);

        // A small rectangle strictly inside the top face becomes a coplanar
        // sub-face (additive imprint).
        let loop_path = vec![
            Point3::new(0.25, 0.25, 1.0),
            Point3::new(0.75, 0.25, 1.0),
            Point3::new(0.75, 0.75, 1.0),
            Point3::new(0.25, 0.75, 1.0),
        ];
        let report = cube
            .split_face_inner(top, &loop_path)
            .expect("imprint interior sub-face");
        cube.validate().expect("topology valid after imprint");

        assert_eq!(
            cube.faces()[report.sub_face].material,
            Some(mat),
            "imprinted sub-face inherits the parent face's material"
        );
    }

    // -------------------------------------------------------- classify_endpoint

    /// classify_endpoint should snap to a vertex when the point coincides with
    /// a loop vertex (within POINT_MERGE).
    #[test]
    fn classify_endpoint_hits_vertex() {
        let cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));
        let outer_loop = cube.faces()[top].outer_loop;
        let outer_hes: Vec<HalfEdgeId> = cube.loop_half_edges(outer_loop).collect();

        // (0,0,1) is an exact corner of the top face.
        let corner = Point3::new(0.0, 0.0, 1.0);
        let hit = classify_endpoint(&cube, &outer_hes, corner)
            .unwrap()
            .expect("corner must be on the boundary");
        assert!(
            matches!(hit, EndpointHit::Vertex(_)),
            "exact corner must resolve to Vertex, got {hit:?}"
        );
    }

    /// classify_endpoint should resolve to an Edge hit when the point lies in
    /// the strict interior of a boundary edge.
    #[test]
    fn classify_endpoint_hits_edge_interior() {
        let cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));
        let outer_loop = cube.faces()[top].outer_loop;
        let outer_hes: Vec<HalfEdgeId> = cube.loop_half_edges(outer_loop).collect();

        // (0.5, 0.0, 1.0) is the midpoint of one boundary edge of the top face.
        let midpoint = Point3::new(0.5, 0.0, 1.0);
        let hit = classify_endpoint(&cube, &outer_hes, midpoint)
            .unwrap()
            .expect("midpoint must be on the boundary");
        assert!(
            matches!(hit, EndpointHit::Edge { .. }),
            "edge midpoint must resolve to Edge hit, got {hit:?}"
        );
    }

    /// classify_endpoint returns None (not an error) for a point strictly
    /// interior to the face.
    #[test]
    fn classify_endpoint_interior_point_returns_none() {
        let cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));
        let outer_loop = cube.faces()[top].outer_loop;
        let outer_hes: Vec<HalfEdgeId> = cube.loop_half_edges(outer_loop).collect();

        // (0.5, 0.5, 1.0) is the centroid — strictly interior.
        let interior = Point3::new(0.5, 0.5, 1.0);
        let result = classify_endpoint(&cube, &outer_hes, interior).unwrap();
        assert!(
            result.is_none(),
            "interior point must return None, got {result:?}"
        );
    }

    // ------------------------------------------------- multi-segment path split

    /// A path with an interior waypoint (3 points, 2 segments) should produce a
    /// split with 2 new edges and a valid watertight result.
    #[test]
    fn split_face_multi_segment_path_creates_two_new_edges() {
        let mut cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));

        // Path: bottom-edge midpoint → interior waypoint → top-edge midpoint.
        let path = [
            Point3::new(0.5, 0.0, 1.0), // midpoint of bottom edge (y=0)
            Point3::new(0.5, 0.5, 1.0), // interior waypoint
            Point3::new(0.5, 1.0, 1.0), // midpoint of top edge (y=1)
        ];
        let report = cube.split_face(top, &path).unwrap();

        assert_eq!(
            report.new_edges.len(),
            2,
            "two path segments → two new cut edges"
        );
        cube.validate().unwrap();
        assert_eq!(cube.watertight(), WatertightState::Watertight);
        // Two original boundary edges were split (one per endpoint).
        assert_eq!(
            report.split_boundary_edges.len(),
            2,
            "both endpoints land on edge interiors → two boundary splits"
        );
    }

    /// Regression (DESIGN risk #1): splitting a boundary edge must not leave a
    /// dangling `vertex.outgoing`.
    ///
    /// A vertex's `outgoing` is an arbitrary-but-valid half-edge originating at
    /// it. On an extruded box a top-cap corner's `outgoing` may point at the very
    /// top-cap boundary half-edge that a split removes; the builder once assigned
    /// it via HashMap iteration, so the validator flaked (~3/5) on the per-process
    /// seed (the determinism class now banned by  — the builder iterates the
    /// half-edge slotmap and `directed` is a `BTreeMap`).
    /// Here we *force* that adversarial assignment so the case is deterministic:
    /// every top-loop origin's `outgoing` points into the top loop, then we cut
    /// the top face boundary-to-boundary. `split_boundary_edge` must re-point any
    /// endpoint vertex whose `outgoing` it invalidates.
    #[test]
    fn split_face_repoints_dangling_outgoing_on_boundary_split() {
        let mut box_obj = Object::from_extrusion(&rect_profile(1.0, 1.0), 1.0).unwrap();
        let top = face_with_normal(&box_obj, Vec3::new(0.0, 0.0, 1.0));

        // Adversarial: point every top-loop vertex's `outgoing` at its top-loop
        // half-edge (the ones whose twins live on the walls). The two endpoints
        // of the cut below land on top-loop edges, so their origin vertices'
        // `outgoing` will reference half-edges that the split removes.
        let top_loop = box_obj.faces[top].outer_loop;
        let top_hes: Vec<HalfEdgeId> = box_obj.loop_half_edges(top_loop).collect();
        for h in top_hes {
            let origin = box_obj.half_edges[h].origin;
            box_obj.vertices[origin].outgoing = h;
        }

        // Cut from one top edge midpoint to the opposite — both endpoints are
        // edge-interior hits, so both trigger split_boundary_edge.
        let path = [Point3::new(0.5, 0.0, 1.0), Point3::new(0.5, 1.0, 1.0)];
        box_obj
            .split_face(top, &path)
            .expect("boundary-to-boundary split on extruded box");

        // The internal validator (run by split_face) already guards this, but
        // assert explicitly: no vertex points at a removed half-edge.
        box_obj
            .validate()
            .expect("no dangling outgoing after split");
        assert_eq!(box_obj.watertight(), WatertightState::Watertight);
    }

    /// A wall `from_extrusion` sweeps from an edge attributed to a circle
    /// keeps the cylinder only where its own vertices lie on it: a 24-gon
    /// of radius 0.2 on the ground attributed to its own circle stamps
    /// every wall, and attributed to a circle whose center stands 0.1 off
    /// the plane (each vertex still at that circle's radius) stamps none,
    /// as an outer boundary and as a hole.
    #[test]
    fn extrusion_walls_keep_only_a_cylinder_their_vertices_lie_on() {
        let n = 24;
        let ring: Vec<Point3> = (0..n)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                Point3::new(0.2 * trig::cos(a), 0.2 * trig::sin(a), 0.0)
            })
            .collect();
        let plane = crate::math::Plane::from_polygon(&ring).unwrap();
        let walls = |g: crate::sketch::CurveGeom| {
            let mut profile = Profile::new(plane, ring.clone(), vec![]).unwrap();
            profile.set_curve_attribution(vec![Some(g); n], Vec::new());
            let obj = Object::from_extrusion(&profile, 0.5).unwrap();
            obj.faces().values().filter(|f| f.surface.is_some()).count()
        };
        let own = crate::sketch::CurveGeom {
            center: Point3::new(0.0, 0.0, 0.0),
            radius: 0.2,
        };
        assert_eq!(walls(own), n);
        let off = crate::sketch::CurveGeom {
            center: Point3::new(0.0, 0.0, 0.1),
            radius: (0.2f64 * 0.2 + 0.1 * 0.1).sqrt(),
        };
        assert_eq!(walls(off), 0);
        // The same circle as a hole in a square (a tunnel): its walls keep
        // the claim on the same terms.
        let outer = vec![
            Point3::new(-0.5, -0.5, 0.0),
            Point3::new(0.5, -0.5, 0.0),
            Point3::new(0.5, 0.5, 0.0),
            Point3::new(-0.5, 0.5, 0.0),
        ];
        let hole: Vec<Point3> = ring.iter().rev().copied().collect();
        let tunnel = |g: crate::sketch::CurveGeom| {
            let mut profile = Profile::new(plane, outer.clone(), vec![hole.clone()]).unwrap();
            profile.set_curve_attribution(vec![None; 4], vec![vec![Some(g); n]]);
            let obj = Object::from_extrusion(&profile, 0.5).unwrap();
            obj.faces().values().filter(|f| f.surface.is_some()).count()
        };
        assert_eq!(tunnel(own), n);
        assert_eq!(tunnel(off), 0);
    }

    /// rect_profile mirror of the test helper in `tests/op_specs.rs`.
    fn rect_profile(width: f64, height: f64) -> Profile {
        let plane = crate::math::Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .unwrap();
        Profile::new(
            plane,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(width, 0.0, 0.0),
                Point3::new(width, height, 0.0),
                Point3::new(0.0, height, 0.0),
            ],
            vec![],
        )
        .unwrap()
    }

    /// A multi-segment split followed by merge restores the original topology.
    #[test]
    fn split_face_multi_segment_then_merge_is_identity() {
        let original = unit_cube();
        let mut cube = original.clone();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));

        let path = [
            Point3::new(0.5, 0.0, 1.0),
            Point3::new(0.5, 0.5, 1.0),
            Point3::new(0.5, 1.0, 1.0),
        ];
        let split = cube.split_face(top, &path).unwrap();
        cube.validate().unwrap();

        // Merge using the first cut edge.
        cube.merge_faces(split.new_edges[0]).unwrap();
        cube.validate().unwrap();

        // After heal, the cube must be topologically equivalent to original.
        // Verify vertex count and face count match — objects_equivalent is
        // defined in op_specs so we check the proxy invariants here.
        assert_eq!(
            cube.vertices().len(),
            original.vertices().len(),
            "healed merge must remove split-point scars"
        );
        assert_eq!(cube.faces().len(), original.faces().len());
        assert_eq!(cube.edges().len(), original.edges().len());
        assert_eq!(cube.watertight(), WatertightState::Watertight);
    }

    // -------------------------------------- neighbor-face integrity after split

    /// After split_face where both endpoints land on boundary-edge interiors,
    /// the two neighbor faces that share those boundary edges must remain
    /// valid: their loops must close, and their planes must still contain all
    /// their vertices.
    #[test]
    fn neighbor_faces_valid_after_boundary_edge_split() {
        let mut cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));

        // Endpoint 0 lies on the boundary edge shared with the front face (y=0).
        // Endpoint 1 lies on the boundary edge shared with the back face (y=1).
        let path = [Point3::new(0.5, 0.0, 1.0), Point3::new(0.5, 1.0, 1.0)];
        cube.split_face(top, &path).unwrap();

        // The full topology validator checks that all loops close,
        // every half-edge has a valid twin (watertight), and planes are
        // consistent (via the debug invariant check already called in split_face).
        cube.validate().unwrap();

        // Extra check: all 8 faces must have vertices that lie on their plane.
        for (_, face) in cube.faces().iter() {
            let plane = face.plane;
            for pt in cube.loop_positions(face.outer_loop) {
                assert!(
                    plane.signed_distance(pt).abs() <= tol::PLANE_DIST * 1000.0,
                    "vertex {pt:?} is not on face plane {plane:?}"
                );
            }
        }

        // The front face (normal -y) must now have 5 vertices (V0 inserted).
        let front = face_with_normal(&cube, Vec3::new(0.0, -1.0, 0.0));
        let front_verts: Vec<_> = cube
            .loop_positions(cube.faces()[front].outer_loop)
            .collect();
        assert_eq!(
            front_verts.len(),
            5,
            "front face gains the split vertex; expected 5-gon, got {front_verts:?}"
        );

        // The back face (normal +y) must also have 5 vertices.
        let back = face_with_normal(&cube, Vec3::new(0.0, 1.0, 0.0));
        let back_verts: Vec<_> = cube.loop_positions(cube.faces()[back].outer_loop).collect();
        assert_eq!(
            back_verts.len(),
            5,
            "back face gains the split vertex; expected 5-gon, got {back_verts:?}"
        );
    }

    /// Endpoints that land exactly on existing vertices (vertex-to-vertex cut)
    /// must NOT insert new boundary-edge splits.
    #[test]
    fn vertex_to_vertex_cut_has_no_boundary_splits() {
        let mut cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));

        // Both endpoints are exact corners of the top face.
        let corners: Vec<Point3> = cube.loop_positions(cube.faces()[top].outer_loop).collect();
        // corners[0] and corners[2] are opposite corners of the top square.
        let path = [corners[0], corners[2]];
        let report = cube.split_face(top, &path).unwrap();

        assert_eq!(
            report.split_boundary_edges.len(),
            0,
            "vertex-to-vertex cut must not split any boundary edges"
        );
        assert_eq!(report.new_edges.len(), 1, "one segment → one new edge");
        cube.validate().unwrap();
        assert_eq!(cube.watertight(), WatertightState::Watertight);
    }

    /// split_face must reject a path where an endpoint is strictly interior
    /// to the face (not on any boundary).
    #[test]
    fn split_face_endpoint_off_boundary_is_rejected() {
        let mut cube = unit_cube();
        let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));

        let path = [
            Point3::new(0.5, 0.0, 1.0), // on boundary
            Point3::new(0.5, 0.5, 1.0), // interior — not on boundary
        ];
        let err = cube.split_face(top, &path).unwrap_err();
        assert_eq!(err, StickyError::EndpointNotOnBoundary { which: 1 });
        // Strong guarantee: cube is unchanged.
        cube.validate().unwrap();
    }

    /// A non-finite push/pull distance (NaN or infinity) must be refused
    /// typed, not accepted — every geometric predicate downstream compares
    /// with `>`/`<`, which IEEE-754 evaluates false against NaN, so an
    /// accepted NaN would sail through validation as "on its plane" and
    /// commit corrupt geometry (audit q-kernel-correctness, critical).
    #[test]
    fn push_pull_refuses_non_finite_distance() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut cube = unit_cube();
            let top = face_with_normal(&cube, Vec3::new(0.0, 0.0, 1.0));
            assert_eq!(
                cube.push_pull(top, bad),
                Err(PushPullError::DistanceTooSmall),
                "distance {bad} must be refused"
            );
            // Strong guarantee: the cube is untouched and still valid.
            cube.validate().unwrap();
        }
    }

    /// A 2 × 3 × 1 box whose top is two coplanar faces split along y = 0,
    /// the back one `T` (y in 0..2) holding a triangular hole, filled by a
    /// disc face, that touches `T`'s outer loop at (1, 0, 1) on the split.
    /// At that vertex both of `T`'s loops turn between wall edges (the
    /// split beside the coplanar front strip, the hole beside the disc).
    fn box_with_a_hole_touching_a_coplanar_split() -> (Object, FaceId) {
        let p = [
            (0.0, -1.0, 0.0), // 0 b0
            (2.0, -1.0, 0.0), // 1 b1
            (2.0, 2.0, 0.0),  // 2 b2
            (0.0, 2.0, 0.0),  // 3 b3
            (0.0, -1.0, 1.0), // 4 t0
            (2.0, -1.0, 1.0), // 5 t1
            (2.0, 2.0, 1.0),  // 6 t2
            (0.0, 2.0, 1.0),  // 7 t3
            (0.0, 0.0, 1.0),  // 8 m0
            (2.0, 0.0, 1.0),  // 9 m1
            (1.0, 0.0, 1.0),  // 10 v, the touch
            (1.5, 1.0, 1.0),  // 11 p
            (0.5, 1.0, 1.0),  // 12 q
        ]
        .map(|(x, y, z)| Point3::new(x, y, z));
        let faces = vec![
            vec![0, 3, 2, 1],     // bottom
            vec![0, 1, 5, 4],     // front
            vec![1, 2, 6, 9, 5],  // right
            vec![2, 3, 7, 6],     // back
            vec![3, 0, 4, 8, 7],  // left
            vec![4, 5, 9, 10, 8], // front strip of the top
            vec![8, 10, 9, 6, 7], // T
            vec![10, 11, 12],     // the disc
        ];
        let mut holes = vec![Vec::new(); faces.len()];
        holes[6] = vec![vec![10, 12, 11]];
        let obj = Object::from_polygons_with_holes(&p, &faces, &holes).expect("the box");
        obj.validate().expect("valid");
        let t = obj
            .faces
            .iter()
            .find(|(_, f)| f.inner_loops.len() == 1)
            .map(|(id, _)| id)
            .expect("T");
        (obj, t)
    }

    /// Pushing `T` would raise one vertical at the touch vertex per loop:
    /// two edges between the vertex and its raised copy. The wall builder
    /// refuses it typed in its first pass, before it builds anything (the
    /// sweep's contact guard, which runs only on what the builder built,
    /// happens to catch this shape too but misses others by a rounding
    /// margin), and `push_pull` leaves the object bit for bit as it was.
    #[test]
    fn push_pull_refuses_two_walled_loops_at_one_shared_vertex() {
        for d in [0.25, -0.25] {
            let (mut obj, t) = box_with_a_hole_touching_a_coplanar_split();
            let before = format!("{obj:?}");

            let loops: Vec<LoopId> = std::iter::once(obj.faces[t].outer_loop)
                .chain(obj.faces[t].inner_loops.iter().copied())
                .collect();
            let kinds = obj.boundary_edge_kinds(t, &loops).expect("kinds");
            let mut neighbors: Vec<FaceId> = Vec::new();
            for &l in &loops {
                for h in obj.loop_half_edges(l) {
                    let nf =
                        obj.loops[obj.half_edges[obj.half_edges[h].twin.unwrap()].loop_id].face;
                    if nf != t && !neighbors.contains(&nf) {
                        neighbors.push(nf);
                    }
                }
            }
            let sweep = obj.faces[t].plane.normal() * d;
            let mut scratch = obj.clone();
            assert_eq!(
                push_pull_build_walls(&mut scratch, t, &loops, &kinds, &neighbors, sweep),
                Err(PushPullError::NonManifoldResult),
                "push by {d}: the wall builder refuses"
            );
            assert_eq!(format!("{scratch:?}"), before, "push by {d}: nothing built");

            assert_eq!(obj.push_pull(t, d), Err(PushPullError::NonManifoldResult));
            assert_eq!(format!("{obj:?}"), before, "push by {d}: untouched");
        }
    }

    /// The validator itself is the backstop: a vertex forced non-finite by
    /// any path must fail `validate()` typed, rather than pass because every
    /// planarity comparison is false against NaN.
    #[test]
    fn validate_rejects_a_non_finite_vertex() {
        let mut cube = unit_cube();
        cube.validate().unwrap();
        // Poke a NaN into one vertex position through the test-only mutator.
        let vid = cube.vertices().iter().next().map(|(id, _)| id).unwrap();
        cube.debug_set_vertex_position(vid, Point3::new(f64::NAN, 0.0, 0.0));
        assert_eq!(
            cube.validate(),
            Err(crate::error::TopologyError::VertexNotFinite { vertex: vid })
        );
    }

    /// Each face's texture coordinate at each of its outer corners.
    fn corner_uvs(obj: &Object) -> Vec<[f64; 2]> {
        obj.faces
            .values()
            .flat_map(|f| {
                let fr = f.uv_frame.expect("every face is framed");
                obj.loop_positions(f.outer_loop)
                    .map(move |p| fr.apply(p))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// A component session's pose bakes through `apply_session_pose`, not
    /// `apply_transform`: it carries every face's texture frame too, so
    /// each corner keeps its texture coordinate when a placed component
    /// opens for editing.
    #[test]
    fn a_session_pose_carries_each_faces_texture_frame() {
        let mut cube = unit_cube();
        for f in cube.faces.values_mut() {
            f.uv_frame = Some(crate::material::UvFrame::new(
                Vec3::new(1.0, 0.2, 0.1),
                Vec3::new(0.1, 1.0, 0.3),
                0.25,
                -0.5,
            ));
        }
        let before = corner_uvs(&cube);
        let pose = Transform::uniform_scale(2.5)
            .then(&Transform::rotation(Vec3::new(1.0, -2.0, 0.5), 1.1).unwrap())
            .then(&Transform::translation(Vec3::new(4.0, -3.0, 7.0)));
        cube.apply_session_pose(&pose);
        let after = corner_uvs(&cube);
        assert_eq!(before.len(), after.len());
        for (a, b) in before.iter().zip(&after) {
            assert!(
                (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9,
                "{a:?} became {b:?}"
            );
        }
        // And back: the session's close bakes the inverse.
        cube.apply_session_pose(&pose.inverse().unwrap());
        for (a, b) in before.iter().zip(&corner_uvs(&cube)) {
            assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        }
    }

    /// A cylinder of radius 0.25 m in 48 facets, 0.4 m tall, drawn on the
    /// ground at `(far, far)`: every wall facet claims the cylinder.
    fn far_cylinder(far: f64) -> Object {
        use crate::document::Document;
        let c = Point3::new(far, far, 0.0);
        let mut doc = Document::new();
        let s = doc.add_sketch(Plane::from_point_normal(c, Vec3::new(0.0, 0.0, 1.0)).unwrap());
        let sk = doc.sketch_mut(s).unwrap();
        sk.begin_curve_with(crate::sketch::CurveGeom {
            center: c,
            radius: 0.25,
        })
        .unwrap();
        let p = |i: usize| {
            let a = std::f64::consts::TAU * (i % 48) as f64 / 48.0;
            Point3::new(far + 0.25 * trig::cos(a), far + 0.25 * trig::sin(a), 0.0)
        };
        for i in 0..48 {
            sk.add_segment(p(i), p(i + 1)).unwrap();
        }
        sk.end_curve();
        let r = doc.extrudable_regions(s).unwrap()[0];
        let id = doc.extrude_region(s, r, 0.4).unwrap().0;
        doc.object(id).unwrap().clone()
    }

    /// A session pose bakes a far-out claimed cylinder (the explode-session
    /// close and its undo) onto, for each face, the first plane its claim
    /// agrees with: 1,000 km out the wall facets' refit tilts past what the
    /// cylinder allows, so taking the first candidate unchecked broke the
    /// object's invariants, while the preference lands on the exactly
    /// mapped plane and the object stays valid with every claim.
    #[test]
    fn a_session_pose_bake_far_out_prefers_the_plane_its_claim_agrees_with() {
        let far = 1e6;
        let pivot = Point3::new(far, far, 0.2);
        for (axis, angle) in [
            (Vec3::new(1.0, 1.0, 0.0), 0.7),
            (Vec3::new(0.2, -1.0, 0.4), 1.3),
        ] {
            let pose = Transform::translation(Point3::ORIGIN - pivot)
                .then(&Transform::rotation(axis, angle).unwrap())
                .then(&Transform::translation(pivot - Point3::ORIGIN));
            let mut obj = far_cylinder(far);
            let claims = obj.faces.values().filter(|f| f.surface.is_some()).count();
            assert_eq!(claims, 48);
            obj.apply_session_pose(&pose);
            obj.validate().unwrap();
            assert_eq!(
                obj.faces.values().filter(|f| f.surface.is_some()).count(),
                claims
            );
            for f in obj.faces.values() {
                if let Some(c) = f.surface {
                    let pts: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
                    assert!(
                        crate::surface::validate_face_claim(&c, &f.plane, &pts, obj.planarity_tol),
                        "{axis:?} by {angle}: a claimed face sits on a plane its claim refuses"
                    );
                }
            }
            // And back, as the close's undo bakes the inverse.
            obj.apply_session_pose(&pose.inverse().unwrap());
            obj.validate().unwrap();
        }
    }
}

#[cfg(test)]
mod point_contact_orientation_specs {
    use super::*;
    use crate::transform::Transform;

    fn cube(lo: [f64; 3], hi: [f64; 3]) -> (Vec<Point3>, Vec<Vec<usize>>) {
        let p = |x: usize, y: usize, z: usize| {
            Point3::new(
                if x == 0 { lo[0] } else { hi[0] },
                if y == 0 { lo[1] } else { hi[1] },
                if z == 0 { lo[2] } else { hi[2] },
            )
        };
        let pts = vec![
            p(0, 0, 0),
            p(1, 0, 0),
            p(1, 1, 0),
            p(0, 1, 0),
            p(0, 0, 1),
            p(1, 0, 1),
            p(1, 1, 1),
            p(0, 1, 1),
        ];
        let faces = vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        (pts, faces)
    }

    fn tetra(q: [Point3; 4]) -> (Vec<Point3>, Vec<Vec<usize>>) {
        let c = Point3::new(
            (q[0].x + q[1].x + q[2].x + q[3].x) / 4.0,
            (q[0].y + q[1].y + q[2].y + q[3].y) / 4.0,
            (q[0].z + q[1].z + q[2].z + q[3].z) / 4.0,
        );
        let mut faces = Vec::new();
        for tri in [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]] {
            let (a, b, d) = (q[tri[0]], q[tri[1]], q[tri[2]]);
            let n = (b - a).cross(d - a);
            if n.dot(a - c) > 0.0 {
                faces.push(vec![tri[0], tri[1], tri[2]]);
            } else {
                faces.push(vec![tri[0], tri[2], tri[1]]);
            }
        }
        (q.to_vec(), faces)
    }

    fn join(
        a: (Vec<Point3>, Vec<Vec<usize>>),
        b: (Vec<Point3>, Vec<Vec<usize>>),
    ) -> (Vec<Point3>, Vec<Vec<usize>>) {
        let n = a.0.len();
        let mut pts = a.0;
        pts.extend(b.0);
        let mut faces = a.1;
        faces.extend(
            b.1.into_iter()
                .map(|f| f.into_iter().map(|i| i + n).collect()),
        );
        (pts, faces)
    }

    fn p3(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    type Poly = (Vec<Point3>, Vec<Vec<usize>>);

    fn configs() -> Vec<(&'static str, Poly)> {
        let a = || cube([0.0; 3], [1.0; 3]);
        vec![
            ("corner-corner", join(a(), cube([1.0; 3], [2.0; 3]))),
            (
                "vertex-on-edge (from outside, diagonal)",
                join(
                    a(),
                    tetra([
                        p3(0.5, 0.0, 1.0),
                        p3(0.2, -1.0, 2.0),
                        p3(0.8, -1.0, 2.0),
                        p3(0.5, -0.3, 2.5),
                    ]),
                ),
            ),
            (
                "vertex-on-edge (from above)",
                join(
                    a(),
                    tetra([
                        p3(0.5, 0.0, 1.0),
                        p3(0.2, -0.5, 2.0),
                        p3(0.8, -0.5, 2.0),
                        p3(0.5, 0.5, 2.0),
                    ]),
                ),
            ),
            (
                "edge-cross-edge",
                join(
                    a(),
                    tetra([
                        p3(0.5, -0.5, 0.5),
                        p3(0.5, 0.5, 1.5),
                        p3(0.2, -1.0, 1.5),
                        p3(0.8, -1.0, 1.5),
                    ]),
                ),
            ),
            (
                "vertex-on-face (control)",
                join(
                    a(),
                    tetra([
                        p3(0.5, 0.5, 1.0),
                        p3(0.2, 0.2, 2.0),
                        p3(0.8, 0.2, 2.0),
                        p3(0.5, 0.8, 2.0),
                    ]),
                ),
            ),
            (
                "edge-in-face (control)",
                join(
                    a(),
                    tetra([
                        p3(0.3, 0.5, 1.0),
                        p3(0.7, 0.5, 1.0),
                        p3(0.5, 0.2, 2.0),
                        p3(0.5, 0.8, 2.0),
                    ]),
                ),
            ),
            (
                "vertex-on-vertex tetra",
                join(
                    a(),
                    tetra([
                        p3(1.0, 1.0, 1.0),
                        p3(1.5, 1.2, 2.0),
                        p3(1.2, 1.5, 2.0),
                        p3(1.6, 1.6, 1.4),
                    ]),
                ),
            ),
            ("apart (control)", join(a(), cube([1.1; 3], [2.0; 3]))),
        ]
    }

    /// Whether some face pair across the two solids of a configuration
    /// contacts improperly, the same in every orientation. Two solids that
    /// touch at a point on both faces' boundaries (a vertex on an edge, two
    /// edges crossing, a vertex on a vertex) are a solid pinched at that
    /// point, which is accepted. A touch inside a face (a vertex or an edge
    /// resting on it) is contact. The answer once hung on a point-in-polygon
    /// test of a point on the face's own boundary, which a turn of the whole
    /// flips: edges crossing were refused unturned and accepted turned a
    /// half turn about x, and a vertex on a vertex accepted only turned a
    /// quarter turn about z. These specs were first written for the
    /// opposite rule (every point touch refused); the maintainer ruled for
    /// accepting the touch once its results were measured sound.
    fn expected_contact(name: &str) -> bool {
        matches!(name, "vertex-on-face (control)" | "edge-in-face (control)")
    }

    #[test]
    fn faces_improperly_contact_accepts_point_touches_in_every_orientation() {
        let orients: Vec<Transform> = vec![
            Transform::IDENTITY,
            Transform::rotation(Vec3::new(1.0, 0.0, 0.0), std::f64::consts::FRAC_PI_2).unwrap(),
            Transform::rotation(Vec3::new(0.0, 1.0, 0.0), std::f64::consts::FRAC_PI_2).unwrap(),
            Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap(),
            Transform::rotation(Vec3::new(1.0, 0.0, 0.0), std::f64::consts::PI).unwrap(),
            Transform::rotation(Vec3::new(0.0, 0.0, 1.0), -std::f64::consts::FRAC_PI_2).unwrap(),
            Transform::rotation(Vec3::new(0.0, 1.0, 0.0), -std::f64::consts::FRAC_PI_2).unwrap(),
            Transform::translation(Vec3::new(123.25, -7.5, 3.0)),
        ];
        let mut wrong = Vec::new();
        for (name, (pts, faces)) in configs() {
            let touches = expected_contact(name);
            for (oi, t) in orients.iter().enumerate() {
                let pts: Vec<Point3> = pts.iter().map(|&p| t.apply_point(p)).collect();
                let obj = Object::from_polygons(&pts, &faces).expect("two solids");
                let inv = t.inverse().unwrap();
                let in_a = |p: Point3| {
                    let q = inv.apply_point(p);
                    [q.x, q.y, q.z]
                        .iter()
                        .all(|&c| (-1e-9..=1.0 + 1e-9).contains(&c))
                };
                let mut sides: [Vec<FaceId>; 2] = [Vec::new(), Vec::new()];
                for (fid, f) in &obj.faces {
                    let a = obj.loop_positions(f.outer_loop).all(in_a);
                    sides[usize::from(!a)].push(fid);
                }
                let seen = sides[0].iter().any(|&fa| {
                    sides[1]
                        .iter()
                        .any(|&fb| faces_improperly_contact(&obj, fa, fb))
                });
                if seen != touches {
                    wrong.push(format!("{name} orientation {oi}: contact seen {seen}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The points where each configuration's two solids touch, in the
    /// unturned frame, by construction (both ends and the middle of a
    /// touching edge). A face pair touches exactly when both closed faces
    /// hold one of them.
    fn contact_points(name: &str) -> Vec<Point3> {
        match name {
            "corner-corner" | "vertex-on-vertex tetra" => vec![p3(1.0, 1.0, 1.0)],
            "vertex-on-face (control)" => vec![p3(0.5, 0.5, 1.0)],
            "edge-in-face (control)" => {
                vec![p3(0.3, 0.5, 1.0), p3(0.5, 0.5, 1.0), p3(0.7, 0.5, 1.0)]
            }
            "apart (control)" => Vec::new(),
            _ => vec![p3(0.5, 0.0, 1.0)],
        }
    }

    /// Whether `p` lies on one of face `f`'s loops.
    fn on_face_boundary(obj: &Object, f: FaceId, p: Point3) -> bool {
        let face = &obj.faces[f];
        std::iter::once(face.outer_loop)
            .chain(face.inner_loops.iter().copied())
            .any(|l| {
                let ring: Vec<Point3> = obj.loop_positions(l).collect();
                crate::geom2d::point_on_ring(p, &ring)
            })
    }

    /// Whether the closed face `f` (interior and boundary) holds `p`, decided
    /// in the unturned frame where every contact point is exact.
    fn closed_face_holds(obj: &Object, f: FaceId, p: Point3) -> bool {
        let face = &obj.faces[f];
        let outer: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
        let holes: Vec<Vec<Point3>> = face
            .inner_loops
            .iter()
            .map(|&l| obj.loop_positions(l).collect())
            .collect();
        face.plane.signed_distance(p).abs() <= 1e-12
            && crate::geom2d::point_on_region(p, &outer, &holes, face.plane.normal())
    }

    /// A cube [-1,1]^3 and the octahedron |x|+|y|+|z| <= 2 in one Object.
    /// Their volumes overlap and the octahedron's 12 edges cross the cube's
    /// 12 edge midpoints, so many face pairs cross through each other's
    /// interiors along a chord. Faces 0..6 are the cube's, 6..14 the
    /// octahedron's.
    fn cube_and_octahedron() -> Poly {
        let (mut pts, mut faces) = cube([-1.0; 3], [1.0; 3]);
        let o = pts.len();
        pts.extend([
            p3(2.0, 0.0, 0.0),
            p3(-2.0, 0.0, 0.0),
            p3(0.0, 2.0, 0.0),
            p3(0.0, -2.0, 0.0),
            p3(0.0, 0.0, 2.0),
            p3(0.0, 0.0, -2.0),
        ]);
        // Outward-wound triangles, one per octant.
        for (sx, sy, sz) in [
            (1, 1, 1),
            (-1, 1, 1),
            (1, -1, 1),
            (-1, -1, 1),
            (1, 1, -1),
            (-1, 1, -1),
            (1, -1, -1),
            (-1, -1, -1),
        ] {
            let x = o + if sx > 0 { 0 } else { 1 };
            let y = o + if sy > 0 { 2 } else { 3 };
            let z = o + if sz > 0 { 4 } else { 5 };
            // The triangle x,y,z is counterclockwise seen from outside
            // exactly when the octant has an even number of negative signs.
            if (sx * sy * sz) > 0 {
                faces.push(vec![x, y, z]);
            } else {
                faces.push(vec![x, z, y]);
            }
        }
        (pts, faces)
    }

    /// Two faces cross through each other's interiors along a chord when
    /// they are not coplanar, neither is a face of the shared solid, and the
    /// segment where their planes meet passes through the interior of both
    /// closed faces for a positive length. Decided in the unturned frame by
    /// clipping the plane-plane line against each convex face.
    fn chord_len(obj: &Object, fa: FaceId, fb: FaceId) -> f64 {
        let (a, b) = (&obj.faces[fa], &obj.faces[fb]);
        let (na, nb) = (a.plane.normal(), b.plane.normal());
        let dir = na.cross(nb);
        if dir.length() < 1e-9 {
            return 0.0;
        }
        let dir = dir * (1.0 / dir.length());
        // A point on both planes: solve with the third direction `dir`.
        let da = -a.plane.signed_distance(Point3::new(0.0, 0.0, 0.0));
        let db = -b.plane.signed_distance(Point3::new(0.0, 0.0, 0.0));
        let denom = dir.dot(dir);
        let o = (nb.cross(dir) * da + dir.cross(na) * db) * (1.0 / denom);
        let o = Point3::new(o.x, o.y, o.z);
        // Interval of the line (o + t dir) inside a convex polygon.
        let interval = |f: FaceId| -> (f64, f64) {
            let ring: Vec<Point3> = obj.loop_positions(obj.faces[f].outer_loop).collect();
            let n = obj.faces[f].plane.normal();
            let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                // Inward normal of the edge within the face plane.
                let inward = n.cross(q - p);
                let s0 = inward.dot(o - p);
                let s1 = inward.dot(dir);
                if s1.abs() < 1e-12 {
                    if s0 < 0.0 {
                        return (1.0, 0.0);
                    }
                } else if s1 > 0.0 {
                    lo = lo.max(-s0 / s1);
                } else {
                    hi = hi.min(-s0 / s1);
                }
            }
            (lo, hi)
        };
        let ((l1, h1), (l2, h2)) = (interval(fa), interval(fb));
        (h1.min(h2) - l1.max(l2)).max(0.0)
    }

    fn orientations() -> Vec<Transform> {
        let r = |ax: [f64; 3], ang: f64| {
            Transform::rotation(Vec3::new(ax[0], ax[1], ax[2]), ang).unwrap()
        };
        vec![
            Transform::IDENTITY,
            r([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2),
            r([0.0, 1.0, 0.0], std::f64::consts::FRAC_PI_2),
            r([1.0, 2.0, 3.0], 0.7),
            r([-2.0, 1.0, 0.5], 2.1),
            r([0.3, -1.0, 0.9], -1.3),
            r([1.0, 1.0, 1.0], 0.4),
            r([0.0, 0.0, 1.0], 0.123),
        ]
    }

    /// The pairs of the cube and octahedron's 14 faces that share no vertex
    /// and whose interiors cross along a chord of positive length.
    fn chord_pairs(flat: &Object) -> Vec<(usize, usize)> {
        let ids: Vec<FaceId> = flat.faces.iter().map(|(f, _)| f).collect();
        assert_eq!(ids.len(), 14);
        let vs = |f: FaceId| -> Vec<VertexId> {
            flat.loop_half_edges(flat.faces[f].outer_loop)
                .map(|h| flat.half_edges[h].origin)
                .collect()
        };
        let mut chords = Vec::new();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                // Faces of one solid that meet at an edge or a corner are
                // neighbors, not a crossing.
                let (va, vb) = (vs(ids[i]), vs(ids[j]));
                if va.iter().any(|v| vb.contains(v)) {
                    continue;
                }
                if chord_len(flat, ids[i], ids[j]) > 1e-6 {
                    chords.push((i, j));
                }
            }
        }
        chords
    }

    /// Interpenetrating solids stay refused. Every pair of the 14 faces whose
    /// interiors cross along a chord of positive length is refused, in every
    /// orientation; accepting a point touch must not accept these. This
    /// includes the 12 pairs whose chord runs corner to corner through a
    /// face's edge midpoints, which main answered differently in different
    /// orientations.
    #[test]
    fn faces_improperly_contact_refuses_interpenetrating_chords_in_every_orientation() {
        let (pts, faces) = cube_and_octahedron();
        let flat = Object::from_polygons(&pts, &faces).expect("one object");
        let chords = chord_pairs(&flat);
        assert!(
            chords.len() == 24,
            "construction should give 24 chord crossings, got {}",
            chords.len()
        );
        let mut missed = Vec::new();
        for (oi, t) in orientations().iter().enumerate() {
            let tp: Vec<Point3> = pts.iter().map(|&p| t.apply_point(p)).collect();
            let obj = Object::from_polygons(&tp, &faces).expect("one object");
            let tids: Vec<FaceId> = obj.faces.iter().map(|(f, _)| f).collect();
            for &(i, j) in &chords {
                if !faces_improperly_contact(&obj, tids[i], tids[j]) {
                    missed.push(format!("orientation {oi}: faces {i} and {j} accepted"));
                }
            }
        }
        assert!(
            missed.is_empty(),
            "{} chord pairs accepted:\n{}",
            missed.len(),
            missed.join("\n")
        );
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(96))]

        /// Rotation invariance of the contact predicate: under a random
        /// rotation and translation of the whole object, every face pair of
        /// two touching solids answers exactly as the construction says
        /// (both closed faces hold a contact point, inside at least one of
        /// them; a point on both boundaries is a pinch), and the answer is
        /// the one the unturned object gives.
        #[test]
        fn contact_answers_match_the_construction_under_random_turns(
            ax in -1.0f64..1.0,
            ay in -1.0f64..1.0,
            az in -1.0f64..1.0,
            angle in -std::f64::consts::PI..std::f64::consts::PI,
            tx in -500.0f64..500.0,
            ty in -500.0f64..500.0,
            tz in -500.0f64..500.0,
        ) {
            let axis = Vec3::new(ax, ay, az);
            proptest::prop_assume!(axis.length() > 0.1);
            let turn = Transform::rotation(axis, angle)
                .unwrap()
                .then(&Transform::translation(Vec3::new(tx, ty, tz)));
            for (name, (pts, faces)) in configs() {
                let flat = Object::from_polygons(&pts, &faces).expect("two solids");
                let ids: Vec<FaceId> = flat.faces.iter().map(|(f, _)| f).collect();
                let turned_pts: Vec<Point3> = pts.iter().map(|&p| turn.apply_point(p)).collect();
                let turned = Object::from_polygons(&turned_pts, &faces).expect("two solids");
                let turned_ids: Vec<FaceId> = turned.faces.iter().map(|(f, _)| f).collect();
                proptest::prop_assert_eq!(ids.len(), turned_ids.len());
                let contacts = contact_points(name);
                for i in 0..ids.len() {
                    for j in (i + 1)..ids.len() {
                        let expected = contacts.iter().any(|&c| {
                            closed_face_holds(&flat, ids[i], c)
                                && closed_face_holds(&flat, ids[j], c)
                                && !(on_face_boundary(&flat, ids[i], c)
                                    && on_face_boundary(&flat, ids[j], c))
                        });
                        // Faces of one solid share their contacts; only pairs
                        // across the two solids are judged here.
                        let shares_vertex = {
                            let vs = |o: &Object, f: FaceId| -> Vec<VertexId> {
                                o.loop_half_edges(o.faces[f].outer_loop)
                                    .map(|h| o.half_edges[h].origin)
                                    .collect()
                            };
                            let (a, b) = (vs(&flat, ids[i]), vs(&flat, ids[j]));
                            a.iter().any(|v| b.contains(v))
                        };
                        let same_solid = (i < 6) == (j < 6);
                        if same_solid || shares_vertex {
                            continue;
                        }
                        let unturned = faces_improperly_contact(&flat, ids[i], ids[j]);
                        let got = faces_improperly_contact(&turned, turned_ids[i], turned_ids[j]);
                        proptest::prop_assert_eq!(
                            unturned, expected,
                            "{} faces {} and {} unturned", name, i, j
                        );
                        proptest::prop_assert_eq!(
                            got, expected,
                            "{} faces {} and {} turned {:?} by {}", name, i, j, axis, angle
                        );
                    }
                }
            }
        }

        /// Every chord crossing of the cube and octahedron stays refused
        /// under a random rotation and translation of the whole object.
        #[test]
        fn chord_crossings_stay_refused_under_random_turns(
            ax in -1.0f64..1.0,
            ay in -1.0f64..1.0,
            az in -1.0f64..1.0,
            angle in -std::f64::consts::PI..std::f64::consts::PI,
            tx in -500.0f64..500.0,
            ty in -500.0f64..500.0,
            tz in -500.0f64..500.0,
        ) {
            let axis = Vec3::new(ax, ay, az);
            proptest::prop_assume!(axis.length() > 0.1);
            let turn = Transform::rotation(axis, angle)
                .unwrap()
                .then(&Transform::translation(Vec3::new(tx, ty, tz)));
            let (pts, faces) = cube_and_octahedron();
            let flat = Object::from_polygons(&pts, &faces).expect("one object");
            let chords = chord_pairs(&flat);
            proptest::prop_assert_eq!(chords.len(), 24);
            let turned_pts: Vec<Point3> = pts.iter().map(|&p| turn.apply_point(p)).collect();
            let turned = Object::from_polygons(&turned_pts, &faces).expect("one object");
            let ids: Vec<FaceId> = turned.faces.iter().map(|(f, _)| f).collect();
            for &(i, j) in &chords {
                proptest::prop_assert!(
                    faces_improperly_contact(&turned, ids[i], ids[j]),
                    "faces {} and {} accepted, turned {:?} by {}", i, j, axis, angle
                );
            }
        }
    }
}
